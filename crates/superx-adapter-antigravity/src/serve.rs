//! `run` (spec step 10): the adapter registered, then the loop, a pass and
//! then a wait, until SIGINT or SIGTERM; and stopping, bounded as a whole.
//!
//! The wait after a pass is a function of how the pass went and the
//! parameters, in one place: [`wait_after`]. Stopping has three bounds,
//! each a part of `stop`'s own wait and written once here: the pass in
//! flight ([`pass_bound`]), `mark_disabled` ([`registry_bound`]) and the
//! runtime's shutdown ([`shutdown_bound`]). Their sum is less than `stop`'s
//! wait, so `stop` never reports a process still stopping.

use std::future::Future;
use std::time::{Duration, Instant};

use superx_kernel::Kernel;
use tokio::signal::unix::{signal, SignalKind};
use tokio::sync::watch;

use crate::capture::{self, Capture};
use crate::daemon::{stop_wait, PidFile};
use crate::instance::Instance;
use crate::params::{self, Params};
use crate::report::{self, Outcome, Report};
use crate::store::Store;
use crate::{registry, Error, Result, ADAPTER_NAME};

/// How long a pass in flight is given once a stop comes: a third of
/// `stop`'s wait. A bound, not policy.
#[must_use]
pub fn pass_bound() -> Duration {
    stop_wait() / 3
}

/// How long `mark_disabled` is given when the adapter stops: a sixth of
/// `stop`'s wait.
#[must_use]
pub fn registry_bound() -> Duration {
    stop_wait() / 6
}

/// How long the runtime is given to shut down, a file read that never
/// answers included: a sixth of `stop`'s wait.
#[must_use]
pub fn shutdown_bound() -> Duration {
    stop_wait() / 6
}

/// The most that passes between a stop and the end of the process: less
/// than `stop`'s wait, so `stop` never reports a process still stopping.
#[must_use]
pub fn stopping_bound() -> Duration {
    pass_bound() + registry_bound() + shutdown_bound()
}

/// The two bounds of stopping the loop is given, so a test gives its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// For the pass in flight.
    pub pass: Duration,
    /// For `mark_disabled`.
    pub registry: Duration,
}

impl Bounds {
    /// The bounds `run` gives.
    #[must_use]
    pub fn of_stop() -> Self {
        Self {
            pass: pass_bound(),
            registry: registry_bound(),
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
        told(
            registry::stopped(&kernel, registry_bound()).await,
            "stopped",
        );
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
    let ended = serve_then_stopped(&mut capture, &kernel, stop, Bounds::of_stop(), &clock).await;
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
    /// A refused value stops capture; the poll is not 0 there.
    Refused,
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
            Outcome::Refused => Self::Refused,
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
        Ended::Ran { more: false } | Ended::Refused => Duration::from_secs(p.poll_secs).max(floor),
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
                report::log_pass(report, clock().saturating_sub(started));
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

/// [`serve`], then the registry told the adapter stopped, each under its
/// bound: what `run` does from its first pass to its last write. It returns
/// no later than the two bounds after a stop, whatever a call is doing.
pub async fn serve_then_stopped(
    capture: &mut Capture,
    store: &dyn Store,
    stop: watch::Receiver<bool>,
    bounds: Bounds,
    clock: &dyn Fn() -> Duration,
) -> Ending {
    let ended = serve(capture, store, stop, bounds.pass, clock).await;
    told(registry::stopped(store, bounds.registry).await, "stopped");
    ended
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
    tracing::warn!(target: ADAPTER_NAME, error = %e, state, "the registry was not told the adapter's state");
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

    fn with(poll_secs: u64) -> Params {
        Params {
            poll_secs,
            ..params::fallback(None).params
        }
    }

    /// A test's expected wait, in seconds.
    fn secs(n: u64) -> Duration {
        Duration::from_secs(n) // skill-allow: §9-duration — a test's expected wait, not a policy
    }

    #[test]
    fn the_wait_after_every_way_a_pass_can_go_with_the_poll_at_zero_and_at_five() {
        let ways = [
            Ended::Ran { more: true },
            Ended::Ran { more: false },
            Ended::Disabled,
            Ended::Paused,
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
            [pause, secs(5), secs(5), secs(120), secs(5), secs(80)]
        );
        let zero: Vec<Duration> = ways.iter().map(|&w| wait_after(w, &with(0))).collect();
        assert_eq!(
            zero,
            [pause, secs(1), secs(120), secs(120), secs(1), secs(80)]
        );
        for (i, w) in five.iter().chain(&zero).enumerate() {
            assert!(
                i % ways.len() == 0 || *w >= secs(1),
                "only the catch-up pause is under a second: way {i}"
            );
        }
    }

    #[test]
    fn stopping_takes_less_than_stop_waits() {
        assert!(stopping_bound() < stop_wait());
        assert_eq!(stopping_bound(), secs(20));
        assert_eq!(
            (pass_bound(), registry_bound(), shutdown_bound()),
            (secs(10), secs(5), secs(5))
        );
    }

    #[test]
    fn a_refused_pass_waits_the_poll() {
        assert_eq!(wait_after(Ended::Refused, &with(5)), secs(5));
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
}
