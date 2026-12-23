//! A table's new rows, read in the order of their UUIDv7 ids: all of them
//! the first time, then only the ones added since (#576).
//!
//! A row's id is minted before it is written, so a row can commit after a
//! newer one was read. It commits within the late-commit window
//! ([`crate::activity::LATE_COMMIT_SECS`]) of its stamp, as the live feed
//! takes it (#183), so each read starts again at the newest id from before
//! that window of when the read before it began, and skips every id it holds
//! from there on. When capture is quiet, that is the newest row alone: the
//! read costs one row, not the window again at every poll.

use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, TimeDelta, Utc};
use superx_kernel::types::{Object, RecordId, RecordIdKey, Uuid, Value};
use superx_kernel::{Kernel, Result};

use crate::span::SLACK_SECS;
use crate::thrown::time_of;

/// Where a table's next read starts: the ids read within the late-commit
/// window of the last read, and the newest from before it, each with when
/// it was captured.
#[derive(Debug, Default)]
pub(crate) struct Cursor {
    recent: BTreeMap<Uuid, DateTime<Utc>>,
    /// The rows read whose id is no UUID. The kernel mints a UUIDv7 for
    /// every row, so these are rows something else wrote: they have no
    /// place in the order of ids, and are met only while no UUID is held,
    /// when a read starts at the table's first row.
    other: HashSet<String>,
}

impl Cursor {
    /// A read of `table`'s new rows from here, `limit` at a time, each with
    /// `fields`, its `id` and `valid_from` among them. `what` names it in the
    /// log when no answer comes.
    pub(crate) fn pass<'a>(&'a mut self, what: &'a str, table: &'a str, fields: &'a str, limit: i64) -> Pass<'a> {
        // The first page starts at the oldest id held, again; the rest after
        // the page before.
        let from = self.recent.keys().next().copied();
        Pass { cursor: self, what, table, fields, limit, began: Utc::now(), from, again: true, done: false }
    }

    /// Keep what the next read needs. A row this read did not find commits
    /// later, so it is stamped no earlier than the late-commit window before
    /// the read `began`, and its id was minted at most [`SLACK_SECS`] before
    /// its stamp. The newest id stamped before both is below every such row:
    /// the next read starts there, or at a lower id stamped since, and every
    /// id held from there on is kept. Two writers can stamp two rows in the
    /// other order than their ids, so an id dropped for its stamp alone
    /// would be read, and counted, again at every read.
    fn prune(&mut self, began: DateTime<Utc>) {
        let edge = settled(began) - TimeDelta::seconds(SLACK_SECS);
        let newest_before = self.recent.iter().rev().find(|(_, at)| **at < edge).map(|(id, _)| *id);
        let first_since = self.recent.iter().find(|(_, at)| **at >= edge).map(|(id, _)| *id);
        if let Some(start) = newest_before.into_iter().chain(first_since).min() {
            self.recent = self.recent.split_off(&start);
        }
    }
}

/// One read of a table's new rows, page by page.
pub(crate) struct Pass<'a> {
    cursor: &'a mut Cursor,
    what: &'a str,
    table: &'a str,
    fields: &'a str,
    limit: i64,
    began: DateTime<Utc>,
    from: Option<Uuid>,
    again: bool,
    done: bool,
}

impl Pass<'_> {
    /// The next page's rows, those read before left out; `None` once the
    /// newest has been read. A page that fails is read again by the next
    /// pass: only what this returns counts as read.
    ///
    /// # Errors
    ///
    /// [`superx_kernel::KernelError::Db`] when the substrate does not answer.
    pub(crate) async fn page(&mut self, kernel: &Kernel) -> Result<Option<Vec<Object>>> {
        if self.done {
            return Ok(None);
        }
        let rows = page(kernel, self).await?;
        self.again = false;
        let full = i64::try_from(rows.len()).unwrap_or(i64::MAX) >= self.limit;
        let last = rows.last().and_then(crate::thrown::obj).and_then(|o| uuid_of(o.get("id")));
        let mut fresh = Vec::with_capacity(rows.len());
        for row in rows {
            let Value::Object(o) = row else { continue };
            match uuid_of(o.get("id")) {
                Some(id) if self.cursor.recent.contains_key(&id) => continue,
                Some(id) => {
                    self.cursor.recent.insert(id, time_of(&o, "valid_from").unwrap_or_else(Utc::now));
                }
                None if record_key(o.get("id")).is_some_and(|id| self.cursor.other.insert(id)) => {}
                None => continue,
            }
            fresh.push(o);
        }
        self.cursor.prune(self.began);
        // A page that ends on an id that is no UUID cannot say where the
        // next starts: the read stops there rather than read it again.
        match last {
            Some(last) if full => self.from = Some(last),
            _ => self.done = true,
        }
        Ok(Some(fresh))
    }

    /// The last id of the newest page, when another follows it: every row
    /// with a lower one, committed by now, has been read.
    pub(crate) fn reached(&self) -> Option<Uuid> {
        self.from.filter(|_| !self.done)
    }

    /// Every row captured before this has been read, once the pass is done: a
    /// row stamped before the read began may commit after it (#183).
    pub(crate) fn settled(&self) -> DateTime<Utc> {
        settled(self.began)
    }
}

/// The late-commit window before a read `began`.
fn settled(began: DateTime<Utc>) -> DateTime<Utc> {
    began - TimeDelta::seconds(crate::activity::LATE_COMMIT_SECS)
}

/// Up to `limit` rows from `from` (`again`: that id too), in id order; with
/// no `from`, from the table's first row, whatever its id is.
async fn page(kernel: &Kernel, pass: &Pass<'_>) -> Result<Vec<Value>> {
    let table = pass.table;
    let rows = match (pass.from, pass.again) {
        (None, _) => table.to_string(),
        (Some(_), true) => format!("type::record('{table}', $from..)"),
        (Some(_), false) => format!("type::record('{table}', $from>..)"),
    };
    let sql = format!("SELECT {} FROM {rows} LIMIT $limit", pass.fields);
    let (from, limit) = (pass.from.unwrap_or_else(Uuid::nil), pass.limit);
    crate::answered(pass.what, || async {
        Ok(kernel.db().query(sql.as_str()).bind(("from", from)).bind(("limit", limit)).await?.take(0)?)
    })
    .await
}

/// A row id's UUID; `None` for a row the kernel did not write.
pub(crate) fn uuid_of(v: Option<&Value>) -> Option<Uuid> {
    match v {
        Some(Value::RecordId(RecordId { key: RecordIdKey::Uuid(u), .. })) => Some(*u),
        _ => None,
    }
}

/// A record's key, as text.
pub(crate) fn record_key(v: Option<&Value>) -> Option<String> {
    match v {
        Some(Value::RecordId(id)) => Some(superx_ops::record_uuid(id)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The next read starts at the newest id from before the late-commit
    /// window and holds the ones inside it; once capture is quiet past the
    /// window, it holds the newest alone (#576 review).
    #[test]
    fn a_cursor_holds_the_window_and_the_newest_row_before_it() {
        let began = Utc::now();
        let ago = |secs| began - TimeDelta::seconds(secs);
        let mut ids = [Uuid::new_v7(), Uuid::new_v7(), Uuid::new_v7(), Uuid::new_v7()];
        ids.sort();
        let [oldest, before, inside, newest] = ids;
        let recent = BTreeMap::from([(oldest, ago(90)), (before, ago(30)), (inside, ago(5)), (newest, ago(1))]);
        let mut cursor = Cursor { recent, ..Cursor::default() };
        cursor.prune(began);
        assert_eq!(cursor.recent.keys().copied().collect::<Vec<_>>(), [before, inside, newest]);
        cursor.prune(began + TimeDelta::seconds(60));
        assert_eq!(cursor.recent.keys().copied().collect::<Vec<_>>(), [newest], "quiet: the newest alone");
    }

    /// Two writers mint their ids in one order and stamp their rows in the
    /// other: every id from where the next read starts is still held.
    #[test]
    fn a_cursor_holds_every_id_the_next_read_meets_again() {
        let began = Utc::now();
        let ago = |micros| began - TimeDelta::microseconds(micros);
        let mut ids = [Uuid::new_v7(), Uuid::new_v7(), Uuid::new_v7()];
        ids.sort();
        let [low, high, late] = ids;
        let kept = |rows: &[(Uuid, DateTime<Utc>)]| {
            let mut cursor = Cursor { recent: rows.iter().copied().collect(), ..Cursor::default() };
            cursor.prune(began);
            cursor.recent.into_keys().collect::<Vec<_>>()
        };
        assert_eq!(kept(&[(low, ago(60_000_000)), (high, ago(60_000_005))]), [high], "both long read: the higher id");
        assert_eq!(kept(&[(low, ago(5_000_000)), (high, ago(60_000_000)), (late, ago(1))]), [low, high, late], "none between is dropped");
    }
}
