//! `run`: registered and active, its loops and its page, until SIGINT or
//! SIGTERM; and stopping, bounded as a whole.
//!
//! From a stop to the end of the process there are three bounds, each a part
//! of `stop`'s own wait: the loops and the answers under way, the mark that it
//! stopped, and the runtime's shutdown. Their sum is under `stop`'s wait
//! whatever the database, a command or a page is doing.

use std::future::Future;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use superx_jeffe::value::RecordId;
use superx_jeffe::{Kernel, Lifecycle, Limits, Reader};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::signal::unix::{signal, Signal, SignalKind};
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::commands::{Commands, Machine};
use crate::daemon::{stop_wait, PidFile};
use crate::desk::Desk;
use crate::held::Held;
use crate::http::{self, Pages};
use crate::instance::Instance;
use crate::looks::adapters::{Adapters, Places};
use crate::looks::hubs::Hubs;
use crate::looks::lines::MainLines;
use crate::looks::passes::Passes;
use crate::looks::standings::Standings;
use crate::looks::{self, unless_stopped, Clock, Look};
use crate::read::Reading;
use crate::time::Zone;
use crate::{params, start, within, Error, Result, MODULE_NAME};

/// The part of `stop`'s wait the loops and the answers under way are given.
const LOOPS_PART: u32 = 3; // skill-allow: §9-const — a bound of stopping, 10 s of stop's 30, not a policy tunable
/// The part of `stop`'s wait the mark that it stopped is given.
const MARK_PART: u32 = 6; // skill-allow: §9-const — a bound of stopping, 5 s of stop's 30, not a policy tunable
/// The part of `stop`'s wait the runtime's shutdown is given.
const SHUTDOWN_PART: u32 = 6; // skill-allow: §9-const — a bound of stopping, 5 s of stop's 30, not a policy tunable
/// The part of `stop`'s wait the answers under way are given.
const ANSWERS_PART: u32 = 15; // skill-allow: §9-const — a bound of stopping, 2 s of stop's 30, not a policy tunable

/// The bounds of stopping the process keeps while its runtime runs; the last
/// is [`shutdown_bound`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// The most the loops are given once a stop comes.
    pub loops: Duration,
    /// Of that, the most the answers under way are given.
    pub answers: Duration,
    /// The most the mark that it stopped is given.
    pub mark: Duration,
}

impl Bounds {
    /// The bounds `run` keeps.
    #[must_use]
    pub fn of_stopping() -> Self {
        Self {
            loops: stop_wait() / LOOPS_PART,
            answers: stop_wait() / ANSWERS_PART,
            mark: stop_wait() / MARK_PART,
        }
    }
}

/// The most the runtime's shutdown is given, the pid file's removal before it
/// included: a thread that is kept busy is not waited for without end.
#[must_use]
pub fn shutdown_bound() -> Duration {
    stop_wait() / SHUTDOWN_PART
}

/// The most time from a stop to the end of the process.
#[must_use]
pub fn stopping_bound() -> Duration {
    let bounds = Bounds::of_stopping();
    bounds.loops + bounds.mark + shutdown_bound()
}

/// The process itself: registered and starting; its page's port taken; active;
/// its loops run until it is asked to stop; then stopped. A stop that comes
/// while it starts ends it there.
///
/// # Errors
///
/// The stop signals cannot be watched, the database cannot be reached, it could
/// not start, or one of its loops ended by itself.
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
    let began = Instant::now();
    log_starting(instance);
    let mut known = None;
    let begun = unless_stopped(&mut stop, begin(instance, &mut known, began)).await;
    let started = match begun {
        Some(Ok(started)) => started,
        Some(Err(why)) => {
            log_not_started(instance, &why);
            mark_failed(known, &why, &mut stop).await;
            return Err(why);
        }
        None => {
            if let Some((kernel, entity)) = &known {
                mark_stopped(kernel, entity, Bounds::of_stopping().mark).await;
            }
            log_stopped(instance, "a stop came while it started");
            return Ok(());
        }
    };
    log_active(instance, started.port, began.elapsed());
    let ending = serve(started, stop, Bounds::of_stopping()).await;
    match ending {
        Ending::Stopped => log_stopped(instance, "asked to stop"),
        Ending::Abandoned => log_stopped(instance, "asked to stop; what was held was abandoned"),
        Ending::Broken => {
            return Err(Error::Command(
                "one of its loops ended by itself: it would have shown old numbers".into(),
            ))
        }
    }
    Ok(())
}

/// The program's entity, and the connection it was made over.
type Registered = Option<(Kernel, RecordId)>;

/// Everything that runs, made and not yet begun.
pub struct Started {
    /// The connection the marks go over.
    pub kernel: Kernel,
    /// The program's entity.
    pub entity: RecordId,
    /// What the loops share.
    pub held: Arc<Held>,
    /// Where the pages ask for the texts of a conversation.
    pub desk: Arc<Desk>,
    /// Each loop, with the name a log calls it by.
    pub looks: Vec<(&'static str, Box<dyn Look>)>,
    /// Where the page is asked for.
    pub listener: TcpListener,
    /// Its port.
    pub port: u16,
    /// The zone the days are counted by.
    pub zone: Zone,
    /// What time it is.
    pub clock: Clock,
}

/// From nothing to active: connected, registered, the parameters read, the
/// sessions' names read, the port taken, the pid file written, and marked. The
/// calls are those of the start, each made once.
async fn begin(instance: &Instance, known: &mut Registered, began: Instant) -> Result<Started> {
    let held = Arc::new(Held::new()?);
    let limit = held.params().params.command;
    let place = instance.place(limit).await?;
    let kernel = Kernel::connect(place.clone(), Limits::default()).await?;
    let mut entity = None;
    let registered = start::register(&kernel, &mut entity).await;
    *known = entity.map(|entity| (kernel.clone(), entity));
    let entity = registered?;
    let names = params::names().map_err(Error::Fallbacks)?;
    for name in held.set(&kernel.values(&entity, &names).await?)? {
        start::log_refused(&name);
    }
    let reader = Reader::open(&kernel, place).await?;
    let clock: Clock = Arc::new(Utc::now);
    let zone = Zone::Here;
    let desk = Arc::new(Desk::beside(&reader, Arc::clone(&held.turn)));
    let own = (kernel.fork().await?, entity.clone());
    let reading = Reading::begin(own.0, reader, own.1, Arc::clone(&held), (zone, clock())).await?;
    let port = held.params().params.port;
    let listener = listen(port).await?;
    let pid = PidFile::at(instance.pid_path());
    within(limit, "writing the pid file", pid.write(port)).await?;
    let startup = began.elapsed();
    let active = Lifecycle::Active { startup };
    kernel.mark(&entity, MODULE_NAME, &active).await?;
    let home = std::env::home_dir();
    let places = Places {
        instance: instance.home.clone(),
        home,
    };
    let looks = looks(reading, &held, &(Arc::new(Machine) as _), zone, places);
    Ok(Started {
        kernel,
        entity,
        held,
        desk,
        looks,
        listener,
        port,
        zone,
        clock,
    })
}

async fn listen(port: u16) -> Result<TcpListener> {
    let listening = TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await;
    listening.map_err(|e| {
        Error::Command(format!(
            "its page cannot be at http://127.0.0.1:{port}: {e}; attr_dashboard_port names another port"
        ))
    })
}

/// The five loops over the sources.
#[must_use]
pub fn looks(
    reading: Reading,
    held: &Arc<Held>,
    commands: &Arc<dyn Commands>,
    zone: Zone,
    places: Places,
) -> Vec<(&'static str, Box<dyn Look>)> {
    let own = || (Arc::clone(held), Arc::clone(commands));
    let home: Option<PathBuf> = places.home.clone();
    let (passes_held, _) = own();
    let (lines_held, lines_commands) = own();
    let (standings_held, standings_commands) = own();
    let (hubs_held, hubs_commands) = own();
    let (adapters_held, adapters_commands) = own();
    vec![
        ("passes", Box::new(Passes::new(reading, passes_held))),
        (
            "git",
            Box::new(MainLines::new(lines_held, lines_commands, zone, home)),
        ),
        (
            "standing",
            Box::new(Standings::new(standings_held, standings_commands)),
        ),
        ("github", Box::new(Hubs::new(hubs_held, hubs_commands))),
        (
            "adapters",
            Box::new(Adapters::new(adapters_held, adapters_commands, places)),
        ),
    ]
}

/// How the process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// It was asked to stop, and everything ended.
    Stopped,
    /// It was asked to stop, and something still ran past the bound.
    Abandoned,
    /// A loop, or the page's server, ended without a stop.
    Broken,
}

/// Everything run until `stop`, then the registry told: returns no later than
/// the sum of `bounds` after the stop. When one of the loops ends by itself,
/// all end: a dashboard that no longer reads must not look as if it did.
pub async fn serve(started: Started, mut stop: watch::Receiver<bool>, bounds: Bounds) -> Ending {
    let (kernel, entity) = (started.kernel, started.entity);
    let mut tasks = JoinSet::new();
    for (name, look) in started.looks {
        let running = looks::run(look, Arc::clone(&started.clock), stop.clone());
        tasks.spawn(named(name, running));
    }
    let pages = Pages::new(started.held, started.desk, started.zone, started.clock);
    let router = http::router(pages, started.port);
    let serving = http::serve(started.listener, router, stop.clone(), bounds.answers);
    tasks.spawn(named("pages", serving));
    let ended = unless_stopped(&mut stop, tasks.join_next()).await;
    if let Some(ended) = ended {
        log_broken(ended.map(|joined| joined.map_err(|e| e.to_string())));
        let error = "a loop ended by itself".to_string();
        let failed_during = "running".to_string();
        let said = Lifecycle::Failed {
            error,
            failed_during,
        };
        mark(&kernel, &entity, &said, bounds.mark).await;
        return Ending::Broken;
    }
    let all = async { while tasks.join_next().await.is_some() {} };
    let ending = match tokio::time::timeout(bounds.loops, all).await {
        Ok(()) => Ending::Stopped,
        Err(_) => Ending::Abandoned,
    };
    mark_stopped(&kernel, &entity, bounds.mark).await;
    ending
}

/// `running`, and then its name.
async fn named(name: &'static str, running: impl Future<Output = ()>) -> &'static str {
    running.await;
    name
}

/// Tells the registry `state`, inside `bound`. When it cannot be told, that is
/// said, and the process ends all the same.
async fn mark(kernel: &Kernel, entity: &RecordId, state: &Lifecycle, bound: Duration) {
    let telling = kernel.mark(entity, MODULE_NAME, state);
    if let Err(e) = within(bound, "telling the registry", telling).await {
        log_untold(&e, state);
    }
}

async fn mark_stopped(kernel: &Kernel, entity: &RecordId, bound: Duration) {
    mark(kernel, entity, &Lifecycle::Disabled, bound).await;
}

/// The registry told that it did not start, when it knows the program. A stop
/// ends this wait too: the registry then keeps `starting`.
async fn mark_failed(known: Registered, why: &Error, stop: &mut watch::Receiver<bool>) {
    let Some((kernel, entity)) = known else {
        return;
    };
    let said = Lifecycle::Failed {
        error: why.to_string(),
        failed_during: "startup".to_string(),
    };
    let telling = mark(&kernel, &entity, &said, Bounds::of_stopping().mark);
    unless_stopped(stop, telling).await;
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
    tracing::info!(target: MODULE_NAME, home = %instance.home.display(), "starting");
}

fn log_active(instance: &Instance, port: u16, startup: Duration) {
    tracing::info!(target: MODULE_NAME, home = %instance.home.display(), address = %format_args!("http://127.0.0.1:{port}"), elapsed_ms = startup.as_millis(), "active");
}

fn log_stopped(instance: &Instance, why: &str) {
    tracing::info!(target: MODULE_NAME, home = %instance.home.display(), why, "stopped");
}

fn log_not_started(instance: &Instance, why: &Error) {
    tracing::error!(target: MODULE_NAME, home = %instance.home.display(), error = %why.said(), "it did not start");
}

fn log_broken(ended: Option<std::result::Result<&'static str, String>>) {
    let (task, error) = match ended {
        Some(Ok(task)) => (task, String::new()),
        Some(Err(e)) => ("", e),
        None => ("", String::new()),
    };
    tracing::error!(target: MODULE_NAME, task, error, "a loop ended by itself; the program ends");
}

fn log_untold(e: &Error, state: &Lifecycle) {
    tracing::warn!(target: MODULE_NAME, error = %e.said(), state = ?state, "the registry could not be told; the program ends all the same");
}

fn log_pid_file_left(e: &Error) {
    tracing::warn!(target: MODULE_NAME, error = %e.said(), "the pid file stays; the next start finds it names no running program");
}
