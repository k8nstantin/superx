//! A database for each test, with the locked schema applied and the kernel's
//! account signed in. The operator applies the schema in production; here the
//! fixture stands in for that step.

use superx_jeffe::value::{Object, RecordId, SurrealValue, ToSql, Value};
use superx_jeffe::{
    AgentNames, CursorCategory, CursorTypeSpec, Directory, Given, Kernel, Limits, Line,
    ModuleDescriptor, ModuleKind, NewMessage, Reached, SessionName,
};
use surrealdb::engine::any::{connect, Any};
use surrealdb::opt::auth::Database;
use surrealdb::Surreal;
use tokio::sync::Mutex;

const SCHEMA: &str = include_str!("../../../../schema/kernel.surql");
pub const PASSWORD: &str = "a-password-no-log-may-hold";
/// In the text of every line the tests write.
pub const LINE_TEXT: &str = "a-text-no-log-may-hold";
const NAMESPACE: &str = "jeffe_test";
static ONE_AT_A_TIME: Mutex<()> = Mutex::const_new(());

pub const MODULE: ModuleDescriptor = ModuleDescriptor {
    name: "adapter-x",
    version: "1.2.3",
    kind: ModuleKind::Adapter,
    depends_on: &["kernel"],
};
pub const AGENT: AgentNames = AgentNames {
    agent: "agent-x",
    adapter: "adapter-x",
};
pub const CURSOR: CursorTypeSpec = CursorTypeSpec {
    uid: "cursor_x",
    category: CursorCategory::Telemetry,
    description: "how far a transcript is read",
};

/// The scratch server, when the run has one.
pub fn server() -> Option<String> {
    std::env::var("SUPERX_JEFFE_TEST_SERVER").ok()
}

/// A database of its own: its connection, signed in, and its name.
pub async fn named_database() -> (Surreal<Any>, String) {
    let name = format!("t{}", uuid::Uuid::now_v7().simple());
    let db = match server() {
        Some(endpoint) => {
            let db = connect(endpoint).await.unwrap();
            refuse_a_real_instance(&db).await;
            db
        }
        None => connect("mem://").await.unwrap(),
    };
    {
        // The first to use a namespace makes it, and 3.1.4 lets one of many
        // that do so at once through.
        let _alone = ONE_AT_A_TIME.lock().await;
        db.use_ns(NAMESPACE).use_db(name.as_str()).await.unwrap();
    }
    db.query(SCHEMA.replace("$SUPERX_KERNEL_PASSWORD", PASSWORD))
        .await
        .unwrap()
        .check()
        .unwrap();
    db.signin(Database {
        namespace: NAMESPACE.into(),
        database: name.clone(),
        username: "superx_kernel".into(),
        password: PASSWORD.into(),
    })
    .await
    .unwrap();
    (db, name)
}

/// The tests make databases: never on a server that holds an instance.
async fn refuse_a_real_instance(db: &Surreal<Any>) {
    let info: Option<Object> = db.query("INFO FOR ROOT").await.unwrap().take(0).unwrap();
    let info = info.expect("a scratch server, started with --unauthenticated, says what it holds");
    let Some(Value::Object(namespaces)) = info.get("namespaces") else {
        panic!("the server names no namespaces")
    };
    assert!(
        !namespaces.contains_key("superx"),
        "this server holds an instance of SuperX: it is no scratch server"
    );
}

pub fn place(database: &str) -> superx_jeffe::Place {
    superx_jeffe::Place {
        endpoint: server().expect("a scratch server"),
        namespace: NAMESPACE.into(),
        database: database.into(),
        password: superx_jeffe::Password::new(PASSWORD.into()),
    }
}

pub async fn database() -> Surreal<Any> {
    named_database().await.0
}

/// A kernel with its types made.
pub async fn kernel_on(db: &Surreal<Any>, limits: Limits) -> Kernel {
    let kernel = Kernel::from_db(db.clone(), limits).await.unwrap();
    kernel.seed_types(&[]).await.unwrap();
    kernel
}

pub fn limits(given: Given) -> Limits {
    let (limits, refused) = Limits::from_given(&given);
    assert!(refused.is_empty());
    limits
}

/// A session and a cursor type, ready for lines.
pub struct Transcript {
    pub agent: RecordId,
    pub session: RecordId,
    pub cursor_type: RecordId,
}

pub async fn transcript(kernel: &Kernel) -> Transcript {
    let mut directory = Directory::load(kernel, MODULE, AGENT).await.unwrap();
    let agent = directory.agent(kernel).await.unwrap();
    let session = directory
        .sessions(kernel, &[session_name("s1")])
        .await
        .unwrap()
        .remove(0);
    let cursor_type = kernel.cursor_type(&CURSOR).await.unwrap();
    Transcript {
        agent,
        session,
        cursor_type,
    }
}

pub fn session_name(key: &str) -> SessionName {
    SessionName {
        key: key.into(),
        locator: format!("/transcripts/{key}.jsonl"),
    }
}

pub fn object(fields: &[(&str, Value)]) -> Object {
    let mut object = Object::new();
    for (name, value) in fields {
        object.insert(*name, value.clone());
    }
    object
}

pub fn text(text: &str) -> Value {
    Value::String(text.into())
}

impl Transcript {
    /// The line numbered `seq`.
    pub fn message(&self, seq: i64) -> NewMessage {
        let line = format!(r#"{{"text":"{LINE_TEXT} {seq}"}}"#);
        NewMessage {
            session: self.session.clone(),
            agent: self.agent.clone(),
            role: "user".into(),
            content: format!("{LINE_TEXT} {seq}"),
            raw: Some(object(&[("text", text(&format!("{LINE_TEXT} {seq}")))])),
            raw_text: Some(line),
            seq: Some(seq),
            emitted_at: None,
        }
    }

    pub fn line(&self, seq: i64) -> Line {
        Line::Message(self.message(seq))
    }

    /// A batch of `count` lines from line 1, reaching the last.
    pub fn batch(&self, kernel: &Kernel, count: i64) -> superx_jeffe::Batch {
        let mut batch = kernel.batch(&self.session, &self.cursor_type, Reached::default());
        for seq in 1..=count {
            assert!(matches!(
                batch.push(self.line(seq)),
                superx_jeffe::Pushed::Taken
            ));
        }
        batch.reached(at(count));
        batch
    }
}

pub fn at(place: i64) -> Reached {
    Reached {
        last_processed: Some(place.to_string()),
        metadata: Some(object(&[("line", place.into_value())])),
    }
}

/// Every row of a table, in the order of its ids.
pub async fn rows(db: &Surreal<Any>, table: &str) -> Vec<Object> {
    db.query("SELECT * FROM type::table($table)")
        .bind(("table", table.to_string()))
        .await
        .unwrap()
        .take(0)
        .unwrap()
}

pub async fn count(db: &Surreal<Any>, table: &str) -> usize {
    rows(db, table).await.len()
}

/// The numbers of the messages there are, in the order of their ids.
pub async fn seqs(db: &Surreal<Any>) -> Vec<i64> {
    rows(db, "message")
        .await
        .iter()
        .map(|row| row.get("seq").unwrap().clone().into_int().unwrap())
        .collect()
}

/// A field of a row, as the engine writes it.
pub fn field(row: &Object, name: &str) -> String {
    row.get(name).map(ToSql::to_sql).unwrap_or_default()
}
