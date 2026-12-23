//! Every read the keyword search and its notes make of the database (#606):
//! one method for each, so that a test counts them, fails one, or holds one
//! so that it never answers. The kernel's are the real ones.

use std::future::Future;
use std::time::Duration;

use superx_kernel::types::{RecordId, Uuid, Value};
use superx_kernel::{Kernel, MessageRecord, Result};

use crate::activity::Before;
use crate::api::SseEvent;
use crate::grams::Stretch;

/// Which read it is: what the log calls it when no answer comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    /// A page of a table's new rows.
    Page,
    /// The texts too long to come with their page.
    LongTexts,
    /// The rows of some stretches that hold a word: ids and times.
    Matching,
    /// The rows found, whole.
    Found,
}

impl Read {
    /// Its name in the log.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Page => "search words",
            Self::LongTexts => "search words, long texts",
            Self::Matching => "activity search",
            Self::Found => "activity search, its rows",
        }
    }
}

/// What one [`Reads::matching`] asks: `sql` with the word, the limit, the
/// ends of each stretch, and the cursor bound.
pub(crate) struct Asked<'a> {
    pub sql: &'a str,
    pub table: &'static str,
    pub word: &'a str,
    pub limit: i64,
    pub stretches: &'a [Stretch],
    pub before: Before,
}

/// The reads. Each is one call to the database, made again only by
/// [`answered`].
pub(crate) trait Reads: Sync {
    /// How long `read` may go unanswered before it is asked once more.
    fn limit(&self, read: Read) -> Option<Duration>;

    /// Up to `limit` rows, from the id `from` where `sql` names it.
    fn page(&self, sql: &str, from: Uuid, limit: i64) -> impl Future<Output = Result<Vec<Value>>> + Send;

    /// The texts of the rows `ids`.
    fn long_texts(&self, sql: &str, ids: &[RecordId]) -> impl Future<Output = Result<Vec<Value>>> + Send;

    /// The rows of some stretches that hold a word.
    fn matching(&self, asked: &Asked<'_>) -> impl Future<Output = Result<Vec<Value>>> + Send;

    /// The rows `ids`, whole.
    fn found(&self, sql: &str, ids: &[RecordId]) -> impl Future<Output = Result<Vec<Value>>> + Send;

    /// `rows` with their captured lines parsed ([`crate::parsed::messages`]).
    fn parsed(&self, rows: Vec<MessageRecord>) -> impl Future<Output = Result<Vec<MessageRecord>>> + Send;

    /// The search answered from the whole tables
    /// ([`crate::activity::global_activity`]).
    fn everything(&self, limit: u32, before: Before, word: &str) -> impl Future<Output = Result<Vec<SseEvent>>> + Send;
}

/// One read, asked once more if no answer comes in time.
///
/// # Errors
///
/// The engine's, or a read that got no answer, twice.
pub(crate) async fn answered<R, T, F, Fut>(reads: &R, read: Read, ask: F) -> Result<T>
where
    R: Reads,
    F: Fn() -> Fut,
    Fut: Future<Output = Result<T>>,
{
    crate::answered_within(reads.limit(read), read.name(), ask).await
}

/// The rows `ids`, as `sql` reads them.
async fn by_id(kernel: &Kernel, sql: &str, ids: &[RecordId]) -> Result<Vec<Value>> {
    Ok(kernel.db().query(sql).bind(("ids", ids.to_vec())).await?.take(0)?)
}

impl Reads for Kernel {
    fn limit(&self, _read: Read) -> Option<Duration> {
        crate::query_timeout()
    }

    async fn page(&self, sql: &str, from: Uuid, limit: i64) -> Result<Vec<Value>> {
        Ok(self.db().query(sql).bind(("from", from)).bind(("limit", limit)).await?.take(0)?)
    }

    async fn long_texts(&self, sql: &str, ids: &[RecordId]) -> Result<Vec<Value>> {
        by_id(self, sql, ids).await
    }

    async fn matching(&self, asked: &Asked<'_>) -> Result<Vec<Value>> {
        let mut ask = self.db().query(asked.sql).bind(("q", asked.word.to_string())).bind(("limit", asked.limit));
        for (n, s) in asked.stretches.iter().enumerate() {
            ask = ask.bind((format!("first{n}"), s.first)).bind((format!("last{n}"), s.last));
        }
        if let Some((cut, id)) = asked.before {
            ask = ask.bind(("cut", cut));
            if let Some(id) = id {
                ask = ask.bind(("cut_id", RecordId::new(asked.table, id)));
            }
        }
        Ok(ask.await?.take(0)?)
    }

    async fn found(&self, sql: &str, ids: &[RecordId]) -> Result<Vec<Value>> {
        by_id(self, sql, ids).await
    }

    async fn parsed(&self, rows: Vec<MessageRecord>) -> Result<Vec<MessageRecord>> {
        crate::parsed::messages(self, rows).await
    }

    async fn everything(&self, limit: u32, before: Before, word: &str) -> Result<Vec<SseEvent>> {
        crate::activity::global_activity(self, limit, before, Some(word)).await
    }
}
