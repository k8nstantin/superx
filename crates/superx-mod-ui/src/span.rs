//! The rows of `message` captured in a stretch of time, read by their ids
//! (#589).
//!
//! `message` is indexed by `(session, valid_from)` and by `(agent,
//! valid_from)`, never by `valid_from` alone: a read that bounds or orders
//! it by capture time alone scans the table. On 278,420 rows one such read
//! took minutes (2026-12-20), and the live stream makes one every few
//! seconds.
//!
//! The kernel mints a row's UUIDv7 an instant before it stamps the row's
//! `valid_from`, on the same clock. So the rows captured in a stretch of
//! time hold a range of ids, and a record range is read in the order of
//! the ids, with no scan. A read keeps its `WHERE` and its `ORDER BY`: the
//! range only spares it the rows that could not match.

use chrono::{DateTime, TimeDelta, Utc};
use superx_kernel::types::Uuid;
use superx_kernel::Result;

/// How far a row's id may lie from its `valid_from`: the id carries whole
/// milliseconds and is minted first, a few instructions before.
pub(crate) const SLACK_SECS: i64 = 2; // skill-allow: §9-const — read-path bound, not a policy tunable

/// How far back the newest rows are looked for, each stretch wider than the
/// one before; then all of the table.
pub(crate) const BACK_SECS: [i64; 3] = [3600, 86_400, 30 * 86_400]; // skill-allow: §9-const — read-path bound, not a policy tunable

/// The rows of `message` captured after one instant and up to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    after: Option<DateTime<Utc>>,
    until: Option<DateTime<Utc>>,
}

impl Span {
    /// The rows captured after `at`.
    pub(crate) fn after(at: DateTime<Utc>) -> Self {
        Self { after: Some(at), until: None }
    }

    /// The rows captured after `after` and up to `until`; all of them on a
    /// side that names no instant.
    pub(crate) fn between(after: Option<DateTime<Utc>>, until: Option<DateTime<Utc>>) -> Self {
        Self { after, until }
    }

    /// What a query reads these rows `FROM`, with `$floor` and `$ceil`
    /// bound to [`Span::floor`] and [`Span::ceil`]. With no instant to start
    /// from it is the table: only a range that starts at an id is read.
    pub(crate) fn rows(&self) -> &'static str {
        match (self.after, self.until) {
            (None, _) => "message",
            (Some(_), None) => "type::record('message', $floor..)",
            (Some(_), Some(_)) => "type::record('message', $floor..$ceil)",
        }
    }

    /// An id below every row's captured after the span's start.
    pub(crate) fn floor(&self) -> Uuid {
        self.after.map_or_else(Uuid::nil, |at| Uuid::new_v7_from_datetime((at - TimeDelta::seconds(SLACK_SECS)).into()))
    }

    /// An id above every row's captured up to the span's end.
    pub(crate) fn ceil(&self) -> Uuid {
        self.until.map_or_else(Uuid::max, |at| Uuid::new_v7_from_datetime((at + TimeDelta::seconds(SLACK_SECS)).into()))
    }
}

/// The newest `want` rows captured after `after` and up to `until`, as `ask`
/// reads them from a span: asked of the last hour before `until`, then a
/// day, then thirty, and the first that holds `want` rows is the answer;
/// else of the whole stretch. `ask` orders by capture time, newest first,
/// and stops at `want`: every row outside a span that starts later is older
/// than every row in it, so a span that fills the answer holds the newest.
///
/// # Errors
///
/// Whatever `ask` returns.
pub(crate) async fn newest<T, F, Fut>(
    after: Option<DateTime<Utc>>,
    until: Option<DateTime<Utc>>,
    want: usize,
    ask: F,
) -> Result<Vec<T>>
where
    F: Fn(Span) -> Fut,
    Fut: std::future::Future<Output = Result<Vec<T>>>,
{
    let end = until.unwrap_or_else(Utc::now);
    for secs in BACK_SECS {
        let start = end - TimeDelta::seconds(secs);
        if after.is_some_and(|after| start <= after) {
            break;
        }
        let rows = ask(Span::between(Some(start), until)).await?;
        if rows.len() >= want {
            return Ok(rows);
        }
    }
    ask(Span::between(after, until)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row's id is minted an instant before its `valid_from`: it lies
    /// inside the span of its capture time, and outside a span that ends
    /// before it or starts after it.
    #[test]
    fn a_rows_id_lies_in_the_span_of_its_capture_time() {
        let id = Uuid::new_v7();
        let at = Utc::now();
        let hour = TimeDelta::seconds(3600);
        let held = Span::between(Some(at - hour), Some(at));
        assert!(held.floor() < id && id < held.ceil());
        assert!(Span::after(at - TimeDelta::milliseconds(1)).floor() < id);
        assert!(Span::between(None, Some(at - hour)).ceil() < id, "a span that ended an hour before");
        assert!(Span::after(at + hour).floor() > id, "a span that starts an hour after");
        assert_eq!(Span::between(None, Some(at)).rows(), "message", "no id to start from: the table");
    }

    /// The newest rows are asked of wider and wider stretches, and the
    /// first that fills the answer ends the search; a stretch that reaches
    /// the start is the last.
    #[tokio::test]
    async fn the_newest_rows_are_looked_for_in_wider_stretches() {
        let asked = std::sync::Mutex::new(Vec::new());
        let now = Utc::now();
        let ask = |held: usize| {
            let asked = &asked;
            move |span: Span| async move {
                let mut asked = asked.lock().expect("asked");
                asked.push(span);
                // The second stretch holds enough.
                Ok(vec![0u8; if asked.len() >= 2 { held } else { 1 }])
            }
        };
        let rows = newest(None, Some(now), 5, ask(5)).await.expect("rows");
        assert_eq!(rows.len(), 5);
        let spans = asked.lock().expect("asked").clone();
        assert_eq!(
            spans,
            [
                Span::between(Some(now - TimeDelta::seconds(3600)), Some(now)),
                Span::between(Some(now - TimeDelta::seconds(86_400)), Some(now)),
            ]
        );

        asked.lock().expect("asked").clear();
        let since = now - TimeDelta::seconds(7200);
        newest(Some(since), Some(now), 5, ask(2)).await.expect("rows");
        let spans = asked.lock().expect("asked").clone();
        assert_eq!(
            spans,
            [Span::between(Some(now - TimeDelta::seconds(3600)), Some(now)), Span::between(Some(since), Some(now))],
            "a day reaches past the start: the stretch asked for is the last"
        );
    }
}
