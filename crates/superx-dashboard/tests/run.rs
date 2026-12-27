//! The built program on instances of made-up homes whose params file names a
//! port nothing listens on: never a real one.
#![cfg(test)]

use std::path::PathBuf;
use std::process::{Command, Output};

use superx_dashboard::daemon;
use superx_dashboard::instance::PASSWORD_ENV;
use superx_jeffe::value::Uuid;

/// A home, removed when it is dropped, a failed test included.
struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let name = format!("superx-dashboard-run-{}", Uuid::new_v7());
        let home = Self(std::env::temp_dir().join(name));
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        std::fs::create_dir_all(home.0.join("params")).unwrap();
        let params = format!("{{\"endpoint\":\"ws://127.0.0.1:{port}\"}}");
        std::fs::write(home.0.join("params/superx.json"), params).unwrap();
        home
    }

    fn run(&self, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_superx-dashboard"));
        command.arg("--home").arg(&self.0).args(args);
        command.env(PASSWORD_ENV, "made-up").output().unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let removed = std::fs::remove_dir_all(&self.0);
        assert!(removed.is_ok() || std::thread::panicking(), "{removed:?}");
    }
}

fn text(said: &[u8]) -> String {
    String::from_utf8_lossy(said).into_owned()
}

#[test]
fn without_a_database_it_does_not_start_and_says_why() {
    let home = Home::new();
    // What `start` runs in the background says why in its log.
    for (command, why) in [
        ("run", "connect"),
        ("start", "exited before it was running"),
    ] {
        let ran = home.run(&[command]);
        let said = text(&ran.stderr);
        assert_eq!(ran.status.code(), Some(1), "{command}: {said}");
        assert!(said.contains(why), "{command}: {said}");
    }
    assert_eq!(daemon::live(&home.0), None);
}

#[test]
fn status_and_stop_of_one_that_does_not_run_say_so() {
    let home = Home::new();
    let status = home.run(&["status"]);
    assert_eq!(status.status.code(), Some(1));
    assert_eq!(text(&status.stdout), "superx-dashboard does not run\n");
    let json = text(&home.run(&["status", "--json"]).stdout);
    let said: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(said["running"], serde_json::json!(false));
    let stopped = home.run(&["stop"]);
    let said = text(&stopped.stdout) + &text(&stopped.stderr);
    assert!(
        said.contains("not running") || said.contains("does not run"),
        "{said}"
    );
}

#[test]
fn a_second_one_is_refused_while_the_first_holds_the_lock() {
    let home = Home::new();
    let lock = home.0.join("modules/dashboard/superx-dashboard.lock");
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let held = std::fs::File::create(&lock).unwrap();
    held.lock().unwrap();
    let refused = home.run(&["run"]);
    assert_eq!(refused.status.code(), Some(1));
    let said = text(&refused.stderr);
    assert!(said.contains("another"), "{said}");
}
