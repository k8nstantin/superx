//! `run` (spec step 10): registered and active, then a pass and a wait,
//! until SIGINT or SIGTERM; and stopping, bounded as a whole.
//!
//! From a stop to the end of the process there are three bounds, each a
//! part of `stop`'s own wait: the pass in flight, `mark_disabled`, and the
//! runtime's shutdown. Their sum is under `stop`'s wait whatever the
//! database or a file is doing.

use std::future::Future;
use std::time::{Duration, Instant};

use superx_kernel::Kernel;
use tokio::runtime::Runtime;
use tokio::signal::unix::{signal, Signal, SignalKind};
use tokio::sync::watch;

use crate::capture::{retry_wait, Capture, InFlight, MIN_WAIT};
use crate::daemon::{stop_wait, PidFile};
use crate::instance::Instance;
use crate::params::{self, Params};
use crate::report::{self, Outcome, Report};
use crate::store::Store;
use crate::{registry, within, Error, Result, ADAPTER_NAME};

/// The part of `stop`'s wait a pass in flight is given.
const PASS_PART: u32 = 3; // skill-allow: §9-const — a bound of stopping, 10 s of stop's 30, not a policy tunable
/// The part of `stop`'s wait `mark_disabled` is given.
const MARK_PART: u32 = 6; // skill-allow: §9-const — a bound of stopping, 5 s of stop's 30, not a policy tunable
/// The part of `stop`'s wait the runtime's shutdown is given.
const SHUTDOWN_PART: u32 = 6; // skill-allow: §9-const — a bound of stopping, 5 s of stop's 30, not a policy tunable

/// The two bounds of stopping the loop keeps; the third is
/// [`shutdown_bound`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// The most a pass still running is given once a stop comes.
    pub pass: Duration,
    /// The most `mark_disabled` is given.
    pub mark: Duration,
}

impl Bounds {
    /// The bounds `run` keeps.
    #[must_use]
    pub fn of_stopping() -> Self {
        Self {
            pass: stop_wait() / PASS_PART,
            mark: stop_wait() / MARK_PART,
        }
    }
}

/// The most the runtime's shutdown is given, the pid file's removal before
/// it included: a file read that never answers
/// holds a thread of it that a drop would wait for without end.
#[must_use]
pub fn shutdown_bound() -> Duration {
    stop_wait() / SHUTDOWN_PART
}

/// The most time from a stop to the end of the process.
#[must_use]
pub fn stopping_bound() -> Duration {
    let bounds = Bounds::of_stopping();
    bounds.pass + bounds.mark + shutdown_bound()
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
    let (mut interrupt, mut terminate) = (
        watched(SignalKind::interrupt())?,
        watched(SignalKind::terminate())?,
    );
    let (asked, stop) = watch::channel(false);
    let running = run_until(instance, stop);
    tokio::pin!(running);
    let signalled = async {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    };
    tokio::select! {
        ran = &mut running => return ran,
        () = signalled => {}
    }
    asked.send_replace(true);
    running.await
}

fn watched(kind: SignalKind) -> Result<Signal> {
    signal(kind).map_err(|e| Error::Command(format!("the stop signals cannot be watched: {e}")))
}

async fn run_until(instance: &Instance, mut stop: watch::Receiver<bool>) -> Result<()> {
    let started = Instant::now();
    let limit = params::fallback(None).params.call_limit();
    let bounds = Bounds::of_stopping();
    log_starting(instance);
    let Some(reached) = unless_stopped(&mut stop, instance.connect(limit)).await else {
        log_stopped(instance, "a stop came before it reached the substrate");
        return Ok(());
    };
    let kernel = reached.inspect_err(|why| log_not_started(instance, why))?;
    let pid = PidFile::at(instance.pid_path());
    let starting = start_up(&kernel, &pid, started);
    let Some(up) = unless_stopped(&mut stop, starting).await else {
        mark_stopped(&kernel, bounds.mark).await;
        log_stopped(instance, "a stop came while it started");
        return Ok(());
    };
    let mut capture = match up {
        Ok(capture) => capture,
        Err(why) => {
            log_not_started(instance, &why);
            let text = why.to_string();
            let telling = registry::failed(&kernel, &text, limit);
            // A stop ends this wait too: the registry then keeps `starting`.
            if let Some(Err(e)) = unless_stopped(&mut stop, telling).await {
                log_untold(&e, "failed");
            }
            return Err(why);
        }
    };
    log_active(instance, started.elapsed());
    let clock = move || started.elapsed();
    let ending = serve(&mut capture, &kernel, stop, bounds, &clock).await;
    log_stopped(
        instance,
        match ending {
            Ending::Stopped => "asked to stop",
            Ending::Abandoned => "asked to stop; a pass held by a call was abandoned",
        },
    );
    Ok(())
}

/// Registered and starting, the agent and the cursor type made, active,
/// and its pid file written.
async fn start_up(kernel: &Kernel, pid: &PidFile, started: Instant) -> Result<Capture> {
    let capture = Capture::begin(kernel).await?;
    let limit = capture.params().call_limit();
    let startup_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    if let Err(e) = registry::active(kernel, startup_ms, limit).await {
        log_untold(&e, "active");
        return Err(e);
    }
    within(limit, "writing the pid file", pid.write()).await?;
    Ok(capture)
}

/// How a pass ended, for the wait after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It moved an offset and left bytes unread.
    RanWithMore,
    /// It ran, and left nothing a pass at once would take.
    Ran,
    /// The adapter is switched off.
    Disabled,
    /// `attr_antigravity_poll_secs` is 0.
    Paused,
    /// A refused value stops capture.
    Refused,
    /// It failed whole.
    Failed {
        /// The wait after the pass before, when that one failed whole too.
        before: Option<Duration>,
    },
}

impl Ended {
    fn of(report: &Report) -> Self {
        match report.outcome {
            Outcome::Ran if report.more => Self::RanWithMore,
            Outcome::Ran => Self::Ran,
            Outcome::Disabled => Self::Disabled,
            Outcome::Paused => Self::Paused,
            Outcome::Refused => Self::Refused,
        }
    }
}

/// The wait after a pass (spec step 10), in one place: the catch-up pause
/// after a pass that moved an offset and left bytes unread, the only wait
/// that may be zero; else never less than a second.
#[must_use]
pub fn wait_after(ended: Ended, p: &Params) -> Duration {
    let poll = Duration::from_secs(p.poll_secs).max(MIN_WAIT);
    match ended {
        Ended::RanWithMore => Duration::from_millis(p.catchup_pause_ms),
        Ended::Ran | Ended::Refused => poll,
        Ended::Disabled if p.poll_secs > 0 => poll,
        Ended::Disabled | Ended::Paused => p.call_limit(),
        Ended::Failed { before } => retry_wait(before, p),
    }
}

/// How the loop ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// A stop came during a wait, or a pass ended at it.
    Stopped,
    /// A stop came while a pass was held by a call that did not answer
    /// inside the bound: the pass was abandoned.
    Abandoned,
}

/// The loop until `stop`, then the registry told it stopped: returns no later than the sum of `bounds` after the stop.
/// `clock` gives each pass its time.
pub async fn serve(
    capture: &mut Capture,
    store: &dyn Store,
    stop: watch::Receiver<bool>,
    bounds: Bounds,
    clock: &dyn Fn() -> Duration,
) -> Ending {
    let ending = passes(capture, store, stop, bounds.pass, clock).await;
    mark_stopped(store, bounds.mark).await;
    ending
}

/// A pass at `clock()`, then the wait after it, until `stop`. A stop during
/// the wait ends it at once; during a pass, the pass ends at its next line,
/// and is given `bound` before it is abandoned.
async fn passes(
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
            Ok(done) => {
                report::log(done, clock().saturating_sub(started));
                Ended::of(done)
            }
            Err(_) => Ended::Failed { before: failing },
        };
        let wait = wait_after(ended, capture.params());
        failing = None;
        if let Err(e) = &passed {
            log_failed_whole(e, wait);
            failing = Some(wait);
        }
        if unless_stopped(&mut stop, tokio::time::sleep(wait))
            .await
            .is_none()
        {
            return Ending::Stopped;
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
    if let Some(passed) = unless_stopped(stop, &mut pass).await {
        return Some(passed);
    }
    let Ok(passed) = tokio::time::timeout(bound, &mut pass).await else {
        return None;
    };
    Some(passed)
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

/// The registry told it stopped, inside `bound`. When it cannot be, that is
/// said and the process ends all the same.
async fn mark_stopped(store: &dyn Store, bound: Duration) {
    if let Err(e) = registry::stopped(store, bound).await {
        log_untold(&e, "stopped");
    }
}

/// The end of the process, whatever `run` returned: the pid file removed,
/// then the runtime shut down, both inside [`shutdown_bound`]. Blocking:
/// `main` calls it outside any runtime.
pub fn shut_down(rt: Runtime, pid: &PidFile) {
    let begun = Instant::now();
    let removing = async { within(shutdown_bound(), "removing the pid file", pid.remove()).await };
    // skill-allow: block_on — called by main, which is synchronous: no runtime runs here
    if let Err(e) = rt.block_on(removing) {
        log_pid_file_left(&e);
    }
    rt.shutdown_timeout(shutdown_bound().saturating_sub(begun.elapsed()));
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_starting(instance: &Instance) {
    tracing::info!(target: ADAPTER_NAME, adapter = ADAPTER_NAME, home = %instance.home.display(), "starting");
}

fn log_active(instance: &Instance, startup: Duration) {
    tracing::info!(target: ADAPTER_NAME, adapter = ADAPTER_NAME, home = %instance.home.display(), elapsed_ms = startup.as_millis(), "active");
}

fn log_stopped(instance: &Instance, why: &str) {
    tracing::info!(target: ADAPTER_NAME, adapter = ADAPTER_NAME, home = %instance.home.display(), why, "stopped");
}

fn log_not_started(instance: &Instance, why: &Error) {
    tracing::error!(target: ADAPTER_NAME, adapter = ADAPTER_NAME, home = %instance.home.display(), error = %why, "not started: the process ends");
}

fn log_abandoned(doing: Option<&InFlight>, bound: Duration) {
    let (what, on) = match doing {
        Some(InFlight::Settings) => ("reading the parameters and the switch", None),
        Some(InFlight::Listing) => ("listing the transcripts", None),
        Some(InFlight::Transcript(place)) => ("a transcript", Some(place)),
        None => ("nothing", None),
    };
    let conversation = on.map(|p| p.conversation.as_str());
    let file = on.map(|p| p.path.display().to_string());
    tracing::warn!(target: ADAPTER_NAME, what, conversation, file, elapsed_ms = bound.as_millis(), "a pass held by a call at the stop is abandoned");
}

fn log_failed_whole(e: &Error, wait: Duration) {
    tracing::warn!(target: ADAPTER_NAME, error = %e, retry_in_secs = wait.as_secs(), "a pass failed whole; the next runs after retry_in_secs");
}

fn log_untold(e: &Error, state: &str) {
    tracing::warn!(target: ADAPTER_NAME, state, error = %e, "the registry was not told the adapter's state");
}

fn log_pid_file_left(e: &Error) {
    tracing::warn!(target: ADAPTER_NAME, error = %e, "the pid file is not removed");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(poll_secs: u64) -> Params {
        Params {
            poll_secs,
            ..params::fallback(None).params
        }
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn the_wait_after_every_way_a_pass_can_go_with_the_poll_at_zero_and_at_five() {
        let ways = [
            Ended::RanWithMore,
            Ended::Ran,
            Ended::Disabled,
            Ended::Paused,
            Ended::Refused,
            Ended::Failed { before: None },
            Ended::Failed {
                before: Some(secs(40)),
            },
        ];
        // skill-allow: §9-duration — the catch-up pause's fallback, a test's expected wait
        let pause = Duration::from_millis(100);
        let five: Vec<Duration> = ways.iter().map(|&w| wait_after(w, &with(5))).collect();
        assert_eq!(
            five,
            [
                pause,
                secs(5),
                secs(5),
                secs(120),
                secs(5),
                secs(5),
                secs(80)
            ]
        );
        let zero: Vec<Duration> = ways.iter().map(|&w| wait_after(w, &with(0))).collect();
        assert_eq!(
            zero,
            [
                pause,
                secs(1),
                secs(120),
                secs(120),
                secs(1),
                secs(1),
                secs(80)
            ]
        );
    }

    #[test]
    fn the_catch_up_pause_is_the_only_wait_that_may_be_zero() {
        let p = Params {
            catchup_pause_ms: 0,
            call_secs: 1,
            ..with(0)
        };
        assert_eq!(wait_after(Ended::RanWithMore, &p), Duration::ZERO);
        for way in [
            Ended::Ran,
            Ended::Disabled,
            Ended::Paused,
            Ended::Refused,
            Ended::Failed { before: None },
        ] {
            assert!(wait_after(way, &p) >= secs(1), "{way:?}");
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

    /// A scratch folder, removed when dropped, a failed test included.
    struct Scratch(std::path::PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let removed = std::fs::remove_dir_all(&self.0);
            assert!(
                removed.is_ok() || std::thread::panicking(),
                "scratch {} not removed: {removed:?}",
                self.0.display()
            );
        }
    }

    #[test]
    fn the_pid_file_is_gone_once_the_process_shut_down_and_one_never_written_is_no_fault() {
        let folder = Scratch(std::env::temp_dir().join(format!(
            "superx-adapter-antigravity-serve-{}",
            superx_kernel::types::Uuid::new_v7()
        )));
        std::fs::create_dir_all(&folder.0).expect("scratch");
        let path = folder.0.join("adapter.pid");
        let pid = PidFile::at(path.clone());
        let runtime = || Runtime::new().expect("a runtime");
        shut_down(runtime(), &pid);
        let rt = runtime();
        rt.block_on(pid.write()).expect("written"); // skill-allow: block_on — a plain test: no runtime runs here
        assert!(path.exists());
        shut_down(rt, &pid);
        assert!(!path.exists());
    }

    #[test]
    fn the_whole_of_stopping_is_twenty_seconds_and_less_than_stop_waits() {
        assert_eq!(
            Bounds::of_stopping(),
            Bounds {
                pass: secs(10),
                mark: secs(5)
            }
        );
        assert_eq!(shutdown_bound(), secs(5));
        assert_eq!(stopping_bound(), secs(20));
        assert!(stopping_bound() < stop_wait());
    }
}
