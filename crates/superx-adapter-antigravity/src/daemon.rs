//! The adapter as its own process (spec step 10), as superx-recon runs
//! (its `daemon.rs` and `main.rs`, written again here, not imported):
//!
//! - `start` runs this executable again as `run` in the background, in its
//!   own process group, its output appended to its log, and waits for its
//!   pid file, which `run` writes once it is active;
//! - `stop` asks it to stop (SIGINT) and waits for it to go;
//! - `run` registers it, then [`serve`]s: a pass, then a wait, until SIGINT
//!   or SIGTERM. A pass still held by a call when the stop comes is given
//!   half of `stop`'s wait, then abandoned, so `stop` never waits on the
//!   database.

use std::future::Future;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use superx_kernel::Kernel;
use tokio::signal::unix::{signal, SignalKind};
use tokio::sync::watch;
use tracing_appender::non_blocking::WorkerGuard;

use crate::capture::{self, Capture, Outcome, Report};
use crate::instance::Instance;
use crate::params::{self, Params};
use crate::store::Store;
use crate::{registry, Error, Result, ADAPTER_NAME, EXE_NAME};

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

/// How long `run` gives a pass, and the registry's last write, once a stop
/// comes: half of `stop`'s wait.
#[must_use]
pub fn stop_bound() -> Duration {
    stop_wait() / 2
}

/// The pid in the pid file, when the process it names is alive and is this
/// executable. Blocking: it runs `ps`.
#[must_use]
pub fn live_pid(instance: &Instance) -> Option<u32> {
    let pid: u32 = std::fs::read_to_string(instance.pid_path())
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
    if let Some(pid) = live_pid(instance) {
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
        if let Some(pid) = live_pid(instance) {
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

/// Ask the running adapter to stop, and wait for it to go. A command of its
/// own, outside any runtime.
///
/// # Errors
///
/// A signal that could not be sent, or a process still running after the
/// wait.
pub fn stop(instance: &Instance) -> Result<String> {
    let Some(pid) = live_pid(instance) else {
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
    if let Some(pid) = live_pid(instance) {
        return Err(Error::Command(format!(
            "already running (pid {pid}): `{EXE_NAME} stop` first"
        )));
    }
    Ok(superx_kernel::logging::init_with_filter(
        &instance.log_dir(),
        &instance.log_filter,
    )?)
}

/// The pid file, written once it is active and removed when it stops.
pub struct PidFile(std::path::PathBuf);

impl PidFile {
    /// Write this process's pid.
    ///
    /// # Errors
    ///
    /// The pid file's path and why it could not be written.
    pub async fn write(instance: &Instance) -> Result<Self> {
        let path = instance.pid_path();
        if let Some(parent) = path.parent() {
            tokio::fs::create_dir_all(parent)
                .await
                .map_err(|source| Error::Io {
                    path: parent.to_path_buf(),
                    source,
                })?;
        }
        tokio::fs::write(&path, std::process::id().to_string())
            .await
            .map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })?;
        Ok(Self(path))
    }

    /// Remove it; a pid file that cannot be removed is logged.
    pub async fn remove(self) {
        if let Err(e) = tokio::fs::remove_file(&self.0).await {
            tracing::warn!(target: ADAPTER_NAME, error = %e, file = %self.0.display(), "pid file not removed");
        }
    }
}

/// The process itself, in the order the kernel's boot starts a module:
/// registered and starting; active; served until asked to stop; then
/// stopped. A stop that comes while it starts ends it there.
///
/// # Errors
///
/// The stop signals cannot be watched, the substrate cannot be reached, or
/// it could not start.
pub async fn run(instance: &Instance) -> Result<()> {
    let (asked, stop) = watch::channel(false);
    let signals = tokio::spawn(stop_on_signal(asked));
    let ran = run_until(instance, stop).await;
    signals.abort();
    ran
}

async fn run_until(instance: &Instance, mut stop: watch::Receiver<bool>) -> Result<()> {
    let started = Instant::now();
    let limit = params::fallback(None).params.call_limit();
    log_starting(instance);
    let Some(kernel) = unless_stopped(&mut stop, instance.connect(limit)).await else {
        log_stopped("a stop came before it reached the substrate");
        return Ok(());
    };
    let kernel = kernel?;
    let Some(up) = unless_stopped(&mut stop, start_up(&kernel, instance, started)).await else {
        log_stopped("a stop came while it started");
        told(registry::stopped(&kernel, stop_bound()).await, "stopped");
        return Ok(());
    };
    let (mut capture, pid) = match up {
        Ok(up) => up,
        Err(why) => {
            log_not_started(&why);
            told(
                registry::failed(&kernel, &why.to_string(), limit).await,
                "failed",
            );
            return Err(why);
        }
    };
    log_running(instance, started.elapsed());
    let clock = move || started.elapsed();
    let ended = serve(&mut capture, &kernel, stop, stop_bound(), &clock).await;
    told(registry::stopped(&kernel, stop_bound()).await, "stopped");
    pid.remove().await;
    log_stopped(match ended {
        Ending::Stopped => "asked to stop",
        Ending::Abandoned => "asked to stop; a pass held by a call was abandoned",
    });
    Ok(())
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_starting(instance: &Instance) {
    tracing::info!(target: ADAPTER_NAME, home = %instance.home.display(), "starting");
}

fn log_running(instance: &Instance, startup: Duration) {
    tracing::info!(target: ADAPTER_NAME, home = %instance.home.display(), startup_ms = startup.as_millis(), "running");
}

fn log_stopped(why: &str) {
    tracing::info!(target: ADAPTER_NAME, why, "stopped");
}

fn log_not_started(why: &Error) {
    tracing::error!(target: ADAPTER_NAME, error = %why, "not started; the registry is told it failed and the process exits 1");
}

fn log_abandoned(conversation: Option<&str>, bound: Duration) {
    tracing::warn!(target: ADAPTER_NAME, conversation = conversation.unwrap_or(""), bound_ms = bound.as_millis(), "a pass still held by a call at the stop is abandoned; lines it wrote without a cursor are read again at the next start");
}

fn log_failed_whole(e: &Error, wait: Duration) {
    tracing::warn!(target: ADAPTER_NAME, error = %e, retry_in_secs = wait.as_secs(), "the pass failed whole; nothing is recorded; the next pass runs after retry_in_secs");
}

/// Registered and starting, the agent and the cursor type made, active,
/// and its pid file written.
async fn start_up(
    kernel: &Kernel,
    instance: &Instance,
    started: Instant,
) -> Result<(Capture, PidFile)> {
    let capture = Capture::begin(kernel).await?;
    let startup_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    registry::active(kernel, startup_ms, capture.params().call_limit()).await?;
    Ok((capture, PidFile::write(instance).await?))
}

/// How a pass ended, for the wait after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It ran; `more` when it moved an offset and left bytes unread.
    Ran {
        /// Whether it left bytes a pass at once would take.
        more: bool,
    },
    /// The adapter is switched off.
    Disabled,
    /// `attr_antigravity_poll_secs` is 0.
    Paused,
    /// It failed whole; the wait it failed after, when the pass before
    /// failed whole too.
    Failed {
        /// The wait after the pass before, when that one failed whole too.
        before: Option<Duration>,
    },
}

impl Ended {
    fn of(report: &Report) -> Self {
        match report.outcome {
            Outcome::Ran => Self::Ran { more: report.more },
            Outcome::Disabled => Self::Disabled,
            Outcome::Paused => Self::Paused,
        }
    }
}

/// The wait after a pass (spec step 10), in one place: the catch-up pause
/// after a pass that left bytes unread, the only wait that may be zero;
/// else never less than a second.
#[must_use]
pub fn wait_after(ended: Ended, p: &Params) -> Duration {
    let floor = capture::MIN_WAIT;
    match ended {
        Ended::Ran { more: true } => Duration::from_millis(p.catchup_pause_ms),
        Ended::Ran { more: false } => Duration::from_secs(p.poll_secs).max(floor),
        Ended::Disabled if p.poll_secs > 0 => Duration::from_secs(p.poll_secs),
        Ended::Disabled | Ended::Paused => p.call_limit().max(floor),
        Ended::Failed { before } => capture::retry_wait(before, p),
    }
}

/// Why [`serve`] returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// A stop came during a wait, or a pass ended at it.
    Stopped,
    /// A stop came while a pass was held by a call that did not answer
    /// inside the bound: the pass was abandoned.
    Abandoned,
}

/// The loop: a pass at `clock()`, then the wait after it, until `stop`. A
/// stop during the wait ends it at once; during a pass, the pass ends at its
/// next line, and is given `bound` before it is abandoned.
pub async fn serve(
    capture: &mut Capture,
    store: &dyn Store,
    mut stop: watch::Receiver<bool>,
    bound: Duration,
    clock: &dyn Fn() -> Duration,
) -> Ending {
    let mut failing: Option<Duration> = None;
    // bounded-by: the stop, which ends every wait and every pass.
    loop {
        if *stop.borrow() {
            return Ending::Stopped;
        }
        let started = clock();
        let Some(passed) = bounded_pass(capture, store, started, &mut stop, bound).await else {
            log_abandoned(capture.in_flight(), bound);
            return Ending::Abandoned;
        };
        let ended = match &passed {
            Ok(report) => {
                capture::log_pass(report, clock().saturating_sub(started));
                Ended::of(report)
            }
            Err(_) => Ended::Failed { before: failing },
        };
        let wait = wait_after(ended, capture.params());
        failing = None;
        if let Err(e) = &passed {
            log_failed_whole(e, wait);
            failing = Some(wait);
        }
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            _ = stop.wait_for(|stopped| *stopped) => return Ending::Stopped,
        }
    }
}

/// One pass, raced against the stop: `None` when it was still running
/// `bound` after the stop came.
async fn bounded_pass(
    capture: &mut Capture,
    store: &dyn Store,
    now: Duration,
    stop: &mut watch::Receiver<bool>,
    bound: Duration,
) -> Option<Result<Report>> {
    let watching = stop.clone();
    let pass = capture.pass(store, now, &watching);
    tokio::pin!(pass);
    tokio::select! {
        passed = &mut pass => Some(passed),
        _ = stop.wait_for(|stopped| *stopped) => tokio::time::timeout(bound, &mut pass).await.ok(),
    }
}

/// A registry write that did not go through is logged; the process goes on.
fn told(result: Result<()>, what: &str) {
    if let Err(e) = result {
        log_untold(&e, what);
    }
}

fn log_untold(e: &Error, state: &str) {
    tracing::warn!(target: ADAPTER_NAME, error = %e, state, "the registry was not told the adapter's state; status reads the pid file, as before");
}

/// `step`, unless a stop comes first: then `None`.
async fn unless_stopped<T>(
    stop: &mut watch::Receiver<bool>,
    step: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        out = step => Some(out),
        _ = stop.wait_for(|stopped| *stopped) => None,
    }
}

/// Sends the stop on SIGINT (`stop`, ctrl-c) or SIGTERM. Owned by `run`,
/// which aborts it when it returns.
async fn stop_on_signal(asked: watch::Sender<bool>) {
    let (Ok(mut interrupt), Ok(mut terminate)) = (
        signal(SignalKind::interrupt()),
        signal(SignalKind::terminate()),
    ) else {
        tracing::error!(target: ADAPTER_NAME, "the stop signals cannot be watched: stopping");
        asked.send_replace(true);
        return;
    };
    tokio::select! {
        _ = interrupt.recv() => {}
        _ = terminate.recv() => {}
    }
    asked.send_replace(true);
    // The sender lives until `run` aborts this task, so no pass sees it gone.
    std::future::pending::<()>().await;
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

    fn with(poll_secs: u64) -> Params {
        Params {
            poll_secs,
            ..params::fallback(None).params
        }
    }

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn the_wait_after_every_way_a_pass_can_go_with_the_poll_at_zero_and_at_five() {
        let ways = [
            Ended::Ran { more: true },
            Ended::Ran { more: false },
            Ended::Disabled,
            Ended::Paused,
            Ended::Failed { before: None },
            Ended::Failed {
                before: Some(S(40)),
            },
        ];
        // skill-allow: §9-duration — the catch-up pause's fallback, a test's expected wait
        let pause = Duration::from_millis(100);
        let five: Vec<Duration> = ways.iter().map(|&w| wait_after(w, &with(5))).collect();
        assert_eq!(five, [pause, S(5), S(5), S(120), S(5), S(80)]);
        let zero: Vec<Duration> = ways.iter().map(|&w| wait_after(w, &with(0))).collect();
        assert_eq!(zero, [pause, S(1), S(120), S(120), S(1), S(80)]);
        for (i, w) in five.iter().chain(&zero).enumerate() {
            assert!(
                i % ways.len() == 0 || *w >= S(1),
                "only the catch-up pause is under a second: way {i}"
            );
        }
    }

    #[test]
    fn the_catch_up_pause_is_the_only_wait_that_may_be_zero() {
        let p = Params {
            catchup_pause_ms: 0,
            ..with(0)
        };
        assert_eq!(wait_after(Ended::Ran { more: true }, &p), Duration::ZERO);
        for way in [
            Ended::Ran { more: false },
            Ended::Disabled,
            Ended::Paused,
            Ended::Failed { before: None },
        ] {
            assert!(wait_after(way, &p) >= S(1), "{way:?}");
        }
    }

    #[test]
    fn passes_that_keep_failing_whole_wait_twice_as_long_up_to_the_most_and_no_further() {
        let p = Params {
            retry_max_secs: 60,
            ..with(5)
        };
        let mut before = None;
        let mut waits = Vec::new();
        for _ in 0..7 {
            let w = wait_after(Ended::Failed { before }, &p);
            waits.push(w.as_secs());
            before = Some(w);
        }
        assert_eq!(waits, [5, 10, 20, 40, 60, 60, 60]);
    }
}
