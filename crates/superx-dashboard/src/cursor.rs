//! Where the next read of a table starts.
//!
//! A row's id is made just before it is sent, and the row is there at most the
//! time limit of one call later. So a row can appear behind one that was read:
//! each pass begins some seconds before the pass before it did, and leaves out
//! the rows held from there on.

use std::collections::BTreeSet;

use chrono::{DateTime, TimeDelta, Utc};
use superx_jeffe::value::Uuid;
use superx_jeffe::Reader;

/// How far back a row can still appear: the kernel's longest call, 10 s, and
/// 2 s more.
const BACK: TimeDelta = TimeDelta::seconds(12);

/// The place in one table.
#[derive(Debug, Clone)]
pub struct Cursor {
    from: Uuid,
    held: BTreeSet<Uuid>,
}

impl Cursor {
    /// At the first row made at `at` or after it.
    #[must_use]
    pub fn at(at: DateTime<Utc>) -> Self {
        Self {
            from: Reader::first_id_at(at),
            held: BTreeSet::new(),
        }
    }

    /// The id above which the next page is asked for.
    #[must_use]
    pub fn from(&self) -> Uuid {
        self.from
    }

    /// Whether the row was read before.
    #[must_use]
    pub fn holds(&self, id: Uuid) -> bool {
        self.held.contains(&id)
    }

    /// The row is read: its facts are held, or it has none.
    pub fn took(&mut self, id: Uuid) {
        self.held.insert(id);
    }

    /// Every row up to `last` is read, in a pass that began at `began`. The
    /// next begins after it, but for the rows that can still appear before it.
    pub fn reached(&mut self, last: Uuid, began: DateTime<Utc>) {
        let settled = Reader::first_id_at(began - BACK);
        self.from = self.from.max(last.min(settled));
        self.held = self.held.split_off(&self.from);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::at;

    /// A row's id, made at `secs`.
    fn id(secs: i64) -> Uuid {
        Uuid::new_v7_from_datetime(at(secs).into())
    }

    #[test]
    fn a_row_that_appears_behind_newer_ones_is_still_ahead_of_the_next_pass() {
        let mut cursor = Cursor::at(at(0));
        let late = id(90);
        let newer = id(99);
        cursor.took(newer);
        cursor.reached(newer, at(100));
        assert!(late > cursor.from(), "10 s behind the pass");
        assert!(cursor.holds(newer) && newer > cursor.from());
        assert!(!cursor.holds(late));
    }

    #[test]
    fn what_is_settled_is_let_go_and_never_asked_for_again() {
        let mut cursor = Cursor::at(at(0));
        let (old, new) = (id(10), id(95));
        cursor.took(old);
        cursor.took(new);
        cursor.reached(new, at(100));
        assert!(old < cursor.from() && !cursor.holds(old));
        assert!(cursor.holds(new));
    }

    #[test]
    fn it_never_goes_back_and_never_past_what_was_read() {
        let mut cursor = Cursor::at(at(50));
        cursor.reached(id(60), at(1000));
        let from = cursor.from();
        assert!(from >= id(59) && from < id(61), "no further than the last");
        cursor.reached(id(70), at(20));
        assert_eq!(cursor.from(), from);
    }
}
