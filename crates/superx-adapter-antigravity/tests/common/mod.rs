//! What the tests of a pass share: a kernel on the in-memory engine with the
//! kernel's schema applied, made as superx-mod-recon's tests make theirs
//! (written again here, not imported), and fixture transcripts of made-up
//! content in a scratch folder the test names as the Antigravity root.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use superx_adapter_antigravity::capture::{position, Capture, Report, Writes};
use superx_adapter_antigravity::params::ROOT_PARAM;
use superx_adapter_antigravity::{registry, AGENT_NAME, CURSOR_TYPE};
use superx_kernel::types::{Number, Object, RecordId, Value};
use superx_kernel::{Kernel, KernelError, NewMessage, REQUIRED_METAMODEL_TYPES};
use tokio::sync::watch;

pub const KERNEL_PASSWORD: &str = "adapter-antigravity-test-password";

pub async fn kernel() -> Kernel {
    let db = surrealdb::engine::any::connect("mem://").await.expect("mem");
    db.use_ns("superx").use_db("kernel").await.expect("nsdb");
    let ddl = superx_kernel::SCHEMA_DDL.replace("$SUPERX_KERNEL_PASSWORD", KERNEL_PASSWORD);
    db.query(ddl).await.expect("ddl").check().expect("ddl ok");
    db.signin(surrealdb::opt::auth::Database {
        namespace: "superx".to_string(),
        database: "kernel".to_string(),
        username: "superx_kernel".to_string(),
        password: KERNEL_PASSWORD.to_string(),
    })
    .await
    .expect("service sign-in");
    let kernel = Kernel::from_db(db);
    for t in REQUIRED_METAMODEL_TYPES {
        kernel.ensure_type_definition(t.uid, t.category, t.memory_tier).await.expect("metamodel");
    }
    kernel
}

/// A scratch Antigravity root under the system's temporary folder, removed
/// when dropped. Never a real root.
pub struct Root(pub PathBuf);

impl Root {
    pub fn new() -> Self {
        let root = std::env::temp_dir().join(format!("superx-adapter-antigravity-test-{}", superx_kernel::types::Uuid::new_v7()));
        std::fs::create_dir_all(&root).expect("scratch root");
        Self(root)
    }

    /// Where the fallback pattern puts `conversation`'s transcript.
    pub fn transcript(&self, conversation: &str) -> PathBuf {
        self.0.join("brain").join(conversation).join(".system_generated/logs/transcript_full.jsonl")
    }

    /// Write `conversation`'s transcript whole.
    pub fn write(&self, conversation: &str, bytes: &[u8]) -> PathBuf {
        let path = self.transcript(conversation);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
        std::fs::write(&path, bytes).expect("write");
        path
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// Append `bytes` to the file at `path`.
pub fn append(path: &Path, bytes: &[u8]) {
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new().append(true).open(path).expect("open for append");
    f.write_all(bytes).expect("append");
}

/// One made-up step line, with its newline.
pub fn step(index: i64, ty: &str, content: &str) -> String {
    format!("{}\n", serde_json::json!({ "step_index": index, "type": ty, "status": "DONE", "created_at": "2026-12-21T10:00:00Z", "content": content }))
}

/// The adapter registered, with `root` as its Antigravity root.
pub async fn adapter(kernel: &Kernel, root: &Root) -> RecordId {
    let entity = registry::starting(kernel).await.expect("registered");
    kernel.set_parameter(entity.clone(), ROOT_PARAM, Value::String(root.0.to_string_lossy().into_owned())).await.expect("root set");
    entity
}

pub fn int(i: i64) -> Value {
    Value::Number(Number::Int(i))
}

/// One pass, never asked to stop.
pub async fn pass(kernel: &Kernel, capture: &mut Capture) -> Report {
    pass_through(kernel, kernel, capture).await
}

/// One pass whose writes go through `writes`.
pub async fn pass_through(kernel: &Kernel, writes: &dyn Writes, capture: &mut Capture) -> Report {
    let (_never, stop) = watch::channel(false);
    capture.pass(kernel, writes, &stop).await.expect("the pass")
}

pub async fn session(kernel: &Kernel, conversation: &str) -> RecordId {
    kernel
        .find_entity_by_name("node_session", "attr_session_descriptor", &format!("{AGENT_NAME}/{conversation}"))
        .await
        .expect("lookup")
        .expect("the session exists")
}

/// The raw_text of a session's messages, in the order they were written.
pub async fn texts(kernel: &Kernel, session: &RecordId) -> Vec<String> {
    kernel
        .db()
        .query("SELECT VALUE raw_text FROM message WHERE session = $s ORDER BY id")
        .bind(("s", session.clone()))
        .await
        .expect("query")
        .take(0)
        .expect("texts")
}

/// The roles of a session's messages, in the order they were written.
pub async fn roles(kernel: &Kernel, session: &RecordId) -> Vec<String> {
    kernel
        .db()
        .query("SELECT VALUE role FROM message WHERE session = $s ORDER BY id")
        .bind(("s", session.clone()))
        .await
        .expect("query")
        .take(0)
        .expect("roles")
}

/// The payloads of the telemetry events named `event`, oldest first.
pub async fn events(kernel: &Kernel, event: &str) -> Vec<Object> {
    let mut rows = kernel.recent_telemetry(10_000).await.expect("telemetry");
    rows.reverse();
    rows.into_iter()
        .filter(|r| r.lifecycle_event == event)
        .filter_map(|r| match r.payload {
            Value::Object(o) => Some(o),
            _ => None,
        })
        .collect()
}

pub fn text_of(o: &Object, key: &str) -> Option<String> {
    match o.get(key) {
        Some(Value::String(s)) => Some(s.clone()),
        _ => None,
    }
}

/// The offset and lines a session's newest cursor says.
pub async fn cursor(kernel: &Kernel, session: &RecordId) -> (u64, u64) {
    let c = kernel.latest_cursor(session.clone(), CURSOR_TYPE).await.expect("cursor read").expect("a cursor");
    position(&c).expect("a cursor the adapter wrote")
}

/// Rows in `table`.
pub async fn count(kernel: &Kernel, table: &str) -> i64 {
    let n: Option<i64> = kernel
        .db()
        .query(format!("RETURN (SELECT count() AS n FROM {table} GROUP ALL)[0].n"))
        .await
        .expect("count")
        .take(0)
        .expect("n");
    n.unwrap_or(0)
}

/// Rows in every table a pass or status could write.
pub async fn counts(kernel: &Kernel) -> Vec<i64> {
    let mut out = Vec::new();
    for table in ["message", "telemetry_stream", "cursor", "cursor_type", "entity", "state_ledger"] {
        out.push(count(kernel, table).await);
    }
    out
}

/// Writes through the kernel, counting each, and failing the `fail_at`-th
/// message (from 1) once.
pub struct Seam<'a> {
    pub kernel: &'a Kernel,
    pub fail_at: u64,
    pub messages: AtomicU64,
    pub events: AtomicU64,
    pub cursors: AtomicU64,
}

impl<'a> Seam<'a> {
    pub fn new(kernel: &'a Kernel, fail_at: u64) -> Self {
        Self { kernel, fail_at, messages: AtomicU64::new(0), events: AtomicU64::new(0), cursors: AtomicU64::new(0) }
    }

    pub fn calls(&self) -> u64 {
        self.messages.load(Ordering::SeqCst) + self.events.load(Ordering::SeqCst) + self.cursors.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Writes for Seam<'_> {
    async fn message(&self, message: NewMessage, raw_text: String) -> superx_kernel::Result<()> {
        let n = self.messages.fetch_add(1, Ordering::SeqCst) + 1;
        if n == self.fail_at {
            return Err(KernelError::Module("a write failed on purpose".to_string()));
        }
        Writes::message(self.kernel, message, raw_text).await
    }

    async fn event(&self, event: &str, payload: Object, subject: RecordId, agent: RecordId) -> superx_kernel::Result<()> {
        self.events.fetch_add(1, Ordering::SeqCst);
        Writes::event(self.kernel, event, payload, subject, agent).await
    }

    async fn cursor(&self, session: RecordId, last_processed: String, metadata: Object) -> superx_kernel::Result<()> {
        self.cursors.fetch_add(1, Ordering::SeqCst);
        Writes::cursor(self.kernel, session, last_processed, metadata).await
    }
}
