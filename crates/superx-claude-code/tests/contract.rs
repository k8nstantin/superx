//! What is written, field for field, as `specs/adapters/contract.xml` has it;
//! and what the old adapter wrote, gone on from.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use std::path::{Path, PathBuf};

use common::rig::{id_of, pass_at, saved_at, Rig};
use common::*;
use superx_claude_code::names::own_types;
use superx_claude_code::params::{POLL_SECS_PARAM, ROLES_PARAM};
use superx_claude_code::rows::{CAPTURE_ERROR, TRANSCRIPT_EVENT};
use superx_jeffe::value::{Object, RecordId, ToSql, Value};
use superx_jeffe::Table;

/// Every field of `row` but its id and its own time, each written as the
/// database writes it, with the fields of an event's payload and a position's
/// metadata beside them under their full names.
fn fields(row: &Object, session: &RecordId, agent: &RecordId) -> Vec<(String, String)> {
    let mut all = Vec::new();
    for (name, value) in row
        .iter()
        .filter(|(n, _)| !["id", "valid_from"].contains(&n.as_str()))
    {
        if let (Value::Object(inner), true) = (value, name != "raw") {
            all.extend(
                inner
                    .iter()
                    .map(|(n, v)| (format!("{name}.{n}"), v.to_sql())),
            );
        } else if *value == Value::RecordId(session.clone()) {
            all.push((name.clone(), "SESSION".to_string()));
        } else if *value == Value::RecordId(agent.clone()) {
            all.push((name.clone(), "AGENT".to_string()));
        } else {
            all.push((name.clone(), value.to_sql()));
        }
    }
    assert!(row.get("valid_from").is_some(), "a time of its own");
    all.sort();
    all
}

fn quoted(path: &Path) -> String {
    string(&path.to_string_lossy()).to_sql()
}

fn expected(fields: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut all: Vec<_> = fields
        .iter()
        .map(|(n, v)| ((*n).to_string(), (*v).to_string()))
        .collect();
    all.sort();
    all
}

const FULL: &str = r#"{"step_index":4,"type":"PLANNER_RESPONSE","created_at":"2026-12-21T10:00:00Z","content":"made-up"}"#;
const LEAST: &str = r#"{"other":null}"#;

/// A transcript of a line of every kind captured, then replaced by a shorter
/// one that cannot be read.
struct Every {
    rig: Rig,
    path: PathBuf,
    /// Where the unparsed line starts, and where the first capture ended.
    unparsed_at: String,
    ended_at: String,
    session: RecordId,
    agent: RecordId,
}

impl Every {
    async fn captured() -> Self {
        let rig = Rig::on_the_engine().await;
        let mut bytes = format!("{FULL}\n{LEAST}\n").into_bytes();
        let unparsed_at = bytes.len().to_string();
        bytes.extend_from_slice(b"\xffwords\n");
        let path = rig.root.write("conv-a", &bytes);
        let mut capture = rig.begin().await;
        pass_at(&mut capture, 0).await;
        put(&path, b"{}\n");
        {
            let _shut = Mode::set(&path, 0o000);
            assert_eq!(pass_at(&mut capture, 5).await.failed, 1);
        }
        let session = rig.session("conv-a").await;
        let agent = id_of(&rig.rows(Table::Message).await[0], "agent");
        assert_ne!(agent, session);
        Self {
            rig,
            path,
            unparsed_at,
            ended_at: bytes.len().to_string(),
            session,
            agent,
        }
    }

    /// The fields of each row of `table`; of the events, the transcript's.
    async fn rows(&self, table: Table) -> Vec<Vec<(String, String)>> {
        let mut rows = self.rig.rows(table).await;
        rows.retain(|row| {
            let event = text_of(row, "lifecycle_event");
            event.is_none_or(|e| [TRANSCRIPT_EVENT, CAPTURE_ERROR].contains(&e.as_str()))
        });
        let of = |row: &Object| fields(row, &self.session, &self.agent);
        rows.iter().map(of).collect()
    }
}

/// Each message holds every field the contract names for it, with its value,
/// and no other.
#[tokio::test]
async fn each_message_has_every_field_of_the_contract_and_no_other() {
    let every = Every::captured().await;
    let raw = "{ content: 'made-up', created_at: '2026-12-21T10:00:00Z', step_index: 4, type: 'PLANNER_RESPONSE' }";
    let text = string(FULL).to_sql();
    let whole = expected(&[
        ("session", "SESSION"),
        ("agent", "AGENT"),
        ("role", "'assistant'"),
        ("content", "'made-up'"),
        ("raw", raw),
        ("raw_text", &text),
        ("seq", "4"),
        ("emitted_at", "d'2026-12-21T10:00:00Z'"),
    ]);
    let text = string(LEAST).to_sql();
    let least = expected(&[
        ("session", "SESSION"),
        ("agent", "AGENT"),
        ("role", "'system'"),
        ("content", "''"),
        ("raw", "{ other: NULL }"),
        ("raw_text", &text),
    ]);
    assert_eq!(every.rows(Table::Message).await, [whole, least]);
}

/// The same of each event: a line that is no JSON object, a transcript found
/// shorter, a try that failed.
#[tokio::test]
async fn each_event_has_every_field_of_the_contract_and_no_other() {
    let every = Every::captured().await;
    let file = quoted(&every.path);
    let error = format!("{}: Permission denied (os error 13)", every.path.display());
    let error = string(&error).to_sql();
    let unparsed = [
        ("payload.kind", "'unparsed'"),
        ("payload.session", "'conv-a'"),
        ("payload.file", &file),
        ("payload.offset", &every.unparsed_at),
        ("payload.raw_text", "'\u{fffd}words'"),
        ("payload.lossy", "true"),
    ];
    let replaced = [
        ("payload.kind", "'transcript_replaced'"),
        ("payload.session", "'conv-a'"),
        ("payload.file", &file),
        ("payload.saved_offset", &every.ended_at),
        ("payload.size", "3"),
    ];
    let failed = [
        ("payload.source", "'claude_code/conv-a'"),
        ("payload.file", &file),
        ("payload.error", &error),
    ];
    let of = |event: &str, payload: &[(&str, &str)]| {
        let of_both = [
            ("lifecycle_event", event),
            ("subject", "SESSION"),
            ("agent", "AGENT"),
        ];
        expected(&[&of_both, payload].concat())
    };
    let wanted = [
        of("'transcript_event'", &unparsed),
        of("'transcript_event'", &replaced),
        of("'capture_error'", &failed),
    ];
    assert_eq!(every.rows(Table::TelemetryStream).await, wanted);
}

/// The same of each position.
#[tokio::test]
async fn each_position_has_every_field_of_the_contract_and_no_other() {
    let every = Every::captured().await;
    let (file, end) = (quoted(&every.path), string(&every.ended_at).to_sql());
    let rows = every.rig.rows(Table::Cursor).await;
    let cursor_type = id_of(&rows[0], "cursor_type").to_sql();
    let at = |offset: &str, last_processed: &str, lines: &str| {
        expected(&[
            ("subject", "SESSION"),
            ("cursor_type", &cursor_type),
            ("last_processed", last_processed),
            ("metadata.file", &file),
            ("metadata.offset", offset),
            ("metadata.lines", lines),
        ])
    };
    let after = at("0", "'0'", "0");
    let wanted = [at(&every.ended_at, &end, "3"), after.clone(), after];
    assert_eq!(every.rows(Table::Cursor).await, wanted);
}

/// The rows of the old adapter for one conversation, each field written out:
/// its entity, its agent and its session with their descriptors, its switch,
/// two parameters, its cursor type and a position.
const OLD_ROWS: &str = "
LET $type = |$uid: string| (SELECT VALUE id FROM ONLY type_definition WHERE uid = $uid LIMIT 1);
LET $adapter = type::record('entity', rand::uuid::v7());
LET $agent = type::record('entity', rand::uuid::v7());
LET $conversation = type::record('entity', rand::uuid::v7());
LET $cursor_type = type::record('cursor_type', rand::uuid::v7());
CREATE $adapter CONTENT { type: $type('node_adapter'), valid_from: time::now() };
CREATE $agent CONTENT { type: $type('node_agent'), valid_from: time::now() };
CREATE $conversation CONTENT { type: $type('node_session'), valid_from: time::now() };
CREATE $cursor_type CONTENT { uid: 'claude_code_transcript_offset', category: 'telemetry',
  description: 'Claude Code transcript read position (byte offset of each file of a session)', valid_from: time::now() };
FOR $said IN [
  [$adapter, 'attr_module_descriptor', { name: 'adapter_claude_code', version: '1.0.0', kind: 'adapter', depends_on: [] }],
  [$adapter, 'attr_module_status', { value: 'enabled' }],
  [$agent, 'attr_agent_descriptor', { name: 'claude_code', adapter: 'adapter_claude_code' }],
  [$conversation, 'attr_session_descriptor', { name: 'claude_code/conv-a', session: 'conv-a', locator: $file }],
  [$adapter, 'attr_claude_code_root', { value: $root }],
  [$adapter, 'attr_claude_code_roles', { value: { '*': 'tool' } }]
] {
  CREATE type::record('state_ledger', rand::uuid::v7()) CONTENT
    { target: $said[0], type: $type($said[1]), payload: $said[2], valid_from: time::now() };
};
CREATE type::record('module', rand::uuid::v7()) CONTENT { uid: 'adapter_claude_code', entity: $adapter,
  kind: 'adapter', version: '1.0.0', provisioned: true, valid_from: time::now() };
CREATE type::record('cursor', rand::uuid::v7()) CONTENT { subject: $conversation, cursor_type: $cursor_type,
  last_processed: <string>$offset, metadata: { file: $file, offset: $offset, lines: 3 }, valid_from: time::now() };
";

/// On a database that holds what the old adapter wrote, the names, the
/// parameters and the position are those that are there, none is made, and
/// only the lines behind the offset are captured. The position then written has
/// the same fields.
#[tokio::test]
async fn it_goes_on_from_the_rows_of_the_old_adapter() {
    let rig = Rig::on_the_engine().await;
    let path = rig.root.write("conv-a", steps(0, 5).as_bytes());
    let offset = i64::try_from(steps(0, 3).len()).expect("small");
    let seeded = rig.operator.seed_types(&own_types()).await;
    seeded.expect("the types both kernels make");
    let made = rig.db().query(OLD_ROWS);
    let made = made
        .bind(("file", path.to_string_lossy().into_owned()))
        .bind(("root", rig.root.0.to_string_lossy().into_owned()))
        .bind(("offset", offset));
    made.await.expect("asked").check().expect("the old rows");
    let was = rig.rows(Table::Cursor).await;
    let entities = rig.rows(Table::Entity).await;
    let types = rig.rows(Table::TypeDefinition).await.len();
    assert_eq!(entities.len(), 3);

    let mut capture = rig.begin_as_it_is().await;
    assert_eq!(pass_at(&mut capture, 0).await.lines, 2);
    assert_eq!(rig.rows(Table::Entity).await, entities, "none is made");
    assert_eq!(rig.rows(Table::TypeDefinition).await.len(), types);
    assert_eq!(rig.rows(Table::CursorType).await.len(), 1);
    assert_eq!(*capture.entity(), id_of(&entities[0], "id"));
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(3, 2)));
    let messages = rig.messages("conv-a").await;
    assert!(
        messages
            .iter()
            .all(|m| text_of(m, "role").as_deref() == Some("tool")),
        "the roles the operator set are in force"
    );
    assert_eq!(id_of(&messages[0], "agent"), id_of(&entities[1], "id"));
    let end = u64::try_from(steps(0, 5).len()).expect("small");
    assert_eq!(rig.position("conv-a").await, saved_at(&path, end, 5));

    let now = rig.rows(Table::Cursor).await;
    let shape = |row: &Object| -> Vec<String> {
        let Some(Value::Object(metadata)) = row.get("metadata") else {
            panic!("metadata: {row:?}");
        };
        row.keys().chain(metadata.keys()).cloned().collect()
    };
    assert_eq!(now.len(), 2);
    assert_eq!(shape(&now[1]), shape(&was[0]), "the same fields");
    rig.set(&capture, POLL_SECS_PARAM, int(5)).await;
    assert!(!pass_at(&mut capture, 5).await.wrote());
    assert!(capture
        .settings()
        .iter()
        .any(|s| s.name == ROLES_PARAM && s.set));
}
