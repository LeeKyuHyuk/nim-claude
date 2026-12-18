//! Shared state between the axum proxy server and the eframe GUI.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config::ProxySettings;
use crate::proxy::limiter::RateLimiter;

/// Lifetime counters shown on the GUI Status tab.
#[derive(Debug, Default)]
pub struct Counters {
    pub requests_total: AtomicU64,
    pub requests_ok: AtomicU64,
    pub requests_failed: AtomicU64,
    /// Upstream-reported prompt tokens, summed over completed requests.
    pub tokens_in: AtomicU64,
    /// Upstream-reported completion tokens, summed over completed requests.
    pub tokens_out: AtomicU64,
    /// Wall-clock time spent waiting on upstream, in nanoseconds.
    upstream_nanos: AtomicU64,
}

impl Counters {
    pub fn ok(&self) {
        self.requests_total.fetch_add(1, Ordering::Relaxed);
        self.requests_ok.fetch_add(1, Ordering::Relaxed);
    }

    pub fn failed(&self) {
        self.requests_total.fetch_add(1, Ordering::Relaxed);
        self.requests_failed.fetch_add(1, Ordering::Relaxed);
    }

    /// Accumulate one completed upstream call's usage and wall time.
    pub fn record_usage(&self, tokens_in: u64, tokens_out: u64, elapsed: Duration) {
        self.tokens_in.fetch_add(tokens_in, Ordering::Relaxed);
        self.tokens_out.fetch_add(tokens_out, Ordering::Relaxed);
        let nanos = u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
        self.upstream_nanos.fetch_add(nanos, Ordering::Relaxed);
    }

    /// Lifetime average output rate: total completion tokens over total
    /// upstream wall time. 0.0 until the first completed request.
    pub fn avg_tokens_per_second(&self) -> f64 {
        let out = self.tokens_out.load(Ordering::Relaxed) as f64;
        let seconds = self.upstream_nanos.load(Ordering::Relaxed) as f64 / 1e9;
        if seconds <= 0.0 { 0.0 } else { out / seconds }
    }

    pub fn load_u64(&self, counter: &AtomicU64) -> u64 {
        counter.load(Ordering::Relaxed)
    }
}

/// Whether the proxy server is listening, with the address it bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerStatus {
    Starting,
    Running { addr: String },
    Failed { message: String },
}

impl ServerStatus {
    /// Short lowercase label for logs and the GUI.
    pub fn to_label(&self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running { .. } => "running",
            Self::Failed { .. } => "failed",
        }
    }
}

/// State shared between the GUI thread and the proxy runtime.
pub struct AppState {
    /// Current provider settings; the GUI writes, each request reads.
    pub settings: Mutex<ProxySettings>,
    pub limiter: RateLimiter,
    pub counters: Counters,
    pub status: Mutex<ServerStatus>,
    /// Last observed request count inside the RPM window, for lock-free GUI reads.
    rpm_in_window: AtomicU64,
}

impl AppState {
    pub fn new(settings: ProxySettings) -> Arc<Self> {
        let limiter = RateLimiter::new(
            crate::config::MAX_REQUESTS_PER_WINDOW,
            std::time::Duration::from_secs(crate::config::RATE_WINDOW_SECONDS),
        );
        Arc::new(Self {
            settings: Mutex::new(settings),
            limiter,
            counters: Counters::default(),
            status: Mutex::new(ServerStatus::Starting),
            rpm_in_window: AtomicU64::new(0),
        })
    }

    /// Requests currently counted inside the RPM window (GUI-friendly read).
    pub fn rpm_in_window(&self) -> u64 {
        self.rpm_in_window.load(Ordering::Relaxed)
    }

    /// Publish the window count observed after the most recent admission.
    pub fn set_rpm_in_window(&self, count: usize) {
        self.rpm_in_window.store(count as u64, Ordering::Relaxed);
    }

    pub fn snapshot_settings(&self) -> ProxySettings {
        match self.settings.lock() {
            Ok(settings) => settings.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    pub fn store_settings(&self, settings: ProxySettings) {
        match self.settings.lock() {
            Ok(mut guard) => *guard = settings,
            Err(poisoned) => *poisoned.into_inner() = settings,
        }
    }

    pub fn status(&self) -> ServerStatus {
        match self.status.lock() {
            Ok(status) => status.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    pub fn set_status(&self, status: ServerStatus) {
        match self.status.lock() {
            Ok(mut guard) => *guard = status,
            Err(poisoned) => *poisoned.into_inner() = status,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> Arc<AppState> {
        AppState::new(ProxySettings::default())
    }

    #[test]
    fn counters_track_ok_and_failed_requests() {
        let state = test_state();
        state.counters.ok();
        state.counters.ok();
        state.counters.failed();

        assert_eq!(state.counters.load_u64(&state.counters.requests_total), 3);
        assert_eq!(state.counters.load_u64(&state.counters.requests_ok), 2);
        assert_eq!(state.counters.load_u64(&state.counters.requests_failed), 1);
    }

    #[test]
    fn record_usage_accumulates_tokens_and_time() {
        let state = test_state();
        state
            .counters
            .record_usage(100, 50, std::time::Duration::from_secs(2));
        state
            .counters
            .record_usage(10, 25, std::time::Duration::from_secs(2));

        assert_eq!(state.counters.load_u64(&state.counters.tokens_in), 110);
        assert_eq!(state.counters.load_u64(&state.counters.tokens_out), 75);
        assert!((state.counters.avg_tokens_per_second() - 18.75).abs() < 1e-9);
    }

    #[test]
    fn avg_tokens_per_second_is_zero_before_any_request() {
        let state = test_state();
        assert_eq!(state.counters.avg_tokens_per_second(), 0.0);
    }

    #[test]
    fn settings_round_trip_through_the_shared_lock() {
        let state = test_state();
        let mut settings = state.snapshot_settings();
        settings.model = "changed".to_string();

        state.store_settings(settings);

        assert_eq!(state.snapshot_settings().model, "changed");
    }

    #[test]
    fn status_transitions_starting_to_running() {
        let state = test_state();
        assert_eq!(state.status(), ServerStatus::Starting);

        state.set_status(ServerStatus::Running {
            addr: "127.0.0.1:8090".to_string(),
        });

        assert_eq!(
            state.status(),
            ServerStatus::Running {
                addr: "127.0.0.1:8090".to_string()
            }
        );
    }
}
