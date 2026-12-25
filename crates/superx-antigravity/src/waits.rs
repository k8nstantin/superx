//! What failed and is left alone for a while: how long, and which transcripts.
//! It reads no clock: the time is given to it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::params::Params;
use crate::transcript::Place;
use crate::Error;

/// The least wait there is but the catch-up pause: the code rules'
/// min-retry-secs, a bound and not a tunable. The loop's waits use it too.
pub const MIN_WAIT: Duration = Duration::from_secs(1); // skill-allow: §9-duration — specs/rules/code.xml min-retry-secs, a floor not a policy

/// The wait before the next try of what failed: the poll, never less than a
/// second, after the first failure; twice the wait before after each further
/// one; never more than `attr_antigravity_retry_max_secs`.
#[must_use]
pub fn retry_wait(before: Option<Duration>, p: &Params) -> Duration {
    let wait = before.map_or(Duration::from_secs(p.poll_secs), |w| w.saturating_mul(2));
    wait.min(Duration::from_secs(p.retry_max_secs))
        .max(MIN_WAIT)
}

/// What a transcript that failed waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Until {
    /// A time, and the wait it came of.
    Time { next: Duration, wait: Duration },
    /// A line longer than `max_bytes` to be allowed, by another value of
    /// `attr_antigravity_line_bytes_max`, or to be gone: the file then has
    /// fewer than `file_bytes`, its size when it was last looked at.
    Line { max_bytes: u64, file_bytes: u64 },
}

/// A transcript that failed and is left alone until then.
#[derive(Debug)]
struct Waiting {
    place: Place,
    error: String,
    until: Until,
}

/// The transcripts that failed, by their paths.
#[derive(Debug, Default)]
pub struct Waits(BTreeMap<PathBuf, Waiting>);

impl Waits {
    /// Whether the transcript at `path` is left alone at `now`, not even
    /// looked at.
    #[must_use]
    pub fn holds(&self, path: &Path, now: Duration) -> bool {
        self.0.get(path).is_some_and(|w| match w.until {
            Until::Time { next, .. } => now < next,
            Until::Line { .. } => false,
        })
    }

    /// Whether the transcript at `path`, which has `size` bytes now, still
    /// waits at a line too long. When it does not, that wait is over, also when
    /// the pass ends before the transcript is tried.
    pub fn holds_at_line(&mut self, path: &Path, size: u64, p: &Params) -> bool {
        let Some(Until::Line {
            max_bytes,
            file_bytes,
        }) = self.0.get_mut(path).map(|w| &mut w.until)
        else {
            return false;
        };
        if *max_bytes != p.line_bytes_max || size < *file_bytes {
            self.end(path);
            return false;
        }
        *file_bytes = size;
        true
    }

    /// The transcript at `place` failed at `now` with `e`: how long it waits;
    /// none when it waits at a line too long.
    pub fn after(
        &mut self,
        e: &Error,
        place: &Place,
        now: Duration,
        p: &Params,
    ) -> Option<Duration> {
        let before = self.0.get(&place.path).and_then(|w| match w.until {
            Until::Time { wait, .. } => Some(wait),
            Until::Line { .. } => None,
        });
        let (until, waits) = if let Error::LineTooLong {
            max_bytes,
            file_bytes,
            ..
        } = *e
        {
            let until = Until::Line {
                max_bytes,
                file_bytes,
            };
            (until, None)
        } else {
            let wait = retry_wait(before, p);
            let next = now.saturating_add(wait);
            (Until::Time { next, wait }, Some(wait))
        };
        let waiting = Waiting {
            place: place.clone(),
            error: e.said(),
            until,
        };
        self.0.insert(place.path.clone(), waiting);
        waits
    }

    /// A try of the transcript at `path` did not fail, or its file is gone.
    pub fn end(&mut self, path: &Path) {
        self.0.remove(path);
    }

    /// Those that wait at a line too long are tried again.
    pub fn try_long_lines_again(&mut self) {
        self.0.retain(|_, w| matches!(w.until, Until::Time { .. }));
    }

    /// Why the transcript at `path` failed, and when it is tried again: none
    /// when that is not at a time.
    #[must_use]
    pub fn of(&self, path: &Path) -> Option<(String, Option<Duration>)> {
        self.0.get(path).map(|w| match w.until {
            Until::Time { next, .. } => (w.error.clone(), Some(next)),
            Until::Line { .. } => (w.error.clone(), None),
        })
    }

    /// Every one of them.
    pub fn places(&self) -> impl Iterator<Item = &Place> {
        self.0.values().map(|w| &w.place)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    fn p(poll_secs: u64, retry_max_secs: u64) -> Params {
        Params {
            poll_secs,
            retry_max_secs,
            ..crate::params::fallback(None).params
        }
    }

    #[test]
    fn a_failure_waits_the_poll_then_twice_as_long_each_time_up_to_the_most() {
        assert_eq!(retry_wait(None, &p(5, 300)), secs(5));
        assert_eq!(retry_wait(Some(secs(5)), &p(5, 300)), secs(10));
        assert_eq!(
            retry_wait(Some(secs(160)), &p(5, 300)),
            secs(300),
            "never more than the most"
        );
        assert_eq!(retry_wait(Some(secs(300)), &p(5, 300)), secs(300));
        assert_eq!(
            retry_wait(Some(Duration::MAX), &p(5, 300)),
            secs(300),
            "no overflow"
        );
    }

    #[test]
    fn a_wait_at_a_line_ends_with_another_bound_or_a_shorter_file_and_stays_ended() {
        let place = Place {
            conversation: "c".to_string(),
            path: PathBuf::from("/r/c/t.jsonl"),
        };
        let long = Error::LineTooLong {
            offset: 10,
            seen_bytes: 90,
            max_bytes: p(5, 300).line_bytes_max,
            file_bytes: 100,
        };
        let waiting = || {
            let mut waits = Waits::default();
            assert_eq!(waits.after(&long, &place, secs(0), &p(5, 300)), None);
            waits
        };
        let mut waits = waiting();
        assert!(!waits.holds(&place.path, secs(0)), "it is looked at");
        for size in [100, 100, 200] {
            assert!(waits.holds_at_line(&place.path, size, &p(5, 300)));
        }
        assert!(!waits.holds_at_line(&place.path, 199, &p(5, 300)));
        assert!(!waits.holds_at_line(&place.path, 300, &p(5, 300)), "over");
        let raised = Params {
            line_bytes_max: 50,
            ..p(5, 300)
        };
        assert!(!waiting().holds_at_line(&place.path, 100, &raised));
    }

    #[test]
    fn a_failure_never_waits_less_than_a_second() {
        assert_eq!(
            retry_wait(None, &p(0, 300)),
            secs(1),
            "paused, a failure still waits a second"
        );
        assert_eq!(retry_wait(Some(Duration::ZERO), &p(0, 300)), secs(1));
        assert_eq!(retry_wait(None, &p(5, 1)), secs(1), "the most is the most");
    }
}
