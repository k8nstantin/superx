//! Ids and times, made together.
//!
//! The database's time index puts a time of a whole millisecond in the wrong
//! place inside its second, so none is made. Times and ids only rise, also when
//! the clock steps back, so the newest row is the last one written.

use std::fmt;
use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, SubsecRound, TimeDelta, Utc};
use surrealdb::types::Uuid;
use uuid::{ContextV7, Timestamp};

/// Where the time comes from.
pub trait Clock: Send + Sync {
    /// The time now.
    fn now(&self) -> DateTime<Utc>;
}

/// The machine's clock.
#[derive(Debug, Clone, Copy)]
pub struct MachineClock;

impl Clock for MachineClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// The id and the time of one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    /// A `UUIDv7` above every one made before it.
    pub(crate) id: Uuid,
    /// A time after every one made before it, never a whole millisecond.
    pub(crate) at: DateTime<Utc>,
}

/// The one maker of stamps of a process, shared by every fork.
pub(crate) struct Stamper {
    clock: Box<dyn Clock>,
    last: Mutex<Last>,
}

struct Last {
    at: Option<DateTime<Utc>>,
    context: ContextV7,
}

impl Stamper {
    pub(crate) fn new(clock: Box<dyn Clock>) -> Self {
        Self {
            clock,
            last: Mutex::new(Last {
                at: None,
                context: ContextV7::new(),
            }),
        }
    }

    /// The next stamp.
    pub(crate) fn next(&self) -> Stamp {
        // A holder that panicked left the last time as it was, which is still
        // the last: there is nothing to mend.
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let at = next_time(last.at, self.clock.now());
        last.at = Some(at);
        let seconds = u64::try_from(at.timestamp()).unwrap_or(0);
        let time = Timestamp::from_unix(&last.context, seconds, at.timestamp_subsec_nanos());
        Stamp {
            id: Uuid::from(uuid::Uuid::new_v7(time)),
            at,
        }
    }
}

impl fmt::Debug for Stamper {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Stamper")
    }
}

/// The time after `last` that `now` allows: later by a microsecond at least,
/// and never a whole millisecond.
fn next_time(last: Option<DateTime<Utc>>, now: DateTime<Utc>) -> DateTime<Utc> {
    let step = TimeDelta::microseconds(1);
    let now = now.trunc_subsecs(6);
    let at = match last {
        Some(last) if now <= last => last + step,
        Some(_) | None => now,
    };
    if at.timestamp_subsec_micros() % 1_000 == 0 {
        at + step
    } else {
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicI64, Ordering};

    /// A clock that stands still, steps back and gives whole milliseconds.
    struct Unruly(AtomicI64);

    impl Clock for Unruly {
        fn now(&self) -> DateTime<Utc> {
            let turn = self.0.fetch_add(1, Ordering::Relaxed);
            let millis = match turn % 4 {
                0 | 1 => turn / 2_000,
                2 => turn / 2_000 - 5_000,
                _ => turn / 1_000,
            };
            DateTime::from_timestamp_millis(1_800_000_000_000 + millis).expect("a time")
        }
    }

    #[test]
    fn a_hundred_thousand_stamps_only_rise_and_none_is_a_whole_millisecond() {
        let stamper = Stamper::new(Box::new(Unruly(AtomicI64::new(0))));
        let mut before = stamper.next();
        for _ in 0..100_000 {
            let stamp = stamper.next();
            assert!(stamp.at > before.at);
            assert!(stamp.id > before.id);
            assert_ne!(stamp.at.timestamp_subsec_nanos() % 1_000_000, 0);
            before = stamp;
        }
    }

    #[test]
    fn a_clock_that_moves_on_is_followed() {
        let at = |micros| DateTime::from_timestamp_micros(micros).expect("a time");
        assert_eq!(next_time(None, at(1_500)), at(1_500));
        assert_eq!(next_time(Some(at(1_500)), at(9_250)), at(9_250));
        assert_eq!(
            next_time(Some(at(1_500)), at(9_000)),
            at(9_001),
            "a whole millisecond is passed over"
        );
        assert_eq!(
            next_time(Some(at(1_999)), at(10)),
            at(2_001),
            "and so it is when the clock stepped back"
        );
    }
}
