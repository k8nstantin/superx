//! Reading captured lines back: what `message` and `telemetry_stream` hold, in
//! the order of their ids, and nothing written.
//!
//! In two steps. [`Reader::heads`] says which rows there are and how much each
//! holds; [`Reader::texts`] brings what those asked for hold: their text, or,
//! of a row without one, everything it has instead, as the content of a file
//! kept beside a transcript. So the caller decides how much one answer holds,
//! however the long lines lie: at 64 MiB the client drops its socket.
//!
//! Its calls have a seam of their own, [`LineStore`]: a program that writes
//! needs none of them. What each costs is in specs/dashboard/631_dashboard.xml,
//! the element kernel.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use surrealdb::engine::any::Any;
use surrealdb::types::{Object, RecordId, SurrealValue, ToSql, Uuid, Value, Variables};
use surrealdb::{Error, Surreal};

use crate::connect::{open, Place};
use crate::error::{Answer, Call, Failure, KernelError, Result};
use crate::kernel::{limited, uuid_of, Kernel};
use crate::limits::Limits;
use crate::rows::Table;
use crate::types::SESSION_DESCRIPTOR;

// A row without a text is measured by all it holds, written as text: that is
// never shorter than what it holds, each character of a text being at least
// one there and each byte two.
const MESSAGE_HEADS: &str = concat!(
    "SELECT id, valid_from AS at, ",
    // skill-allow: §14-cast — the cast's text is only measured, for the caller's budget; no value is read from it
    "string::len(raw_text ?? <string> $this) AS chars ",
    "FROM type::record('message', $after>..) LIMIT $limit",
);
const EVENT_HEADS: &str = concat!(
    "SELECT id, valid_from AS at, lifecycle_event AS event, payload.kind AS kind, ",
    // skill-allow: §14-cast — as above: measured in the database, never sent
    "string::len(payload.raw_text ?? <string> (payload ?? '')) AS chars ",
    "FROM type::record('telemetry_stream', $after>..) LIMIT $limit",
);
const MESSAGE_TEXTS: &str = "SELECT id, session, role, raw_text AS text, \
     IF type::is_string(raw_text) THEN NONE ELSE \
     { content: content, raw: raw, seq: seq, emitted_at: emitted_at } END AS instead \
     FROM $ids LIMIT $limit";
const EVENT_TEXTS: &str = "SELECT id, lifecycle_event AS event, subject AS session, \
     payload.session AS key, payload.kind AS kind, payload.raw_text AS text, \
     IF type::is_string(payload.raw_text) THEN NONE ELSE payload END AS instead \
     FROM $ids LIMIT $limit";
const SESSIONS: &str = "SELECT id, target AS entity, payload.name AS name \
     FROM type::record('state_ledger', $after>..) WHERE type = $attribute LIMIT $limit";

/// Which rows are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lines {
    /// The lines of conversations: the table `message`.
    Message,
    /// The other lines and what happened: the table `telemetry_stream`.
    Event,
}

impl Lines {
    fn table(self) -> &'static str {
        match self {
            Self::Message => Table::Message.name(),
            Self::Event => Table::TelemetryStream.name(),
        }
    }

    fn heads(self) -> &'static str {
        match self {
            Self::Message => MESSAGE_HEADS,
            Self::Event => EVENT_HEADS,
        }
    }

    fn texts(self) -> &'static str {
        match self {
            Self::Message => MESSAGE_TEXTS,
            Self::Event => EVENT_TEXTS,
        }
    }
}

/// A row, without its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineHead {
    /// Its id.
    pub id: Uuid,
    /// When it was written.
    pub at: DateTime<Utc>,
    /// The name of the event; a message has none.
    pub event: Option<String>,
    /// What kind of line the event holds, when it says.
    pub kind: Option<String>,
    /// How many characters its text has, each at most four bytes. Of a row
    /// without a text, no fewer than what it holds instead has, a byte counted
    /// as one: a bound for asking, not a count to show. 0 when it holds nothing.
    pub chars: u64,
}

/// What a row holds: its text, as the agent wrote it, or what it has instead.
/// It has no Debug: it holds a line of a conversation.
#[derive(Clone)]
pub struct LineText {
    /// The row's id.
    pub id: Uuid,
    /// The name of the event; a message has none.
    pub event: Option<String>,
    /// The entity the row is of: a message's session, an event's subject.
    pub session: Option<RecordId>,
    /// The agent's own key for the session, when an event says it.
    pub key: Option<String>,
    /// Who speaks, in a message.
    pub role: Option<String>,
    /// What kind of line an event holds, when it says.
    pub kind: Option<String>,
    /// The line; none in a row without one.
    pub text: Option<String>,
    /// All that a row without a text holds: of an event its payload, as of a
    /// file kept beside a transcript its path, size, time and content, which
    /// is bytes when it is no text; of a message its fields `content`, `raw`,
    /// `seq` and `emitted_at`. None in a row that has a text.
    pub instead: Option<Value>,
}

/// A name a session was given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedSession {
    /// The id of the row that gives it.
    pub id: Uuid,
    /// The session's entity.
    pub entity: RecordId,
    /// `AGENT/KEY`.
    pub name: String,
}

/// Every call that reads lines, one method for each.
#[async_trait]
pub trait LineStore: Send + Sync {
    /// Another socket to the same place, signed in.
    async fn connect(&self) -> Answer<Arc<dyn LineStore>>;
    /// Up to `limit` rows with an id above `after`, in the order of their ids.
    async fn heads(&self, lines: Lines, after: Uuid, limit: u32) -> Answer<Vec<LineHead>>;
    /// The rows of these ids, with their texts or what they hold instead.
    async fn texts(&self, lines: Lines, ids: Vec<RecordId>) -> Answer<Vec<LineText>>;
    /// Up to `limit` rows of the state ledger with an id above `after` that
    /// give a session its name, in the order of their ids.
    async fn sessions(
        &self,
        attribute: RecordId,
        after: Uuid,
        limit: u32,
    ) -> Answer<Vec<NamedSession>>;
}

/// The seam over a real connection.
pub struct LineDatabase {
    db: Surreal<Any>,
    /// Where it is; `None` for a connection given ready made.
    place: Option<Place>,
}

impl LineDatabase {
    async fn at(place: Place) -> Answer<Self> {
        Ok(Self {
            db: open(&place).await?,
            place: Some(place),
        })
    }

    /// Over a connection that is signed in and has its database chosen, as a
    /// test makes it.
    #[must_use]
    pub fn from_db(db: Surreal<Any>) -> Self {
        Self { db, place: None }
    }

    /// The rows of one statement, each made by `of`.
    async fn rows<T>(
        &self,
        text: &str,
        vars: Variables,
        of: impl Fn(Fields) -> Answer<T>,
    ) -> Answer<Vec<T>> {
        let mut answer = self
            .db
            .query(text)
            .bind(vars)
            .await
            .map_err(Failure::of_request)?;
        let rows: Vec<Object> = answer
            .take(0)
            .map_err(|error| Failure::Refused(Box::new(error)))?;
        rows.into_iter()
            .map(|row| Fields::of(row).and_then(&of))
            .collect()
    }
}

/// A page of rows after an id.
fn page(after: Uuid, limit: u32) -> Variables {
    let mut vars = Variables::new();
    vars.insert("after", after);
    vars.insert("limit", limit);
    vars
}

#[async_trait]
impl LineStore for LineDatabase {
    async fn connect(&self) -> Answer<Arc<dyn LineStore>> {
        let another = match &self.place {
            Some(place) => Self::at(place.clone()).await?,
            // A connection given ready made has no address: another session
            // on it is what there is.
            None => Self::from_db(self.db.clone()),
        };
        Ok(Arc::new(another))
    }

    async fn heads(&self, lines: Lines, after: Uuid, limit: u32) -> Answer<Vec<LineHead>> {
        self.rows(lines.heads(), page(after, limit), |mut row| {
            Ok(LineHead {
                id: row.id,
                at: row.must("at")?,
                event: row.may("event")?,
                kind: row.may("kind")?,
                chars: row.must("chars")?,
            })
        })
        .await
    }

    async fn texts(&self, lines: Lines, ids: Vec<RecordId>) -> Answer<Vec<LineText>> {
        let mut vars = Variables::new();
        vars.insert("limit", ids.len());
        vars.insert("ids", ids);
        self.rows(lines.texts(), vars, |mut row| {
            Ok(LineText {
                id: row.id,
                event: row.may("event")?,
                session: row.may("session")?,
                key: row.may("key")?,
                role: row.may("role")?,
                kind: row.may("kind")?,
                text: row.may("text")?,
                instead: row.may("instead")?,
            })
        })
        .await
    }

    async fn sessions(
        &self,
        attribute: RecordId,
        after: Uuid,
        limit: u32,
    ) -> Answer<Vec<NamedSession>> {
        let mut vars = page(after, limit);
        vars.insert("attribute", attribute);
        self.rows(SESSIONS, vars, |mut row| {
            Ok(NamedSession {
                id: row.id,
                entity: row.must("entity")?,
                name: row.must("name")?,
            })
        })
        .await
    }
}

/// The fields of one row, taken one by one. One that is not of its type is an
/// error that names the row and the field, and says nothing of what it holds.
struct Fields {
    id: Uuid,
    name: String,
    fields: Object,
}

impl Fields {
    fn of(mut fields: Object) -> Answer<Self> {
        let id = fields.remove("id").unwrap_or(Value::None);
        let Value::RecordId(id) = id else {
            return Err(wrong("a row", "id"));
        };
        Ok(Self {
            id: uuid_of(&id).map_err(|_not_a_uuid| wrong(&id.to_sql(), "id"))?,
            name: id.to_sql(),
            fields,
        })
    }

    /// A field that may be absent.
    fn may<T: SurrealValue>(&mut self, field: &str) -> Answer<Option<T>> {
        match self.fields.remove(field) {
            None | Some(Value::None | Value::Null) => Ok(None),
            Some(value) => T::from_value(value)
                .map(Some)
                .map_err(|_what_it_holds| wrong(&self.name, field)),
        }
    }

    /// A field every such row has.
    fn must<T: SurrealValue>(&mut self, field: &str) -> Answer<T> {
        self.may(field)?.ok_or_else(|| wrong(&self.name, field))
    }
}

fn wrong(row: &str, field: &str) -> Failure {
    Failure::Refused(Box::new(Error::internal(format!(
        "{row} has no {field} of the type it should be"
    ))))
}

/// Reads captured lines, over a socket of its own. It tries nothing again.
#[derive(Clone)]
pub struct Reader {
    store: Arc<dyn LineStore>,
    limits: Limits,
    /// The attribute that gives a session its name.
    descriptor: RecordId,
}

impl Reader {
    /// Opens a socket to the instance at `place`, with the limits and the held
    /// types of `kernel`. Three round trips.
    ///
    /// # Errors
    ///
    /// [`KernelError::Call`] when nobody answers inside the limit or the
    /// sign-in is refused; [`KernelError::UnknownType`] when the kernel's
    /// types were never made.
    pub async fn open(kernel: &Kernel, place: Place) -> Result<Self> {
        let on = place.endpoint.clone();
        let store = limited(
            kernel.limits.connect,
            Call::Connect,
            &on,
            LineDatabase::at(place),
        )
        .await?;
        Self::over(kernel, Arc::new(store)).await
    }

    /// Over any seam: what a test puts in front of the real one.
    ///
    /// # Errors
    ///
    /// [`KernelError::UnknownType`] when the kernel's types were never made.
    pub async fn over(kernel: &Kernel, store: Arc<dyn LineStore>) -> Result<Self> {
        Ok(Self {
            store,
            limits: kernel.limits,
            descriptor: kernel.type_id(SESSION_DESCRIPTOR).await?,
        })
    }

    /// The same over another socket: what a caller goes on with after a call
    /// that got no answer. Three round trips.
    ///
    /// # Errors
    ///
    /// [`KernelError::Call`] as for [`Reader::open`].
    pub async fn again(&self) -> Result<Self> {
        let store = limited(
            self.limits.connect,
            Call::Connect,
            "a reader",
            self.store.connect(),
        )
        .await?;
        Ok(Self {
            store,
            limits: self.limits,
            descriptor: self.descriptor.clone(),
        })
    }

    /// An id below every id made in the millisecond of `at` or after it, and
    /// above every id made before. No call.
    #[must_use]
    pub fn first_id_at(at: DateTime<Utc>) -> Uuid {
        let before = u64::try_from(at.timestamp_millis())
            .ok()
            .and_then(|millis| millis.checked_sub(1));
        // The last id of the millisecond before.
        Uuid::from(before.map_or(uuid::Uuid::nil(), |millis| {
            uuid::Builder::from_unix_timestamp_millis(millis, &[u8::MAX; 10]).into_uuid()
        }))
    }

    /// The next rows with an id above `after`, in the order of their ids: one
    /// page. One that is not full is the last there is now. One call, by id.
    ///
    /// # Errors
    ///
    /// [`KernelError::Call`] when the call fails or a row is not of its shape.
    pub async fn heads(&self, lines: Lines, after: Uuid) -> Result<Vec<LineHead>> {
        let answer = self.store.heads(lines, after, self.limits.page_rows);
        limited(self.limits.call, Call::Heads, lines.table(), answer).await
    }

    /// Whether `rows` is a whole page: there may be more after it.
    #[must_use]
    pub fn is_full(&self, rows: usize) -> bool {
        u32::try_from(rows).map_or(true, |rows| rows >= self.limits.page_rows)
    }

    /// The most rows [`Reader::texts`] takes at once.
    #[must_use]
    pub fn most_texts(&self) -> usize {
        self.limits.read_items
    }

    /// What these rows hold, their texts or what they have instead, in one
    /// answer: the caller sees to it, by [`LineHead::chars`], that they fit in
    /// one. One call, by id; none when nothing is asked. An id that is not
    /// there has no row in the answer.
    ///
    /// # Errors
    ///
    /// [`KernelError::WrongShape`] for more rows than [`Reader::most_texts`],
    /// and then no call is made; [`KernelError::Call`] when the call fails or
    /// a row is not of its shape.
    pub async fn texts(&self, lines: Lines, ids: &[Uuid]) -> Result<Vec<LineText>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        if ids.len() > self.limits.read_items {
            return Err(KernelError::WrongShape {
                on: format!("a question for {} rows", ids.len()),
                expected: "no more rows than read_items",
            });
        }
        let ids = ids
            .iter()
            .map(|id| RecordId::new(lines.table(), *id))
            .collect();
        let answer = self.store.texts(lines, ids);
        limited(self.limits.call, Call::Texts, lines.table(), answer).await
    }

    /// Every name given to a session by a row with an id above `after`, in the
    /// order of their ids. The state ledger from there on, page by page; from
    /// the nil id, the whole of it: once, at a start.
    ///
    /// # Errors
    ///
    /// [`KernelError::Call`] when a page fails or a row is not of its shape.
    pub async fn sessions(&self, after: Uuid) -> Result<Vec<NamedSession>> {
        let mut named = Vec::new();
        let mut next = Some(after);
        while let Some(after) = next {
            let page = self
                .store
                .sessions(self.descriptor.clone(), after, self.limits.page_rows);
            let page = limited(self.limits.call, Call::SessionNames, "a page", page).await?;
            next = page
                .last()
                .filter(|_| self.is_full(page.len()))
                .map(|last| last.id);
            named.extend(page);
        }
        Ok(named)
    }
}
