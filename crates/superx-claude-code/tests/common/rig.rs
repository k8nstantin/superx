//! The adapter on a database, as a test drives it: begun as `run` begins it,
//! its passes at times the test gives, its parameters set as the operator sets
//! them, and what is in the database read back row by row.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use superx_claude_code::capture::Capture;
use superx_claude_code::names::{session_name, Names, CURSOR_TYPE};
use superx_claude_code::params::ROOT_PARAM;
use superx_claude_code::report::Report;
use superx_claude_code::rows::{Reach, Saved};
use superx_jeffe::value::{Object, RecordId, SurrealValue, Value};
use superx_jeffe::{Database, Kernel, Limits, MachineClock, Position, Reached, Substrate, Table};
use surrealdb::engine::any::Any;
use surrealdb::Surreal;
use tokio::sync::watch;

use super::gate::Gate;
use super::mem::Mem;
use super::{string, text_of, Root};

/// The database's own schema, as the operator applies it.
const SCHEMA: &str = include_str!("../../../../schema/kernel.surql");
pub const PASSWORD: &str = "a-password-no-log-may-hold";

/// What is under the gate.
enum Under {
    Engine(Surreal<Any>),
    Mem(Mem),
}

pub struct Rig {
    pub root: Root,
    pub gate: Gate,
    /// Another, for what the operator does.
    pub operator: Kernel,
    under: Under,
}

/// A database in the engine's memory, its schema applied, signed in to as the
/// kernel's account.
async fn engine() -> Surreal<Any> {
    let db = surrealdb::engine::any::connect("mem://")
        .await
        .expect("mem");
    db.use_ns("superx").use_db("kernel").await.expect("nsdb");
    let schema = SCHEMA.replace("$SUPERX_KERNEL_PASSWORD", PASSWORD);
    let applied = db.query(schema).await.expect("schema");
    applied.check().expect("schema applied");
    db.signin(surrealdb::opt::auth::Database {
        namespace: "superx".to_string(),
        database: "kernel".to_string(),
        username: "superx_kernel".to_string(),
        password: PASSWORD.to_string(),
    })
    .await
    .expect("signed in");
    db
}

async fn over(substrate: Arc<dyn Substrate>) -> Kernel {
    Kernel::over(substrate, Limits::default(), Box::new(MachineClock))
        .await
        .expect("a kernel")
}

impl Rig {
    /// On the engine the live instance runs, in memory.
    pub async fn on_the_engine() -> Self {
        let db = engine().await;
        let real = Arc::new(Database::from_db(db.clone()));
        Self::on(real, Under::Engine(db)).await
    }

    /// On the tests' own database, which time may pass over.
    pub async fn in_memory() -> Self {
        let mem = Mem::default();
        Self::on(Arc::new(mem.clone()), Under::Mem(mem)).await
    }

    async fn on(real: Arc<dyn Substrate>, under: Under) -> Self {
        let gate = Gate::before(Arc::clone(&real));
        Self {
            root: Root::new(),
            operator: over(real).await,
            gate,
            under,
        }
    }

    /// The adapter begun as `run` begins it, on a connection of its own as a
    /// new process has one, with this rig's root as its Antigravity root.
    pub async fn begin(&self) -> Capture {
        let capture = self.begin_as_it_is().await;
        let root = string(&self.root.0.to_string_lossy());
        self.set(&capture, ROOT_PARAM, root).await;
        self.gate.made();
        capture
    }

    /// The same, its parameters as they are in the database.
    pub async fn begin_as_it_is(&self) -> Capture {
        let kernel = self.connected().await;
        let names = Names::begin(&kernel, &mut None).await.expect("begun");
        Capture::new(kernel, names)
    }

    /// A connection of its own, through the gate.
    pub async fn connected(&self) -> Kernel {
        over(Arc::new(self.gate.clone())).await
    }

    /// A parameter set on the adapter's entity, as the operator sets one.
    pub async fn set(&self, capture: &Capture, name: &str, value: Value) {
        let set = self.operator.set_value(capture.entity(), name, value).await;
        set.expect("set");
    }

    /// Every row of `table`, in the order of their ids, which is the order
    /// they were written in.
    pub async fn rows(&self, table: Table) -> Vec<Object> {
        let db = match &self.under {
            Under::Engine(db) => db,
            Under::Mem(mem) => return mem.rows(table),
        };
        let mut answer = db
            // bounded-by: the rows of one test's own fixture.
            .query("SELECT * FROM type::table($table) ORDER BY id")
            .bind(("table", table.name()))
            .await
            .expect("read");
        let rows: Vec<Value> = answer.take(0).expect("rows");
        rows.into_iter().map(object_of).collect()
    }

    /// The engine under it, for a test's own rows.
    pub fn db(&self) -> &Surreal<Any> {
        match &self.under {
            Under::Engine(db) => db,
            Under::Mem(_) => panic!("this rig has no engine"),
        }
    }

    /// How many rows each table has that a pass could write.
    pub async fn counts(&self) -> Vec<usize> {
        let mut counts = Vec::new();
        for table in [
            Table::Message,
            Table::TelemetryStream,
            Table::Cursor,
            Table::Entity,
            Table::StateLedger,
        ] {
            counts.push(self.rows(table).await.len());
        }
        counts
    }

    /// The entity of `conversation`'s session: there is one.
    pub async fn session(&self, conversation: &str) -> RecordId {
        let name = session_name(conversation);
        let of_it = |row: &Object| {
            let Some(Value::Object(payload)) = row.get("payload") else {
                return None;
            };
            let is_it = text_of(payload, "name").as_ref() == Some(&name);
            is_it.then(|| id_of(row, "target"))
        };
        let ledger = self.rows(Table::StateLedger).await;
        let found: Vec<RecordId> = ledger.iter().filter_map(of_it).collect();
        let [one] = &found[..] else {
            panic!("one session of {conversation}: {found:?}");
        };
        one.clone()
    }

    /// The messages of `conversation`, in the order written.
    pub async fn messages(&self, conversation: &str) -> Vec<Object> {
        let session = self.session(conversation).await;
        let mut rows = self.rows(Table::Message).await;
        rows.retain(|row| id_of(row, "session") == session);
        rows
    }

    /// The text of each of `conversation`'s messages, in the order written.
    pub async fn texts(&self, conversation: &str) -> Vec<String> {
        let messages = self.messages(conversation).await;
        messages
            .iter()
            .filter_map(|m| text_of(m, "raw_text"))
            .collect()
    }

    /// The payloads of the events named `event`, in the order written.
    pub async fn events(&self, event: &str) -> Vec<Object> {
        let mut rows = self.rows(Table::TelemetryStream).await;
        rows.retain(|row| text_of(row, "lifecycle_event").as_deref() == Some(event));
        let payload = |mut row: Object| row.remove("payload").map(object_of);
        rows.into_iter().filter_map(payload).collect()
    }

    /// The tags of the adapter's lifecycle, in the order written.
    pub async fn states(&self) -> Vec<String> {
        let of_it = |uid: &str| uid == "attr_lifecycle_state";
        let types = self.rows(Table::TypeDefinition).await;
        let is_it = |t: &&Object| text_of(t, "uid").is_some_and(|uid| of_it(&uid));
        let lifecycle = types.iter().find(is_it).map(|t| id_of(t, "id"));
        let mut ledger = self.rows(Table::StateLedger).await;
        ledger.retain(|row| Some(id_of(row, "type")) == lifecycle);
        let tag = |row: &Object| match row.get("payload") {
            Some(Value::Object(payload)) => text_of(payload, "tag"),
            other => panic!("a payload: {other:?}"),
        };
        ledger.iter().filter_map(tag).collect()
    }

    /// The positions of `conversation`, in the order written.
    pub async fn positions(&self, conversation: &str) -> Vec<Position> {
        let session = self.session(conversation).await;
        let rows = self.rows(Table::Cursor).await;
        let of_it = rows
            .into_iter()
            .filter(|row| id_of(row, "subject") == session);
        of_it
            .map(|row| Position::from_value(Value::Object(row)).expect("a position"))
            .collect()
    }

    /// A position another program wrote for `conversation`.
    pub async fn set_position(&self, conversation: &str, reached: Reached) {
        let session = self.session(conversation).await;
        let cursor_type = self.operator.cursor_type(&CURSOR_TYPE).await;
        let cursor_type = cursor_type.expect("the cursor type");
        let batch = self.operator.batch(&session, &cursor_type, reached);
        self.operator.write(&batch).await.expect("a position");
    }

    /// What `conversation`'s newest position says.
    pub async fn position(&self, conversation: &str) -> Saved {
        let positions = self.positions(conversation).await;
        let newest = positions.iter().max_by_key(|p| p.valid_from);
        Saved::of(newest.expect("a position")).expect("one the adapter wrote")
    }
}

/// The transcript at `path` captured to `offset`, which gave `lines` rows.
pub fn saved_at(path: &Path, offset: u64, lines: u64) -> Saved {
    Saved::at(path, Reach { offset, lines })
}

fn object_of(value: Value) -> Object {
    let Value::Object(object) = value else {
        panic!("an object: {value:?}");
    };
    object
}

pub fn id_of(row: &Object, field: &str) -> RecordId {
    let Some(Value::RecordId(id)) = row.get(field) else {
        panic!("an id in {field}: {row:?}");
    };
    id.clone()
}

/// One pass at `secs` seconds, never asked to stop.
pub async fn pass_at(capture: &mut Capture, secs: u64) -> Report {
    try_pass_at(capture, secs).await.expect("the pass")
}

/// The same, for a pass that may fail whole.
pub async fn try_pass_at(capture: &mut Capture, secs: u64) -> superx_claude_code::Result<Report> {
    let (_never, stop) = watch::channel(false);
    capture.pass(Duration::from_secs(secs), &stop).await
}
