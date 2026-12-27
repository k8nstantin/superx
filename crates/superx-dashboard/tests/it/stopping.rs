//! Proves 16 of specs/dashboard/631_dashboard.xml: whatever is held, the
//! process ends inside its bounds and leaves no child.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use superx_dashboard::commands::{Commands, Machine};
use superx_dashboard::looks::adapters::{Adapters, Places};
use superx_dashboard::looks::{self, Look};
use superx_dashboard::serve::{serve, stopping_bound, Bounds, Ending};
use superx_jeffe::Call;
use tokio::io::{AsyncBufReadExt as _, BufReader};
use tokio::sync::watch;
use tokio::time::Instant;

use crate::gate::Act;
use crate::programs::{Program, Programs};
use crate::rig::{at, clock, work, Rig};

async fn seconds(count: u64) {
    tokio::time::timeout(Duration::from_secs(count), std::future::pending::<()>())
        .await
        .unwrap_err();
}

/// Runs, is asked to stop after 100 s, and how long it took from there.
async fn stopped(rig: &mut Rig, programs: &Programs, before: impl FnOnce(&Rig)) -> Duration {
    let started = rig.started(programs).await;
    let (ask, stop) = watch::channel(false);
    let bounds = Bounds::of_stopping();
    let running = tokio::spawn(serve(started, stop, bounds));
    seconds(1).await;
    before(rig);
    seconds(99).await;
    assert!(!running.is_finished(), "it runs until it is asked to stop");
    let asked = Instant::now();
    ask.send_replace(true);
    assert_eq!(running.await.unwrap(), Ending::Stopped);
    asked.elapsed()
}

#[tokio::test(start_paused = true)]
async fn a_stop_ends_it_at_once_whichever_call_or_command_is_held() {
    let mark = Bounds::of_stopping().mark;
    for call in [Call::Values, Call::Heads, Call::Texts, Call::Connect] {
        let mut rig = Rig::new().await;
        let programs = Programs::default();
        let took = stopped(&mut rig, &programs, |rig| {
            rig.store.message(1, at(1), &work("r1", 1));
            rig.gate.next(call, std::iter::repeat_n(Act::Hold, 100));
        });
        let took = took.await;
        assert!(took <= mark, "{call}: {took:?}");
    }
    for program in [Program::Git, Program::Gh, Program::Adapter] {
        let mut rig = Rig::new().await;
        rig.store.message(1, at(-9), &work("r1", -9));
        let programs = Programs::default();
        programs.always(program, Act::Hold);
        let took = stopped(&mut rig, &programs, |_| {}).await;
        assert!(took <= mark, "{program:?}: {took:?}");
    }
    let mut rig = Rig::new().await;
    let programs = Programs::default();
    let holds_the_mark = |rig: &Rig| rig.gate.next(Call::Write, [Act::Hold]);
    let took = stopped(&mut rig, &programs, holds_the_mark).await;
    assert_eq!(took, mark, "the mark alone is held");
    assert_eq!(stopping_bound(), Duration::from_secs(20));
}

struct Breaks;

#[async_trait]
impl Look for Breaks {
    async fn turn(&mut self, _: DateTime<Utc>) -> Duration {
        panic!("the test's own fault")
    }
}

#[tokio::test(start_paused = true)]
async fn a_loop_that_ends_by_itself_ends_the_program() {
    let mut rig = Rig::new().await;
    let mut started = rig.started(&Programs::default()).await;
    started.looks.push(("breaks", Box::new(Breaks)));
    let (_ask, stop) = watch::channel(false);
    rig.gate.made();
    let ending = serve(started, stop, Bounds::of_stopping()).await;
    assert_eq!(ending, Ending::Broken);
    assert!(
        rig.gate.made().contains(&Call::Write),
        "the registry is told"
    );
}

/// A folder of the test's own, gone when it is dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let removed = std::fs::remove_dir_all(&self.0);
        assert!(removed.is_ok() || std::thread::panicking(), "{removed:?}");
    }
}

fn run(program: &str, args: &[&str]) {
    assert!(Command::new(program).args(args).status().unwrap().success());
}

#[tokio::test]
async fn a_command_under_way_is_ended_at_a_stop() {
    let name = format!(
        "superx-dashboard-stop-{}",
        superx_jeffe::value::Uuid::new_v7()
    );
    let scratch = Scratch(std::env::temp_dir().join(name));
    std::fs::create_dir_all(&scratch.0).unwrap();
    let path = |name: &str| scratch.0.join(name).to_str().unwrap().to_string();
    let (pipe, program) = (path("pipe"), path("adapter"));
    run("mkfifo", &[&pipe]);
    let script = format!("#!/bin/sh\nexec 3>'{pipe}'\necho begun >&3\nexec sleep 1000\n");
    std::fs::write(&program, script).unwrap();
    run("chmod", &["+x", &program]);
    let rig = Rig::new().await;
    let adapters = serde_json::json!([{ "name": "A", "agent": "a", "program": program }]);
    rig.set("adapters", adapters).await;
    let names = superx_dashboard::params::names().unwrap();
    let values = rig.kernel.values(&rig.entity, &names).await.unwrap();
    assert!(rig.held.set(&values).unwrap().is_empty());
    let commands: Arc<dyn Commands> = Arc::new(Machine);
    let places = Places {
        instance: Path::new("/i").into(),
        home: None,
    };
    let look = Adapters::new(Arc::clone(&rig.held), commands, places);
    let (ask, stop) = watch::channel(false);
    let running = tokio::spawn(looks::run(Box::new(look), clock(), stop));
    // The program holds the pipe open for as long as it lives: its line comes
    // once it has begun, and the end of the pipe once it is gone.
    let mut held = BufReader::new(tokio::fs::File::open(&pipe).await.unwrap());
    let mut said = String::new();
    held.read_line(&mut said).await.unwrap();
    assert_eq!(said, "begun\n");
    ask.send_replace(true);
    running.await.unwrap();
    assert_eq!(held.read_line(&mut said).await.unwrap(), 0, "it is ended");
}
