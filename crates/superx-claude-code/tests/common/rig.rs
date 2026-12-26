//! The adapter on a database, as a test drives it: begun as `run` begins it,
//! its passes at times the test gives, its parameters set as the operator sets
//! them, and what is in the database read back row by row.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use superx_claude_code::capture::Capture;
use superx_claude_code::disk::Version;
use superx_claude_code::names::{owner_name, Names, OFFSET_TYPE, VERSION_TYPE};
use superx_claude_code::params::ROOT_PARAM;
use superx_claude_code::report::Report;
use superx_claude_code::rows::{
    reaches_of, versions_of, Reach, Reaches, Versions, SIDE_FILE, TRANSCRIPT_EVENT,
};
use superx_claude_code::tree::Owner;
use superx_jeffe::value::{Object, RecordId, SurrealValue, Value};
use superx_jeffe::{
    CursorTypeSpec, Database, Kernel, Limits, MachineClock, Position, Reached, Substrate, Table,
};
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
    /// new process has one, with this rig's root as the one it looks under.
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

    /// The entity of `owner`: there is one.
    pub async fn entity(&self, owner: &Owner) -> RecordId {
        let name = owner_name(owner);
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
            panic!("one entity of {name}: {found:?}");
        };
        one.clone()
    }

    /// The entity of `session`.
    pub async fn session(&self, session: &str) -> RecordId {
        self.entity(&of(session)).await
    }

    /// The messages of `session`, in the order written.
    pub async fn messages(&self, session: &str) -> Vec<Object> {
        let entity = self.session(session).await;
        let mut rows = self.rows(Table::Message).await;
        rows.retain(|row| id_of(row, "session") == entity);
        rows
    }

    /// The text of each of `session`'s messages, in the order written.
    pub async fn texts(&self, session: &str) -> Vec<String> {
        let messages = self.messages(session).await;
        messages
            .iter()
            .filter_map(|m| text_of(m, "raw_text"))
            .collect()
    }

    /// What was captured of each side file, in the order written: whose it is,
    /// its path from its project and its text.
    pub async fn side_files(&self) -> Vec<(Option<String>, String, Option<String>)> {
        let mut events = self.events(TRANSCRIPT_EVENT).await;
        events.retain(|e| text_of(e, "kind").as_deref() == Some(SIDE_FILE));
        let of_it = |event: &Object| {
            let Some(Value::Object(line)) = event.get("line") else {
                panic!("a side file: {event:?}");
            };
            let path = text_of(line, "path").expect("its path");
            (text_of(event, "session"), path, text_of(line, "content"))
        };
        events.iter().map(of_it).collect()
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

    /// The positions of `owner` of the type `spec`, in the order written.
    pub async fn positions(&self, owner: &Owner, spec: &CursorTypeSpec) -> Vec<Position> {
        let entity = self.entity(owner).await;
        let types = self.rows(Table::CursorType).await;
        let is_it = |row: &&Object| text_of(row, "uid").as_deref() == Some(spec.uid);
        let Some(cursor_type) = types.iter().find(is_it).map(|row| id_of(row, "id")) else {
            return Vec::new();
        };
        let mut rows = self.rows(Table::Cursor).await;
        rows.retain(|row| {
            id_of(row, "subject") == entity && id_of(row, "cursor_type") == cursor_type
        });
        rows.into_iter()
            .map(|row| Position::from_value(Value::Object(row)).expect("a position"))
            .collect()
    }

    /// A position of the type `spec` another program wrote for `owner`.
    pub async fn set_position(&self, owner: &Owner, spec: &CursorTypeSpec, reached: Reached) {
        let entity = self.entity(owner).await;
        let cursor_type = self.operator.cursor_type(spec).await;
        let cursor_type = cursor_type.expect("the cursor type");
        let batch = self.operator.batch(&entity, &cursor_type, reached);
        self.operator.write(&batch).await.expect("a position");
    }

    /// How far each transcript of `session` is, by its newest position.
    pub async fn position(&self, session: &str) -> Reaches {
        let positions = self.positions(&of(session), &OFFSET_TYPE).await;
        let newest = positions.iter().max_by_key(|p| p.valid_from);
        reaches_of(newest).expect("one the adapter wrote")
    }

    /// How far `session`'s own transcript is.
    pub async fn reach(&self, session: &str) -> Reach {
        let key = self.root.transcript(session).to_string_lossy().into_owned();
        self.position(session).await[&key]
    }

    /// Which version of each side file of `owner` is captured, by its newest
    /// position.
    pub async fn versions(&self, owner: &Owner) -> Versions {
        let positions = self.positions(owner, &VERSION_TYPE).await;
        let newest = positions.iter().max_by_key(|p| p.valid_from);
        versions_of(newest).expect("one the adapter wrote")
    }
}

/// The session `id`, as an owner of files.
pub fn of(id: &str) -> Owner {
    Owner::Session(id.to_string())
}

/// The one transcript at `path` captured to `offset`, which gave `lines` rows.
pub fn saved_at(path: &Path, offset: u64, lines: u64) -> Reaches {
    let key = path.to_string_lossy().into_owned();
    Reaches::from([(key, Reach { offset, lines })])
}

/// The version of the file at `path` now.
pub fn version_of(path: &Path) -> Version {
    let version = superx_claude_code::disk::Files::look(&superx_claude_code::disk::Disk, path);
    version.expect("looked at").expect("there")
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
