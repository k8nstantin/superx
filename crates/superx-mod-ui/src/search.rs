//! The Activity page's keyword search (#606): the rows
//! [`crate::activity::global_activity`] finds, read only where the word can
//! be.
//!
//! A search reads the runs of rows that [`Words`] says may hold its word and
//! the rows not noted yet, newest first, until nothing left to read can be
//! on the page. The engine matches every row with the clause it always did;
//! the notes only spare it rows. While the first noting is under way, what
//! it has not reached is read, so a search is right from the start and grows
//! faster.

use std::time::Instant;

use chrono::{DateTime, TimeDelta, Utc};
use superx_kernel::types::{RecordId, SurrealValue, Uuid};
use superx_kernel::{Kernel, KernelError, MessageRecord, Result, TelemetryRecord};

use crate::activity::{merge_newest, projection, Before};
use crate::api::SseEvent;
use crate::grams::{Stretch, RUN_ROWS};
use crate::newrows::uuid_of;
use crate::reads::{answered, Asked, Read, Reads};
use crate::span::{Span, BACK_SECS};
use crate::thrown::{obj, time_of};
use crate::words::{Noter, Words};

/// About how many rows one read of a search looks through.
const SCAN_ROWS: u32 = RUN_ROWS * 2;

/// A row found: when it was captured, and its id.
type Hit = (DateTime<Utc>, Uuid);

/// How much a search read of one table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Looked {
    reads: usize,
    /// About how many rows lie in what was read: a stretch not noted yet
    /// counts as [`SCAN_ROWS`].
    rows: u64,
}

/// What a search of one table found.
struct Found {
    /// The newest, newest first.
    hits: Vec<Hit>,
    looked: Looked,
}

impl Noter {
    /// The stretches of the table that may hold `word`, newest first, up to
    /// the id `until`; `None` when it has to be read whole.
    fn stretches(&self, word: &str, until: Uuid) -> Option<Vec<Stretch>> {
        let (mut all, noted_to) = self.may_hold(word)?;
        all.extend(tail(noted_to, Utc::now()));
        all.retain(|s| s.first <= until);
        Some(joined(all))
    }

    /// The newest `limit` rows that hold `word`, older than `before`. With
    /// `since`, those captured before it may be missing. Reads about
    /// [`SCAN_ROWS`] rows a call, one call at a time, until a page is full of
    /// rows newer than any left. `None` when the table has to be read whole.
    async fn newest<R: Reads>(
        &self,
        reads: &R,
        word: &str,
        limit: usize,
        since: Option<DateTime<Utc>>,
        before: Before,
    ) -> Result<Option<Found>> {
        let until = Span::between(None, before.map(|(cut, _)| cut)).ceil();
        let Some(mut stretches) = self.stretches(word, until) else { return Ok(None) };
        if let Some(since) = since {
            let from = Span::after(since).floor();
            stretches.retain(|s| s.last >= from);
        }
        let mut found = Found { hits: Vec::new(), looked: Looked::default() };
        let Found { hits, looked } = &mut found;
        for batch in batches(&stretches) {
            // `limit` rows are held and every row left is older than each.
            let left = batch.first().map_or_else(Uuid::nil, |s| s.last);
            if hits.get(limit.saturating_sub(1)).is_some_and(|(at, _)| left < Span::after(*at).floor()) {
                break;
            }
            hits.extend(self.matching(reads, word, batch, limit, before).await?);
            hits.sort_unstable_by(|a, b| b.cmp(a));
            hits.truncate(limit);
            looked.reads += 1;
            looked.rows += batch.iter().map(|s| u64::from(s.rows)).sum::<u64>();
        }
        Ok(Some(found))
    }

    /// The newest `limit` rows of `stretches` that hold `word`, older than
    /// `before`: their ids and times alone. A range of ids is read, and no
    /// index on the time, so the engine compares and orders the times of one
    /// second rightly here (#487).
    async fn matching<R: Reads>(
        &self,
        reads: &R,
        word: &str,
        stretches: &[Stretch],
        limit: usize,
        before: Before,
    ) -> Result<Vec<Hit>> {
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
        let asked = Asked { sql: &sql, table: self.table, word, limit, stretches, before };
        let rows = answered(reads, Read::Matching, || reads.matching(&asked)).await?;
        Ok(rows.iter().filter_map(obj).filter_map(|o| time_of(o, "valid_from").zip(uuid_of(o.get("id")))).collect())
    }

    /// The rows themselves, as the feed reads them.
    async fn rows<R: Reads, T: SurrealValue>(&self, reads: &R, hits: &[Hit]) -> Result<Vec<T>> {
        if hits.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<RecordId> = hits.iter().map(|(_, id)| RecordId::new(self.table, *id)).collect();
        // bounded-by: the ids, at most one page of them.
        let sql = format!("SELECT {} FROM $ids", projection(self.table));
        let rows = answered(reads, Read::Found, || reads.found(&sql, &ids)).await?;
        rows.into_iter()
            .map(|row| T::from_value(row).map_err(|e| KernelError::Module(format!("a row of {} could not be read: {e}", self.table))))
            .collect()
    }
}

/// The rows from `noted_to` on, whatever they hold, newest first, cut where
/// [`BACK_SECS`] before `now` lie: a word common in the newest does not read
/// the rest. No id lies in two of them.
fn tail(noted_to: Uuid, now: DateTime<Utc>) -> Vec<Stretch> {
    let mut last = Uuid::max();
    let mut all = Vec::new();
    for secs in BACK_SECS {
        let cut = Span::after(now - TimeDelta::seconds(secs)).floor();
        if cut <= noted_to {
            break;
        }
        all.push(Stretch { first: cut, last, rows: SCAN_ROWS });
        last = below(cut);
    }
    all.push(Stretch { first: noted_to, last, rows: SCAN_ROWS });
    all
}

/// The id just below `id`.
fn below(id: Uuid) -> Uuid {
    // Always 32 hex digits. `id` itself would be read twice, and is no
    // row's: it is made here, for a moment in time.
    format!("{:032x}", id.as_u128().saturating_sub(1)).parse().unwrap_or(id)
}

/// `stretches` by their last id, newest first, those that share an id made
/// one: a row read twice would be shown twice, and push a row that belongs
/// on the page off it. Runs overlap by a row that committed late, and by the
/// newest rows, which are noted and read all the same; while the first
/// noting is under way, the last row noted is where the rest begin.
fn joined(mut stretches: Vec<Stretch>) -> Vec<Stretch> {
    stretches.sort_by_key(|s| std::cmp::Reverse(s.last));
    let mut all: Vec<Stretch> = Vec::with_capacity(stretches.len());
    for s in stretches {
        match all.last_mut() {
            Some(newer) if s.last >= newer.first => {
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
pub async fn searched_activity(kernel: &Kernel, words: &Words, limit: u32, before: Before, word: &str) -> Result<Vec<SseEvent>> {
    searched(kernel, words, limit, before, word).await
}

/// [`searched_activity`], over any [`Reads`].
async fn searched<R: Reads>(reads: &R, words: &Words, limit: u32, before: Before, word: &str) -> Result<Vec<SseEvent>> {
    let started = Instant::now();
    let lower = word.to_lowercase();
    let most = usize::try_from(limit).unwrap_or(usize::MAX);
    if most == 0 {
        return Ok(Vec::new());
    }
    let messages = words.messages.newest(reads, &lower, most, None, before).await?;
    // Messages that fill the page leave no room for an event older than all
    // of them.
    let since = messages.as_ref().and_then(|found| found.hits.get(most - 1)).map(|(at, _)| *at);
    let events = words.events.newest(reads, &lower, most, since, before).await?;
    let (page, looked) = match (messages, events) {
        (Some(messages), Some(events)) => {
            let looked = Some((messages.looked, events.looked));
            (page(reads, words, limit, messages.hits, events.hits).await?, looked)
        }
        _ => (reads.everything(limit, before, word).await?, None),
    };
    let (of_messages, of_events) = looked.unwrap_or_default();
    // Never the word: it is what the operator looks for.
    tracing::info!(
        target: "ui", rows = page.len(), whole_tables = looked.is_none(), message_reads = of_messages.reads,
        message_rows_read = of_messages.rows, event_reads = of_events.reads, event_rows_read = of_events.rows,
        elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX), "activity searched"
    );
    Ok(page)
}

/// The newest `limit` of the rows found, read whole, oldest first.
async fn page<R: Reads>(
    reads: &R,
    words: &Words,
    limit: u32,
    mut messages: Vec<Hit>,
    mut events: Vec<Hit>,
) -> Result<Vec<SseEvent>> {
    let most = usize::try_from(limit).unwrap_or(usize::MAX);
    let mut page: Vec<Hit> = messages.iter().chain(&events).copied().collect();
    page.sort_unstable_by(|a, b| b.cmp(a));
    if let Some(oldest) = most.checked_sub(1).and_then(|last| page.get(last)) {
        messages.retain(|hit| hit >= oldest);
        events.retain(|hit| hit >= oldest);
    }
    let messages: Vec<MessageRecord> = words.messages.rows(reads, &messages).await?;
    let messages = reads.parsed(messages).await?;
    let events: Vec<TelemetryRecord> = words.events.rows(reads, &events).await?;
    Ok(merge_newest(&messages, &events, limit))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use superx_kernel::types::Value;

    use super::*;

    /// How long a read that never answers is waited for.
    const NO_ANSWER: Duration = Duration::new(0, 5_000_000);

    /// What a test makes of one kind of read.
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum Broken {
        Fails,
        NeverAnswers,
    }

    /// A kernel whose reads are counted, and one kind of them broken once as
    /// many of it as are spared have been made.
    struct Watched {
        kernel: Kernel,
        calls: Mutex<Vec<Read>>,
        broken: Mutex<Option<(Read, Broken)>>,
        spared: Mutex<usize>,
    }

    impl Watched {
        fn new(kernel: Kernel) -> Self {
            Self { kernel, calls: Mutex::default(), broken: Mutex::default(), spared: Mutex::default() }
        }

        fn how(&self, read: Read) -> Option<Broken> {
            if *self.spared.lock().expect("spared") > 0 {
                return None;
            }
            self.broken.lock().expect("broken").filter(|(broken, _)| *broken == read).map(|(_, how)| how)
        }

        fn breaks(&self, broken: Option<(Read, Broken)>) {
            *self.broken.lock().expect("broken") = broken;
            self.calls.lock().expect("calls").clear();
        }

        fn calls(&self) -> Vec<Read> {
            std::mem::take(&mut *self.calls.lock().expect("calls"))
        }

        async fn met(&self, read: Read) -> Result<()> {
            self.calls.lock().expect("calls").push(read);
            let how = self.how(read);
            let left = self.spared.lock().expect("spared").saturating_sub(1);
            *self.spared.lock().expect("spared") = left;
            match how {
                None => Ok(()),
                Some(Broken::Fails) => Err(KernelError::Module("broken for the test".to_string())),
                Some(Broken::NeverAnswers) => std::future::pending().await,
            }
        }
    }

    impl Reads for Watched {
        /// Only a read that never answers has one, so that no other is cut
        /// however slow the machine is.
        fn limit(&self, read: Read) -> Option<Duration> {
            (self.how(read) == Some(Broken::NeverAnswers)).then_some(NO_ANSWER)
        }

        async fn page(&self, sql: &str, from: Uuid, limit: i64) -> Result<Vec<Value>> {
            self.met(Read::Page).await?;
            Reads::page(&self.kernel, sql, from, limit).await
        }

        async fn long_texts(&self, sql: &str, ids: &[RecordId]) -> Result<Vec<Value>> {
            self.met(Read::LongTexts).await?;
            self.kernel.long_texts(sql, ids).await
        }

        async fn matching(&self, asked: &Asked<'_>) -> Result<Vec<Value>> {
            self.met(Read::Matching).await?;
            self.kernel.matching(asked).await
        }

        async fn found(&self, sql: &str, ids: &[RecordId]) -> Result<Vec<Value>> {
            self.met(Read::Found).await?;
            self.kernel.found(sql, ids).await
        }

        async fn parsed(&self, rows: Vec<MessageRecord>) -> Result<Vec<MessageRecord>> {
            self.kernel.parsed(rows).await
        }

        async fn everything(&self, limit: u32, before: Before, word: &str) -> Result<Vec<SseEvent>> {
            self.kernel.everything(limit, before, word).await
        }
    }

    async fn fresh() -> Watched {
        let db = surrealdb::engine::any::connect("mem://").await.expect("mem");
        db.use_ns("superx").use_db("kernel").await.expect("nsdb");
        let ddl = superx_kernel::SCHEMA_DDL.replace("$SUPERX_KERNEL_PASSWORD", "test-kernel-password-for-mem-engine");
        db.query(ddl).await.expect("ddl").check().expect("ddl ok");
        Watched::new(Kernel::from_db(db))
    }

    /// `n` events captured a second apart, two days ago, each naming
    /// `detail`.
    async fn events(kernel: &Kernel, n: i64, detail: &str) {
        let rows: Vec<Value> = (0..n)
            .map(|n| {
                let at = Utc::now() - TimeDelta::days(2) + TimeDelta::seconds(n);
                let mut row = superx_kernel::types::Object::new();
                row.insert("id".to_string(), Value::Uuid(Uuid::new_v7_from_datetime(at.into())));
                row.insert("at".to_string(), Value::Datetime(at.into()));
                Value::Object(row)
            })
            .collect();
        let sql = "FOR $r IN $rows { CREATE type::record('telemetry_stream', $r.id) CONTENT \
                   { lifecycle_event: 'event', payload: { detail: $detail }, valid_from: $r.at } }";
        let written = kernel.db().query(sql).bind(("rows", rows)).bind(("detail", detail.to_string())).await;
        written.expect("rows").check().expect("rows written");
    }

    async fn found(reads: &Watched, words: &Words, word: &str) -> Result<Vec<String>> {
        Ok(searched(reads, words, 1_000, None, word).await?.into_iter().map(|row| row.id).collect())
    }

    /// While the first noting is under way a search finds every row once,
    /// the last one noted too; and a read that fails or never answers ends
    /// the noting with an error, keeps what was noted, loses no row, and the
    /// next goes on from there.
    #[tokio::test]
    async fn noting_that_stops_midway_loses_no_row_and_shows_none_twice() {
        let reads = fresh().await;
        events(&reads.kernel, 1_100, "a needle").await;
        for broken in [Broken::Fails, Broken::NeverAnswers] {
            let words = Words::default();
            // One page of the events is noted, then the second does not come.
            words.messages.read_on(&reads, Duration::ZERO).await.expect("no messages");
            reads.breaks(Some((Read::Page, broken)));
            *reads.spared.lock().expect("spared") = 1;
            assert!(words.events.read_on(&reads, Duration::ZERO).await.is_err(), "{broken:?}");
            reads.breaks(None);
            assert_eq!(words.size().runs, 1, "{broken:?}: the first page is noted");
            let whole = found(&reads, &words, "needle").await.expect("found");
            assert_eq!(whole.len(), 1_000, "{broken:?}");
            assert_eq!(whole.iter().collect::<std::collections::BTreeSet<_>>().len(), 1_000, "{broken:?}: each once");
            reads.calls();
            words.read_on(&reads, Duration::ZERO).await.expect("read on");
            assert_eq!(reads.calls(), [Read::Page; 3], "{broken:?}: the messages, then the two pages left");
            assert_eq!(found(&reads, &words, "needle").await.expect("found"), whole, "{broken:?}");
        }
    }

    /// A long text that cannot be read leaves its row found all the same,
    /// and is read again the next time; with nothing new, a reading is one
    /// read of each table.
    #[tokio::test]
    async fn a_long_text_that_does_not_come_is_asked_for_again() {
        let reads = fresh().await;
        events(&reads.kernel, 2, &format!("{} the needle", "hay ".repeat(6_000))).await;
        for broken in [Broken::Fails, Broken::NeverAnswers] {
            let words = Words::default();
            reads.breaks(Some((Read::LongTexts, broken)));
            assert!(words.read_on(&reads, Duration::ZERO).await.is_err(), "{broken:?}");
            assert_eq!(found(&reads, &words, "needle").await.expect("found").len(), 2, "{broken:?}");
            reads.breaks(None);
            words.read_on(&reads, Duration::ZERO).await.expect("read on");
            assert_eq!(reads.calls(), [Read::Page, Read::Page, Read::LongTexts], "{broken:?}");
            words.read_on(&reads, Duration::ZERO).await.expect("nothing new");
            assert_eq!(reads.calls(), [Read::Page, Read::Page], "{broken:?}: idle");
            assert_eq!(words.events.may_hold("zebra").map(|(runs, _)| runs), Some(Vec::new()), "{broken:?}: no run waits");
            assert_eq!(found(&reads, &words, "needle").await.expect("found").len(), 2, "{broken:?}");
        }
    }

    /// A search whose read fails or never answers says so: never an empty
    /// page.
    #[tokio::test]
    async fn a_search_that_cannot_read_is_an_error() {
        let reads = fresh().await;
        events(&reads.kernel, 2, "a needle").await;
        let words = Words::default();
        words.read_on(&reads, Duration::ZERO).await.expect("noted");
        for read in [Read::Matching, Read::Found] {
            for (broken, tries) in [(Broken::Fails, 1), (Broken::NeverAnswers, 2)] {
                reads.breaks(Some((read, broken)));
                assert!(found(&reads, &words, "needle").await.is_err(), "{read:?} {broken:?}");
                assert_eq!(reads.calls().iter().filter(|r| **r == read).count(), tries, "{read:?} {broken:?}");
            }
        }
        reads.breaks(None);
        assert_eq!(found(&reads, &words, "needle").await.expect("found").len(), 2);
        assert_eq!(found(&reads, &words, "nowhere").await.expect("found"), Vec::<String>::new());
    }

    /// What is not noted yet is read newest first, in stretches that leave
    /// no id between them and share none: a few when it is all of history, one when the
    /// notes are up to date.
    #[test]
    fn the_rows_not_noted_yet_are_read_newest_first_with_no_gap() {
        let now = Utc::now();
        let all = tail(Uuid::nil(), now);
        assert_eq!(all.len(), 4);
        assert_eq!((all[0].last, all[3].first), (Uuid::max(), Uuid::nil()));
        assert!(all.windows(2).all(|w| below(w[0].first) == w[1].last && w[1].last < w[0].first));
        let noted_to = Span::after(now - TimeDelta::seconds(10)).floor();
        assert_eq!(tail(noted_to, now), [Stretch { first: noted_to, last: Uuid::max(), rows: SCAN_ROWS }]);
    }

    /// Stretches that share an id, one alone too, are read as one, so that no
    /// row is read twice; the rest stay apart.
    #[test]
    fn stretches_that_share_an_id_are_read_as_one() {
        let id = |n: i64| Span::after(DateTime::from_timestamp(1_800_000_000 + n, 0).expect("a time")).floor();
        let of = |first: Uuid, last: Uuid| Stretch { first, last, rows: 1 };
        let ids: Vec<Uuid> = (0..8).map(id).collect();
        let all = joined(vec![of(ids[0], ids[1]), of(ids[2], ids[4]), of(ids[3], ids[5]), of(ids[5], ids[6]), of(ids[2], ids[3])]);
        assert_eq!(all, [Stretch { first: ids[2], last: ids[6], rows: 4 }, of(ids[0], ids[1])]);
        assert_eq!(joined(vec![of(ids[0], ids[1]), of(ids[2], ids[3])]).len(), 2);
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
