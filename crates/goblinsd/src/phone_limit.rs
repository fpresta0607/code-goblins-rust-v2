use goblins_core::state::Clock;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
};

pub(crate) const UNPAIRED_REQUESTS_PER_MINUTE: usize = 60;
const MINUTE_MS: i64 = 60_000;

pub(crate) struct UnpairedLimit {
    clock: Arc<dyn Clock>,
    admitted_at_ms: Mutex<VecDeque<i64>>,
}

impl UnpairedLimit {
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            admitted_at_ms: Mutex::new(VecDeque::with_capacity(UNPAIRED_REQUESTS_PER_MINUTE)),
        }
    }

    pub(crate) fn admits(&self) -> bool {
        let now = self.clock.now_ms();
        let mut admitted = self
            .admitted_at_ms
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while admitted
            .front()
            .is_some_and(|at| *at <= now.saturating_sub(MINUTE_MS))
        {
            admitted.pop_front();
        }
        if admitted.len() >= UNPAIRED_REQUESTS_PER_MINUTE {
            return false;
        }
        admitted.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};

    struct TestClock(AtomicI64);
    impl Clock for TestClock {
        fn now_ms(&self) -> i64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn sixty_unpaired_requests_pass_in_a_minute_and_the_next_waits_for_the_oldest() {
        let clock = Arc::new(TestClock(AtomicI64::new(1_000_000)));
        let limit = UnpairedLimit::new(clock.clone());

        let first_minute: Vec<bool> = (0..=UNPAIRED_REQUESTS_PER_MINUTE)
            .map(|_| limit.admits())
            .collect();
        clock.0.fetch_add(MINUTE_MS - 1, Ordering::SeqCst);
        let still_full = limit.admits();
        clock.0.fetch_add(1, Ordering::SeqCst);
        let after_a_minute = limit.admits();

        assert!(
            first_minute[..UNPAIRED_REQUESTS_PER_MINUTE]
                .iter()
                .all(|admitted| *admitted)
        );
        assert!(!first_minute[UNPAIRED_REQUESTS_PER_MINUTE]);
        assert!(!still_full);
        assert!(after_a_minute);
    }
}
