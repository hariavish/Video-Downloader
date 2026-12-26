use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub struct WatchdogConfig {
    /// Threshold after which a slow-operation warning is emitted (default 15s).
    pub slow_threshold: Duration,
    /// Hard timeout for link analysis (default 45s).
    pub check_timeout: Duration,
    /// Idle/stall timeout when no progress or output arrives during a download (default 30s).
    pub stall_timeout: Duration,
}

impl Default for WatchdogConfig {
    fn default() -> Self {
        Self {
            slow_threshold: Duration::from_secs(15),
            check_timeout: Duration::from_secs(45),
            stall_timeout: Duration::from_secs(30),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchdogTick {
    Ok,
    SlowWarning { elapsed_secs: u64 },
    TimedOut { elapsed_secs: u64 },
}

/// Tracks elapsed and idle durations for a single long-running operation.
pub struct OperationWatchdog {
    started_at: Instant,
    last_activity: Instant,
    slow_threshold: Duration,
    hard_limit: Duration,
    slow_emitted: bool,
}

impl OperationWatchdog {
    pub fn new(slow_threshold: Duration, hard_limit: Duration) -> Self {
        let now = Instant::now();
        Self {
            started_at: now,
            last_activity: now,
            slow_threshold,
            hard_limit,
            slow_emitted: false,
        }
    }

    pub fn mark_activity(&mut self) {
        self.last_activity = Instant::now();
    }

    pub fn elapsed(&self) -> Duration {
        self.started_at.elapsed()
    }

    pub fn idle(&self) -> Duration {
        self.last_activity.elapsed()
    }

    /// Evaluates total elapsed time for bounded checks (or idle time for stall-monitored downloads).
    pub fn evaluate(&mut self, check_idle_only: bool) -> WatchdogTick {
        let measured = if check_idle_only {
            self.last_activity.elapsed()
        } else {
            self.started_at.elapsed()
        };

        if measured >= self.hard_limit {
            return WatchdogTick::TimedOut {
                elapsed_secs: self.started_at.elapsed().as_secs(),
            };
        }

        if !self.slow_emitted && self.started_at.elapsed() >= self.slow_threshold {
            self.slow_emitted = true;
            return WatchdogTick::SlowWarning {
                elapsed_secs: self.started_at.elapsed().as_secs(),
            };
        }

        WatchdogTick::Ok
    }
}
