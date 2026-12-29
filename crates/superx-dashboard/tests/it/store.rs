//! Captured lines a test makes up, read as the kernel reads them: any row at
//! any time, behind newer ones too.

use std::collections::BTreeSet;
use std::future::pending;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use superx_jeffe::value::{Object, RecordId, RecordIdKey, ToSql, Uuid, Value};
use superx_jeffe::{Answer, Call, LineHead, LineStore, LineText, Lines, NamedSession};

use crate::gate::{refused, Act, Gate};

#[derive(Clone)]
pub struct Row {
    pub lines: Lines,
    pub id: Uuid,
    pub at: DateTime<Utc>,
    /// The session's entity.
    pub session: u128,
    pub event: Option<&'static str>,
    pub kind: Option<&'static str>,
    pub text: Option<String>,
    /// What it holds in place of a text.
    pub instead: Option<Value>,
}

#[derive(Default)]
struct Kept {
    rows: Vec<Row>,
    named: Vec<NamedSession>,
    /// The texts asked for: how many characters and how many rows at once.
    asked: Vec<(usize, usize)>,
    /// A question for one of these is refused, or never answered.
    bad: Vec<(Uuid, Act)>,
}

#[derive(Clone)]
pub struct Store {
    kept: Arc<Mutex<Kept>>,
    pub gate: Gate,
}

pub fn entity(session: u128) -> RecordId {
    RecordId::new("entity", format!("{session:032x}").parse::<Uuid>().unwrap())
}

/// An id made at `at`.
pub fn id_at(at: DateTime<Utc>) -> Uuid {
    Uuid::new_v7_from_datetime(at.into())
}

impl Store {
    pub fn before(gate: Gate) -> Self {
        Self {
            kept: Arc::default(),
            gate,
        }
    }

    /// A message of `session`, its row made at `at`.
    pub fn message(&self, session: u128, at: DateTime<Utc>, text: &str) -> Uuid {
        self.row(Lines::Message, session, at, None, Some(text))
    }

    pub fn row(
        &self,
        lines: Lines,
        session: u128,
        at: DateTime<Utc>,
        kind: Option<&'static str>,
        text: Option<&str>,
    ) -> Uuid {
        let id = id_at(at);
        let text = text.map(ToString::to_string);
        let row = Row {
            lines,
            id,
            at,
            session,
            event: (lines == Lines::Event).then_some("transcript_event"),
            kind,
            text,
            instead: None,
        };
        self.kept.lock().unwrap().rows.push(row);
        id
    }

    /// An event of session 1 that has no text and holds `instead`.
    pub fn without_text(
        &self,
        at: DateTime<Utc>,
        (event, kind): (&'static str, Option<&'static str>),
        instead: Object,
    ) {
        let row = Row {
            lines: Lines::Event,
            id: id_at(at),
            at,
            session: 1,
            event: Some(event),
            kind,
            text: None,
            instead: Some(Value::Object(instead)),
        };
        self.kept.lock().unwrap().rows.push(row);
    }

    /// The session's name is given at `at`.
    pub fn name(&self, session: u128, at: DateTime<Utc>, name: &str) {
        let named = NamedSession {
            id: id_at(at),
            entity: entity(session),
            name: name.into(),
        };
        self.kept.lock().unwrap().named.push(named);
    }

    /// What becomes of every question for this row from here on.
    pub fn always(&self, row: Uuid, act: Act) {
        let mut kept = self.kept.lock().unwrap();
        kept.bad.retain(|(id, _)| *id != row);
        kept.bad.push((row, act));
    }

    /// The characters and the rows of each question for texts since this was
    /// last asked.
    pub fn asked(&self) -> Vec<(usize, usize)> {
        std::mem::take(&mut self.kept.lock().unwrap().asked)
    }
}

fn chars(row: &Row) -> usize {
    match (&row.text, &row.instead) {
        (Some(text), _) => text.chars().count(),
        (None, Some(instead)) => instead.to_sql().chars().count(),
        (None, None) => 0,
    }
}

#[async_trait]
impl LineStore for Store {
    async fn connect(&self) -> Answer<Arc<dyn LineStore>> {
        self.gate.pass(Call::Connect).await?;
        Ok(Arc::new(self.clone()))
    }

    async fn heads(&self, lines: Lines, after: Uuid, limit: u32) -> Answer<Vec<LineHead>> {
        self.gate.pass(Call::Heads).await?;
        let kept = self.kept.lock().unwrap();
        let mut rows: Vec<&Row> = kept
            .rows
            .iter()
            .filter(|row| row.lines == lines && row.id > after)
            .collect();
        rows.sort_by_key(|row| row.id);
        rows.truncate(usize::try_from(limit).unwrap());
        let head = |row: &Row| LineHead {
            id: row.id,
            at: row.at,
            event: row.event.map(ToString::to_string),
            kind: row.kind.map(ToString::to_string),
            chars: u64::try_from(chars(row)).unwrap(),
        };
        Ok(rows.into_iter().map(head).collect())
    }

    async fn texts(&self, lines: Lines, ids: Vec<RecordId>) -> Answer<Vec<LineText>> {
        self.gate.pass(Call::Texts).await?;
        let (texts, bad) = {
            let mut kept = self.kept.lock().unwrap();
            let is_asked = |row: &&Row| {
                row.lines == lines && ids.iter().any(|id| id.key == RecordIdKey::Uuid(row.id))
            };
            let rows: Vec<Row> = kept.rows.iter().filter(is_asked).cloned().collect();
            kept.asked.push((rows.iter().map(chars).sum(), rows.len()));
            let ids: BTreeSet<Uuid> = rows.iter().map(|row| row.id).collect();
            let bad = kept
                .bad
                .iter()
                .find(|(id, _)| ids.contains(id))
                .map(|(_, act)| *act);
            (rows, bad)
        };
        match bad {
            Some(Act::Refuse) => return Err(refused()),
            Some(Act::Hold) => pending().await,
            Some(Act::Pass) | None => {}
        }
        let text = |row: Row| LineText {
            id: row.id,
            event: row.event.map(ToString::to_string),
            session: Some(entity(row.session)),
            key: None,
            role: None,
            kind: row.kind.map(ToString::to_string),
            text: row.text,
            instead: row.instead,
        };
        Ok(texts.into_iter().map(text).collect())
    }

    async fn sessions(&self, _: RecordId, after: Uuid, limit: u32) -> Answer<Vec<NamedSession>> {
        self.gate.pass(Call::SessionNames).await?;
        let kept = self.kept.lock().unwrap();
        let mut named: Vec<NamedSession> = kept
            .named
            .iter()
            .filter(|name| name.id > after)
            .cloned()
            .collect();
        named.sort_by_key(|name| name.id);
        named.truncate(usize::try_from(limit).unwrap());
        Ok(named)
    }
}
