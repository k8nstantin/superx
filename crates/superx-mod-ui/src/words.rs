//! What the keyword search knows of everything captured (#606): the text of
//! every message and every event noted once, by [`crate::grams`], then only
//! the new ones.
//!
//! The notes are made off the async threads and put in under a lock held
//! only to merge them, so that a search never waits for a page to be taken
//! apart. If that is cut short, the notes are not trusted again: a search
//! then reads the whole table.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use superx_kernel::types::{Object, RecordId, Uuid, Value};
use superx_kernel::{Kernel, KernelError, Result};

use crate::activity::{act_match, MSG_MATCH, SEARCHED_PAYLOAD_FIELDS};
use crate::grams::{Noted, Pieces, Runs, Stretch};
use crate::newrows::{record_key, uuid_of, Cursor};
use crate::reads::{answered, Read, Reads};
use crate::span::Span;
use crate::thrown::obj;

/// Rows whose text is read at once. With [`SHORT_CHARS`] it keeps a page
/// under 32 MiB, whatever the rows hold: an answer past 64 MiB drops the
/// socket.
const PAGE: i64 = 500; // skill-allow: §9-const — read-path bound, not a policy tunable

/// A longer text is not sent with its page; it is read after it.
const SHORT_CHARS: i64 = 16_000; // skill-allow: §9-const — read-path bound, not a policy tunable

/// The longer texts read at once, in characters: half of what a page may
/// hold. A row longer than this is never noted, and its run is read by every
/// search.
const LONG_CHARS: i64 = PAGE * SHORT_CHARS / 2;

/// The words of everything captured, as far as they have been noted.
pub struct Words {
    pub(crate) messages: Noter,
    pub(crate) events: Noter,
}

/// One table's notes, and what reads it on.
pub(crate) struct Noter {
    pub(crate) table: &'static str,
    /// The text of a row its search looks in.
    text: String,
    /// The clause that search matches rows by.
    pub(crate) matches: String,
    reading: tokio::sync::Mutex<Reading>,
    held: Arc<Mutex<Held>>,
}

/// Where the next read of a table starts.
#[derive(Default)]
struct Reading {
    cursor: Cursor,
    /// Rows noted whose text is still to be read.
    long: Vec<Long>,
}

/// A row noted whose text is still to be read.
#[derive(Clone)]
struct Long {
    id: RecordId,
    chars: i64,
    noted: Noted,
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
    /// [`PAGE`] rows a call, one call at a time, with a `pause` after each
    /// that others follow; with nothing new, one row of each table.
    ///
    /// # Errors
    ///
    /// The engine's, or a read that got no answer, twice. What was noted
    /// before it is kept, and the next read goes on from there.
    pub async fn refresh(&self, kernel: &Kernel, pause: Duration) -> Result<()> {
        self.read_on(kernel, pause).await
    }

    /// [`Words::refresh`], over any [`Reads`].
    pub(crate) async fn read_on<R: Reads>(&self, reads: &R, pause: Duration) -> Result<()> {
        self.messages.read_on(reads, pause).await?;
        self.events.read_on(reads, pause).await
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

    /// The runs that may hold `word`, and the id every row below is noted;
    /// `None` when only the whole table is sure to hold every row.
    pub(crate) fn may_hold(&self, word: &str) -> Option<(Vec<Stretch>, Uuid)> {
        let Ok(held) = self.held.lock() else { return None };
        Some((held.runs.may_hold(word)?, held.noted_to.unwrap_or_else(Uuid::nil)))
    }

    pub(crate) async fn read_on<R: Reads>(&self, reads: &R, pause: Duration) -> Result<()> {
        let text = &self.text;
        let fields = format!(
            "id, valid_from, string::len({text}) AS chars, \
             (IF string::len({text}) <= {SHORT_CHARS} THEN string::lowercase({text}) END) AS text"
        );
        let mut reading = self.reading.lock().await;
        let Reading { cursor, long } = &mut *reading;
        let mut pass = cursor.pass(Read::Page.name(), self.table, &fields, PAGE);
        while let Some(rows) = pass.page(reads).await? {
            // A row stamped before the read began may commit after it (#183):
            // the rows are all there up to its late-commit window alone.
            let settled = Span::after(pass.settled()).floor();
            let to = pass.reached().map_or(settled, |id| id.min(settled));
            let page = self.changed(move || pieces_of(rows), move |held, rows| held.note(rows, to)).await?;
            if let Some(id) = page.odd {
                tracing::warn!(
                    target: "ui", table = self.table, %id,
                    "a row whose id is no UUID: the kernel did not write it, and every search reads the whole table until the module restarts without it"
                );
            }
            long.extend(page.long);
            if pass.reached().is_some() {
                tokio::time::sleep(pause).await;
            }
        }
        self.read_long(reads, long, pause).await
    }

    /// Change what is held, off the async threads: `prepare` takes the texts
    /// apart with nothing locked, `change` puts them in. If either is cut
    /// short, no run is trusted again.
    async fn changed<P, T: Send + 'static>(
        &self,
        prepare: impl FnOnce() -> P + Send + 'static,
        change: impl FnOnce(&mut Held, P) -> T + Send + 'static,
    ) -> Result<T> {
        let held = self.held.clone();
        let work = move || {
            let prepared = prepare();
            held.lock().map(|mut held| change(&mut held, prepared)).map_err(|e| e.to_string())
        };
        tokio::task::spawn_blocking(work).await.map_err(|e| e.to_string()).and_then(|done| done).map_err(|e| {
            // A lock that cannot be taken says the same to a search.
            if let Ok(mut held) = self.held.lock() {
                held.runs.doubt();
            }
            KernelError::Module(format!("noting the words of {}: {e}; a search reads the whole table", self.table))
        })
    }

    /// The texts too long to come with their page, a bounded number of
    /// characters at a time.
    async fn read_long<R: Reads>(&self, reads: &R, long: &mut Vec<Long>, pause: Duration) -> Result<()> {
        long.retain(|row| row.chars <= LONG_CHARS);
        let sql = format!("SELECT id, string::lowercase({}) AS text FROM $ids LIMIT {PAGE}", self.text);
        // bounded-by: each turn takes at least one row off `long`, or fails.
        while !long.is_empty() {
            let mut chars = 0;
            let fits = |row: &&Long| {
                chars += row.chars;
                chars <= LONG_CHARS
            };
            let batch: Vec<Long> = long.iter().take_while(fits).cloned().collect();
            let ids: Vec<RecordId> = batch.iter().map(|row| row.id.clone()).collect();
            let (sql, ids) = (sql.as_str(), ids.as_slice());
            let rows = answered(reads, Read::LongTexts, || reads.long_texts(sql, ids)).await?;
            long.drain(..batch.len());
            let runs: HashMap<Uuid, Noted> =
                batch.into_iter().filter_map(|row| Some((uuid_of(Some(&Value::RecordId(row.id)))?, row.noted))).collect();
            let prepare = move || {
                let noted = |o: &Object| {
                    let run = uuid_of(o.get("id")).and_then(|id| runs.get(&id).copied())?;
                    Some((run, Pieces::of(text_of(o)?)))
                };
                rows.iter().filter_map(obj).filter_map(noted).collect::<Vec<_>>()
            };
            self.changed(prepare, |held, rows| rows.iter().for_each(|(run, pieces)| held.runs.follow(*run, pieces))).await?;
            if !long.is_empty() {
                tokio::time::sleep(pause).await;
            }
        }
        Ok(())
    }
}

/// A row as a page brings it, its text taken apart; `None` when the text
/// comes later, with how long it is.
struct Row {
    id: Option<(Uuid, RecordId)>,
    /// The id as text, for a row whose id is no UUID.
    odd: Option<String>,
    pieces: Option<Pieces>,
    chars: i64,
}

/// A row's text as it came, an empty one too: a message that only calls a
/// tool has none, and nothing more is to come for it.
fn text_of(o: &Object) -> Option<&str> {
    match o.get("text") {
        Some(Value::String(text)) => Some(text),
        _ => None,
    }
}

/// A page's rows, each text taken apart.
fn pieces_of(rows: Vec<Object>) -> Vec<Row> {
    rows.iter()
        .map(|o| {
            let id = match o.get("id") {
                Some(Value::RecordId(record)) => uuid_of(o.get("id")).map(|id| (id, record.clone())),
                _ => None,
            };
            let chars = match o.get("chars") {
                Some(Value::Number(n)) => n.to_int().unwrap_or(i64::MAX),
                _ => i64::MAX,
            };
            let odd = if id.is_none() { record_key(o.get("id")) } else { None };
            Row { id, odd, pieces: text_of(o).map(Pieces::of), chars }
        })
        .collect()
}

/// What noting a page leaves to do.
struct Page {
    /// The rows whose text was too long to come with it.
    long: Vec<Long>,
    /// The first row met whose id is no UUID; no later one is named.
    odd: Option<String>,
}

impl Held {
    /// Note a page's rows; every row with an id below `to` is then noted.
    fn note(&mut self, rows: Vec<Row>, to: Uuid) -> Page {
        let mut page = Page { long: Vec::new(), odd: None };
        for row in rows {
            let Some((id, record)) = row.id else {
                // Not a row the kernel wrote: it has no place in the order.
                if self.runs.doubt() {
                    page.odd = row.odd;
                }
                continue;
            };
            let noted = self.runs.note(id, row.pieces.as_ref());
            if row.pieces.is_none() {
                page.long.push(Long { id: record, chars: row.chars, noted });
            }
        }
        self.noted_to = self.noted_to.max(Some(to));
        page
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Noting that is cut short leaves no run trusted: rows were read and
    /// may not be in one.
    #[tokio::test]
    async fn notes_cut_short_are_not_trusted_again() {
        let words = Words::default();
        assert!(words.messages.may_hold("needle").is_some());
        let cut = words.messages.changed(|| assert_eq!("cut short", "whole"), |_, ()| ()).await;
        assert!(cut.is_err());
        assert!(words.messages.may_hold("needle").is_none(), "the whole table");
        assert!(words.events.may_hold("needle").is_some(), "the other table's stand");
    }

    /// An empty text is a text: its row waits for nothing, and its run is
    /// not read for a word it lacks. A text left out of its page is waited
    /// for.
    #[test]
    fn a_row_with_an_empty_text_waits_for_nothing() {
        let row = |text: Option<&str>| {
            let mut o = Object::new();
            o.insert("id".to_string(), Value::RecordId(RecordId::new("message", Uuid::new_v7())));
            o.insert("chars".to_string(), Value::Number(0.into()));
            o.insert("text".to_string(), text.map_or(Value::None, |t| Value::String(t.to_string())));
            o
        };
        let mut held = Held::default();
        assert!(held.note(pieces_of(vec![row(Some("")), row(Some("hay"))]), Uuid::nil()).long.is_empty());
        assert_eq!(held.runs.may_hold("needle"), Some(Vec::new()));
        assert_eq!(held.note(pieces_of(vec![row(None)]), Uuid::nil()).long.len(), 1);
        assert_eq!(held.runs.may_hold("needle").map(|runs| runs.len()), Some(1));
    }

    /// The first row whose id is no UUID is named, once.
    #[test]
    fn a_row_no_run_can_hold_is_named_once() {
        let odd = |key: &str| Row { id: None, odd: Some(key.to_string()), pieces: None, chars: 1 };
        let mut held = Held::default();
        assert_eq!(held.note(vec![odd("a"), odd("b")], Uuid::nil()).odd.as_deref(), Some("a"));
        assert_eq!(held.note(vec![odd("c")], Uuid::nil()).odd, None);
        assert_eq!(held.runs.may_hold("x"), None);
    }
}
