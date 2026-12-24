//! `superx-ui run`: the UI as a process of its own. Registered and
//! starting, serving, active with its pid file written, until SIGINT or
//! SIGTERM; then stopped, inside a bound.
//!
//! From a stop to the end of the process there are three bounds, each a
//! part of `stop`'s own wait: the server's parts, `mark_disabled`, and the
//! runtime's shutdown. Their sum is under `stop`'s wait whatever the
//! database or an open connection is doing.

use std::future::Future;
use std::time::{Duration, Instant};

use superx_kernel::{Kernel, NodeKind};
use tokio::runtime::Runtime;
use tokio::signal::unix::{signal, Signal, SignalKind};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::daemon::{stop_wait, PidFile};
use crate::fault::{within, Error, Result};
use crate::instance::Instance;
use crate::MODULE_NAME;

/// The part of `stop`'s wait one database call of starting or stopping is
/// given.
const CALL_PART: u32 = 3; // skill-allow: §9-const — a bound of starting and stopping, 10 s of the 30, not a policy tunable: no parameter can be read before the substrate is reached
/// The part of `stop`'s wait the server's parts are given to end.
const PARTS_PART: u32 = 3; // skill-allow: §9-const — a bound of stopping, 10 s of stop's 30, not a policy tunable
/// The part of `stop`'s wait the runtime's shutdown is given.
const SHUTDOWN_PART: u32 = 6; // skill-allow: §9-const — a bound of stopping, 5 s of stop's 30, not a policy tunable
/// How many calls' time starting the server is given: its sockets, its two
/// parameters and its telemetry row together.
const SERVE_CALLS: u32 = 2; // skill-allow: §9-const — a bound of starting, 20 s of start's 30, not a policy tunable

/// The bounds the process keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// The most one database call of starting or stopping is given.
    pub call: Duration,
    /// The most starting the server is given.
    pub serve: Duration,
    /// The most the server's parts are given to end once a stop comes.
    pub parts: Duration,
}

impl Bounds {
    /// The bounds `run` keeps.
    #[must_use]
    pub fn of_the_process() -> Self {
        let call = stop_wait() / CALL_PART;
        Self { call, serve: call * SERVE_CALLS, parts: stop_wait() / PARTS_PART }
    }
}

/// The most the runtime's shutdown is given, the pid file's removal before
/// it included.
#[must_use]
pub fn shutdown_bound() -> Duration {
    stop_wait() / SHUTDOWN_PART
}

/// The most time from a stop to the end of the process.
#[must_use]
pub fn stopping_bound() -> Duration {
    let bounds = Bounds::of_the_process();
    bounds.parts + bounds.call + shutdown_bound()
}

/// How the serving ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// A stop came before it served: nothing was started.
    BeforeServing,
    /// A stop came, and every part of the server ended inside the bound.
    Stopped,
    /// A stop came, and parts still running at the bound were abandoned.
    Abandoned,
}

/// The process itself: served until SIGINT or SIGTERM. A stop that comes
/// while it starts ends it there.
///
/// # Errors
///
/// The stop signals cannot be watched, the substrate cannot be reached, it
/// could not start, or its server ended without a stop.
pub async fn run(instance: &Instance) -> Result<()> {
    let (mut interrupt, mut terminate) = (watched(SignalKind::interrupt())?, watched(SignalKind::terminate())?);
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
    let bounds = Bounds::of_the_process();
    log_starting(instance);
    let Some(reached) = unless_stopped(&mut stop, instance.connect(bounds.call)).await else {
        log_stopped(Ending::BeforeServing);
        return Ok(());
    };
    let kernel = reached.inspect_err(log_not_started)?;
    let pid = PidFile::at(instance.pid_path());
    let ending = serve_until(&kernel, &pid, stop, bounds, started).await?;
    log_stopped(ending);
    Ok(())
}

/// On a substrate already reached: registered and starting, serving, active
/// with `pid` written; then, at `stop`, the server's parts ended and the
/// registry told. It returns no later than `bounds.parts + bounds.call`
/// after the stop.
///
/// Its calls to the database, each made once and each inside its bound:
/// `register_module`, `mark_starting`, what [`crate::serve`] makes,
/// `mark_active`, and at the end `mark_disabled`; `mark_failed` when it
/// could not start. Each of the four is a lookup by name, which no index
/// serves: none is made in a loop.
///
/// # Errors
///
/// It could not start, and why; or its server ended without a stop.
pub async fn serve_until(
    kernel: &Kernel,
    pid: &PidFile,
    mut stop: watch::Receiver<bool>,
    bounds: Bounds,
    started: Instant,
) -> Result<Ending> {
    let (asking, hearing) = crate::stop::stop();
    let starting = start_up(kernel, pid, hearing, bounds, started);
    let Some(up) = unless_stopped(&mut stop, starting).await else {
        asking.ask();
        mark_stopped(kernel, bounds.call).await;
        return Ok(Ending::BeforeServing);
    };
    let mut parts = match up {
        Ok(parts) => parts,
        Err(why) => {
            log_not_started(&why);
            let text = why.to_string();
            let telling = within(bounds.call, "saying it failed", kernel.mark_failed(NodeKind::KernelModule, MODULE_NAME, &text, "startup"));
            // A stop ends this wait too: the registry then keeps `starting`.
            if let Some(Err(e)) = unless_stopped(&mut stop, telling).await {
                log_untold(&e, "failed");
            }
            return Err(why);
        }
    };
    log_active(started.elapsed());
    let by_itself = tokio::select! {
        _ = stop.wait_for(|stopped| *stopped) => false,
        _ = &mut parts => true,
    };
    if by_itself {
        mark_stopped(kernel, bounds.call).await;
        return Err(Error::Command("the server ended without a stop: see its log".to_string()));
    }
    asking.ask();
    let ending = ended_within(&mut parts, bounds.parts).await;
    mark_stopped(kernel, bounds.call).await;
    Ok(ending)
}

/// Registered and starting, the server started, active, and the pid file
/// written. The server's parts hear `stop`.
async fn start_up(
    kernel: &Kernel,
    pid: &PidFile,
    stop: crate::stop::Stop,
    bounds: Bounds,
    started: Instant,
) -> Result<JoinHandle<()>> {
    let limit = bounds.call;
    let descriptor = crate::descriptor();
    within(limit, "registering", kernel.register_module(&descriptor)).await?;
    within(limit, "saying it is starting", kernel.mark_starting(NodeKind::KernelModule, MODULE_NAME)).await?;
    let parts = within(bounds.serve, "starting the server", crate::serve(kernel, stop)).await?;
    let startup_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    within(limit, "saying it is active", kernel.mark_active(NodeKind::KernelModule, MODULE_NAME, startup_ms)).await?;
    within(limit, "writing the pid file", pid.write()).await?;
    Ok(parts)
}

/// The server's parts, waited for up to `bound` after the stop was asked
/// for. Parts still running then are ended where they stand: an open
/// live-events connection can hold the server's own shutdown without end.
async fn ended_within(parts: &mut JoinHandle<()>, bound: Duration) -> Ending {
    match tokio::time::timeout(bound, &mut *parts).await {
        Ok(Ok(())) => Ending::Stopped,
        Ok(Err(e)) => {
            tracing::error!(target: "ui", error = %e, "the task that waits for the server's parts crashed");
            Ending::Stopped
        }
        Err(_) => {
            parts.abort();
            tracing::warn!(target: "ui", elapsed_ms = bound.as_millis(), "the server's parts were still running at the bound of the stop and are abandoned");
            Ending::Abandoned
        }
    }
}

/// `step`, unless a stop comes first: then `None`.
async fn unless_stopped<T>(stop: &mut watch::Receiver<bool>, step: impl Future<Output = T>) -> Option<T> {
    // A stop already asked for is seen before the step is begun.
    tokio::select! {
        biased;
        _ = stop.wait_for(|stopped| *stopped) => None,
        out = step => Some(out),
    }
}

/// The registry told it stopped, inside `bound`. When it cannot be, that is
/// said and the process ends all the same.
async fn mark_stopped(kernel: &Kernel, bound: Duration) {
    let telling = within(bound, "saying it stopped", kernel.mark_disabled(NodeKind::KernelModule, MODULE_NAME));
    if let Err(e) = telling.await {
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
        tracing::warn!(target: "ui", error = %e, "the pid file is not removed");
    }
    rt.shutdown_timeout(shutdown_bound().saturating_sub(begun.elapsed()));
}

fn log_starting(instance: &Instance) {
    tracing::info!(target: "ui", home = %instance.home.display(), "starting");
}

fn log_active(startup: Duration) {
    tracing::info!(target: "ui", elapsed_ms = startup.as_millis(), "active");
}

fn log_stopped(ending: Ending) {
    let why = match ending {
        Ending::BeforeServing => "a stop came before it served",
        Ending::Stopped => "asked to stop",
        Ending::Abandoned => "asked to stop; parts of the server held open were abandoned",
    };
    tracing::info!(target: "ui", why, "stopped");
}

fn log_not_started(why: &Error) {
    tracing::error!(target: "ui", error = %why, "not started: the process ends");
}

fn log_untold(e: &Error, state: &str) {
    tracing::warn!(target: "ui", state, error = %e, "the registry was not told the UI's state; the process goes on to its end");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stopping is done inside `stop`'s own wait, with room to spare.
    #[test]
    fn the_bounds_of_stopping_sum_to_less_than_stop_waits() {
        let bounds = Bounds::of_the_process();
        assert_eq!((bounds.call.as_secs(), bounds.serve.as_secs(), bounds.parts.as_secs()), (10, 20, 10));
        assert_eq!(shutdown_bound().as_secs(), 5);
        assert_eq!(stopping_bound().as_secs(), 25);
        assert!(stopping_bound() < stop_wait());
    }

    /// Parts that end are waited for; parts held open are abandoned at the
    /// bound, and ended.
    #[tokio::test(start_paused = true)]
    async fn parts_held_open_are_abandoned_at_the_bound() {
        let bound = Bounds::of_the_process().parts;
        let mut ending = tokio::spawn(async {});
        assert_eq!(ended_within(&mut ending, bound).await, Ending::Stopped);
        let mut held = tokio::spawn(std::future::pending::<()>());
        let began = tokio::time::Instant::now();
        assert_eq!(ended_within(&mut held, bound).await, Ending::Abandoned);
        assert_eq!(began.elapsed(), bound);
        assert!(held.await.expect_err("it was ended").is_cancelled());
    }

    /// A step runs to its answer unless a stop comes first.
    #[tokio::test]
    async fn a_stop_ends_a_step_that_never_answers() {
        let (asked, mut stop) = watch::channel(false);
        assert_eq!(unless_stopped(&mut stop, async { 7 }).await, Some(7));
        asked.send_replace(true);
        assert_eq!(unless_stopped(&mut stop, std::future::pending::<u8>()).await, None);
    }
}
