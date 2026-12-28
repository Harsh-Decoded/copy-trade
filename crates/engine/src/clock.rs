//! The clock. Code that needs the time takes a [`Clock`] so tests can move it (standard 5.15, 13.4). `now` is the time
//! of day; `running_for` only ever goes forward, so a PC clock set back or forward cannot lengthen or shorten a
//! person's session.

use std::fmt::Debug;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use jiff::{SignedDuration, Timestamp};

pub trait Clock: Send + Sync + Debug + 'static {
    fn now(&self) -> Timestamp;

    /// Time since the clock was made, from the computer's monotonic clock.
    fn running_for(&self) -> Duration;
}

/// The computer's clock.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    started: Instant,
}

impl Default for SystemClock {
    fn default() -> Self {
        Self { started: Instant::now() }
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    fn running_for(&self) -> Duration {
        self.started.elapsed()
    }
}

/// A clock that moves only when told, for tests.
#[derive(Debug)]
pub struct ManualClock {
    at: Mutex<(Timestamp, Duration)>,
}

impl ManualClock {
    pub fn new(at: Timestamp) -> Self {
        Self { at: Mutex::new((at, Duration::ZERO)) }
    }

    /// Moves both the time of day and the running time.
    pub fn advance(&self, by: Duration) {
        let mut at = self.at.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let step = SignedDuration::try_from(by).expect("a test moves the clock by a sensible time");
        *at = (at.0.checked_add(step).expect("the test clock stays within the supported range"), at.1 + by);
    }

    /// Lets the time pass until `then`, which is not in the past.
    pub fn advance_to(&self, then: Timestamp) {
        let step = then.duration_since(self.now());
        self.advance(step.try_into().expect("a test moves the clock forward"));
    }

    /// Sets only the time of day, as when someone changes the PC's clock.
    pub fn set_time_of_day(&self, now: Timestamp) {
        self.at.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0 = now;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Timestamp {
        self.at.lock().unwrap_or_else(std::sync::PoisonError::into_inner).0
    }

    fn running_for(&self) -> Duration {
        self.at.lock().unwrap_or_else(std::sync::PoisonError::into_inner).1
    }
}
