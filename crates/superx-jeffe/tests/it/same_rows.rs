//! Prove 1: each kind of row, written by both kernels, field by field the
//! same, ids and times aside.

use std::collections::HashMap;
use std::time::Duration;

use async_trait::async_trait;
use superx_jeffe::value::{Array, Object, RecordId, ToSql, Value};
use superx_jeffe::{Directory, Kernel, Lifecycle, Limits, Line, NewEvent, Reached};
use superx_kernel as old;
use surrealdb::engine::any::Any;
use surrealdb::Surreal;

use crate::common::{database, kernel_on, object, rows, session_name, text, AGENT, CURSOR, MODULE};

const TABLES: [&str; 8] = [
    "type_definition",
    "cursor_type",
    "entity",
    "cursor",
    "state_ledger",
    "message",
    "telemetry_stream",
    "module",
];
const LINE: &str = r#"{"a":null,"n":[1,2.5,18446744073709551615],"t":"text"}"#;

struct OldAdapter;

#[async_trait]
impl old::AgentAdapter for OldAdapter {
    fn name(&self) -> &'static str {
        AGENT.adapter
    }
    fn agent_name(&self) -> &'static str {
        AGENT.agent
    }
    async fn discover(&self, _kernel: &old::Kernel) -> old::Result<Vec<old::DiscoveredSource>> {
        Ok(Vec::new())
    }
    async fn poll(&self, _kernel: &old::Kernel, _source: &old::SourceRef) -> old::Result<u64> {
        Ok(0)
    }
}

fn parsed() -> serde_json::Value {
    serde_json::from_str(LINE).unwrap()
}

fn emitted_at() -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp_micros(1_790_000_000_123_456).unwrap()
}

fn line_object() -> Value {
    Value::Object(object(&[(
        "line",
        Value::Object(old::message::line_to_object(&parsed())),
    )]))
}

async fn write_with_the_old(db: &Surreal<Any>) {
    let kernel = old::Kernel::from_db(db.clone());
    for t in old::REQUIRED_METAMODEL_TYPES {
        kernel
            .ensure_type_definition(t.uid, t.category, t.memory_tier)
            .await
            .unwrap();
    }
    old_module(&kernel).await;
    old_transcript(&kernel).await;
}

async fn old_module(kernel: &old::Kernel) {
    let descriptor = old::KernelModuleDescriptor {
        name: MODULE.name,
        version: MODULE.version,
        kind: old::NodeKind::Adapter,
        depends_on: MODULE.depends_on,
        required_metamodel: &[],
    };
    let (kind, name) = (old::NodeKind::Adapter, MODULE.name);
    let module = kernel.register_module(&descriptor).await.unwrap();
    kernel.register_module(&descriptor).await.unwrap();
    kernel.mark_starting(kind, name).await.unwrap();
    kernel.mark_active(kind, name, 1_234).await.unwrap();
    kernel
        .mark_failed(kind, name, "it broke", "startup")
        .await
        .unwrap();
    kernel.mark_disabled(kind, name).await.unwrap();
    kernel
        .set_parameter(module, "attr_x_secs", Value::Number(5.into()))
        .await
        .unwrap();
}

async fn old_transcript(kernel: &old::Kernel) {
    let agent = old::capture::ensure_agent(kernel, &OldAdapter)
        .await
        .unwrap();
    let s1 = session_name("s1");
    let session = old::capture::ensure_session(kernel, &agent, AGENT.agent, &s1.key, &s1.locator)
        .await
        .unwrap();
    kernel
        .ensure_cursor_type(CURSOR.uid, "telemetry", CURSOR.description)
        .await
        .unwrap();
    let message = |raw, seq, emitted_at| old::NewMessage {
        session: session.clone(),
        agent: agent.clone(),
        role: "user".into(),
        content: "text".into(),
        raw,
        seq,
        emitted_at,
    };
    let whole = message(
        old::message::parsed_copy(&parsed(), 15),
        Some(1),
        Some(emitted_at()),
    );
    kernel
        .log_message_line(whole, Some(LINE.to_string()))
        .await
        .unwrap();
    kernel
        .log_message_line(message(None, None, None), None)
        .await
        .unwrap();
    let event = "transcript_event";
    kernel
        .log_telemetry_for_agent(
            event,
            line_object(),
            Some(session.clone()),
            Some(agent.clone()),
        )
        .await
        .unwrap();
    kernel
        .log_telemetry(event, line_object(), None)
        .await
        .unwrap();
    old_positions(kernel, session).await;
}

async fn old_positions(kernel: &old::Kernel, session: RecordId) {
    let metadata = object(&[("line", Value::Number(1.into()))]);
    let place = Some("77".into());
    kernel
        .write_cursor(session.clone(), CURSOR.uid, place, Some(metadata))
        .await
        .unwrap();
    kernel
        .write_cursor(session, CURSOR.uid, None, None)
        .await
        .unwrap();
}

async fn write_with_the_new(db: &Surreal<Any>) {
    let kernel = kernel_on(db, Limits::default()).await;
    let mut directory = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
    new_module(&kernel, &mut directory).await;
    new_transcript(&kernel, &mut directory).await;
}

async fn new_module(kernel: &Kernel, directory: &mut Directory) {
    let module = directory.register(kernel).await.unwrap();
    directory.register(kernel).await.unwrap();
    for state in [
        Lifecycle::Starting,
        Lifecycle::Active {
            startup: Duration::from_millis(1_234),
        },
        Lifecycle::Failed {
            error: "it broke".into(),
            failed_during: "startup".into(),
        },
        Lifecycle::Disabled,
    ] {
        kernel.mark(&module, MODULE.name, &state).await.unwrap();
    }
    kernel
        .set_value(&module, "attr_x_secs", Value::Number(5.into()))
        .await
        .unwrap();
}

async fn new_transcript(kernel: &Kernel, directory: &mut Directory) {
    let agent = directory.agent(kernel).await.unwrap();
    let session = directory
        .sessions(kernel, &[session_name("s1")])
        .await
        .unwrap()
        .remove(0);
    let cursor_type = kernel.cursor_type(&CURSOR).await.unwrap();
    let copy = superx_jeffe::parsed_copy(&parsed(), 15, LINE.len()).unwrap();
    let message = |raw, raw_text, seq, emitted_at| {
        Line::Message(superx_jeffe::NewMessage {
            session: session.clone(),
            agent: agent.clone(),
            role: "user".into(),
            content: "text".into(),
            raw,
            raw_text,
            seq,
            emitted_at,
        })
    };
    let event = |subject, agent| {
        Line::Event(NewEvent {
            event: "transcript_event".into(),
            payload: object(&[("line", Value::Object(copy.clone()))]),
            subject,
            agent,
        })
    };
    let mut batch = kernel.batch(&session, &cursor_type, Reached::default());
    batch.push(message(
        Some(copy.clone()),
        Some(LINE.to_string()),
        Some(1),
        Some(emitted_at()),
    ));
    batch.push(message(None, None, None, None));
    batch.push(event(Some(session.clone()), Some(agent.clone())));
    batch.push(event(None, None));
    let metadata = object(&[("line", Value::Number(1.into()))]);
    batch.reached(Reached {
        last_processed: Some("77".into()),
        metadata: Some(metadata),
    });
    kernel.write(&batch).await.unwrap();
    kernel
        .write(&kernel.batch(&session, &cursor_type, Reached::default()))
        .await
        .unwrap();
}

/// Each row's name in place of its id: a type's own name, an entity's type.
async fn names_of_ids(db: &Surreal<Any>) -> HashMap<String, String> {
    let mut names = HashMap::new();
    let id = |row: &Object, name: &str| row.get(name).unwrap().to_sql();
    for table in ["type_definition", "cursor_type"] {
        for row in rows(db, table).await {
            names.insert(id(&row, "id"), row.get("uid").unwrap().to_sql());
        }
    }
    for row in rows(db, "entity").await {
        let of_type = names[&id(&row, "type")].clone();
        names.insert(id(&row, "id"), format!("the {of_type}"));
    }
    names
}

fn with_names(value: Value, names: &HashMap<String, String>) -> Value {
    match value {
        Value::RecordId(id) => text(&names[&id.to_sql()]),
        Value::Object(object) => {
            let mut named = Object::new();
            for (key, value) in object.into_inner() {
                named.insert(key, with_names(value, names));
            }
            Value::Object(named)
        }
        Value::Array(items) => Value::Array(Array::from(
            items
                .into_iter()
                .map(|item| with_names(item, names))
                .collect::<Vec<_>>(),
        )),
        other @ (Value::None
        | Value::Null
        | Value::Bool(_)
        | Value::Number(_)
        | Value::String(_)
        | Value::Bytes(_)
        | Value::Duration(_)
        | Value::Datetime(_)
        | Value::Uuid(_)
        | Value::Geometry(_)
        | Value::Table(_)
        | Value::File(_)
        | Value::Range(_)
        | Value::Regex(_)
        | Value::Set(_)) => other,
    }
}

/// The rows of a table without their ids and times, as text, sorted.
async fn written(db: &Surreal<Any>, table: &str) -> Vec<String> {
    let names = names_of_ids(db).await;
    let mut written = Vec::new();
    for row in rows(db, table).await {
        let mut fields = row.into_inner();
        assert!(fields.remove("id").is_some());
        assert!(matches!(
            fields.remove("valid_from"),
            Some(Value::Datetime(_))
        ));
        let row: Vec<String> = fields
            .into_iter()
            .map(|(name, value)| format!("{name}: {}", with_names(value, &names).to_sql()))
            .collect();
        written.push(row.join(", "));
    }
    written.sort();
    written
}

#[tokio::test]
async fn each_kind_of_row_is_the_same_from_both_kernels() {
    let (before, after) = (database().await, database().await);
    write_with_the_old(&before).await;
    write_with_the_new(&after).await;
    for table in TABLES {
        let old = written(&before, table).await;
        assert!(!old.is_empty(), "{table} is compared on nothing");
        assert_eq!(old, written(&after, table).await, "{table}");
    }
    assert_eq!(written(&before, "state_ledger").await.len(), 11);
    assert_eq!(written(&before, "telemetry_stream").await.len(), 8);
}
