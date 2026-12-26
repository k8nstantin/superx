//! Proves 22 of specs/dashboard/631_dashboard.xml: the built program against a
//! real SurrealDB on disk that the test starts itself, on a free port, with
//! 50,000 made-up lines written by the new kernel. The server is frozen for
//! longer than a call may take, and killed and started again, while the program
//! reads and while it has nothing to do: its totals stay right. It needs the
//! path of the server's program in `SUPERX_DASHBOARD_TEST_SURREAL`; without it,
//! it says it proved nothing.
#![cfg(test)]

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{json, Value as Json};
use superx_dashboard::instance::{Instance, PASSWORD_ENV};
use superx_dashboard::start;
use superx_jeffe::value::{RecordId, SurrealValue as _, Uuid, Value};
use superx_jeffe::{
    AgentNames, Batch, Category, CursorCategory, CursorTypeSpec, Directory, Kernel, Limits, Line,
    MemoryTier, ModuleDescriptor, ModuleKind, NewMessage, Password, Place, Pushed, Reached,
    SessionName, TypeSpec,
};
use surrealdb::engine::any::connect;

const SERVER: &str = "SUPERX_DASHBOARD_TEST_SURREAL";
const SCHEMA: &str = include_str!("../../../schema/kernel.surql");
const PASSWORD: &str = "made-up";
/// Ten sessions of a thousand rounds of five lines: 50,000.
const SESSIONS: u64 = 10;
const ROUNDS: u64 = 1_000;
/// The longest any wait of this test may take.
const PATIENCE: Duration = Duration::from_secs(60);

const MODULE: ModuleDescriptor = ModuleDescriptor {
    name: "claude-code",
    version: "1.0.0",
    kind: ModuleKind::KernelModule,
    depends_on: &[],
};
const AGENT: AgentNames = AgentNames {
    agent: "claude_code",
    adapter: "superx-claude-code",
};
const CURSOR: CursorTypeSpec = CursorTypeSpec {
    uid: "made_up_lines",
    category: CursorCategory::Workload,
    description: "How far a made-up transcript was read",
};

/// A process of this test, ended when dropped.
struct Running(Child);

impl Running {
    fn signal(&self, name: &str) {
        let pid = self.0.id().to_string();
        let sent = Command::new("kill").args([name, &pid]).status();
        assert!(sent.unwrap().success(), "{name}");
    }

    /// Killed, unless it is gone already.
    fn end(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let ended = self.0.kill().and_then(|()| self.0.wait().map(drop));
            assert!(ended.is_ok() || std::thread::panicking(), "{ended:?}");
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.end();
    }
}

/// A folder of the test's own, gone when it is dropped.
struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let removed = std::fs::remove_dir_all(&self.0);
        assert!(removed.is_ok() || std::thread::panicking(), "{removed:?}");
    }
}

async fn pause(span: Duration) {
    tokio::time::sleep(span).await; // real-time: real processes are waited for
}

/// Asks again until `look` has an answer.
async fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let began = Instant::now();
    // bounded-by: PATIENCE.
    loop {
        if let Some(seen) = look() {
            return seen;
        }
        assert!(began.elapsed() < PATIENCE, "{what}");
        pause(Duration::from_millis(100)).await;
    }
}

fn free_port() -> u16 {
    let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    free.local_addr().unwrap().port()
}

/// A server of its own on `port`, its data in `folder`.
async fn serve(program: &str, folder: &Path, port: u16) -> Running {
    let server = Command::new(program)
        .args(["start", "--unauthenticated", "--log", "none", "--bind"])
        .arg(format!("127.0.0.1:{port}"))
        .arg(format!("rocksdb:{}", folder.join("db").display()))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let server = Running(server.unwrap());
    let at = (Ipv4Addr::LOCALHOST, port);
    until("the server", || TcpStream::connect(at).ok()).await;
    server
}

/// The lines of one round of a session: a turn, a reply that runs a command,
/// its result, and a reply in two lines, of which the second counts.
fn round(session: u64, round: u64, at: DateTime<Utc>) -> Vec<Json> {
    let line = |place: i64, kind: &str, message: Json| {
        json!({ "type": kind, "uuid": Uuid::new_v7().to_string(), "message": message,
            "timestamp": at + TimeDelta::seconds(place), "origin": { "kind": "human" } })
    };
    let models = ["claude-opus-5-6", "claude-fable-5-2", "claude-haiku-5-5"];
    let model = models[usize::try_from(session % 3).unwrap()];
    let id = |part: &str| format!("{session}-{round}-{part}");
    let reply = |part: &str, written: u64, content: Json| {
        json!({ "id": id(part), "model": model, "content": [content], "usage": {
            "input_tokens": 1, "output_tokens": written, "cache_read_input_tokens": 1_000 } })
    };
    let call = json!({ "type": "tool_use", "id": id("call"), "name": "Bash",
        "input": { "command": "ls" } });
    let result = json!({ "type": "tool_result", "tool_use_id": id("call"), "content": "a.rs" });
    let words = json!({ "type": "text", "text": "made up" });
    vec![
        line(0, "user", json!({ "content": format!("turn {round}") })),
        line(2, "assistant", reply("a", 100 + session, call)),
        line(4, "user", json!({ "content": [result] })),
        line(6, "assistant", reply("b", 7, words.clone())),
        line(8, "assistant", reply("b", 300, words)),
    ]
}

/// What the page must say of the lines written so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Totals {
    written: u64,
    read: u64,
    turns: u64,
}

impl Totals {
    fn add(&mut self, session: u64) {
        self.written += 100 + session + 300;
        self.read += 2 * 1_001;
        self.turns += 1;
    }
}

/// Where the lines are written, as an adapter writes them.
struct Transcripts {
    kernel: Kernel,
    agent: RecordId,
    sessions: Vec<RecordId>,
    cursor_type: RecordId,
}

impl Transcripts {
    async fn open(endpoint: &str) -> Self {
        let kernel = Kernel::connect(place(endpoint), Limits::default())
            .await
            .unwrap();
        let own = TypeSpec {
            uid: "attr_made_up",
            category: Category::Attribute,
            memory_tier: MemoryTier::Working,
        };
        kernel.seed_types(&[own]).await.unwrap();
        let mut directory = Directory::load(&kernel, MODULE, AGENT).await.unwrap();
        directory.register(&kernel).await.unwrap();
        let agent = directory.agent(&kernel).await.unwrap();
        let name = |session| SessionName {
            key: format!("s{session}"),
            locator: format!("/made/up/s{session}.jsonl"),
        };
        let names: Vec<SessionName> = (0..SESSIONS).map(name).collect();
        let sessions = directory.sessions(&kernel, &names).await.unwrap();
        let cursor_type = kernel.cursor_type(&CURSOR).await.unwrap();
        Self {
            kernel,
            agent,
            sessions,
            cursor_type,
        }
    }

    fn batch(&self, session: &RecordId) -> Batch {
        let from = Reached::default();
        self.kernel.batch(session, &self.cursor_type, from)
    }

    /// Writes these rounds of every session, `step` seconds apart from `from`.
    async fn write(&self, rounds: Range<u64>, from: DateTime<Utc>, step: i64) -> Totals {
        let mut totals = Totals::default();
        for (session, entity) in (0..SESSIONS).zip(&self.sessions) {
            let at = |place: i64| from + TimeDelta::seconds(place * step);
            let lines = (0..)
                .zip(rounds.clone())
                .flat_map(|(place, number)| round(session, number, at(place)));
            self.write_lines(entity, lines).await;
            rounds.clone().for_each(|_| totals.add(session));
        }
        totals
    }

    /// Writes the lines of one session, in as many batches as they fill.
    async fn write_lines(&self, session: &RecordId, lines: impl Iterator<Item = Json>) {
        let mut batch = self.batch(session);
        for line in lines {
            if let Pushed::Full(line) = batch.push(self.message(session, &line)) {
                self.kernel.write(&batch).await.unwrap();
                batch = self.batch(session);
                assert!(matches!(batch.push(*line), Pushed::Taken));
            }
        }
        self.kernel.write(&batch).await.unwrap();
    }

    fn message(&self, session: &RecordId, line: &Json) -> Line {
        Line::Message(NewMessage {
            session: session.clone(),
            agent: self.agent.clone(),
            role: "user".into(),
            content: String::new(),
            raw: None,
            raw_text: Some(line.to_string()),
            seq: None,
            emitted_at: None,
        })
    }
}

fn place(endpoint: &str) -> Place {
    Place {
        endpoint: endpoint.to_string(),
        namespace: "superx".to_string(),
        database: "kernel".to_string(),
        password: Password::new(PASSWORD.to_string()),
    }
}

/// What a page answers: its status and its JSON; none while nobody listens.
fn ask(port: u16, path: &str) -> Option<(u16, Json)> {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).ok()?;
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let asked = format!("GET {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n\r\n");
    stream.write_all(asked.as_bytes()).ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    let (head, body) = answer.split_once("\r\n\r\n")?;
    let status = head.split(' ').nth(1)?.parse().ok()?;
    Some((status, serde_json::from_str(body).ok()?))
}

/// How far the first read is; none once it ended.
fn first_read(port: u16) -> Option<f64> {
    ask(port, "/api/system")?.1["first_read"].as_f64()
}

/// The totals of 30 days, from the page Today.
fn totals(port: u16) -> Option<Totals> {
    let (status, page) = ask(port, "/api/today")?;
    if status != 200 {
        return None;
    }
    let rows = page["consumption"]["spans"][2]["tables"][0].as_array()?;
    let sum = |field: &str| -> u64 {
        let of = rows.iter().map(|row| row[field]["n"].as_f64().unwrap());
        format!("{:.0}", of.sum::<f64>()).parse().unwrap()
    };
    let turns = page["quality"]["rows"].as_array()?.iter().map(|row| {
        let turns = row["turns"].as_str().unwrap().replace(',', "");
        turns.parse::<u64>().unwrap()
    });
    Some(Totals {
        written: sum("written"),
        read: sum("read"),
        turns: turns.sum(),
    })
}

/// A server with the lines, and the program on it.
struct Stage {
    program: String,
    home: Home,
    port: u16,
    server: Running,
    lines: Transcripts,
    expected: Totals,
    page: u16,
    dashboard: Running,
}

/// The program of the server to test with; none when it is not named, and that
/// is said.
fn program() -> Option<String> {
    let named = std::env::var(SERVER).ok();
    if named.is_none() {
        let said = writeln!(
            std::io::stderr(),
            "{SERVER} is not set: nothing was proved here"
        );
        said.unwrap();
    }
    named
}

impl Stage {
    async fn set(program: String) -> Self {
        let name = format!("superx-dashboard-server-{}", Uuid::new_v7());
        let home = Home(std::env::temp_dir().join(name));
        std::fs::create_dir_all(home.0.join("params")).unwrap();
        let (port, page) = (free_port(), free_port());
        let endpoint = format!("ws://127.0.0.1:{port}");
        let params = json!({ "endpoint": endpoint }).to_string();
        std::fs::write(home.0.join("params/superx.json"), params).unwrap();
        let instance = Instance::read(&home.0).unwrap();
        assert_eq!(instance.endpoint, endpoint, "never the live one");
        let server = serve(&program, &home.0, port).await;
        apply_the_schema(&endpoint).await;
        set_up(&endpoint, page).await;
        let lines = Transcripts::open(&endpoint).await;
        let from = Utc::now() - TimeDelta::days(20);
        let expected = lines.write(0..ROUNDS, from, 1_700).await;
        let dashboard = run(&home.0);
        Self {
            program,
            home,
            port,
            server,
            lines,
            expected,
            page,
            dashboard,
        }
    }

    /// The server away for longer than a call may take, its process still there.
    async fn freeze(&self) {
        self.server.signal("-STOP");
        pause(Duration::from_secs(12)).await;
        self.server.signal("-CONT");
    }

    /// The server killed, and there again with its data.
    async fn restart(&mut self) {
        self.server.end();
        pause(Duration::from_secs(1)).await;
        self.server = serve(&self.program, &self.home.0, self.port).await;
    }

    /// Ten rounds more of every session, of this minute.
    async fn write_more(&mut self, first: u64) {
        let endpoint = format!("ws://127.0.0.1:{}", self.port);
        let kernel = Kernel::connect(place(&endpoint), Limits::default()).await;
        self.lines.kernel = kernel.unwrap();
        let from = Utc::now() - TimeDelta::seconds(200);
        let more = self.lines.write(first..first + 10, from, 10).await;
        self.expected.written += more.written;
        self.expected.read += more.read;
        self.expected.turns += more.turns;
    }

    async fn is_right(&self, when: &str) {
        let (page, expected) = (self.page, self.expected);
        until(when, || totals(page).filter(|said| *said == expected)).await;
    }

    /// It is the same process, and it stops as asked.
    fn ends(mut self) {
        assert!(matches!(self.dashboard.0.try_wait(), Ok(None)));
        self.dashboard.signal("-INT");
        let ended = self.dashboard.0.wait().unwrap();
        assert!(ended.success(), "stopped as asked: {ended}");
    }
}

async fn apply_the_schema(endpoint: &str) {
    let db = connect(endpoint).await.unwrap();
    db.use_ns("superx").use_db("kernel").await.unwrap();
    let schema = SCHEMA.replace("$SUPERX_KERNEL_PASSWORD", PASSWORD);
    db.query(schema).await.unwrap().check().unwrap();
}

/// The program's parameters set before it first runs: its page on a free port,
/// and no adapter to ask.
async fn set_up(endpoint: &str, page: u16) {
    let kernel = Kernel::connect(place(endpoint), Limits::default())
        .await
        .unwrap();
    let entity = start::register(&kernel, &mut None).await.unwrap();
    for (name, value) in [("port", json!(page)), ("adapters", json!([]))] {
        let value = Value::from_value(value.into_value()).unwrap();
        let name = format!("attr_dashboard_{name}");
        kernel.set_value(&entity, &name, value).await.unwrap();
    }
}

fn run(home: &Path) -> Running {
    let program = Command::new(env!("CARGO_BIN_EXE_superx-dashboard"))
        .arg("--home")
        .arg(home)
        .arg("run")
        .env("HOME", home)
        .env(PASSWORD_ENV, PASSWORD)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    Running(program.unwrap())
}

#[tokio::test]
async fn its_server_frozen_and_restarted_while_it_reads_the_totals_are_right() {
    let Some(program) = program() else { return };
    let mut stage = Stage::set(program).await;
    let page = stage.page;
    let began = until("the first read", || {
        first_read(page).filter(|far| *far > 0.0)
    })
    .await;
    stage.freeze().await;
    // How far is told by the rows' own times, and these rows are all of this
    // minute: that it reads on shows as another number, not as a larger one.
    let more = until("it reads on", || {
        first_read(page).filter(|far| (far - began).abs() > 0.0)
    })
    .await;
    assert!(more < 0.5, "in the middle of the messages: {more}");
    stage.restart().await;
    assert!(first_read(page).is_some(), "the first read still goes on");
    stage.is_right("the totals after the first read").await;
    stage.ends();
}

#[tokio::test]
async fn its_server_frozen_and_restarted_while_it_is_idle_the_totals_are_right() {
    let Some(program) = program() else { return };
    let mut stage = Stage::set(program).await;
    stage.is_right("the totals after the first read").await;
    stage.freeze().await;
    stage.write_more(ROUNDS).await;
    stage.is_right("the totals after the freeze").await;
    stage.restart().await;
    stage.write_more(ROUNDS + 10).await;
    stage.is_right("the totals after the restart").await;
    stage.ends();
}
