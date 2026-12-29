//! Limits how often a crashed page is reloaded.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(60);
const MAX_RELOADS: usize = 3;

/// Allows a few reloads per minute; past that the page is left alone until
/// the user reconnects.
#[derive(Debug, Default)]
pub struct CrashLimiter {
    crashes: VecDeque<Instant>,
}

impl CrashLimiter {
    /// Records a crash and says whether to reload the page.
    pub fn should_reload(&mut self, now: Instant) -> bool {
        self.crashes
            .retain(|&at| now.saturating_duration_since(at) < WINDOW);
        self.crashes.push_back(now);
        self.crashes.len() <= MAX_RELOADS
    }

    pub fn reset(&mut self) {
        self.crashes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stops_after_three_reloads_in_a_minute() {
        let mut limiter = CrashLimiter::default();
        let t0 = Instant::now();
        for i in 0..3 {
            assert!(limiter.should_reload(t0 + Duration::from_secs(i)));
        }
        assert!(!limiter.should_reload(t0 + Duration::from_secs(3)));
        limiter.reset();
        assert!(limiter.should_reload(t0 + Duration::from_secs(4)));
    }

    #[test]
    fn occasional_crashes_always_reload() {
        let mut limiter = CrashLimiter::default();
        let t0 = Instant::now();
        for i in 0..10 {
            assert!(limiter.should_reload(t0 + Duration::from_secs(i * 30)));
        }
    }
}
