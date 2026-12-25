//! The adapter's process seen from outside:
//!
//! - `start` runs this executable again as `run` in the background, in its
//!   own process group, its output appended to its log, and waits for its
//!   pid file, which `run` writes once it is active; a process that has not
//!   written it by then is ended, never left to become active unseen;
//! - `run` holds a lock for as long as it lives, so there is never a second;
//! - `stop` asks it to stop (SIGINT) and waits for it to go.

use std::fs::{File, TryLockError};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use superx_jeffe::log::{self, Log};

use crate::instance::{carry_path, lock_path, pid_path, state_path, Instance};
use crate::{Error, Result, ADAPTER_NAME, EXE_NAME};

/// How long `start` waits for the process to write its pid file, and `stop`
/// for it to exit, in 200 ms polls.
const WAIT_POLLS: u32 = 150; // skill-allow: §9-const — start/stop poll bound, 30 s
const POLL: Duration = Duration::from_millis(200); // skill-allow: §9-duration — start/stop poll cadence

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

/// Whether a pid is a running `superx-claude-code`. A process that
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

/// What a start does on an instance this adapter never ran on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstStart {
    /// It goes on only when positions were handed over.
    HandedOver,
    /// It goes on: what has no position is read from its first line.
    Fresh,
}

/// The option that says [`FirstStart::Fresh`].
const FRESH: &str = "--fresh";

/// Whether the adapter may start on the instance at `home`: it ran there
/// before, or positions were handed over, or `first` says to go on without.
/// Else every line another capture wrote there would be written again.
///
/// # Errors
///
/// It may not, or its folder cannot be looked at.
pub fn may_start(home: &Path, first: FirstStart) -> Result<()> {
    if first == FirstStart::Fresh {
        return Ok(());
    }
    let (carry, state) = (carry_path(home), state_path(home));
    for path in [&carry, &state] {
        let there = path.try_exists().map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })?;
        if there {
            return Ok(());
        }
    }
    Err(Error::Command(format!(
        "the first start on this instance: there is neither {} nor {}. Where another program captured Claude Code before, its positions are handed over first (examples/handover.rs), or every line is written again. `{EXE_NAME} start {FRESH}` goes on without: a position that is in the database holds, and what has none is read from its first line",
        carry.display(),
        state.display()
    )))
}

/// Start the adapter in the background, unless it is already running. A
/// command of its own, outside any runtime.
///
/// # Errors
///
/// It may not start ([`may_start`]), or what kept it from starting: a log it cannot open, a spawn that failed, or
/// a process that exited, or was ended, before it wrote its pid file.
pub fn start(instance: &Instance, exe: &Path, first: FirstStart) -> Result<String> {
    if let Some(pid) = live_pid(&instance.home) {
        return Ok(format!("{EXE_NAME} is already running (pid {pid})\n"));
    }
    may_start(&instance.home, first)?;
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
        .args((first == FirstStart::Fresh).then_some(FRESH))
        .stdin(Stdio::null())
        .stdout(open()?)
        .stderr(open()?);
    // Its own process group: a ctrl-c or a hangup at the terminal that
    // started it never reaches it.
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .spawn()
        .map_err(|e| Error::Command(format!("spawn {}: {e}", exe.display())))?;
    let see = log_path.display();
    match started(&mut child, WAIT_POLLS, &|| live_pid(&instance.home)) {
        Started::Running(pid) => Ok(format!(
            "{EXE_NAME} running in the background (pid {pid}), its log in {}\n",
            logs.display()
        )),
        Started::Exited(how) => Err(Error::Command(format!(
            "{EXE_NAME} exited before it was running ({how}): see {see}"
        ))),
        Started::Ended => Err(Error::Command(format!(
            "{EXE_NAME} was not running after {} s and was ended; it captured nothing: see {see}",
            stop_wait().as_secs()
        ))),
        Started::NotEnded(e) => Err(Error::Command(format!(
            "{EXE_NAME} (pid {}) was not running after {} s and could not be ended ({e}): see {see}",
            child.id(),
            stop_wait().as_secs()
        ))),
    }
}

/// How a process `start` launched came out.
#[derive(Debug)]
enum Started {
    /// Its pid file names it.
    Running(u32),
    /// It exited by itself first.
    Exited(std::process::ExitStatus),
    /// It was not running in time, and was ended.
    Ended,
    /// It was not running in time, and could not be ended.
    NotEnded(std::io::Error),
}

/// What becomes of `child` within `polls`, `running` giving the pid once the
/// pid file is written. One that is not running by then is ended here: left
/// alone it would become active later, unknown to `stop` until it did. It
/// captures nothing before its pid file is written, so no line is lost.
fn started(child: &mut Child, polls: u32, running: &dyn Fn() -> Option<u32>) -> Started {
    for _ in 0..polls {
        if let Some(pid) = running() {
            return Started::Running(pid);
        }
        if let Ok(Some(how)) = child.try_wait() {
            return Started::Exited(how);
        }
        std::thread::sleep(POLL); // sync-context: start is a command of its own, run outside any runtime
    }
    match child.kill().and_then(|()| child.wait()) {
        Ok(_) => Started::Ended,
        Err(e) => Started::NotEnded(e),
    }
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

/// What `run` holds for as long as it lives: the lock that keeps a second
/// adapter out, and its log.
#[derive(Debug)]
pub struct Prepared {
    _lock: File,
    log: Log,
}

impl Prepared {
    /// Says how many lines of the log were lost, when any were.
    pub fn say_lost_lines(&self) {
        let lost = self.log.dropped_lines();
        if lost > 0 {
            tracing::warn!(target: ADAPTER_NAME, lines = lost, "lines of this log were lost: more were waiting than the writer holds");
        }
    }
}

/// The lock of the instance at `home`, held until the file given back is
/// dropped. The system lets go of it when the process ends, however it ends,
/// so none is ever left behind. It is taken before anything else is done:
/// two adapters would write every line twice.
///
/// # Errors
///
/// Another adapter of this instance holds it, or its file cannot be opened.
pub fn lock(home: &Path) -> Result<File> {
    let path = lock_path(home);
    let failed = |source| Error::Io {
        path: path.clone(),
        source,
    };
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(failed)?;
    }
    let file = File::create(&path).map_err(failed)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(Error::Command(
            "another Claude Code adapter of this instance is starting, running or stopping"
                .to_string(),
        )),
        Err(TryLockError::Error(e)) => Err(failed(e)),
    }
}

/// What `run` needs before its runtime: it refuses while its pid file names
/// a live one, another holds the lock, or it may not start ([`may_start`]);
/// then opens its log.
///
/// # Errors
///
/// It is already running or may not start, or its lock or its log cannot be
/// opened.
pub fn prepare(instance: &Instance, first: FirstStart) -> Result<Prepared> {
    if let Some(pid) = live_pid(&instance.home) {
        return Err(Error::Command(format!(
            "already running (pid {pid}): `{EXE_NAME} stop` first"
        )));
    }
    let lock = lock(&instance.home)?;
    may_start(&instance.home, first)?;
    let log = log::start(&instance.log_dir(), EXE_NAME, &instance.log_filter, None)?;
    Ok(Prepared { _lock: lock, log })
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
    use std::sync::{Mutex, MutexGuard, PoisonError};

    /// A scratch home, removed when dropped, a failed test included.
    struct Home(PathBuf);

    impl Drop for Home {
        fn drop(&mut self) {
            let removed = std::fs::remove_dir_all(&self.0);
            assert!(
                removed.is_ok() || std::thread::panicking(),
                "scratch {} not removed: {removed:?}",
                self.0.display()
            );
        }
    }

    /// A child process, ended when dropped, a failed test included.
    struct Running(Child);

    impl Drop for Running {
        fn drop(&mut self) {
            let ended = self.0.kill().and_then(|()| self.0.wait());
            assert!(ended.is_ok() || std::thread::panicking(), "{ended:?}");
        }
    }

    /// Taken by each test that starts a child and by the one that holds the
    /// lock: a child holds what its parent had open until it becomes the
    /// other program, the lock too.
    static STARTING: Mutex<()> = Mutex::new(());

    fn alone() -> MutexGuard<'static, ()> {
        STARTING.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn idle_child() -> Running {
        Running(Command::new("sleep").arg("600").spawn().expect("a child"))
    }

    #[test]
    fn one_instance_has_one_adapter_and_the_lock_goes_with_the_one_that_held_it() {
        let _alone = alone();
        let scratch = |n| {
            Home(std::env::temp_dir().join(format!(
                "superx-claude-code-lock-{n}-{}",
                superx_jeffe::value::Uuid::new_v7()
            )))
        };
        let (home, other) = (scratch(1), scratch(2));
        let held = lock(&home.0).expect("the first");
        let second = lock(&home.0);
        assert!(matches!(second, Err(Error::Command(_))), "{second:?}");
        let elsewhere = lock(&other.0);
        assert!(elsewhere.is_ok(), "another instance has its own");
        drop(held);
        assert!(lock(&home.0).is_ok(), "free once the first is gone");
    }

    #[test]
    fn a_first_start_needs_positions_handed_over_or_the_word_to_go_on_without() {
        let home = Home(std::env::temp_dir().join(format!(
            "superx-claude-code-first-{}",
            superx_jeffe::value::Uuid::new_v7()
        )));
        let may = |first| may_start(&home.0, first).is_ok();
        assert!(!may(FirstStart::HandedOver));
        assert!(may(FirstStart::Fresh));
        for path in [carry_path(&home.0), state_path(&home.0)] {
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("folders");
            std::fs::write(&path, b"{}").expect("write");
            assert!(may(FirstStart::HandedOver), "{}", path.display());
            std::fs::remove_file(&path).expect("remove");
        }
        assert!(!may(FirstStart::HandedOver), "neither is there again");
    }

    #[test]
    fn a_process_that_is_not_running_in_time_is_ended_and_not_left_behind() {
        let _alone = alone();
        let mut child = idle_child();
        let how = started(&mut child.0, 0, &|| None);
        assert!(matches!(how, Started::Ended), "{how:?}");
        let gone = child.0.try_wait().expect("asked");
        assert!(gone.is_some(), "it has exited");
    }

    #[test]
    fn a_process_whose_pid_file_is_written_is_left_running() {
        let _alone = alone();
        let mut child = idle_child();
        let how = started(&mut child.0, 1, &|| Some(7));
        assert!(matches!(how, Started::Running(7)), "{how:?}");
        let gone = child.0.try_wait().expect("asked");
        assert!(gone.is_none(), "it still runs");
    }

    #[test]
    fn names_this_executable_accepts_its_own_name_and_refuses_every_other() {
        assert!(names_this_executable("superx-claude-code"));
        assert!(
            names_this_executable("superx-claude-c"),
            "as much as Linux keeps"
        );
        for other in [
            "superx-recon",
            "superx",
            "superx-claude-code2",
            "superx-claude-",
            "superx-antigravity",
            "",
        ] {
            assert!(!names_this_executable(other), "{other}");
        }
    }
}
