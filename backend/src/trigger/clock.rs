use std::{future::Future, time::{Duration, SystemTime}};

use chrono::{DateTime, Utc};

/// The scheduler samples UTC and a monotonic clock that stops when the machine sleeps.
pub trait Clock: Send + 'static {
    fn sample(&self) -> ClockSample;
    fn sleep(&mut self, delay: Duration) -> impl Future<Output = ()> + Send;
}

#[derive(Clone, Copy)]
pub struct ClockSample {
    pub(super) wall: DateTime<Utc>,
    awake_before: Duration,
    awake_after: Duration,
}

impl ClockSample {
    pub fn new(wall: DateTime<Utc>, awake: Duration) -> Self {
        Self { wall, awake_before: awake, awake_after: awake }
    }

    pub(super) fn follows(self, previous: Self) -> bool {
        let Ok(wall_elapsed) = (self.wall - previous.wall).to_std() else { return false; };
        let earliest = self.awake_before.saturating_sub(previous.awake_after);
        let latest = self.awake_after.saturating_sub(previous.awake_before);
        // The UTC and awake clocks advance at independently adjusted rates. This
        // bounds sampling drift, not the time a wake is allowed to be late.
        let drift = Duration::from_millis(2);
        wall_elapsed >= earliest.saturating_sub(drift) && wall_elapsed <= latest.saturating_add(drift)
    }
}

pub(super) struct SystemClock;

impl Clock for SystemClock {
    fn sample(&self) -> ClockSample {
        // Bracket the wall-clock query so scheduler preemption during sampling
        // cannot by itself be mistaken for a clock change or suspension.
        let awake_before = awake_time();
        let wall = SystemTime::now().into();
        let awake_after = awake_time();
        ClockSample { wall, awake_before, awake_after }
    }

    fn sleep(&mut self, delay: Duration) -> impl Future<Output = ()> + Send {
        tokio::time::sleep(delay)
    }
}

#[cfg(windows)]
fn awake_time() -> Duration {
    use windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTimePrecise;
    let mut ticks = 0;
    // SAFETY: the API writes one u64 count of 100-nanosecond intervals.
    unsafe { QueryUnbiasedInterruptTimePrecise(&mut ticks) };
    Duration::from_nanos(ticks * 100)
}

#[cfg(not(windows))]
fn awake_time() -> Duration {
    use std::{sync::LazyLock, time::Instant};
    static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);
    STARTED.elapsed()
}
