//! Tests of the pid file and of the built program, on instances of made-up
//! homes whose params file names a port nothing listens on: never a real one.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use std::process::{Command, Output};

use common::*;
use superx_claude_code::daemon::{self, PidFile};
use superx_claude_code::instance::{Instance, PASSWORD_ENV};

/// A home whose instance is at a port of this machine nothing listens on.
fn home() -> Root {
    let home = Root::new();
    let free = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = free.local_addr().expect("its number").port();
    let params = format!("{{\"endpoint\":\"ws://127.0.0.1:{port}\"}}");
    put(&home.0.join("params/superx.json"), params.as_bytes());
    home
}

/// The built program's `command` on `home`, with a password of its own.
fn superx_claude_code(home: &Root, command: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_superx-claude-code"))
        .arg("--home")
        .arg(&home.0)
        .args(command)
        .env(PASSWORD_ENV, common::rig::PASSWORD)
        .output()
        .expect("it ran")
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The pid file is written and removed; a pid file naming a process that is
/// not this executable is not a running adapter.
#[tokio::test]
async fn the_pid_file_is_written_and_removed_and_another_process_is_not_the_adapter() {
    let home = Root::new();
    let instance = Instance::read(&home.0).expect("instance");
    let pid = PidFile::at(instance.pid_path());
    pid.write().await.expect("written");
    // bounded-by: one pid.
    let written = std::fs::read_to_string(instance.pid_path()).expect("read");
    assert_eq!(written, std::process::id().to_string());
    let check = instance.home.clone();
    let live = tokio::task::spawn_blocking(move || daemon::live_pid(&check))
        .await
        .expect("joined");
    assert_eq!(live, None, "this test's own process is not the adapter");
    pid.remove().await.expect("removed");
    assert!(!instance.pid_path().exists());
    pid.remove()
        .await
        .expect("one that is not there is removed: a stop can come before it is written");
}

/// While another adapter holds the lock of the instance, `run` exits 1 and
/// says another is running; the lock let go, it gets as far as the database.
#[test]
fn run_is_refused_while_another_holds_the_lock() {
    let home = home();
    let lock = home
        .0
        .join("modules/adapter_claude_code/superx-claude-code.lock");
    put(&lock, b"");
    let held = std::fs::File::create(&lock).expect("the lock file");
    held.lock().expect("held as a running one holds it");
    let refused = superx_claude_code(&home, &["run", "--fresh"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        said(&refused).contains("another Claude Code adapter"),
        "{}",
        said(&refused)
    );
    drop(held);
    let ran = superx_claude_code(&home, &["run", "--fresh"]);
    assert_eq!(ran.status.code(), Some(1));
    assert!(said(&ran).contains("connect"), "{}", said(&ran));
}

/// `start` on a database that is not there says it did not start; nothing is
/// left running; and `status`, which asks no database, says it never ran.
#[test]
fn start_without_a_database_says_so_and_status_needs_none() {
    let home = home();
    let started = superx_claude_code(&home, &["start", "--fresh"]);
    assert_eq!(started.status.code(), Some(1), "{}", said(&started));
    assert_eq!(daemon::live_pid(&home.0), None);
    let status = superx_claude_code(&home, &["status"]);
    assert_eq!(status.status.code(), Some(1));
    let shown = String::from_utf8_lossy(&status.stdout).into_owned();
    assert!(
        shown.contains("the adapter has not run on this instance"),
        "{shown}"
    );
}

/// With neither positions handed over nor a run before this one, `start` and
/// `run` exit 1 and say why, before the database is reached.
#[test]
fn a_first_start_is_refused_unless_it_is_said_to_be_one() {
    let home = home();
    for command in ["start", "run"] {
        let refused = superx_claude_code(&home, &[command]);
        assert_eq!(refused.status.code(), Some(1));
        let said = said(&refused);
        assert!(said.contains("the first start on this instance"), "{said}");
        assert!(said.contains("--fresh"), "{said}");
    }
    let folder = home.0.join("modules/adapter_claude_code");
    assert!(!folder.join("logs").exists(), "nothing was run");
}
