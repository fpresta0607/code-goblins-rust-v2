use goblins_core::state::Clock;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

pub(crate) const UNPAIRED_REQUESTS_PER_MINUTE: usize = 60;
pub(crate) const PAIRING_REQUESTS_PER_MINUTE: usize = 10;
const MINUTE_MS: i64 = 60_000;

pub(crate) struct RequestBudget {
    clock: Arc<dyn Clock>,
    per_minute: usize,
    admitted_at_ms: Mutex<VecDeque<i64>>,
}

impl RequestBudget {
    pub(crate) fn new(clock: Arc<dyn Clock>, per_minute: usize) -> Self {
        Self {
            clock,
            per_minute,
            admitted_at_ms: Mutex::new(VecDeque::with_capacity(per_minute)),
        }
    }

    pub(crate) fn admit(&self) -> Result<(), Duration> {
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
        if admitted.len() >= self.per_minute {
            let oldest = admitted.front().copied().unwrap_or(now);
            let wait = oldest.saturating_add(MINUTE_MS).saturating_sub(now).max(1);
            return Err(Duration::from_millis(u64::try_from(wait).unwrap_or(1)));
        }
        admitted.push_back(now);
        Ok(())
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
        let budget = RequestBudget::new(clock.clone(), UNPAIRED_REQUESTS_PER_MINUTE);

        let first_minute: Vec<Result<(), Duration>> = (0..=UNPAIRED_REQUESTS_PER_MINUTE)
            .map(|_| budget.admit())
            .collect();
        clock.0.fetch_add(MINUTE_MS - 1, Ordering::SeqCst);
        let still_full = budget.admit();
        clock.0.fetch_add(1, Ordering::SeqCst);
        let after_a_minute = budget.admit();

        assert!(
            first_minute[..UNPAIRED_REQUESTS_PER_MINUTE]
                .iter()
                .all(Result::is_ok)
        );
        assert_eq!(
            first_minute[UNPAIRED_REQUESTS_PER_MINUTE],
            Err(Duration::from_secs(60))
        );
        assert_eq!(still_full, Err(Duration::from_millis(1)));
        assert!(after_a_minute.is_ok());
    }
}
