//! What happened in a session beside its replies, calls and turns.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use crate::facts::Text;

/// One thing that happened.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mark {
    /// The operator broke in, or wrote what to do in place of a call.
    SteppedIn,
    /// A command was ended before its time.
    Interrupted,
    /// A picture or a document was put into the context.
    Attached,
    /// The agent's program waited: on what, and for how long.
    Waited {
        /// In the program's own word.
        what: Text,
        /// How long, in milliseconds.
        millis: u64,
    },
    /// The context was emptied: how many tokens it held, when that is said.
    Emptied(Option<u64>),
}

/// How often each thing happened at each time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marks(BTreeMap<(DateTime<Utc>, Mark), u64>);

impl Marks {
    /// Notes that `mark` happened at `at`.
    pub fn add(&mut self, at: DateTime<Utc>, mark: Mark) {
        *self.0.entry((at, mark)).or_default() += 1;
    }

    /// Lets go of what is older than `from`.
    pub fn forget(&mut self, from: DateTime<Utc>) {
        self.0.retain(|(at, _), _| *at >= from);
    }

    /// What happened from `from` on, in the order of time, with how often.
    pub fn since(&self, from: DateTime<Utc>) -> impl Iterator<Item = (DateTime<Utc>, &Mark, u64)> {
        let new = self.0.iter().filter(move |((at, _), _)| *at >= from);
        new.map(|((at, mark), n)| (*at, mark, *n))
    }

    /// How often something `is` such happened from `from` on.
    pub fn count(&self, from: DateTime<Utc>, is: impl Fn(&Mark) -> bool) -> u64 {
        let such = self.since(from).filter(|(_, mark, _)| is(mark));
        such.map(|(_, _, n)| n).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::at;

    #[test]
    fn a_mark_counts_as_often_as_it_came_and_is_forgotten_with_its_time() {
        let mut marks = Marks::default();
        marks.add(at(5), Mark::Attached);
        marks.add(at(5), Mark::Attached);
        marks.add(at(9), Mark::Emptied(Some(7)));
        let is_attached = |mark: &Mark| *mark == Mark::Attached;
        assert_eq!(marks.count(at(0), is_attached), 2);
        assert_eq!(marks.count(at(6), is_attached), 0);
        marks.forget(at(6));
        let left: Vec<_> = marks.since(at(0)).collect();
        assert_eq!(left, [(at(9), &Mark::Emptied(Some(7)), 1)]);
    }
}
