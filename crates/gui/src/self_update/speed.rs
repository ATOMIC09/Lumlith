//! The speed of a download, as the mean of the last few seconds.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The span the mean is taken over.
const SPAN: Duration = Duration::from_secs(3);
/// The least span divided by, so that the first bytes do not give a wild number.
const LEAST: Duration = Duration::from_millis(500);

/// The bytes that came lately.
pub struct Speed {
    start: Instant,
    came: VecDeque<(Instant, u64)>,
}

impl Speed {
    /// Nothing has come since `start`.
    pub fn new(start: Instant) -> Speed {
        Speed {
            start,
            came: VecDeque::new(),
        }
    }

    /// Notes `bytes` that came at `now`.
    pub fn add(&mut self, now: Instant, bytes: u64) {
        self.came.push_back((now, bytes));
        while self.came.front().is_some_and(|&(at, _)| now - at >= SPAN) {
            self.came.pop_front();
        }
    }

    /// Bytes per second at `now`; 0 when nothing came in the span.
    pub fn per_second(&self, now: Instant) -> u64 {
        let recent = self.came.iter();
        let recent = recent.filter(|(at, _)| now.saturating_duration_since(*at) < SPAN);
        let bytes: u64 = recent.map(|&(_, bytes)| bytes).sum();
        let span = now.saturating_duration_since(self.start).clamp(LEAST, SPAN);
        (bytes as f64 / span.as_secs_f64()) as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mean_of_the_last_three_seconds() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut speed = Speed::new(start);
        assert_eq!(speed.per_second(start), 0);
        speed.add(at(100), 1000);
        assert_eq!(speed.per_second(at(100)), 2000);
        speed.add(at(1000), 1000);
        assert_eq!(speed.per_second(at(2000)), 1000);
        speed.add(at(4000), 3000);
        // Only the last is within the span.
        assert_eq!(speed.per_second(at(4500)), 1000);
        assert_eq!(speed.per_second(at(7000)), 0);
    }
}
