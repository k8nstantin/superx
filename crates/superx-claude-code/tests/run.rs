//! Tests of the pid file and of the built program, on instances of made-up
//! homes whose params file names a port nothing listens on: never a real one.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use std::process::{Command, Output};

use common::rig::Rig;
use common::*;
use superx_claude_code::daemon::{self, PidFile};
use superx_claude_code::instance::{Instance, PASSWORD_ENV};
use superx_claude_code::params::{self, POLL_SECS_PARAM, ROOT_PARAM, SWITCH};
use superx_claude_code::settings::{self, Ask};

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
    let refused = superx_claude_code(&home, &["run"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        said(&refused).contains("another Claude Code adapter"),
        "{}",
        said(&refused)
    );
    drop(held);
    let ran = superx_claude_code(&home, &["run"]);
    assert_eq!(ran.status.code(), Some(1));
    assert!(said(&ran).contains("connect"), "{}", said(&ran));
}

/// `start` on a database that is not there says it did not start; nothing is
/// left running; and `status`, which asks no database, says it never ran.
#[test]
fn start_without_a_database_says_so_and_status_needs_none() {
    let home = home();
    let started = superx_claude_code(&home, &["start"]);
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

/// A parameter is its fallback until it is set, and what was set after; the
/// switch is one of them. A new start of the
/// adapter reads what was set.
#[tokio::test]
async fn a_parameter_is_shown_then_set_then_shown_as_set() {
    let rig = Rig::in_memory().await;
    let kernel = rig.connected().await;
    let get = |name: &str| Ask::Get {
        name: name.to_string(),
    };
    let shown = settings::answer(&kernel, &get(POLL_SECS_PARAM), None).await;
    assert_eq!(
        shown.expect("shown"),
        format!("{POLL_SECS_PARAM} = 2 (not set: its fallback)\n")
    );
    for (name, value) in [
        (POLL_SECS_PARAM, "60"),
        (ROOT_PARAM, "\"/a/root\""),
        (SWITCH, "\"disabled\""),
    ] {
        let set = set(name, value);
        let given = settings::given(&set).expect("of its shape");
        let said = settings::answer(&kernel, &set, given).await.expect("set");
        assert_eq!(said, format!("{name} = {value}\n"));
        let said = settings::answer(&kernel, &get(name), None).await;
        assert_eq!(said.expect("shown"), format!("{name} = {value}\n"));
    }
    let capture = rig.begin_as_it_is().await;
    let (resolved, on) = params::resolve(&kernel, capture.entity())
        .await
        .expect("read");
    assert_eq!(resolved.params.poll_secs, 60);
    assert!(!on, "the switch is off");
}

/// Registering writes the switch as `enabled`: that is what is shown.
#[tokio::test]
async fn the_switch_is_enabled_until_it_is_turned_off() {
    let rig = Rig::in_memory().await;
    let kernel = rig.connected().await;
    let ask = Ask::Get {
        name: SWITCH.to_string(),
    };
    let shown = settings::answer(&kernel, &ask, None).await.expect("shown");
    assert_eq!(shown, format!("{SWITCH} = \"enabled\"\n"));
}

/// A name there is none of, a value that is not JSON and one of the wrong
/// shape are each refused before a call is made, and say what is wanted.
#[test]
fn what_cannot_be_set_is_refused_by_name() {
    for (name, value, says) in [
        ("attr_nobody", "1", "no parameter is named attr_nobody"),
        (POLL_SECS_PARAM, "sixty", "is not JSON"),
        (POLL_SECS_PARAM, "\"60\"", "nothing was set"),
        (POLL_SECS_PARAM, "-1", "nothing was set"),
        (ROOT_PARAM, "7", "nothing was set"),
        (SWITCH, "\"off\"", "the adapter's switch"),
    ] {
        let refused = settings::given(&set(name, value)).expect_err("refused");
        assert!(
            refused.to_string().contains(says),
            "{name} {value}: {refused}"
        );
    }
    let unknown = Ask::Get {
        name: "attr_nobody".to_string(),
    };
    assert!(settings::given(&unknown).is_err());
}

fn set(name: &str, value: &str) -> Ask {
    Ask::Set {
        name: name.to_string(),
        value: value.to_string(),
    }
}

/// The built program's `param` refuses a wrong value before it looks for the
/// database, and says so when a right one cannot reach it.
#[test]
fn param_exits_1_on_a_wrong_value_and_without_a_database() {
    let home = home();
    let wrong = superx_claude_code(&home, &["param", "set", POLL_SECS_PARAM, "sixty"]);
    assert_eq!(wrong.status.code(), Some(1));
    assert!(said(&wrong).contains("is not JSON"), "{}", said(&wrong));
    let unreached = superx_claude_code(&home, &["param", "get", POLL_SECS_PARAM]);
    assert_eq!(unreached.status.code(), Some(1));
    assert!(said(&unreached).contains("connect"), "{}", said(&unreached));
}
