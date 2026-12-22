//! What the tests of a pass and of the loop share (spec step 14): a kernel
//! on the in-memory engine with the kernel's schema applied, made as
//! superx-mod-recon's tests make theirs (written again here, not imported);
//! fixture transcripts of made-up content in a scratch folder the test names
//! as the Antigravity root; [`mem::Mem`], a store of the tests' own in memory; and
//! [`Seam`], any store wrapped to count every call and to fail, hold or stop
//! at the call a test names.
#![cfg(test)]

pub mod mem;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use superx_adapter_antigravity::capture::Capture;
use superx_adapter_antigravity::follow::{saved, Saved};
use superx_adapter_antigravity::params::ROOT_PARAM;
use superx_adapter_antigravity::report::Report;
use superx_adapter_antigravity::store::Store;
use superx_adapter_antigravity::{session_name, CURSOR_TYPE};
use superx_kernel::types::{Number, Object, RecordId, Value};
use superx_kernel::{Cursor, Kernel, KernelError, NewMessage, REQUIRED_METAMODEL_TYPES};
use tokio::sync::watch;

pub const KERNEL_PASSWORD: &str = "adapter-antigravity-test-password";

pub async fn kernel() -> Kernel {
    let db = surrealdb::engine::any::connect("mem://")
        .await
        .expect("mem");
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
        kernel
            .ensure_type_definition(t.uid, t.category, t.memory_tier)
            .await
            .expect("metamodel");
    }
    kernel
}

/// A scratch folder under the system's temporary folder, removed when
/// dropped, a failed test included. Never a real root.
pub struct Root(pub PathBuf);

impl Root {
    pub fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "superx-adapter-antigravity-test-{}",
            superx_kernel::types::Uuid::new_v7()
        ));
        std::fs::create_dir_all(&root).expect("scratch root");
        Self(root)
    }

    /// Where the fallback pattern puts `conversation`'s transcript.
    pub fn transcript(&self, conversation: &str) -> PathBuf {
        self.0
            .join("brain")
            .join(conversation)
            .join(".system_generated/logs/transcript_full.jsonl")
    }

    /// Write `conversation`'s transcript whole.
    pub fn write(&self, conversation: &str, bytes: &[u8]) -> PathBuf {
        let path = self.transcript(conversation);
        put(&path, bytes);
        path
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let removed = std::fs::remove_dir_all(&self.0);
        assert!(
            removed.is_ok() || std::thread::panicking(),
            "scratch root {} not removed: {removed:?}",
            self.0.display()
        );
    }
}

/// A file or folder whose permissions a test changed, given back its own
/// when dropped.
pub struct Mode {
    path: PathBuf,
    was: u32,
}

impl Mode {
    pub fn set(path: &Path, mode: u32) -> Self {
        let was = std::fs::metadata(path)
            .expect("its mode")
            .permissions()
            .mode();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("mode set");
        Self {
            path: path.to_path_buf(),
            was,
        }
    }
}

impl Drop for Mode {
    fn drop(&mut self) {
        let given = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(self.was));
        assert!(
            given.is_ok() || std::thread::panicking(),
            "{} not given its mode back: {given:?}",
            self.path.display()
        );
    }
}

/// Write the file at `path` whole, its folders made.
pub fn put(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    std::fs::write(path, bytes).expect("write");
}

/// Append `bytes` to the file at `path`.
pub fn append(path: &Path, bytes: &[u8]) {
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("open for append");
    f.write_all(bytes).expect("append");
}

/// One made-up step line, with its newline.
pub fn step(index: i64, ty: &str, content: &str) -> String {
    format!(
        "{}\n",
        serde_json::json!({ "step_index": index, "type": ty, "status": "DONE", "created_at": "2026-12-21T10:00:00Z", "content": content })
    )
}

/// `n` made-up GENERIC steps from `first`, joined.
pub fn steps(first: i64, n: i64) -> String {
    (first..first + n)
        .map(|i| step(i, "GENERIC", &format!("made-up step {i}")))
        .collect()
}

/// The text of each line of `s`, as captured.
pub fn lines_of(s: &str) -> Vec<String> {
    s.lines().map(str::to_string).collect()
}

/// A line's text as captured: without its newline.
pub fn bare(line: &str) -> String {
    line.trim_end_matches('\n').to_string()
}

pub fn int(i: i64) -> Value {
    Value::Number(Number::Int(i))
}

pub fn string(s: &str) -> Value {
    Value::String(s.to_string())
}

/// The adapter begun as `run` begins it, through `store`, with `root` as
/// its Antigravity root.
pub async fn adapter(store: &dyn Store, kernel: &Kernel, root: &Root) -> Capture {
    let capture = Capture::begin(store).await.expect("begun");
    set(
        kernel,
        capture.entity(),
        ROOT_PARAM,
        string(&root.0.to_string_lossy()),
    )
    .await;
    capture
}

/// A parameter set on the adapter's entity, as the operator sets one.
pub async fn set(kernel: &Kernel, entity: &RecordId, name: &str, value: Value) {
    kernel
        .set_parameter(entity.clone(), name, value)
        .await
        .expect("parameter set");
}

/// One pass at `secs` seconds, never asked to stop.
pub async fn pass_at(store: &dyn Store, capture: &mut Capture, secs: u64) -> Report {
    let (_never, stop) = watch::channel(false);
    capture
        .pass(store, Duration::from_secs(secs), &stop)
        .await
        .expect("the pass")
}

pub async fn session(kernel: &Kernel, conversation: &str) -> RecordId {
    kernel
        // once: a test's own look at what was written.
        .find_entity_by_name(
            "node_session",
            "attr_session_descriptor",
            &session_name(conversation),
        )
        .await
        .expect("lookup")
        .expect("the session exists")
}

/// The raw_text of a session's messages, in the order they were written.
pub async fn texts(kernel: &Kernel, session: &RecordId) -> Vec<String> {
    column(
        kernel,
        // bounded-by: the rows of one test's own fixture.
        "SELECT VALUE raw_text FROM message WHERE session = $s ORDER BY id",
        session,
    )
    .await
}

/// The roles of a session's messages, in the order they were written.
pub async fn roles(kernel: &Kernel, session: &RecordId) -> Vec<String> {
    column(
        kernel,
        // bounded-by: the rows of one test's own fixture.
        "SELECT VALUE role FROM message WHERE session = $s ORDER BY id",
        session,
    )
    .await
}

/// Whether each of a session's messages has its parsed copy.
pub async fn has_raw(kernel: &Kernel, session: &RecordId) -> Vec<bool> {
    let raws: Vec<Option<Object>> = kernel
        .db()
        // bounded-by: the rows of one test's own fixture.
        .query("SELECT VALUE raw FROM message WHERE session = $s ORDER BY id")
        .bind(("s", session.clone()))
        .await
        .expect("query")
        .take(0)
        .expect("raws");
    raws.iter().map(Option::is_some).collect()
}

/// One column of a session's messages, by a fixed query that binds the
/// session.
async fn column(kernel: &Kernel, query: &'static str, session: &RecordId) -> Vec<String> {
    kernel
        .db()
        .query(query)
        .bind(("s", session.clone()))
        .await
        .expect("query")
        .take(0)
        .expect("column")
}

/// The payloads of the telemetry events named `event`, in the order they
/// were written (by id, which is a UUIDv7).
pub async fn events(kernel: &Kernel, event: &str) -> Vec<Object> {
    let payloads: Vec<Value> = kernel
        .db()
        // bounded-by: the rows of one test's own fixture.
        .query("SELECT VALUE payload FROM telemetry_stream WHERE lifecycle_event = $e ORDER BY id")
        .bind(("e", event.to_string()))
        .await
        .expect("query")
        .take(0)
        .expect("payloads");
    payloads
        .into_iter()
        .filter_map(|p| {
            if let Value::Object(o) = p {
                Some(o)
            } else {
                None
            }
        })
        .collect()
}

pub fn text_of(o: &Object, key: &str) -> Option<String> {
    o.get(key).and_then(|v| {
        if let Value::String(s) = v {
            Some(s.clone())
        } else {
            None
        }
    })
}

pub fn count_of(o: &Object, key: &str) -> Option<i64> {
    o.get(key).and_then(|v| {
        if let Value::Number(n) = v {
            n.to_int()
        } else {
            None
        }
    })
}

/// What a session's newest cursor says.
pub async fn cursor(kernel: &Kernel, session: &RecordId) -> Saved {
    let c = kernel
        .latest_cursor(session.clone(), CURSOR_TYPE)
        .await
        .expect("cursor read")
        .expect("a cursor");
    saved(&c).expect("a cursor the adapter wrote")
}

/// Rows in every table a pass or status could write, by one fixed query.
// bounded-by: the rows of one test's own fixture.
const COUNTS: &str = "RETURN count(SELECT VALUE id FROM message); \
    RETURN count(SELECT VALUE id FROM telemetry_stream); \
    RETURN count(SELECT VALUE id FROM cursor); \
    RETURN count(SELECT VALUE id FROM cursor_type); \
    RETURN count(SELECT VALUE id FROM entity); \
    RETURN count(SELECT VALUE id FROM state_ledger);";

/// Rows in every table a pass or status could write.
pub async fn counts(kernel: &Kernel) -> Vec<i64> {
    let mut answer = kernel.db().query(COUNTS).await.expect("counts");
    let mut out = Vec::new();
    for i in 0..6 {
        let n: Option<i64> = answer.take(i).expect("a count");
        out.push(n.expect("a count of rows"));
    }
    out
}

/// What [`Seam`] does at the call a test names.
#[derive(Clone)]
pub enum Act {
    /// The call fails.
    Fail,
    /// The call never answers.
    Hold,
    /// The stop is sent, then the call is made.
    Stop(Arc<watch::Sender<bool>>),
    /// The stop is sent, then the call never answers.
    StopAndHold(Arc<watch::Sender<bool>>),
    /// The stop is sent, then neither this call nor any after it answers.
    StopAndHoldAll(Arc<watch::Sender<bool>>),
}

/// One call, or a run of calls, a test names: the `from`-th to the
/// `to`-th call of that name, counted from 1.
struct Fault {
    call: &'static str,
    from: u64,
    to: u64,
    act: Act,
}

/// A store, the kernel or the tests' own, counting every call by name in the order
/// made, and acting at the calls a test names.
pub struct Seam<'a> {
    store: &'a dyn Store,
    made: Mutex<Vec<&'static str>>,
    faults: Mutex<Vec<Fault>>,
    held: AtomicBool,
}

impl<'a> Seam<'a> {
    pub fn new(store: &'a dyn Store) -> Self {
        Self {
            store,
            made: Mutex::new(Vec::new()),
            faults: Mutex::new(Vec::new()),
            held: AtomicBool::new(false),
        }
    }

    /// `act` at the `nth` call named `call`.
    pub fn at(&self, call: &'static str, nth: u64, act: Act) {
        self.during(call, nth, nth, act);
    }

    /// `act` at each of the `from`-th to the `to`-th calls named `call`.
    pub fn during(&self, call: &'static str, from: u64, to: u64, act: Act) {
        self.faults.lock().expect("faults").push(Fault {
            call,
            from,
            to,
            act,
        });
    }

    /// Every call made, by name, in order.
    pub fn made(&self) -> Vec<&'static str> {
        self.made.lock().expect("made").clone()
    }

    /// How many calls named `call` were made.
    pub fn count(&self, call: &str) -> usize {
        self.made().iter().filter(|c| **c == call).count()
    }

    /// The calls made after the first `mark`.
    pub fn since(&self, mark: usize) -> Vec<&'static str> {
        self.made().split_off(mark)
    }

    /// Counts the call, then does what a test named for it. The locks are
    /// never held across an await.
    async fn gate(&self, call: &'static str) -> superx_kernel::Result<()> {
        let nth = {
            let mut made = self.made.lock().expect("made");
            made.push(call);
            u64::try_from(made.iter().filter(|c| **c == call).count()).expect("a count")
        };
        let act = self
            .faults
            .lock()
            .expect("faults")
            .iter()
            .find(|f| f.call == call && (f.from..=f.to).contains(&nth))
            .map(|f| f.act.clone());
        if self.held.load(Ordering::SeqCst) {
            return std::future::pending().await;
        }
        match act {
            None => Ok(()),
            Some(Act::Fail) => Err(KernelError::Module(format!("{call} failed on purpose"))),
            Some(Act::Hold) => std::future::pending().await,
            Some(Act::Stop(stop)) => {
                stop.send_replace(true);
                Ok(())
            }
            Some(Act::StopAndHold(stop)) => {
                stop.send_replace(true);
                std::future::pending().await
            }
            Some(Act::StopAndHoldAll(stop)) => {
                self.held.store(true, Ordering::SeqCst);
                stop.send_replace(true);
                std::future::pending().await
            }
        }
    }
}

#[async_trait]
impl Store for Seam<'_> {
    async fn register(&self) -> superx_kernel::Result<RecordId> {
        self.gate("register").await?;
        Store::register(self.store).await
    }

    async fn mark_starting(&self) -> superx_kernel::Result<()> {
        self.gate("mark_starting").await?;
        Store::mark_starting(self.store).await
    }

    async fn mark_active(&self, startup_ms: u64) -> superx_kernel::Result<()> {
        self.gate("mark_active").await?;
        Store::mark_active(self.store, startup_ms).await
    }

    async fn mark_failed(&self, why: &str) -> superx_kernel::Result<()> {
        self.gate("mark_failed").await?;
        Store::mark_failed(self.store, why).await
    }

    async fn mark_disabled(&self) -> superx_kernel::Result<()> {
        self.gate("mark_disabled").await?;
        Store::mark_disabled(self.store).await
    }

    async fn ensure_agent(&self) -> superx_kernel::Result<RecordId> {
        self.gate("ensure_agent").await?;
        Store::ensure_agent(self.store).await
    }

    async fn ensure_cursor_type(&self) -> superx_kernel::Result<()> {
        self.gate("ensure_cursor_type").await?;
        Store::ensure_cursor_type(self.store).await
    }

    async fn parameter(
        &self,
        entity: &RecordId,
        name: &str,
    ) -> superx_kernel::Result<Option<Value>> {
        self.gate("parameter").await?;
        Store::parameter(self.store, entity, name).await
    }

    async fn switch(&self, entity: &RecordId) -> superx_kernel::Result<Option<Value>> {
        self.gate("switch").await?;
        Store::switch(self.store, entity).await
    }

    async fn ensure_session(
        &self,
        agent: &RecordId,
        conversation: &str,
        locator: &str,
    ) -> superx_kernel::Result<RecordId> {
        self.gate("ensure_session").await?;
        Store::ensure_session(self.store, agent, conversation, locator).await
    }

    async fn latest_cursor(&self, session: &RecordId) -> superx_kernel::Result<Option<Cursor>> {
        self.gate("latest_cursor").await?;
        Store::latest_cursor(self.store, session).await
    }

    async fn message(&self, message: NewMessage, raw_text: String) -> superx_kernel::Result<()> {
        self.gate("message").await?;
        Store::message(self.store, message, raw_text).await
    }

    async fn event(
        &self,
        event: &str,
        payload: Object,
        subject: &RecordId,
        agent: &RecordId,
    ) -> superx_kernel::Result<()> {
        self.gate("event").await?;
        Store::event(self.store, event, payload, subject, agent).await
    }

    async fn cursor(
        &self,
        session: &RecordId,
        last_processed: String,
        metadata: Object,
    ) -> superx_kernel::Result<()> {
        self.gate("cursor").await?;
        Store::cursor(self.store, session, last_processed, metadata).await
    }

    async fn find_module(&self) -> superx_kernel::Result<Option<RecordId>> {
        self.gate("find_module").await?;
        Store::find_module(self.store).await
    }

    async fn find_session(&self, name: &str) -> superx_kernel::Result<Option<RecordId>> {
        self.gate("find_session").await?;
        Store::find_session(self.store, name).await
    }
}
