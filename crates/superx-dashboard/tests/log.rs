//! Proves 15 and 19 of specs/dashboard/631_dashboard.xml for the log, with a
//! subscriber of the test's own. It is the only test in its file: tracing keeps
//! what each log line's place in the code may write for the whole process, and
//! a test of another file running beside it on another thread would change that.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
#[path = "it/gate.rs"]
mod gate;
#[path = "it/mem.rs"]
mod mem;
#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
#[path = "it/programs.rs"]
mod programs;
#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
#[path = "it/rig.rs"]
mod rig;
#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
#[path = "it/store.rs"]
mod store;

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use superx_dashboard::looks;
use superx_jeffe::Call;
use tokio::sync::watch;
use tokio::task::JoinSet;

use gate::Act;
use programs::{Program, Programs};
use rig::{at, work, Rig};

/// What the test's own subscriber writes.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl Lines {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }

    /// The lines at `level` that hold `message`.
    fn with(&self, level: &str, message: &str) -> Vec<String> {
        let text = self.text();
        let level = format!(" {level} ");
        let lines = text
            .lines()
            .filter(|l| l.contains(&level) && l.contains(message));
        lines.map(str::to_string).collect()
    }

    /// The lines at info or above.
    fn said(&self) -> usize {
        ["INFO", "WARN", "ERROR"]
            .map(|level| self.with(level, "").len())
            .iter()
            .sum()
    }
}

impl Write for Lines {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Lines {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

const SECRET: &str = "made-up-words-that-never-reach-the-log";

async fn seconds(count: u64) {
    let forever = std::future::pending::<()>();
    let waited = tokio::time::timeout(Duration::from_secs(count), forever).await;
    waited.unwrap_err();
}

#[tokio::test(start_paused = true)]
async fn an_idle_program_is_silent_and_a_standing_failure_is_said_as_often_as_it_is_tried() {
    let lines = Lines::default();
    let filter = "dashboard=debug,superx_jeffe=debug";
    let subscriber = tracing_subscriber::fmt()
        .with_writer(lines.clone())
        .with_ansi(false)
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .finish();
    let _log = tracing::subscriber::set_default(subscriber);
    let mut rig = Rig::new().await;
    let turn = json!({ "type": "user", "timestamp": at(-90), "origin": { "kind": "human" },
        "uuid": "00000000-0000-0000-0000-000000000009", "message": { "content": SECRET } });
    rig.store.message(1, at(-100), &work("r1", -100));
    rig.store.message(1, at(-90), &turn.to_string());
    rig.store
        .message(1, at(-80), &format!("{{\"text\": \"{SECRET}"));
    rig.set("port", json!(80)).await;
    let programs = Programs::default();
    let started = rig.started(&programs).await;
    let (_ask, stop) = watch::channel(false);
    let mut loops = JoinSet::new();
    for (_, look) in started.looks {
        loops.spawn(looks::run(look, started.clock.clone(), stop.clone()));
    }
    seconds(10).await;
    assert_eq!(rig.held.facts().sessions().next().unwrap().1.turns.len(), 1);
    assert_eq!(lines.with("INFO", "the first read ended").len(), 1);
    assert_eq!(lines.with("WARN", "attr_dashboard_port").len(), 1);
    assert_eq!(lines.with("WARN", "not of the form it has").len(), 1);

    let before = lines.said();
    seconds(700).await;
    assert_eq!(lines.said(), before, "idle: {}", lines.text());
    assert!(lines.with("DEBUG", "pass").len() > 300);

    programs.moves_to("2");
    seconds(61).await;
    let [moved] = &lines.with("INFO", "a main line moved")[..] else {
        panic!("one line: {}", lines.text());
    };
    assert!(moved.contains("product=\"kite\"") && moved.contains("landings=1"));

    rig.gate.next(Call::Values, [Act::Refuse; 5]);
    programs.asked(Program::Gh);
    programs.always(Program::Gh, Act::Refuse);
    seconds(1000).await;
    let failed = lines.with("WARN", "a pass over the database failed");
    let waits = [2, 4, 8, 16, 32].map(|secs| format!("retry_in_secs={secs} "));
    assert_eq!(failed.len(), waits.len());
    for (line, wait) in failed.iter().zip(&waits) {
        assert!(format!("{line} ").contains(wait), "{wait} in {line}");
    }
    let tries = programs.asked(Program::Gh).len();
    let silent = lines.with("WARN", "pull requests and issues are not known");
    assert_eq!((silent.len(), tries > 1), (tries, true));
    let text = lines.text();
    assert!(!text.contains(SECRET), "a fixture line's text");
    assert!(!text.contains("tail"), "a branch or a title");
}
