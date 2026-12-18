use std::collections::VecDeque;
use std::time::Duration;

use tokio::sync::{Mutex, Notify};

/// Pure sliding-window admission decision over an ordered timestamp log.
///
/// Returns `None` when the request is admitted (the timestamp is appended);
/// returns `Some(wait)` when the window is full, where `wait` is how long the
/// caller must wait before the oldest timestamp expires and admission can be
/// retried. This function is the entire RPM policy; [`RateLimiter`] is only an
/// async interpreter around it.
fn plan_admission(
    timestamps: &mut VecDeque<std::time::Instant>,
    now: std::time::Instant,
    max_requests: usize,
    window: Duration,
) -> Option<Duration> {
    while timestamps
        .front()
        .is_some_and(|oldest| now.duration_since(*oldest) >= window)
    {
        timestamps.pop_front();
    }
    if timestamps.len() < max_requests {
        timestamps.push_back(now);
        return None;
    }
    let oldest = timestamps.front().copied()?;
    let elapsed = now.duration_since(oldest);
    Some(window.saturating_sub(elapsed).max(Duration::from_millis(1)))
}

/// Async sliding-window rate limiter enforcing the NIM free-tier request cap.
pub struct RateLimiter {
    timestamps: Mutex<VecDeque<std::time::Instant>>,
    notify: Notify,
    max_requests: usize,
    window: Duration,
}

impl RateLimiter {
    pub fn new(max_requests: usize, window: Duration) -> Self {
        Self {
            timestamps: Mutex::new(VecDeque::new()),
            notify: Notify::new(),
            max_requests,
            window,
        }
    }

    /// Current number of requests counted inside the window.
    pub async fn in_window(&self) -> usize {
        let mut timestamps = self.timestamps.lock().await;
        prune(&mut timestamps, std::time::Instant::now(), self.window);
        timestamps.len()
    }

    /// Wait until the request may proceed, record it against the window, and
    /// return the number of requests now counted inside the window.
    pub async fn acquire(&self) -> usize {
        loop {
            let wait = {
                let mut timestamps = self.timestamps.lock().await;
                plan_admission(
                    &mut timestamps,
                    std::time::Instant::now(),
                    self.max_requests,
                    self.window,
                )
            };
            let Some(wait) = wait else {
                self.notify.notify_one();
                let timestamps = self.timestamps.lock().await;
                return timestamps.len();
            };
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = self.notify.notified() => {}
            }
        }
    }
}

fn prune(timestamps: &mut VecDeque<std::time::Instant>, now: std::time::Instant, window: Duration) {
    while timestamps
        .front()
        .is_some_and(|oldest| now.duration_since(*oldest) >= window)
    {
        timestamps.pop_front();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limiter_with(max_requests: usize) -> RateLimiter {
        RateLimiter::new(max_requests, Duration::from_secs(60))
    }

    #[test]
    fn admits_requests_while_window_has_capacity() {
        let mut timestamps = VecDeque::new();
        let now = std::time::Instant::now();

        assert_eq!(
            plan_admission(&mut timestamps, now, 40, Duration::from_secs(60)),
            None
        );
        assert_eq!(
            plan_admission(&mut timestamps, now, 40, Duration::from_secs(60)),
            None
        );
        assert_eq!(timestamps.len(), 2);
    }

    #[test]
    fn blocks_admission_when_window_is_full() {
        let mut timestamps = VecDeque::new();
        let start = std::time::Instant::now();
        for offset in 0..40 {
            timestamps.push_back(start + Duration::from_millis(offset));
        }

        let wait = plan_admission(
            &mut timestamps,
            start + Duration::from_millis(41),
            40,
            Duration::from_secs(60),
        );

        let wait = wait.expect("window is full so admission must wait");
        // The oldest entry (offset 0) expires 60 s after it was recorded.
        assert_eq!(wait, Duration::from_secs(60) - Duration::from_millis(41));
        // Waiting must not mutate the log.
        assert_eq!(timestamps.len(), 40);
    }

    #[test]
    fn prunes_expired_entries_before_deciding() {
        let mut timestamps = VecDeque::new();
        let start = std::time::Instant::now();
        for offset in 0..40 {
            timestamps.push_back(start + Duration::from_millis(offset));
        }

        // 61 s later every earlier entry has left the window.
        let later = start + Duration::from_secs(61);
        assert_eq!(
            plan_admission(&mut timestamps, later, 40, Duration::from_secs(60)),
            None
        );
        assert_eq!(timestamps.len(), 1);
    }

    #[test]
    fn never_reports_zero_wait_when_full() {
        let mut timestamps = VecDeque::new();
        let start = std::time::Instant::now();
        for _ in 0..40 {
            timestamps.push_back(start);
        }

        // 1 ms before the edge: the oldest entry is still inside the window,
        // so the only choice is the minimal wait until it expires.
        let wait = plan_admission(
            &mut timestamps,
            start + Duration::from_secs(60) - Duration::from_millis(1),
            40,
            Duration::from_secs(60),
        );

        assert_eq!(wait, Some(Duration::from_millis(1)));
    }

    #[tokio::test]
    async fn acquire_admits_within_capacity_without_delay() {
        let limiter = limiter_with(3);
        assert_eq!(limiter.acquire().await, 1);
        assert_eq!(limiter.acquire().await, 2);
        assert_eq!(limiter.acquire().await, 3);
        assert_eq!(limiter.in_window().await, 3);
    }

    #[tokio::test]
    async fn acquire_blocks_until_capacity_frees() {
        let limiter = RateLimiter::new(1, Duration::from_millis(20));
        let first = tokio::time::Instant::now();
        limiter.acquire().await;
        limiter.acquire().await;
        // The second acquire can only return after the window rolled over.
        assert!(first.elapsed() >= Duration::from_millis(20));
        assert_eq!(limiter.in_window().await, 1);
    }
}
