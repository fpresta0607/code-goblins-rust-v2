use goblins_core::{
    phone_devices::{IDLE_LIFETIME_MS, LAST_SEEN_RESOLUTION_MS, PhoneDevice},
    state::Clock,
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::Duration,
};
use tokio_util::sync::CancellationToken;

struct DeviceLife {
    ended: CancellationToken,
    absolute_ms: AtomicI64,
    idle_ms: AtomicI64,
    noted_ms: AtomicI64,
    is_watched: AtomicBool,
}

impl DeviceLife {
    fn deadline_ms(&self) -> i64 {
        self.absolute_ms
            .load(Ordering::SeqCst)
            .min(self.idle_ms.load(Ordering::SeqCst))
    }
}

pub struct PhoneSessions {
    engine: crate::engine_api::EngineStop,
    clock: Arc<dyn Clock>,
    devices: Mutex<HashMap<String, Arc<DeviceLife>>>,
}

impl PhoneSessions {
    pub fn new(clock: Arc<dyn Clock>, engine: crate::engine_api::EngineStop) -> Self {
        Self {
            clock,
            engine,
            devices: Mutex::new(HashMap::new()),
        }
    }

    fn life(&self, device_id: &str) -> Arc<DeviceLife> {
        self.devices
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(device_id.to_owned())
            .or_insert_with(|| {
                Arc::new(DeviceLife {
                    ended: CancellationToken::new(),
                    absolute_ms: AtomicI64::new(i64::MAX),
                    idle_ms: AtomicI64::new(i64::MIN),
                    noted_ms: AtomicI64::new(i64::MIN),
                    is_watched: AtomicBool::new(false),
                })
            })
            .clone()
    }

    pub fn handle(&self, device_id: &str) -> CancellationToken {
        self.life(device_id).ended.clone()
    }

    pub fn end(&self, device_id: &str) {
        self.life(device_id).ended.cancel();
    }

    pub fn seen(&self, device: &PhoneDevice) {
        let life = self.life(&device.id);
        life.absolute_ms
            .store(device.expires_at_ms, Ordering::SeqCst);
        if let Some(idle) = device.idle_expires_at_ms {
            life.idle_ms.fetch_max(idle, Ordering::SeqCst);
        }
    }

    pub fn hold(&self, device: &PhoneDevice) -> CancellationToken {
        self.seen(device);
        let life = self.life(&device.id);
        if !life.is_watched.swap(true, Ordering::SeqCst) {
            let stopped = self.engine.requested();
            let watcher = watch(self.clock.clone(), life.clone());
            self.engine.tasks.spawn(async move {
                tokio::select! { () = stopped => {}, () = watcher => {} }
            });
        }
        life.ended.clone()
    }

    pub fn touched(&self, device_id: &str) -> bool {
        let life = self.life(device_id);
        let now = self.clock.now_ms();
        life.idle_ms
            .fetch_max(now.saturating_add(IDLE_LIFETIME_MS), Ordering::SeqCst);
        let noted = life.noted_ms.load(Ordering::SeqCst);
        now.saturating_sub(noted) >= LAST_SEEN_RESOLUTION_MS
            && life
                .noted_ms
                .compare_exchange(noted, now, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
    }
}

async fn watch(clock: Arc<dyn Clock>, life: Arc<DeviceLife>) {
    loop {
        let now = clock.now_ms();
        let deadline = life.deadline_ms();
        if now >= deadline {
            life.ended.cancel();
            return;
        }
        let wait = Duration::from_millis(u64::try_from(deadline - now).unwrap_or(u64::MAX));
        let Some(at) = tokio::time::Instant::now().checked_add(wait) else {
            life.ended.cancelled().await;
            return;
        };
        tokio::select! {
            () = life.ended.cancelled() => return,
            () = tokio::time::sleep_until(at) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use goblins_core::phone_devices::{PhoneKind, PhoneStatus};

    const BASE_MS: i64 = 1_000_000;
    const DAY_MS: i64 = 24 * 60 * 60 * 1000;

    struct PausedClock(tokio::time::Instant);
    impl Clock for PausedClock {
        fn now_ms(&self) -> i64 {
            BASE_MS.saturating_add(i64::try_from(self.0.elapsed().as_millis()).unwrap_or(i64::MAX))
        }
    }

    fn sessions() -> PhoneSessions {
        PhoneSessions::new(
            Arc::new(PausedClock(tokio::time::Instant::now())),
            Default::default(),
        )
    }

    fn device(expires_at_ms: i64, idle_expires_at_ms: i64) -> PhoneDevice {
        PhoneDevice {
            id: "phone".into(),
            label: "Pixel".into(),
            kind: PhoneKind::OwnerPhone,
            created_at_ms: BASE_MS,
            expires_at_ms,
            idle_expires_at_ms: Some(idle_expires_at_ms),
            last_seen_at_ms: Some(BASE_MS),
            status: PhoneStatus::Paired,
            push: false,
        }
    }

    async fn pass(milliseconds: u64) {
        tokio::time::advance(Duration::from_millis(milliseconds)).await;
        tokio::task::yield_now().await;
    }

    #[tokio::test(start_paused = true)]
    async fn an_open_connection_ends_at_the_phones_absolute_expiry() {
        let sessions = sessions();
        let held = sessions.hold(&device(BASE_MS + 10_000, BASE_MS + 7 * DAY_MS));

        pass(9_999).await;
        let before = held.is_cancelled();
        pass(1).await;

        assert!(!before);
        assert!(held.is_cancelled());
    }

    #[tokio::test(start_paused = true)]
    async fn an_open_connection_ends_after_seven_idle_days_unless_the_phone_acts() {
        let sessions = sessions();
        let held = sessions.hold(&device(BASE_MS + 30 * DAY_MS, BASE_MS + 7 * DAY_MS));

        pass(3 * 24 * 60 * 60 * 1000).await;
        sessions.touched("phone");
        pass(4 * 24 * 60 * 60 * 1000).await;
        let past_the_first_idle_limit = held.is_cancelled();
        pass(3 * 24 * 60 * 60 * 1000 - 1).await;
        let just_before = held.is_cancelled();
        pass(1).await;

        assert!(!past_the_first_idle_limit);
        assert!(!just_before);
        assert!(held.is_cancelled());
    }

    #[tokio::test(start_paused = true)]
    async fn activity_asks_for_last_seen_at_most_once_a_minute() {
        let sessions = sessions();
        sessions.hold(&device(BASE_MS + 30 * DAY_MS, BASE_MS + 7 * DAY_MS));

        let first = sessions.touched("phone");
        pass(59_999).await;
        let within_the_minute = sessions.touched("phone");
        pass(1).await;
        let after_the_minute = sessions.touched("phone");

        assert!(first);
        assert!(!within_the_minute);
        assert!(after_the_minute);
    }

    #[tokio::test(start_paused = true)]
    async fn revoking_ends_what_the_phone_holds_before_any_deadline() {
        let sessions = sessions();
        let held = sessions.hold(&device(BASE_MS + 30 * DAY_MS, BASE_MS + 7 * DAY_MS));

        sessions.end("phone");
        let after_revoke = sessions.handle("phone");

        assert!(held.is_cancelled());
        assert!(after_revoke.is_cancelled());
    }
}
