//! Lines that could not be read yet, and when each is asked for again.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use superx_jeffe::value::Uuid;
use superx_jeffe::Lines;

use crate::batches::Wanted;
use crate::waits::{wait_after, Ended, Pace};

/// Why a line is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Why {
    /// Its session has no name yet.
    NoSession,
    /// The question for it alone failed.
    Failed,
}

#[derive(Debug, Clone)]
struct LeftLine {
    lines: Lines,
    chars: u64,
    why: Why,
    wait: Duration,
    due: DateTime<Utc>,
}

/// The lines left out, by their rows.
#[derive(Debug, Clone, Default)]
pub struct Left(BTreeMap<Uuid, LeftLine>);

impl Left {
    /// How many there are.
    #[must_use]
    pub fn len(&self) -> u64 {
        crate::len64(self.0.len())
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Leaves a line out at `now`: the wait until it is asked for again, twice
    /// as long as the one before it.
    pub fn leave(
        &mut self,
        lines: Lines,
        wanted: Wanted,
        why: Why,
        now: DateTime<Utc>,
        pace: Pace,
    ) -> Duration {
        let before = self.0.get(&wanted.id).map(|left| left.wait);
        let wait = wait_after(Ended::Failed, before, pace);
        let due = now + TimeDelta::from_std(wait).unwrap_or(TimeDelta::MAX / 4);
        let left = LeftLine {
            lines,
            chars: wanted.chars,
            why,
            wait,
            due,
        };
        self.0.insert(wanted.id, left);
        wait
    }

    /// Whether the line was left out because its session had no name.
    #[must_use]
    pub fn has_no_session(&self, id: Uuid) -> bool {
        let left = self.0.get(&id);
        left.is_some_and(|left| left.why == Why::NoSession)
    }

    /// The line was read.
    pub fn found(&mut self, id: Uuid) {
        self.0.remove(&id);
    }

    /// Those due at `now`, by table and reason, in the order of their rows.
    #[must_use]
    pub fn due(&self, now: DateTime<Utc>) -> Vec<(Lines, Why, Vec<Wanted>)> {
        let mut due: HashMap<(Lines, Why), Vec<Wanted>> = HashMap::new();
        for (id, left) in self.0.iter().filter(|(_, left)| left.due <= now) {
            let wanted = Wanted {
                id: *id,
                chars: left.chars,
            };
            due.entry((left.lines, left.why)).or_default().push(wanted);
        }
        let mut due: Vec<_> = due
            .into_iter()
            .map(|((lines, why), rows)| (lines, why, rows))
            .collect();
        due.sort_by_key(|(_, why, rows)| (*why, rows.first().map(|row| row.id)));
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::{at, row, secs};

    #[test]
    fn a_line_is_due_at_waits_that_grow_and_at_no_other_time_until_it_is_read() {
        let pace = Pace {
            every: secs(2),
            with_more: Duration::ZERO,
            most: secs(300),
        };
        let start = at(0);
        let id = row();
        let wanted = Wanted { id, chars: 5 };
        let mut left = Left::default();
        let mut now = start;
        for secs in [2, 4, 8, 16, 32, 64, 128, 256, 300, 300] {
            let wait = left.leave(Lines::Event, wanted, Why::Failed, now, pace);
            assert_eq!(wait.as_secs(), secs);
            now += wait;
            assert!(left.due(now - TimeDelta::seconds(1)).is_empty());
            assert_eq!(left.due(now), [(Lines::Event, Why::Failed, vec![wanted])]);
        }
        left.found(id);
        assert!(left.is_empty() && left.due(now).is_empty());
        let wait = left.leave(Lines::Event, wanted, Why::NoSession, now, pace);
        assert_eq!(wait.as_secs(), 2, "read once, it begins again");
        assert!(left.has_no_session(id));
    }
}
