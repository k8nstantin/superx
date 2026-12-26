//! What failed and is left alone for a while: how long, and which files,
//! folders and owners. It reads no clock: the time is given to it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::disk::Version;
use crate::params::Params;
use crate::tree::Owner;
use crate::Error;

/// The least wait there is but the catch-up pause: the code rules'
/// min-retry-secs, a bound and not a tunable. The loop's waits use it too.
pub const MIN_WAIT: Duration = Duration::from_secs(1); // skill-allow: §9-duration — specs/rules/code.xml min-retry-secs, a floor not a policy

/// The wait before the next try of what failed: the poll, never less than a
/// second, after the first failure; twice the wait before after each further
/// one; never more than `attr_claude_code_retry_max_secs`.
#[must_use]
pub fn retry_wait(before: Option<Duration>, p: &Params) -> Duration {
    let wait = before.map_or(Duration::from_secs(p.poll_secs), |w| w.saturating_mul(2));
    wait.min(Duration::from_secs(p.retry_max_secs))
        .max(MIN_WAIT)
}

/// What waits.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Of {
    /// A file.
    File(PathBuf),
    /// A folder, and with it what is under it.
    Folder(PathBuf),
    /// An owner, and with it all its files.
    Owner(Owner),
}

/// What something that failed waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Until {
    /// A time, and the wait it came of.
    Time { next: Duration, wait: Duration },
    /// A line longer than `max_bytes` to be allowed, by another value of
    /// `attr_claude_code_line_bytes_max`, or to be gone: the file then has
    /// fewer than `file_bytes`, its size when it was last looked at.
    Line { max_bytes: u64, file_bytes: u64 },
    /// A side file larger than `max_bytes` to be allowed, by another value of
    /// `attr_claude_code_file_bytes_max`, or to be another version.
    Version { max_bytes: u64, version: Version },
}

/// Why something failed, and when it is tried again: none when that is not at
/// a time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    /// What failed, by one word, and why.
    pub error: String,
    /// The time of the next try.
    pub next: Option<Duration>,
}

/// Something that failed and is left alone until then.
#[derive(Debug)]
struct Waiting {
    error: String,
    until: Until,
}

impl Waiting {
    fn trouble(&self) -> Trouble {
        let next = match self.until {
            Until::Time { next, .. } => Some(next),
            Until::Line { .. } | Until::Version { .. } => None,
        };
        Trouble {
            error: self.error.clone(),
            next,
        }
    }

    fn holds(&self, now: Duration) -> bool {
        matches!(self.until, Until::Time { next, .. } if now < next)
    }
}

/// All that failed.
#[derive(Debug, Default)]
pub struct Waits(BTreeMap<Of, Waiting>);

impl Waits {
    /// Whether `of` waits for a time that is not come at `now`.
    #[must_use]
    pub fn holds(&self, of: &Of, now: Duration) -> bool {
        self.0.get(of).is_some_and(|w| w.holds(now))
    }

    /// The files and folders that wait for a time that is not come at `now`:
    /// they are not even looked at.
    #[must_use]
    pub fn left_alone(&self, now: Duration) -> BTreeSet<PathBuf> {
        let held = self.0.iter().filter(|(_, w)| w.holds(now));
        held.filter_map(|(of, _)| path_of(of).map(Path::to_path_buf))
            .collect()
    }

    /// Whether the file at `path`, now of `version`, still waits at a line too
    /// long or for being too large. When it does not, that wait is over, also
    /// when the pass ends before the file is tried.
    pub fn holds_still(&mut self, path: &Path, version: Version, p: &Params) -> bool {
        let of = Of::File(path.to_path_buf());
        let still = match self.0.get_mut(&of).map(|w| &mut w.until) {
            None | Some(Until::Time { .. }) => return false,
            Some(Until::Line {
                max_bytes,
                file_bytes,
            }) => {
                let still = *max_bytes == p.line_bytes_max && version.bytes >= *file_bytes;
                *file_bytes = version.bytes;
                still
            }
            Some(Until::Version {
                max_bytes,
                version: was,
            }) => *max_bytes == p.file_bytes_max && version == *was,
        };
        if !still {
            self.end(&of);
        }
        still
    }

    /// `of` failed at `now` with `e`: how long it waits; none when it waits for
    /// something else than a time.
    pub fn after(&mut self, of: Of, e: &Error, now: Duration, p: &Params) -> Option<Duration> {
        let before = self.0.get(&of).and_then(|w| match w.until {
            Until::Time { wait, .. } => Some(wait),
            Until::Line { .. } | Until::Version { .. } => None,
        });
        let wait = retry_wait(before, p);
        let next = now.saturating_add(wait);
        let until = until(e).unwrap_or(Until::Time { next, wait });
        let error = e.said();
        self.0.insert(of, Waiting { error, until });
        matches!(until, Until::Time { .. }).then_some(wait)
    }

    /// A try of `of` did not fail.
    pub fn end(&mut self, of: &Of) {
        self.0.remove(of);
    }

    /// Ends every wait of a file or a folder `is_over` says so of: it is not
    /// there any more.
    pub fn end_where(&mut self, is_over: impl Fn(&Path) -> bool) {
        self.0.retain(|of, _| !path_of(of).is_some_and(&is_over));
    }

    /// Why `of` failed, when it waits.
    #[must_use]
    pub fn of(&self, of: &Of) -> Option<Trouble> {
        self.0.get(of).map(Waiting::trouble)
    }

    /// The folders that wait, and why.
    pub fn folders(&self) -> impl Iterator<Item = (&Path, Trouble)> {
        self.0.iter().filter_map(|(of, w)| match of {
            Of::Folder(path) => Some((path.as_path(), w.trouble())),
            Of::File(_) | Of::Owner(_) => None,
        })
    }
}

fn path_of(of: &Of) -> Option<&Path> {
    match of {
        Of::File(path) | Of::Folder(path) => Some(path),
        Of::Owner(_) => None,
    }
}

/// What a file that failed with `e` waits for, when that is not a time.
fn until(e: &Error) -> Option<Until> {
    if let Error::LineTooLong {
        max_bytes,
        file_bytes,
        ..
    } = *e
    {
        return Some(Until::Line {
            max_bytes,
            file_bytes,
        });
    }
    if let Error::FileTooLarge { version, max_bytes } = *e {
        return Some(Until::Version { max_bytes, version });
    }
    None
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

    fn of_size(bytes: u64) -> Version {
        Version { bytes, modified: 7 }
    }

    fn at() -> PathBuf {
        PathBuf::from("/r/p/s.jsonl")
    }

    /// The waits after the file failed at 0 with `e`, which is no time.
    fn waiting(e: &Error) -> Waits {
        let mut waits = Waits::default();
        let wait = waits.after(Of::File(at()), e, secs(0), &p(2, 300));
        assert_eq!(wait, None);
        assert!(waits.left_alone(secs(0)).is_empty(), "it is looked at");
        waits
    }

    #[test]
    fn a_failure_waits_the_poll_then_twice_as_long_each_time_up_to_the_most() {
        let mut before = None;
        let mut waits = Vec::new();
        for _ in 0..10 {
            before = Some(retry_wait(before, &p(2, 300)));
            waits.extend(before.map(|w| w.as_secs()));
        }
        assert_eq!(waits, [2, 4, 8, 16, 32, 64, 128, 256, 300, 300]);
        assert_eq!(
            retry_wait(Some(Duration::MAX), &p(5, 300)),
            secs(300),
            "no overflow"
        );
    }

    #[test]
    fn a_wait_at_a_line_ends_with_another_bound_or_a_shorter_file_and_stays_ended() {
        let long = Error::LineTooLong {
            offset: 10,
            seen_bytes: 90,
            max_bytes: p(2, 300).line_bytes_max,
            file_bytes: 100,
        };
        let mut waits = waiting(&long);
        for size in [100, 100, 200] {
            assert!(waits.holds_still(&at(), of_size(size), &p(2, 300)));
        }
        assert!(!waits.holds_still(&at(), of_size(199), &p(2, 300)));
        assert!(!waits.holds_still(&at(), of_size(300), &p(2, 300)), "over");
        let raised = Params {
            line_bytes_max: 50,
            ..p(2, 300)
        };
        assert!(!waiting(&long).holds_still(&at(), of_size(100), &raised));
    }

    #[test]
    fn a_file_too_large_waits_until_it_or_the_bound_is_another() {
        let version = of_size(100);
        let large = Error::FileTooLarge {
            version,
            max_bytes: p(2, 300).file_bytes_max,
        };
        assert!(waiting(&large).holds_still(&at(), version, &p(2, 300)));
        let touched = Version {
            modified: 8,
            ..version
        };
        for other in [touched, of_size(99), of_size(101)] {
            assert!(!waiting(&large).holds_still(&at(), other, &p(2, 300)));
        }
        let raised = Params {
            file_bytes_max: 50,
            ..p(2, 300)
        };
        assert!(!waiting(&large).holds_still(&at(), version, &raised));
    }

    #[test]
    fn what_is_not_there_any_more_waits_for_nothing_and_an_owner_is_no_path() {
        let slow = Error::BadSwitch;
        let mut waits = Waits::default();
        let owner = Of::Owner(Owner::Agent);
        for of in [Of::File(at()), Of::Folder("/r/q".into()), owner.clone()] {
            assert_eq!(waits.after(of, &slow, secs(1), &p(2, 300)), Some(secs(2)));
        }
        assert_eq!(waits.left_alone(secs(2)).len(), 2);
        assert!(waits.holds(&owner, secs(2)) && !waits.holds(&owner, secs(3)));
        waits.end_where(|path| path.starts_with("/r/p"));
        assert_eq!(waits.of(&Of::File(at())), None);
        assert_eq!(waits.folders().count(), 1);
        waits.end_where(|_| true);
        assert!(waits.of(&owner).is_some(), "an owner has no path");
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
