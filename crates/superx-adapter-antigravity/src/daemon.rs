//! The adapter's process seen from outside (spec step 10), as superx-recon
//! keeps its own (its `daemon.rs`, written again here, not imported):
//!
//! - `start` runs this executable again as `run` in the background, in its
//!   own process group, its output appended to its log, and waits for its
//!   pid file, which `run` writes once it is active;
//! - `stop` asks it to stop (SIGINT) and waits for it to go.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use tracing_appender::non_blocking::WorkerGuard;

use crate::instance::{pid_path, Instance};
use crate::{Error, Result, EXE_NAME};

/// How long `start` waits for the process to write its pid file, and `stop`
/// for it to exit, in 200 ms polls.
const WAIT_POLLS: u32 = 150; // skill-allow: §9-const — start/stop poll bound, 30 s, as superx-recon's
const POLL: Duration = Duration::from_millis(200); // skill-allow: §9-duration — start/stop poll cadence, as superx-recon's

/// The most of a process's name Linux keeps (`TASK_COMM_LEN` less its NUL,
/// proc(5)): its `ps` cuts a longer name to this. macOS's `ps` prints the
/// whole path.
const LINUX_NAME_LEN: usize = 15; // skill-allow: §9-const — Linux's own process-name limit, not a policy tunable

/// How long `stop` waits for the process to exit.
#[must_use]
pub fn stop_wait() -> Duration {
    POLL * WAIT_POLLS
}

/// The pid in the pid file of the adapter of the instance at `home`, when
/// the process it names is alive and is this executable. Blocking: it runs
/// `ps`.
#[must_use]
pub fn live_pid(home: &Path) -> Option<u32> {
    // bounded-by: the pid file `run` wrote, a number.
    let pid: u32 = std::fs::read_to_string(pid_path(home))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    is_ours(pid).then_some(pid)
}

/// Whether the name `ps` prints for a process is this executable's: the
/// whole name, or as much of it as Linux keeps.
#[must_use]
pub fn names_this_executable(name: &str) -> bool {
    name == EXE_NAME || (name.len() == LINUX_NAME_LEN && EXE_NAME.starts_with(name))
}

/// Whether a pid is a running `superx-adapter-antigravity`. A process that
/// died without removing its pid file leaves a pid the system may have given
/// to another program since: `stop` never signals that one. One that has
/// exited and is not yet reaped (state `Z`) is not running either.
fn is_ours(pid: u32) -> bool {
    let out = Command::new("ps")
        .arg("-p")
        .arg(pid.to_string())
        .arg("-o")
        .arg("stat=")
        .arg("-o")
        .arg("comm=")
        .stderr(Stdio::null())
        .output();
    let Some(line) = out
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
    else {
        return false;
    };
    let line = line.trim();
    let (state, comm) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    !state.starts_with('Z')
        && Path::new(comm.trim())
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(names_this_executable)
}

/// Start the adapter in the background, unless it is already running. A
/// command of its own, outside any runtime.
///
/// # Errors
///
/// What kept it from starting: a log it cannot open, a spawn that failed, or
/// a process that exited before it wrote its pid file.
pub fn start(instance: &Instance, exe: &Path) -> Result<String> {
    if let Some(pid) = live_pid(&instance.home) {
        return Ok(format!("{EXE_NAME} is already running (pid {pid})\n"));
    }
    let logs = instance.log_dir();
    std::fs::create_dir_all(&logs).map_err(|source| Error::Io {
        path: logs.clone(),
        source,
    })?;
    let log_path = logs.join(format!("{EXE_NAME}.out"));
    let open = || {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|source| Error::Io {
                path: log_path.clone(),
                source,
            })
    };
    let mut command = Command::new(exe);
    command
        .arg("--home")
        .arg(&instance.home)
        .arg("run")
        .stdin(Stdio::null())
        .stdout(open()?)
        .stderr(open()?);
    // Its own process group: a ctrl-c or a hangup at the terminal that
    // started it never reaches it.
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .spawn()
        .map_err(|e| Error::Command(format!("spawn {}: {e}", exe.display())))?;
    for _ in 0..WAIT_POLLS {
        if let Some(pid) = live_pid(&instance.home) {
            return Ok(format!(
                "{EXE_NAME} running in the background (pid {pid}), its log in {}\n",
                logs.display()
            ));
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(Error::Command(format!(
                "{EXE_NAME} exited before it was running ({status}): see {}",
                log_path.display()
            )));
        }
        std::thread::sleep(POLL); // sync-context: start is a command of its own, run outside any runtime
    }
    Err(Error::Command(format!(
        "{EXE_NAME} did not report running: see {}",
        log_path.display()
    )))
}

/// Ask the running adapter of the instance at `home` to stop, and wait for it to go. A command of its
/// own, outside any runtime.
///
/// # Errors
///
/// A signal that could not be sent, or a process still running after the
/// wait.
pub fn stop(home: &Path) -> Result<String> {
    let Some(pid) = live_pid(home) else {
        return Ok(format!("{EXE_NAME} is not running\n"));
    };
    let sent = Command::new("kill")
        .arg("-INT")
        .arg(pid.to_string())
        .status()
        .is_ok_and(|s| s.success());
    if !sent {
        return Err(Error::Command(format!("could not signal pid {pid}")));
    }
    for _ in 0..WAIT_POLLS {
        if !is_ours(pid) {
            return Ok(format!("{EXE_NAME} stopped (pid {pid})\n"));
        }
        std::thread::sleep(POLL); // sync-context: stop is a command of its own, run outside any runtime
    }
    Err(Error::Command(format!(
        "{EXE_NAME} (pid {pid}) is still stopping: check `{EXE_NAME} status` shortly"
    )))
}

/// What `run` needs before its runtime: it refuses while its pid file names
/// a live one, then opens its log. The guard keeps the log open.
///
/// # Errors
///
/// It is already running, or its log cannot be opened.
pub fn prepare(instance: &Instance) -> Result<WorkerGuard> {
    if let Some(pid) = live_pid(&instance.home) {
        return Err(Error::Command(format!(
            "already running (pid {pid}): `{EXE_NAME} stop` first"
        )));
    }
    Ok(superx_kernel::logging::init_with_filter(
        &instance.log_dir(),
        &instance.log_filter,
    )?)
}

/// The pid file, written once the adapter is active and removed when it
/// stops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PidFile(PathBuf);

impl PidFile {
    /// The pid file at `path`, written or not.
    #[must_use]
    pub fn at(path: PathBuf) -> Self {
        Self(path)
    }

    fn failed(&self, source: std::io::Error) -> Error {
        Error::Io {
            path: self.0.clone(),
            source,
        }
    }

    /// Write this process's pid, the file's folder made.
    ///
    /// # Errors
    ///
    /// The pid file's path and why it could not be written.
    pub async fn write(&self) -> Result<()> {
        if let Some(folder) = self.0.parent() {
            let made = tokio::fs::create_dir_all(folder).await;
            made.map_err(|e| self.failed(e))?;
        }
        let written = tokio::fs::write(&self.0, std::process::id().to_string()).await;
        written.map_err(|e| self.failed(e))
    }

    /// Remove it; one that is not there is removed.
    ///
    /// # Errors
    ///
    /// The pid file's path and why it could not be removed.
    pub async fn remove(&self) -> Result<()> {
        match tokio::fs::remove_file(&self.0).await {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(self.failed(e)),
            Ok(()) | Err(_) => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_this_executable_accepts_its_own_name_and_refuses_every_other() {
        assert!(names_this_executable("superx-adapter-antigravity"));
        assert!(
            names_this_executable("superx-adapter-"),
            "as much as Linux keeps"
        );
        for other in [
            "superx-recon",
            "superx",
            "superx-adapter-antigravity2",
            "superx-adapter",
            "",
        ] {
            assert!(!names_this_executable(other), "{other}");
        }
    }
}
