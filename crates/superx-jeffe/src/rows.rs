//! The rows of the substrate, as they are stored.
//!
//! Each kind of row is put together here and nowhere else, field for field as
//! `schema/kernel.surql` has it, with its id and time made just before it is
//! sent.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use surrealdb::types::{Object, RecordId, SurrealValue, Uuid, Value};

use crate::stamp::Stamper;
use crate::types::{Category, MemoryTier};

/// The tables the one write puts rows in, in the order it does: a row comes
/// after the ones it points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Table {
    /// Types of entities, edges and attributes.
    TypeDefinition,
    /// Types of cursors.
    CursorType,
    /// Agents, sessions, modules.
    Entity,
    /// Positions reached.
    Cursor,
    /// What is said of an entity.
    StateLedger,
    /// The lines of conversations.
    Message,
    /// Events.
    TelemetryStream,
}

impl Table {
    /// Every one of them, in the order of the write.
    pub(crate) const ALL: [Self; 7] = [
        Self::TypeDefinition,
        Self::CursorType,
        Self::Entity,
        Self::Cursor,
        Self::StateLedger,
        Self::Message,
        Self::TelemetryStream,
    ];

    /// Its name in the database.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::TypeDefinition => "type_definition",
            Self::CursorType => "cursor_type",
            Self::Entity => "entity",
            Self::Cursor => "cursor",
            Self::StateLedger => "state_ledger",
            Self::Message => "message",
            Self::TelemetryStream => "telemetry_stream",
        }
    }
}

/// One row: its id and its other fields.
#[derive(Debug, Clone)]
pub struct Row {
    /// Its id.
    pub id: RecordId,
    /// Every field but the id.
    pub fields: Object,
}

impl Row {
    fn into_value(self) -> Value {
        let mut fields = self.fields;
        fields.insert("id", self.id);
        Value::Object(fields)
    }
}

/// The rows of one write.
#[derive(Debug, Clone, Default)]
pub struct Rows(BTreeMap<Table, Vec<Row>>);

impl Rows {
    /// Every row, table by table, in the order of the write.
    pub fn iter(&self) -> impl Iterator<Item = (Table, &Row)> {
        self.0
            .iter()
            .flat_map(|(table, rows)| rows.iter().map(|row| (*table, row)))
    }

    /// The rows of one table.
    #[must_use]
    pub fn of(&self, table: Table) -> &[Row] {
        self.0.get(&table).map_or(&[], Vec::as_slice)
    }

    /// Takes the rows of one table out, as the engine takes them.
    pub(crate) fn take(&mut self, table: Table) -> Vec<Value> {
        self.0
            .remove(&table)
            .into_iter()
            .flatten()
            .map(Row::into_value)
            .collect()
    }
}

/// One line of a conversation, to be written.
#[derive(Debug, Clone)]
pub struct NewMessage {
    /// The session it is of.
    pub session: RecordId,
    /// The agent whose session it is.
    pub agent: RecordId,
    /// Who speaks, in the agent's own word.
    pub role: String,
    /// The readable text; empty when the line has none.
    pub content: String,
    /// The line's parsed copy ([`crate::parsed_copy`]), when it has one.
    pub raw: Option<Object>,
    /// The line exactly as the agent wrote it.
    pub raw_text: Option<String>,
    /// Its place in the transcript.
    pub seq: Option<i64>,
    /// The time the agent put on it.
    pub emitted_at: Option<DateTime<Utc>>,
}

/// One event, to be written.
#[derive(Debug, Clone)]
pub struct NewEvent {
    /// Its name.
    pub event: String,
    /// What it says.
    pub payload: Object,
    /// Who it is about.
    pub subject: Option<RecordId>,
    /// The agent it concerns.
    pub agent: Option<RecordId>,
}

/// A row's fields from their names and values.
pub(crate) fn object<const N: usize>(fields: [(&str, Value); N]) -> Object {
    let mut object = Object::new();
    for (name, value) in fields {
        object.insert(name, value);
    }
    object
}

/// Text as a value.
pub(crate) fn text(text: &str) -> Value {
    Value::String(text.to_string())
}

/// The rows of one write while they are put together, each with a fresh time.
pub(crate) struct Draft<'a> {
    stamps: &'a Stamper,
    rows: Rows,
}

impl<'a> Draft<'a> {
    pub(crate) fn new(stamps: &'a Stamper) -> Self {
        Self {
            stamps,
            rows: Rows::default(),
        }
    }

    pub(crate) fn into_rows(self) -> Rows {
        self.rows
    }

    /// Adds a row with a fresh time, under `key` or under a fresh id.
    fn add(&mut self, table: Table, key: Option<Uuid>, mut fields: Object) -> RecordId {
        let stamp = self.stamps.next();
        let id = RecordId::new(table.name(), key.unwrap_or(stamp.id));
        fields.insert("valid_from", stamp.at);
        self.rows.0.entry(table).or_default().push(Row {
            id: id.clone(),
            fields,
        });
        id
    }

    pub(crate) fn type_definition(
        &mut self,
        uid: &str,
        category: Category,
        tier: MemoryTier,
    ) -> RecordId {
        let fields = object([
            ("uid", text(uid)),
            ("category", text(category.name())),
            ("is_acyclic", Value::Bool(true)),
            ("sch_json", Value::None),
            ("memory_tier", text(tier.name())),
        ]);
        self.add(Table::TypeDefinition, None, fields)
    }

    pub(crate) fn cursor_type(&mut self, uid: &str, category: &str, description: &str) -> RecordId {
        let fields = object([
            ("uid", text(uid)),
            ("category", text(category)),
            ("description", text(description)),
            ("sch_json", Value::None),
        ]);
        self.add(Table::CursorType, None, fields)
    }

    /// An entity, a key row: its id is the caller's to keep.
    pub(crate) fn entity(&mut self, key: Uuid, of_type: &RecordId) -> RecordId {
        self.add(
            Table::Entity,
            Some(key),
            object([("type", of_type.clone().into_value())]),
        )
    }

    /// A position, a key row: its id is the caller's to keep.
    pub(crate) fn cursor(
        &mut self,
        key: Uuid,
        (subject, cursor_type): (&RecordId, &RecordId),
        last_processed: Option<&str>,
        metadata: Option<&Object>,
    ) -> RecordId {
        let fields = object([
            ("subject", subject.clone().into_value()),
            ("cursor_type", cursor_type.clone().into_value()),
            ("last_processed", last_processed.map_or(Value::None, text)),
            ("metadata", metadata.cloned().into_value()),
        ]);
        self.add(Table::Cursor, Some(key), fields)
    }

    pub(crate) fn state(
        &mut self,
        target: &RecordId,
        attribute: &RecordId,
        payload: Object,
    ) -> RecordId {
        let fields = object([
            ("target", target.clone().into_value()),
            ("type", attribute.clone().into_value()),
            ("payload", Value::Object(payload)),
        ]);
        self.add(Table::StateLedger, None, fields)
    }

    pub(crate) fn message(&mut self, message: &NewMessage) -> RecordId {
        let fields = object([
            ("session", message.session.clone().into_value()),
            ("agent", message.agent.clone().into_value()),
            ("role", text(&message.role)),
            ("content", text(&message.content)),
            ("raw", message.raw.clone().into_value()),
            ("raw_text", message.raw_text.clone().into_value()),
            ("seq", message.seq.into_value()),
            ("emitted_at", message.emitted_at.into_value()),
        ]);
        self.add(Table::Message, None, fields)
    }

    pub(crate) fn event(&mut self, event: &NewEvent) -> RecordId {
        let fields = object([
            ("lifecycle_event", text(&event.event)),
            ("payload", Value::Object(event.payload.clone())),
            ("subject", event.subject.clone().into_value()),
            ("agent", event.agent.clone().into_value()),
        ]);
        self.add(Table::TelemetryStream, None, fields)
    }
}
