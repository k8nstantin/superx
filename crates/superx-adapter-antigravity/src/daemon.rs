//! The adapter as its own process, as superx-recon runs (its
//! `daemon.rs` and `main.rs`, written again here, not imported):
//!
//! - `start` runs this executable again as `run` in the background, in its
//!   own process group, its output appended to its log, and waits for its
//!   pid file, which `run` writes once it is active;
//! - `stop` asks it to stop (SIGINT) and waits for it to go;
//! - `run` registers it, then loops: a pass, then a wait of
//!   `attr_antigravity_poll_secs`, until SIGINT or SIGTERM. It refuses to
//!   start while its pid file names a live one.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tokio::signal::unix::{signal, Signal, SignalKind};
use tokio::sync::watch;

use crate::capture::{Capture, Outcome};
use crate::instance::Instance;
use crate::{params, registry, Error, Result, ADAPTER_NAME, EXE_NAME};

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

/// The pid in the pid file, when the process it names is alive and is this
/// executable.
#[must_use]
pub fn live_pid(instance: &Instance) -> Option<u32> {
    let pid: u32 = std::fs::read_to_string(instance.pid_path()).ok()?.trim().parse().ok()?;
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
    Command::new("ps")
        .arg("-p")
        .arg(pid.to_string())
        .arg("-o")
        .arg("stat=")
        .arg("-o")
        .arg("comm=")
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .is_some_and(|line| {
            let line = line.trim();
            let (state, comm) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            !state.starts_with('Z')
                && Path::new(comm.trim()).file_name().and_then(|name| name.to_str()).is_some_and(names_this_executable)
        })
}

/// Start the adapter in the background, unless it is already running.
///
/// # Errors
///
/// What kept it from starting: a log it cannot open, a spawn that failed, or
/// a process that exited before it wrote its pid file.
pub fn start(instance: &Instance, exe: &Path) -> Result<String> {
    if let Some(pid) = live_pid(instance) {
        return Ok(format!("{EXE_NAME} is already running (pid {pid})\n"));
    }
    let logs = instance.log_dir();
    std::fs::create_dir_all(&logs).map_err(|source| Error::Io { path: logs.clone(), source })?;
    let log_path = logs.join(format!("{EXE_NAME}.out"));
    let open = || {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
            .map_err(|source| Error::Io { path: log_path.clone(), source })
    };
    let mut command = Command::new(exe);
    command.arg("--home").arg(&instance.home).arg("run").stdin(Stdio::null()).stdout(open()?).stderr(open()?);
    // Its own process group: a ctrl-c or a hangup at the terminal that
    // started it never reaches it.
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    let mut child = command.spawn().map_err(|e| Error::Command(format!("spawn {}: {e}", exe.display())))?;
    for _ in 0..WAIT_POLLS {
        if let Some(pid) = live_pid(instance) {
            return Ok(format!("{EXE_NAME} running in the background (pid {pid}), its log in {}\n", logs.display()));
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(Error::Command(format!("{EXE_NAME} exited before it was running ({status}): see {}", log_path.display())));
        }
        std::thread::sleep(POLL);
    }
    Err(Error::Command(format!("{EXE_NAME} did not report running: see {}", log_path.display())))
}

/// Ask the running adapter to stop, and wait for it to go.
///
/// # Errors
///
/// A signal that could not be sent, or a process still running after the
/// wait.
pub fn stop(instance: &Instance) -> Result<String> {
    let Some(pid) = live_pid(instance) else {
        return Ok(format!("{EXE_NAME} is not running\n"));
    };
    let sent = Command::new("kill").arg("-INT").arg(pid.to_string()).status().is_ok_and(|s| s.success());
    if !sent {
        return Err(Error::Command(format!("could not signal pid {pid}")));
    }
    for _ in 0..WAIT_POLLS {
        if !is_ours(pid) {
            return Ok(format!("{EXE_NAME} stopped (pid {pid})\n"));
        }
        std::thread::sleep(POLL);
    }
    Err(Error::Command(format!("{EXE_NAME} (pid {pid}) is still stopping: check `{EXE_NAME} status` shortly")))
}

/// Own the pid file while running: written now, removed when dropped.
pub struct PidFile(std::path::PathBuf);

impl PidFile {
    /// Write this process's pid.
    ///
    /// # Errors
    ///
    /// The pid file's path and why it could not be written.
    pub fn write(instance: &Instance) -> Result<Self> {
        let path = instance.pid_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| Error::Io { path: parent.to_path_buf(), source })?;
        }
        std::fs::write(&path, std::process::id().to_string()).map_err(|source| Error::Io { path: path.clone(), source })?;
        Ok(Self(path))
    }
}

impl Drop for PidFile {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(&self.0) {
            tracing::warn!(target: ADAPTER_NAME, error = %e, path = %self.0.display(), "pid file not removed");
        }
    }
}

/// The process itself, in the order the kernel's boot starts a module:
/// registered and starting; active; a pass, then a wait, until asked to
/// stop; then stopped. A stop that comes while it starts ends it there.
///
/// # Errors
///
/// It is already running, its log cannot be opened, the stop signals cannot
/// be watched, the substrate cannot be reached, or it could not start.
pub async fn run(instance: &Instance) -> Result<()> {
    if let Some(pid) = live_pid(instance) {
        return Err(Error::Command(format!("already running (pid {pid}): `{EXE_NAME} stop` first")));
    }
    let _log = superx_kernel::logging::init_with_filter(&instance.log_dir(), &instance.log_filter)?;
    // Listening for the stop signals before anything says it runs: once a
    // listener exists, a signal no longer ends the process by itself, so
    // every step of the start is raced against it.
    let interrupt = signal(SignalKind::interrupt()).map_err(|e| Error::Command(format!("SIGINT cannot be watched: {e}")))?;
    let terminate = signal(SignalKind::terminate()).map_err(|e| Error::Command(format!("SIGTERM cannot be watched: {e}")))?;
    let mut stop = Box::pin(stop_signal(interrupt, terminate));
    let mut capture = Capture::new();
    let limit = Duration::from_secs(capture.params().call_secs);
    let Some(kernel) = unless_stopped(&mut stop, instance.connect(limit)).await else {
        tracing::info!(target: ADAPTER_NAME, "stopped before it reached the substrate");
        return Ok(());
    };
    let kernel = kernel?;
    let started = Instant::now();
    let up = unless_stopped(&mut stop, async {
        registry::starting(&kernel).await?;
        let startup_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        registry::active(&kernel, startup_ms).await?;
        PidFile::write(instance)
    })
    .await;
    let _pid = match up {
        Some(Ok(pid)) => pid,
        Some(Err(why)) => {
            tracing::error!(target: ADAPTER_NAME, %why, "not started");
            told(registry::failed(&kernel, &why.to_string()).await, "failed");
            return Err(why);
        }
        None => {
            tracing::info!(target: ADAPTER_NAME, "stopped while starting");
            told(registry::stopped(&kernel).await, "stopped");
            return Ok(());
        }
    };
    tracing::info!(target: ADAPTER_NAME, "running");
    let (asked, mut watched) = watch::channel(false);
    let stopping = tokio::spawn(async move {
        stop.await;
        asked.send_replace(true);
        // The sender lives until the process ends, so no pass sees it gone.
        std::future::pending::<()>().await;
    });
    while !*watched.borrow() {
        let wait = match capture.pass(&kernel, &kernel, &watched).await {
            Ok(report) => {
                if report.lines > 0 || !report.failed.is_empty() {
                    tracing::info!(target: ADAPTER_NAME, lines = report.lines, failed = report.failed.len(), "pass");
                }
                wait_after(&report.outcome, report.more, capture.params())
            }
            Err(e) => {
                tracing::warn!(target: ADAPTER_NAME, error = %e, "the pass failed; the next one starts from the saved positions");
                wait_after(&Outcome::Ran, false, capture.params())
            }
        };
        if wait.is_zero() {
            continue;
        }
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            _ = watched.changed() => {}
        }
    }
    stopping.abort();
    told(registry::stopped(&kernel).await, "stopped");
    tracing::info!(target: ADAPTER_NAME, "stopped");
    Ok(())
}

/// How long to wait before the next pass: none when a transcript was left
/// with bytes to take; `attr_antigravity_call_secs` while paused, so the
/// parameters are read again; else `attr_antigravity_poll_secs`.
fn wait_after(outcome: &Outcome, more: bool, params: &params::Params) -> Duration {
    match outcome {
        Outcome::Ran if more => Duration::ZERO,
        Outcome::Paused => Duration::from_secs(params.call_secs),
        Outcome::Ran | Outcome::Disabled => Duration::from_secs(params.poll_secs),
    }
}

/// A registry write that did not go through is logged; the process goes on.
fn told(result: superx_kernel::Result<()>, what: &str) {
    if let Err(e) = result {
        tracing::warn!(target: ADAPTER_NAME, error = %e, "the registry was not told it {what}");
    }
}

/// `step`, unless a stop signal comes first: then `None`.
async fn unless_stopped<T, S: Future<Output = ()>>(stop: &mut Pin<Box<S>>, step: impl Future<Output = T>) -> Option<T> {
    tokio::select! {
        out = step => Some(out),
        () = stop.as_mut() => None,
    }
}

/// Resolves on SIGINT (`stop`, ctrl-c) or SIGTERM.
async fn stop_signal(mut interrupt: Signal, mut terminate: Signal) {
    tokio::select! {
        _ = interrupt.recv() => {}
        _ = terminate.recv() => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_this_executable_accepts_its_own_name_and_refuses_every_other() {
        assert!(names_this_executable("superx-adapter-antigravity"));
        assert!(names_this_executable("superx-adapter-"), "as much as Linux keeps");
        for other in ["superx-recon", "superx", "superx-adapter-antigravity2", "superx-adapter", ""] {
            assert!(!names_this_executable(other), "{other}");
        }
    }

    #[test]
    fn it_waits_the_poll_after_a_pass_none_with_bytes_left_and_the_call_limit_while_paused() {
        let p = params::fallback(None).params;
        assert_eq!(wait_after(&Outcome::Ran, false, &p), Duration::from_secs(p.poll_secs));
        assert_eq!(wait_after(&Outcome::Ran, true, &p), Duration::ZERO);
        assert_eq!(wait_after(&Outcome::Disabled, true, &p), Duration::from_secs(p.poll_secs));
        assert_eq!(wait_after(&Outcome::Paused, false, &p), Duration::from_secs(p.call_secs));
    }
}
