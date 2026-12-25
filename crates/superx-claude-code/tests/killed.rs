//! The built program against a real SurrealDB on disk that the test starts
//! itself, on a free port: killed ten times while it catches up, the database
//! frozen once for longer than a call may take, and stopped at last; and the
//! server itself killed and started again under it. Every line is there once,
//! in order. It needs the path of the server's program in
//! `SUPERX_CLAUDE_CODE_TEST_SURREAL`; without it, it says it proved nothing.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use std::io::Write as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::rig::PASSWORD;
use common::*;
use superx_claude_code::instance::{Instance, PASSWORD_ENV};
use superx_claude_code::names::{session_name, Names};
use superx_claude_code::params::{PASS_BYTES_PARAM, ROOT_PARAM};
use superx_jeffe::{Kernel, Limits, Password, Place};
use surrealdb::engine::any::{connect, Any};
use surrealdb::Surreal;

const SERVER: &str = "SUPERX_CLAUDE_CODE_TEST_SURREAL";
const SCHEMA: &str = include_str!("../../../schema/kernel.surql");
const CONVERSATIONS: [&str; 3] = ["conv-a", "conv-b", "conv-c"];
const LINES: i64 = 2_000;
/// The longest any wait of this test may take.
const PATIENCE: Duration = Duration::from_secs(90); // skill-allow: §9-duration — a test's own limit

/// A process of this test, ended when dropped.
struct Running(Child);

impl Running {
    fn signal(&self, name: &str) {
        let pid = self.0.id().to_string();
        let sent = Command::new("kill").args([name, &pid]).status();
        assert!(sent.expect("kill runs").success(), "{name}");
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

/// The time between two looks at something this test waits for.
async fn a_moment() {
    tokio::time::sleep(Duration::from_millis(20)).await; // real-time: two real processes are waited for  // skill-allow: §9-duration — a test's own pace
}

/// A server of its own on `port`, its data in `folder`.
fn serve(program: &str, folder: &Path, port: u16) -> Running {
    let server = Command::new(program)
        .args(["start", "--unauthenticated", "--log", "none", "--bind"])
        .arg(format!("127.0.0.1:{port}"))
        .arg(format!("rocksdb:{}", folder.join("data").display()))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    Running(server.expect("the server started"))
}

async fn connected(endpoint: &str) -> Surreal<Any> {
    let began = Instant::now();
    // bounded-by: PATIENCE.
    loop {
        match connect(endpoint).await {
            Ok(db) => return db,
            Err(e) => assert!(began.elapsed() < PATIENCE, "{e}"),
        }
        a_moment().await;
    }
}

fn endpoint(port: u16) -> String {
    format!("ws://127.0.0.1:{port}")
}

/// The database of the server on `port`.
async fn opened(port: u16) -> Surreal<Any> {
    let db = connected(&endpoint(port)).await;
    let named = db.use_ns("superx").use_db("kernel").await;
    named.expect("its database");
    db
}

/// How many messages there are.
async fn captured(db: &Surreal<Any>) -> i64 {
    let counted = db.query("RETURN array::len((SELECT VALUE id FROM message))"); // bounded-by: the fixture's own lines
    let mut answer = counted.await.expect("counted");
    let count: Option<i64> = answer.take(0).expect("a count");
    count.unwrap_or(0)
}

async fn until_captured(db: &Surreal<Any>, wanted: i64) -> i64 {
    let began = Instant::now();
    // bounded-by: PATIENCE.
    loop {
        let there = captured(db).await;
        if there >= wanted {
            return there;
        }
        assert!(began.elapsed() < PATIENCE, "{there} of {wanted}");
        a_moment().await;
    }
}

fn run(home: &Path) -> Running {
    let program = Command::new(env!("CARGO_BIN_EXE_superx-claude-code"))
        .arg("--home")
        .arg(home)
        .arg("run")
        .env(PASSWORD_ENV, PASSWORD)
        .stdout(Stdio::null())
        .spawn();
    Running(program.expect("the adapter started"))
}

/// The adapter's parameters set, before it first runs, as an operator sets
/// them: this test's root, and reads small enough to be killed between.
async fn set_up(endpoint: &str, root: &Path) {
    let place = Place {
        endpoint: endpoint.to_string(),
        namespace: "superx".to_string(),
        database: "kernel".to_string(),
        password: Password::new(PASSWORD.to_string()),
    };
    let kernel = Kernel::connect(place, Limits::default()).await;
    let kernel = kernel.expect("connected");
    let names = Names::begin(&kernel, &mut None).await.expect("begun");
    for (name, value) in [
        (ROOT_PARAM, string(&root.to_string_lossy())),
        (PASS_BYTES_PARAM, int(200_000)),
    ] {
        let set = kernel.set_value(&names.entity, name, value).await;
        set.expect("set");
    }
}

/// 5 KB of made-up words to a line, unlike any other's.
fn line(conversation: &str, i: i64) -> String {
    let words = format!("{conversation} {i} made-up ");
    step(i, "GENERIC", &words.repeat(4_900 / words.len()))
}

async fn texts(db: &Surreal<Any>, conversation: &str) -> Vec<String> {
    let mut all = Vec::new();
    for start in (0..2 * LINES).step_by(500) {
        let mut answer = db
            .query(
                "SELECT VALUE raw_text FROM message WHERE session IN \
                 (SELECT VALUE target FROM state_ledger WHERE payload.name = $name LIMIT 1) \
                 ORDER BY id LIMIT 500 START $start",
            )
            .bind(("name", session_name(conversation)))
            .bind(("start", start))
            .await
            .expect("read");
        let page: Vec<String> = answer.take(0).expect("texts");
        all.extend(page);
    }
    all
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
        said.expect("said");
    }
    named
}

/// A server with the schema, three transcripts to catch up with, and an
/// instance whose adapter has its parameters.
struct Stage {
    program: String,
    home: Root,
    root: Root,
    port: u16,
    server: Running,
    db: Surreal<Any>,
    written: [String; 3],
}

impl Stage {
    async fn set(program: String) -> Self {
        let (home, root) = (Root::new(), Root::new());
        let free = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = free.local_addr().expect("its number").port();
        drop(free);
        let endpoint = endpoint(port);
        let params = format!("{{\"endpoint\":\"{endpoint}\"}}");
        put(&home.0.join("params/superx.json"), params.as_bytes());
        let instance = Instance::read(&home.0).expect("the instance");
        assert_eq!(instance.endpoint, endpoint, "never the live one");

        let server = serve(&program, &root.0, port);
        let db = opened(port).await;
        let schema = SCHEMA.replace("$SUPERX_KERNEL_PASSWORD", PASSWORD);
        let applied = db.query(schema).await.expect("asked");
        applied.check().expect("the schema");
        set_up(&endpoint, &root.0).await;
        let written = CONVERSATIONS.map(|conversation| {
            let lines: String = (0..LINES).map(|i| line(conversation, i)).collect();
            root.write(conversation, lines.as_bytes());
            lines
        });
        Self {
            program,
            home,
            root,
            port,
            server,
            db,
            written,
        }
    }

    /// The server killed, away for `away`, and there again with its data.
    async fn restart_the_server(&mut self, away: Duration) {
        self.server.end();
        tokio::time::sleep(away).await; // real-time: a real server is away
        self.server = serve(&self.program, &self.root.0, self.port);
        self.db = opened(self.port).await;
    }

    /// The adapter stopped as asked, and every line there once, in order.
    async fn ends_whole(&self, mut adapter: Running) {
        adapter.signal("-INT");
        let ended = adapter.0.wait().expect("ended");
        assert!(ended.success(), "stopped as asked: {ended}");
        let all: usize = self.written.iter().map(|lines| lines_of(lines).len()).sum();
        let there = usize::try_from(captured(&self.db).await).expect("a count");
        assert_eq!(there, all);
        for (conversation, lines) in CONVERSATIONS.iter().zip(&self.written) {
            let texts = texts(&self.db, conversation).await;
            let count = texts.len();
            assert!(texts == lines_of(lines), "{conversation}: {count} lines");
        }
    }
}

#[tokio::test]
async fn killed_ten_times_and_its_database_frozen_every_line_is_there_once_in_order() {
    let Some(program) = program() else { return };
    let stage = Stage::set(program).await;
    let (home, db) = (&stage.home.0, &stage.db);
    let mut there = 0;
    for kill in 1..=10 {
        let adapter = run(home);
        there = until_captured(db, there + 200).await;
        drop(adapter);
        there = captured(db).await.max(there);
        assert!(there < 3 * LINES, "still catching up at kill {kill}");
    }
    let adapter = run(home);
    until_captured(db, there + 200).await;
    stage.server.signal("-STOP");
    tokio::time::sleep(Duration::from_secs(12)).await; // real-time: longer than the 10 s a call may take  // skill-allow: §9-duration — a test's own wait
    stage.server.signal("-CONT");
    until_captured(db, 3 * LINES).await;
    stage.ends_whole(adapter).await;
}

/// The server killed in the middle of catching up, away for longer than a call
/// may take; then restarted while the adapter has nothing to do. The adapter
/// lives on and goes on by itself, and every line is there once.
#[tokio::test]
async fn its_database_restarted_under_it_it_goes_on_and_every_line_is_there_once_in_order() {
    let Some(program) = program() else { return };
    let mut stage = Stage::set(program).await;
    let mut adapter = run(&stage.home.0);
    until_captured(&stage.db, 600).await;
    stage.restart_the_server(Duration::from_secs(12)).await; // skill-allow: §9-duration — a test's own wait
    let there = captured(&stage.db).await;
    assert!(there < 3 * LINES, "it was still catching up");
    until_captured(&stage.db, 3 * LINES).await;

    stage.restart_the_server(Duration::ZERO).await;
    let more = line(CONVERSATIONS[0], LINES);
    append(&stage.root.transcript(CONVERSATIONS[0]), more.as_bytes());
    stage.written[0].push_str(&more);
    until_captured(&stage.db, 3 * LINES + 1).await;
    assert!(matches!(adapter.0.try_wait(), Ok(None)), "the same process");
    stage.ends_whole(adapter).await;
}
