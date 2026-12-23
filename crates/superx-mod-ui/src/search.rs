//! The Activity page's keyword search (#606): the rows
//! [`crate::activity::global_activity`] finds, read only where the word can
//! be.
//!
//! [`Words`] notes the text of every message and every event once, by
//! [`crate::grams`], and then only the new ones. A search reads the runs of
//! rows that may hold its word and the rows not noted yet, newest first,
//! until nothing left to read can be on the page. The engine matches every
//! row with the clause it always did; the notes only spare it rows. While
//! the first noting is under way, what it has not reached is read, so a
//! search is right from the start and grows faster.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, TimeDelta, Utc};
use superx_kernel::types::{Object, RecordId, Uuid, Value};
use superx_kernel::{Kernel, KernelError, MessageRecord, Result, TelemetryRecord};

use crate::activity::{act_match, merge_newest, projection, Before, MSG_MATCH, SEARCHED_PAYLOAD_FIELDS};
use crate::api::SseEvent;
use crate::grams::{Noted, Runs, Stretch};
use crate::newrows::{uuid_of, Cursor};
use crate::span::Span;
use crate::thrown::{obj, str_of, time_of};

/// Rows whose text is read at once. With [`SHORT_CHARS`] it keeps a page
/// under 32 MiB, whatever the rows hold: an answer past 64 MiB drops the
/// socket.
const PAGE: i64 = 500; // skill-allow: §9-const — read-path bound, not a policy tunable

/// A longer text is not sent with its page; it is read after it.
const SHORT_CHARS: i64 = 16_000; // skill-allow: §9-const — read-path bound, not a policy tunable

/// The longer texts read at once, in characters. A row longer than this is
/// never noted, and its run is read by every search.
const LONG_CHARS: i64 = 4_000_000; // skill-allow: §9-const — read-path bound, not a policy tunable

/// About how many rows one read of a search looks through.
const SCAN_ROWS: u32 = 2_000; // skill-allow: §9-const — read-path bound, not a policy tunable

/// Where the rows not noted yet are cut, back from now: a word common in
/// the newest does not read the rest.
const TAIL_SECS: [i64; 3] = [3_600, 86_400, 30 * 86_400]; // skill-allow: §9-const — read-path bound, not a policy tunable

/// The words of everything captured, as far as they have been noted.
pub struct Words {
    messages: Noter,
    events: Noter,
}

/// One table's notes, and what reads it on.
struct Noter {
    table: &'static str,
    /// The text of a row its search looks in.
    text: String,
    /// The clause that search matches rows by.
    matches: String,
    reading: tokio::sync::Mutex<Reading>,
    held: Arc<Mutex<Held>>,
}

/// Where the next read of a table starts.
#[derive(Default)]
struct Reading {
    cursor: Cursor,
    /// Rows noted whose text is still to be read: their ids, lengths and
    /// runs.
    long: Vec<(RecordId, i64, Noted)>,
}

#[derive(Default)]
struct Held {
    runs: Runs,
    /// Every row with a lower id is noted; `None` before the first page.
    noted_to: Option<Uuid>,
}

/// How much [`Words`] holds: runs of rows, and the memory they take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub runs: usize,
    pub bytes: usize,
}

impl Default for Words {
    fn default() -> Self {
        // An event is searched by its name and by the fields of its payload
        // that are strings, as `act_match` searches it.
        let fields: Vec<String> = SEARCHED_PAYLOAD_FIELDS
            .iter()
            .map(|f| format!("(IF type::is_string(payload.{f}) THEN payload.{f} ELSE '' END)"))
            .collect();
        Self {
            messages: Noter::new("message", "content".to_string(), MSG_MATCH.to_string()),
            events: Noter::new(
                "telemetry_stream",
                format!("array::join([lifecycle_event, {}], '\\n')", fields.join(", ")),
                act_match(),
            ),
        }
    }
}

impl Words {
    /// Note every row added since the last time: all of them the first. Reads
    /// [`PAGE`] rows a call, one call at a time; with nothing new, one row of
    /// each table.
    ///
    /// # Errors
    ///
    /// The engine's, or a read that got no answer, twice. What was noted
    /// before it is kept, and the next read goes on from there.
    pub async fn refresh(&self, kernel: &Kernel) -> Result<()> {
        self.messages.refresh(kernel).await?;
        self.events.refresh(kernel).await
    }

    /// How much is held.
    #[must_use]
    pub fn size(&self) -> Size {
        [&self.messages, &self.events].into_iter().fold(Size::default(), |sum, noter| {
            let (runs, bytes) = noter.held.lock().map_or((0, 0), |held| held.runs.size());
            Size { runs: sum.runs + runs, bytes: sum.bytes + bytes }
        })
    }
}

impl Noter {
    fn new(table: &'static str, text: String, matches: String) -> Self {
        Self { table, text, matches, reading: tokio::sync::Mutex::default(), held: Arc::default() }
    }

    async fn refresh(&self, kernel: &Kernel) -> Result<()> {
        let text = &self.text;
        let fields = format!(
            "id, valid_from, string::len({text}) AS chars, \
             (IF string::len({text}) <= {SHORT_CHARS} THEN string::lowercase({text}) END) AS text"
        );
        let mut reading = self.reading.lock().await;
        let Reading { cursor, long } = &mut *reading;
        let mut pass = cursor.pass("search words", self.table, &fields, PAGE);
        while let Some(rows) = pass.page(kernel).await? {
            // A row stamped before the read began may commit after it (#183):
            // the rows are all there up to its late-commit window alone.
            let settled = Span::after(pass.settled()).floor();
            let to = pass.reached().map_or(settled, |id| id.min(settled));
            long.extend(self.changed(move |held| held.note(&rows, to)).await?);
        }
        self.read_long(kernel, long).await
    }

    /// Change what is held, off the async threads: a page's text is read
    /// byte by byte. If that is cut short, no run is trusted again.
    async fn changed<T: Send + 'static>(&self, change: impl FnOnce(&mut Held) -> T + Send + 'static) -> Result<T> {
        let held = self.held.clone();
        let failed = |e: String| KernelError::Module(format!("noting the words of {}: {e}", self.table));
        tokio::task::spawn_blocking(move || held.lock().map(|mut held| change(&mut held)).map_err(|e| e.to_string()))
            .await
            .map_err(|e| failed(e.to_string()))?
            .map_err(failed)
    }

    /// The texts too long to come with their page, a bounded number of
    /// characters at a time.
    async fn read_long(&self, kernel: &Kernel, long: &mut Vec<(RecordId, i64, Noted)>) -> Result<()> {
        long.retain(|(_, chars, _)| *chars <= LONG_CHARS);
        let sql = format!("SELECT id, string::lowercase({}) AS text FROM $ids", self.text);
        while !long.is_empty() {
            let mut chars = 0;
            let batch = long
                .iter()
                .take_while(|(_, n, _)| {
                    chars += n;
                    chars <= LONG_CHARS
                })
                .count();
            let ids: Vec<RecordId> = long.iter().take(batch).map(|(id, _, _)| id.clone()).collect();
            let rows: Vec<Value> = crate::answered("search words, long texts", || async {
                Ok(kernel.db().query(sql.as_str()).bind(("ids", ids.clone())).await?.take(0)?)
            })
            .await?;
            let runs: HashMap<Uuid, Noted> =
                long.drain(..batch).filter_map(|(id, _, noted)| Some((uuid_of(Some(&Value::RecordId(id)))?, noted))).collect();
            self.changed(move |held| {
                for o in rows.iter().filter_map(obj) {
                    let noted = uuid_of(o.get("id")).and_then(|id| runs.get(&id));
                    if let (Some(noted), Some(text)) = (noted, str_of(o, "text")) {
                        held.runs.follow(*noted, text);
                    }
                }
            })
            .await?;
        }
        Ok(())
    }

    /// The stretches of the table that may hold `word`, newest first, up to
    /// the id `until`; `None` when it has to be read whole.
    fn stretches(&self, word: &str, until: Uuid) -> Option<Vec<Stretch>> {
        let (noted, noted_to) = {
            let held = self.held.lock().ok()?;
            (held.runs.may_hold(word)?, held.noted_to)
        };
        let mut all = tail(noted_to.unwrap_or_else(Uuid::nil), Utc::now());
        all.extend(noted);
        all.retain(|s| s.first <= until);
        Some(joined(all))
    }

    /// The newest `limit` rows that hold `word`, older than `before`: when
    /// each was captured, and its id. With `since`, those captured before it
    /// may be missing. Reads about [`SCAN_ROWS`] rows a call, one call at a
    /// time, until a page is full of rows newer than any left. `None` when the table has to be read whole.
    async fn newest(
        &self,
        kernel: &Kernel,
        word: &str,
        limit: usize,
        since: Option<DateTime<Utc>>,
        before: Before,
    ) -> Result<Option<Vec<Hit>>> {
        let until = Span::between(None, before.map(|(cut, _)| cut)).ceil();
        let Some(mut stretches) = self.stretches(word, until) else { return Ok(None) };
        if let Some(since) = since {
            let from = Span::after(since).floor();
            stretches.retain(|s| s.last >= from);
        }
        let mut hits: Vec<Hit> = Vec::new();
        for batch in batches(&stretches) {
            // `limit` rows are held and every row left is older than each.
            let left = batch.first().map_or_else(Uuid::nil, |s| s.last);
            if hits.get(limit.saturating_sub(1)).is_some_and(|(at, _)| left < Span::after(*at).floor()) {
                break;
            }
            let rows = self.matching(kernel, word, batch, limit, before).await?;
            hits.extend(rows.iter().filter_map(obj).filter_map(|o| time_of(o, "valid_from").zip(uuid_of(o.get("id")))));
            hits.sort_unstable_by(|a, b| b.cmp(a));
            hits.truncate(limit);
        }
        Ok(Some(hits))
    }

    /// The newest `limit` rows of `stretches` that hold `word`, older than
    /// `before`: their ids and times alone. A range of ids is read, and no
    /// index on the time, so the engine compares and orders the times of one
    /// second rightly here (#487).
    async fn matching(
        &self,
        kernel: &Kernel,
        word: &str,
        stretches: &[Stretch],
        limit: usize,
        before: Before,
    ) -> Result<Vec<Value>> {
        // Only the places of the bound ids are spliced in, never a value.
        let ranges: Vec<String> =
            (0..stretches.len()).map(|n| format!("type::record('{}', $first{n}..=$last{n})", self.table)).collect();
        let older = match before {
            None => "",
            Some((_, None)) => " AND valid_from < $cut",
            Some((_, Some(_))) => " AND (valid_from < $cut OR (valid_from = $cut AND id < $cut_id))",
        };
        let sql = format!(
            "SELECT id, valid_from FROM {} WHERE {}{older} ORDER BY valid_from DESC, id DESC LIMIT $limit",
            ranges.join(", "),
            self.matches
        );
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        crate::answered("activity search", || async {
            let mut ask = kernel.db().query(sql.as_str()).bind(("q", word.to_string())).bind(("limit", limit));
            for (n, s) in stretches.iter().enumerate() {
                ask = ask.bind((format!("first{n}"), s.first)).bind((format!("last{n}"), s.last));
            }
            if let Some((cut, id)) = before {
                ask = ask.bind(("cut", cut));
                if let Some(id) = id {
                    ask = ask.bind(("cut_id", RecordId::new(self.table, id)));
                }
            }
            Ok(ask.await?.take(0)?)
        })
        .await
    }

    /// The rows themselves, as the feed reads them.
    async fn rows<T: superx_kernel::types::SurrealValue>(&self, kernel: &Kernel, hits: &[Hit]) -> Result<Vec<T>> {
        if hits.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<RecordId> = hits.iter().map(|(_, id)| RecordId::new(self.table, *id)).collect();
        let sql = format!("SELECT {} FROM $ids", projection(self.table));
        crate::answered("activity search, its rows", || async {
            Ok(kernel.db().query(sql.as_str()).bind(("ids", ids.clone())).await?.take(0)?)
        })
        .await
    }
}

/// A row found: when it was captured, and its id.
type Hit = (DateTime<Utc>, Uuid);

impl Held {
    /// Note a page's rows; every row with an id below `to` is then noted.
    /// The rows whose text was too long to come with it.
    fn note(&mut self, rows: &[Object], to: Uuid) -> Vec<(RecordId, i64, Noted)> {
        let mut long = Vec::new();
        for o in rows {
            let (Some(id), Some(Value::RecordId(record))) = (uuid_of(o.get("id")), o.get("id")) else {
                // Not a row the kernel wrote: it has no place in the order.
                self.runs.doubt();
                continue;
            };
            match (o.get("text"), o.get("chars")) {
                (Some(Value::String(text)), _) => {
                    self.runs.note(id, Some(text));
                }
                (_, Some(Value::Number(n))) => {
                    let noted = self.runs.note(id, None);
                    long.push((record.clone(), n.to_int().unwrap_or(i64::MAX), noted));
                }
                _ => {
                    self.runs.note(id, None);
                }
            }
        }
        self.noted_to = self.noted_to.max(Some(to));
        long
    }
}

/// The rows from `noted_to` on, whatever they hold, newest first, cut at
/// [`TAIL_SECS`] before `now`.
fn tail(noted_to: Uuid, now: DateTime<Utc>) -> Vec<Stretch> {
    let mut last = Uuid::max();
    let mut all = Vec::new();
    for secs in TAIL_SECS {
        let cut = Span::after(now - TimeDelta::seconds(secs)).floor();
        if cut <= noted_to {
            break;
        }
        all.push(Stretch { first: cut, last, rows: SCAN_ROWS });
        last = cut;
    }
    all.push(Stretch { first: noted_to, last, rows: SCAN_ROWS });
    all
}

/// `stretches` by their last id, newest first, those that overlap made one:
/// a row read twice would take two places of a read's limit, and push a row
/// that belongs on the page off it. Runs overlap by a row that committed
/// late, and by the newest rows, which are noted and read all the same.
fn joined(mut stretches: Vec<Stretch>) -> Vec<Stretch> {
    stretches.sort_by_key(|s| std::cmp::Reverse(s.last));
    let mut all: Vec<Stretch> = Vec::with_capacity(stretches.len());
    for s in stretches {
        match all.last_mut() {
            Some(newer) if s.last > newer.first => {
                newer.first = newer.first.min(s.first);
                newer.rows = newer.rows.saturating_add(s.rows);
            }
            _ => all.push(s),
        }
    }
    all
}

/// `stretches`, in their order, about [`SCAN_ROWS`] rows at a time.
fn batches(mut stretches: &[Stretch]) -> Vec<&[Stretch]> {
    let mut all = Vec::new();
    while !stretches.is_empty() {
        let mut rows = 0;
        let filled = stretches.iter().position(|s| {
            rows += s.rows;
            rows >= SCAN_ROWS
        });
        let (batch, rest) = stretches.split_at(filled.map_or(stretches.len(), |last| last + 1));
        all.push(batch);
        stretches = rest;
    }
    all
}

/// The newest `limit` rows of everything captured that hold `word`, older
/// than `before`, oldest first: what [`crate::activity::global_activity`]
/// answers, read only where `words` says the word can be.
///
/// # Errors
///
/// The engine's, or a read that got no answer, twice.
pub async fn searched_activity(
    kernel: &Kernel,
    words: &Words,
    limit: u32,
    before: Before,
    word: &str,
) -> Result<Vec<SseEvent>> {
    let lower = word.to_lowercase();
    let most = usize::try_from(limit).unwrap_or(usize::MAX);
    if most == 0 {
        return Ok(Vec::new());
    }
    let messages = words.messages.newest(kernel, &lower, most, None, before).await?;
    // Messages that fill the page leave no room for an event older than all
    // of them.
    let since = messages.as_ref().and_then(|hits| hits.get(most - 1)).map(|(at, _)| *at);
    let events = words.events.newest(kernel, &lower, most, since, before).await?;
    let (Some(mut messages), Some(mut events)) = (messages, events) else {
        return crate::activity::global_activity(kernel, limit, before, Some(word)).await;
    };
    // Only the rows on the page are read whole.
    let mut page: Vec<Hit> = messages.iter().chain(&events).copied().collect();
    page.sort_unstable_by(|a, b| b.cmp(a));
    if let Some(oldest) = page.get(most - 1) {
        messages.retain(|hit| hit >= oldest);
        events.retain(|hit| hit >= oldest);
    }
    let messages: Vec<MessageRecord> = words.messages.rows(kernel, &messages).await?;
    let messages = crate::parsed::messages(kernel, messages).await?;
    let events: Vec<TelemetryRecord> = words.events.rows(kernel, &events).await?;
    Ok(merge_newest(&messages, &events, limit))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is not noted yet is read newest first, in stretches that leave
    /// no id between them: a few when it is all of history, one when the
    /// notes are up to date.
    #[test]
    fn the_rows_not_noted_yet_are_read_newest_first_with_no_gap() {
        let now = Utc::now();
        let all = tail(Uuid::nil(), now);
        assert_eq!(all.len(), 4);
        assert_eq!((all[0].last, all[3].first), (Uuid::max(), Uuid::nil()));
        assert!(all.windows(2).all(|w| w[0].first == w[1].last && w[0].last > w[1].last));
        let noted_to = Span::after(now - TimeDelta::seconds(10)).floor();
        assert_eq!(tail(noted_to, now), [Stretch { first: noted_to, last: Uuid::max(), rows: SCAN_ROWS }]);
    }

    /// Stretches that overlap are read as one, so that no row is read twice;
    /// those that only touch stay apart.
    #[test]
    fn stretches_that_overlap_are_read_as_one() {
        let id = |n: i64| Span::after(DateTime::from_timestamp(1_800_000_000 + n, 0).expect("a time")).floor();
        let of = |first: Uuid, last: Uuid| Stretch { first, last, rows: 1 };
        let ids: Vec<Uuid> = (0..8).map(id).collect();
        let all = joined(vec![of(ids[0], ids[1]), of(ids[2], ids[4]), of(ids[3], ids[5]), of(ids[5], ids[6]), of(ids[2], ids[3])]);
        assert_eq!(all, [of(ids[5], ids[6]), Stretch { first: ids[2], last: ids[5], rows: 3 }, of(ids[0], ids[1])]);
    }

    /// A read looks through a bounded number of rows and none is left out,
    /// whatever the runs hold.
    #[test]
    fn stretches_are_read_a_bounded_number_of_rows_at_a_time() {
        let of = |rows: &[u32]| -> Vec<Stretch> {
            rows.iter().map(|&rows| Stretch { first: Uuid::nil(), last: Uuid::max(), rows }).collect()
        };
        let sizes = |rows: &[u32]| batches(&of(rows)).iter().map(|b| b.len()).collect::<Vec<_>>();
        assert_eq!(sizes(&[]), [0_usize; 0]);
        assert_eq!(sizes(&[1]), [1]);
        assert_eq!(sizes(&[SCAN_ROWS, 1, 1]), [1, 2]);
        assert_eq!(sizes(&[1_000, 999, 1, 5_000, 7]), [3, 1, 1]);
    }
}
