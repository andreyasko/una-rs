//! A clock abstraction so time-dependent code can be tested deterministically.

use std::fmt;
use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};

pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> DateTime<Utc>;

    fn now_ms(&self) -> i64 {
        self.now().timestamp_millis()
    }

    /// The time to compare with a timestamp the database stamped. On a
    /// server it is [`now`](Self::now); a test's clock stands still weeks
    /// away from its database's, and measuring an age by it would say
    /// nothing.
    fn database_now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// Wall-clock time.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// A clock that only moves when told to.
pub struct ManualClock {
    now: Mutex<DateTime<Utc>>,
    /// How far a test has moved its database's time from the real one.
    database_ahead: Mutex<Duration>,
}

impl ManualClock {
    pub fn new(start: DateTime<Utc>) -> Self {
        Self {
            now: Mutex::new(start),
            database_ahead: Mutex::new(Duration::zero()),
        }
    }

    pub fn set(&self, to: DateTime<Utc>) {
        *self.lock() = to;
    }

    pub fn advance(&self, by: Duration) {
        let mut now = self.lock();
        *now += by;
    }

    /// Says the database's time is `by` ahead of the real one, for
    /// [`Clock::database_now`]. It leaves [`Clock::now`] where it is.
    pub fn set_database_ahead(&self, by: Duration) {
        *self
            .database_ahead
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = by;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, DateTime<Utc>> {
        // A poisoned lock still holds a valid timestamp.
        self.now.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Clock for ManualClock {
    fn now(&self) -> DateTime<Utc> {
        *self.lock()
    }

    fn database_now(&self) -> DateTime<Utc> {
        Utc::now()
            + *self
                .database_ahead
                .lock()
                .unwrap_or_else(|e| e.into_inner())
    }
}

impl fmt::Debug for ManualClock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ManualClock").field(&self.now()).finish()
    }
}
