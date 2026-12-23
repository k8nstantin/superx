//! The UI module's HTTP layer (epic #141 P4+P5): placeholder page,
//! typed read API, charts aggregation, ONE-poller SSE bridge, and
//! whitelisted command execution with history persisted to the
//! module's OWN database.

use std::collections::HashMap;
use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path as AxumPath, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::Html;
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_core::Stream;
use superx_kernel::{Kernel, KernelError, NodeKind, Result};
use tokio::sync::broadcast;

use crate::api::*;
use crate::MODULE_NAME;

/// The built dashboard (Vite output). Debug builds read from disk
/// (iterate with `npm run build` without recompiling Rust); release
/// builds embed the files in the binary.
#[derive(rust_embed::RustEmbed)]
#[folder = "ui/dist/"]
struct Assets;

/// Commands the UI may execute — the read surface only. Lifecycle
/// (stop/restart) is deliberately excluded until UI v1.1
/// (operator-decided): this server lives INSIDE the daemon.
const COMMAND_WHITELIST: &[&str] = &["agents", "sessions", "actions", "read", "modules"];

/// SSE poller page size per tick.
const SSE_BATCH: u32 = 200; // skill-allow: §9-const — poll page bound

#[derive(Clone)]
struct AppState {
    /// The page's socket: the heavy reads, each answer's recompute.
    kernel: Kernel,
    /// The small reads' own socket (#576): the capture lamp, the status,
    /// the parameters and the entity lists, never behind a recompute.
    live: Kernel,
    /// The sessions list, kept as a running tally by its own task over its
    /// own socket (#576).
    tally: std::sync::Arc<tokio::sync::Mutex<crate::tally::Tally>>,
    /// How the tally's newest read went: until one has read every row, and
    /// while the newest failed, the list says so, and why, rather than show
    /// figures that stopped moving.
    tally_read: std::sync::Arc<std::sync::Mutex<TallyRead>>,
    /// Where each word can be, for the keyword search, kept by its own task
    /// over the tally's socket (#606).
    words: std::sync::Arc<crate::search::Words>,
    events: broadcast::Sender<String>,
    answers: Answers,
    /// What the completeness check has counted of each watched transcript,
    /// across its polls (#489). One check at a time: a second would count
    /// from the same place.
    capture_watch: std::sync::Arc<tokio::sync::Mutex<crate::completeness::Watch>>,
}

impl AppState {
    fn cached(&self, key: &str, ttl: u64) -> Option<String> {
        self.answers.cached(key, ttl)
    }

    fn remember(&self, key: &str, body: &str) {
        self.answers.remember(key, body);
    }

    /// Why the tally cannot be answered from, if it cannot: until a read
    /// has reached the newest row it holds part of history, and showing
    /// part as the whole is worse than saying so.
    fn unread(&self, what: &str) -> Option<String> {
        match self.tally_read.lock().map(|went| went.clone()).unwrap_or_default() {
            TallyRead::Read => None,
            TallyRead::Reading => Some(format!(
                "{what} being read for the first time since the UI started; they show once that read is done"
            )),
            TallyRead::Failed(e) => {
                Some(format!("the newest rows could not be read: {e}; they are read again at every poll"))
            }
        }
    }

    /// What `take` makes of all of history's figures (#587), as the tally
    /// holds them; held only while `take` runs, never across a read. Once
    /// all of history has been read, a poll of the newest rows that fails
    /// leaves them seconds old, and they are answered still.
    async fn history<T>(&self, take: impl FnOnce(&crate::history::History) -> T) -> std::result::Result<T, String> {
        const WHAT: &str = "all of history's figures are";
        match self.tally.lock().await.history() {
            Some(history) => Ok(take(history)),
            None => Err(self.unread(WHAT).unwrap_or_else(|| format!("{WHAT} being read"))),
        }
    }
}

/// How the sessions tally's newest read went (#576).
#[derive(Clone, Debug, Default)]
enum TallyRead {
    /// None has finished: the first, of all history, is under way.
    #[default]
    Reading,
    /// It failed, and why; the keeper reads again at its next poll.
    Failed(String),
    /// It read every row up to the newest: the list is answered from it.
    Read,
}

/// The sockets the module's parts read over (#568, #570, #576): one that
/// waits or drops holds none of the others, and never capture's.
pub struct Sockets {
    /// The page's heavy reads and recomputes.
    pub page: Kernel,
    /// The capture lamp, the status, the parameters, the entity lists.
    pub live: Kernel,
    /// The live events' poller.
    pub events: Kernel,
    /// The sessions tally's keeper, then the search words' (#606).
    pub tally: Kernel,
}

/// An answer still being computed: every request for it watches the one
/// computation.
type Pending = tokio::sync::watch::Receiver<Option<std::result::Result<String, String>>>;

/// Answers computed and being computed, by key.
#[derive(Clone, Default)]
struct Answers {
    /// Answers already computed, with when they were (#390). The long
    /// ranges cost ten seconds and the page polls every fifteen; between
    /// two polls the answer barely moves, and two pilots on the same range
    /// should not each pay for it.
    cache: std::sync::Arc<std::sync::Mutex<HashMap<String, (std::time::Instant, String)>>>,
    /// Answers being computed (#415 QA). Under load a range took longer
    /// than the read budget: it was cut off, its work thrown away, and every
    /// poll after began it again from nothing, so it never showed. Now each
    /// key is computed once, whoever asks joins it, and it runs to its end
    /// and is kept even when the request that started it has given up.
    inflight: std::sync::Arc<std::sync::Mutex<HashMap<String, Pending>>>,
    /// Each key's newest computation that failed, until one succeeds
    /// (#576): an older answer is not served over a failure.
    failed: std::sync::Arc<std::sync::Mutex<HashMap<String, String>>>,
}

impl Answers {
    /// The newest answer for `key` and its age, while caching is on.
    fn held(&self, key: &str, ttl: u64) -> Option<(Duration, String)> {
        if ttl == 0 {
            return None;
        }
        let map = self.cache.lock().ok()?;
        let (at, body) = map.get(key)?;
        Some((at.elapsed(), body.clone()))
    }

    /// A body computed less than `ttl` ago, if there is one.
    fn cached(&self, key: &str, ttl: u64) -> Option<String> {
        self.held(key, ttl).filter(|(age, _)| age.as_secs() < ttl).map(|(_, body)| body)
    }

    fn remember(&self, key: &str, body: &str) {
        if let Ok(mut map) = self.cache.lock() {
            // Bounded: one entry per range plus a handful — a runaway
            // key space would be a leak, not a cache.
            if map.len() >= CACHE_ENTRIES {
                map.clear();
            }
            map.insert(key.to_string(), (std::time::Instant::now(), body.to_string()));
        }
    }

    /// The answer for `key`:
    /// - computed less than `ttl` ago: from the cache;
    /// - computed before that: that answer at once, while its successor is
    ///   computed behind it (#576: the Status page waited 27 s for every
    ///   recompute), unless the newest computation failed, whose error is
    ///   then the answer, as it was before (#415 QA: a page left on old
    ///   figures with nothing saying why);
    /// - else from the computation under way, else from `work`, started on
    ///   its own task so it finishes, and is kept, whether or not this
    ///   request waits for it.
    async fn computed<F>(&self, key: &str, ttl: u64, work: F) -> std::result::Result<String, String>
    where
        F: std::future::Future<Output = std::result::Result<String, String>> + Send + 'static,
    {
        let held = self.held(key, ttl);
        if let Some((age, body)) = &held {
            if age.as_secs() < ttl {
                return Ok(body.clone());
            }
        }
        let mut pending = {
            let Ok(mut map) = self.inflight.lock() else { return work.await };
            if let Some(pending) = map.get(key) {
                pending.clone()
            } else {
                let (tx, pending) = tokio::sync::watch::channel(None);
                map.insert(key.to_string(), pending.clone());
                let answers = self.clone();
                let key = key.to_string();
                tokio::spawn(async move {
                    let answer = work.await;
                    match &answer {
                        Ok(body) => {
                            answers.remember(&key, body);
                            if let Ok(mut failed) = answers.failed.lock() {
                                failed.remove(&key);
                            }
                        }
                        Err(e) => {
                            tracing::warn!(target: "ui", key = %key, error = %e, "an answer could not be computed");
                            if let Ok(mut failed) = answers.failed.lock() {
                                failed.insert(key.clone(), e.clone());
                            }
                        }
                    }
                    if let Ok(mut map) = answers.inflight.lock() {
                        map.remove(&key);
                    }
                    if tx.send(Some(answer)).is_err() {
                        tracing::debug!(target: "ui", key = %key, "answer finished with nobody waiting");
                    }
                });
                pending
            }
        };
        if let Some((_, body)) = held {
            if let Some(e) = self.failed.lock().ok().and_then(|failed| failed.get(key).cloned()) {
                return Err(e);
            }
            return Ok(body);
        }
        loop {
            if let Some(answer) = pending.borrow_and_update().clone() {
                return answer;
            }
            if pending.changed().await.is_err() {
                return Err("the computation ended without an answer".to_string());
            }
        }
    }
}

/// How long the thrown-away answer is held. Git blame across every
/// repository is expensive and the answer only moves when a commit
/// lands, so this is minutes where the status page is seconds.
const THROWN_CACHE_SECS: u64 = 600; // skill-allow: §9-const — read-path bound, not a policy tunable

/// Distinct answers held at once.
const CACHE_ENTRIES: usize = 32; // skill-allow: §9-const — read-path bound, not a policy tunable

/// A JSON body that is already serialized.
fn json_body(body: String) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    (
        [(axum::http::header::CONTENT_TYPE, "application/json")],
        body,
    )
        .into_response()
}

/// Every request answers within the read budget (#415 QA). The reads
/// await the substrate without a bound, and a reply that never came left
/// the page on the last range's figures with nothing saying so: an answer
/// that does not come in time is a failure the page shows, in the
/// `{ is_error, output }` shape of every other. `None` is no bound. The
/// event stream's handler answers at once, so its stream is never cut.
async fn bounded(
    State(budget): State<Option<Duration>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    let Some(budget) = budget else {
        return next.run(request).await;
    };
    let path = request.uri().to_string();
    match tokio::time::timeout(budget, next.run(request)).await {
        Ok(response) => response,
        Err(_) => {
            // Logged, so a hang leaves a trace (#415 QA).
            tracing::warn!(target: "ui", path = %path, budget = ?budget, "request got no answer within the budget");
            (
            StatusCode::GATEWAY_TIMEOUT,
            Json(serde_json::json!({
                "output": format!("no answer within {budget:?} ({})", crate::READ_TIMEOUT_SECS_PARAM),
                "is_error": true,
            })),
        )
            .into_response()
        }
    }
}

/// The port HTTP leaves out of a request's Host.
const HTTP_DEFAULT_PORT: u16 = 80; // skill-allow: §9-const — HTTP's own default port (RFC 9110), not a policy tunable

/// Every request, before any route: answered only when it names this
/// server, refused otherwise. The server holds the operator's prompts and
/// transcripts, and a page from anywhere else could read them by pointing
/// a name of its own at 127.0.0.1 (DNS rebinding); the browser sends that
/// name as the request's Host. The recon module's rule, on the core UI.
async fn only_its_own_name(
    State(port): State<u16>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    let named = request
        .headers()
        .get(axum::http::header::HOST)
        .and_then(|host| host.to_str().ok())
        .or_else(|| request.uri().authority().map(axum::http::uri::Authority::as_str));
    if named.is_some_and(|host| is_its_own(host, port)) {
        next.run(request).await
    } else {
        (StatusCode::FORBIDDEN, format!("the SuperX UI answers only at http://127.0.0.1:{port}\n")).into_response()
    }
}

/// Whether a request's Host names this server: `127.0.0.1` or `localhost`,
/// at `port`, which HTTP leaves out when it is 80.
#[must_use]
pub fn is_its_own(host: &str, port: u16) -> bool {
    let (name, named_port) = match host.rsplit_once(':') {
        Some((name, p)) => match p.parse::<u16>() {
            Ok(p) => (name, p),
            Err(_) => return false,
        },
        None => (host, HTTP_DEFAULT_PORT),
    };
    named_port == port && (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
}

/// Bind and spawn the server, the live events' poller and the sessions
/// tally's keeper, each reading over its own socket.
pub async fn spawn(sockets: Sockets, port: u16) -> Result<()> {
    let Sockets { page, live, events: poller, tally: keeper } = sockets;
    let (events, _) = broadcast::channel(1024);
    let state = AppState {
        kernel: page.clone(),
        live: live.clone(),
        tally: std::sync::Arc::default(),
        tally_read: std::sync::Arc::default(),
        words: std::sync::Arc::default(),
        events: events.clone(),
        answers: Answers::default(),
        capture_watch: std::sync::Arc::default(),
    };
    // Read once, here: resolving it per request would itself await the
    // substrate that might not answer.
    let secs = crate::resolved_read_timeout_secs(&live).await;
    let budget = (secs > 0).then(|| Duration::from_secs(secs));
    // Each substrate query gets a quarter of it, and one retry (#415 QA).
    crate::set_query_timeout(budget);
    let (tally, tally_read, words) = (state.tally.clone(), state.tally_read.clone(), state.words.clone());
    let app = Router::new()
        .route("/api/status", get(api_status))
        .route("/api/capture", get(api_capture))
        .route("/api/agents", get(api_agents))
        .route("/api/sessions", get(api_sessions))
        .route("/api/sessions/{id}/activity", get(api_session_activity))
        .route("/api/sessions/{id}/export", get(api_session_export))
        .route("/api/activity", get(api_activity))
        .route("/api/stats", get(api_stats))
        .route("/api/insights", get(api_insights))
        .route("/api/events", get(api_events))
        .route("/api/command", post(api_command))
        .route_layer(axum::middleware::from_fn_with_state(budget, bounded))
        // The model comparison takes its time (operator, #415 QA): it walks
        // every repository's git, nothing else on the page waits for it,
        // and a slow walk cut off would never finish to be cached. A route
        // added after `route_layer` is outside it.
        .route("/api/compare", get(api_compare))
        .route("/api/tasks", get(api_tasks))
        .fallback(get(static_assets))
        .with_state(state)
        // Outermost, so every route and the page itself are behind it.
        .layer(axum::middleware::from_fn_with_state(port, only_its_own_name));
    let addr = format!("127.0.0.1:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .map_err(|e| KernelError::Module(format!("ui cannot bind {addr}: {e}")))?;
    // Stop means stop (M0): the kernel cancels this token on
    // `modules disable`/`restart`, axum closes the listener and the
    // port is free for the next start.
    let stop = page.module_token(MODULE_NAME);
    let (poller_stop, keeper_stop, words_stop) = (stop.clone(), stop.clone(), stop.clone());
    tokio::spawn(async move {
        let served = axum::serve(listener, app)
            .with_graceful_shutdown(stop.cancelled())
            .await;
        if let Err(e) = served {
            tracing::error!(target: "ui", error = %e, "ui server exited");
        } else {
            tracing::info!(target: "ui", "ui server closed");
        }
    });
    tokio::spawn(sse_poller(poller, events, poller_stop));
    // Started with every query bounded: its first read is all of history.
    tokio::spawn(words_keeper(keeper.clone(), words, tally_read.clone(), words_stop));
    tokio::spawn(tally_keeper(keeper, tally, tally_read, keeper_stop));
    Ok(())
}

/// The sessions tally, kept (#576): all of history read once, then the
/// newest rows at every live poll, until the module stops (M0). The list is
/// answered from it, never by a read of its own.
async fn tally_keeper(
    kernel: Kernel,
    tally: std::sync::Arc<tokio::sync::Mutex<crate::tally::Tally>>,
    tally_read: std::sync::Arc<std::sync::Mutex<TallyRead>>,
    stop: superx_kernel::supervise::CancelToken,
) {
    loop {
        if stop.is_cancelled() {
            tracing::info!(target: "ui", "sessions tally stopped");
            return;
        }
        let read = tally.lock().await.refresh(&kernel).await;
        if let Ok(mut went) = tally_read.lock() {
            *went = match &read {
                Ok(()) => TallyRead::Read,
                Err(e) => TallyRead::Failed(e.to_string()),
            };
        }
        if let Err(e) = read {
            tracing::warn!(target: "ui", error = %e, "the sessions tally could not read the newest rows; it reads them at the next poll");
        }
        let poll = superx_ops::live_poll_secs(&kernel).await;
        tokio::time::sleep(Duration::from_secs(poll)).await;
    }
}

/// How often new rows are noted for the search. A row not noted yet is read
/// by every search, so this moves its cost, never what it finds.
const WORDS_POLL_SECS: u64 = 5; // skill-allow: §9-const — read-path bound, not a policy tunable

/// The longest wait after noting has failed again and again.
const WORDS_POLL_MOST_SECS: u64 = 300; // skill-allow: §9-const — read-path bound, not a policy tunable

/// How long until new rows are noted again, after `failures` in a row.
fn words_wait(failures: u32) -> Duration {
    Duration::from_secs(WORDS_POLL_SECS.saturating_mul(2_u64.saturating_pow(failures)).min(WORDS_POLL_MOST_SECS))
}

/// The search words, kept (#606): everything captured noted once, begun when
/// the tally's own first read is done so that the pages answered from it do
/// not wait, then the newest rows, until the module stops (M0).
async fn words_keeper(
    kernel: Kernel,
    words: std::sync::Arc<crate::search::Words>,
    tally_read: std::sync::Arc<std::sync::Mutex<TallyRead>>,
    stop: superx_kernel::supervise::CancelToken,
) {
    let keep = async {
        let mut failures = 0;
        let mut noted = false;
        // bounded-by: the module's stop, below; every turn waits.
        loop {
            tokio::time::sleep(words_wait(failures)).await;
            if !tally_read.lock().is_ok_and(|went| matches!(*went, TallyRead::Read)) {
                continue;
            }
            let started = std::time::Instant::now();
            match words.refresh(&kernel).await {
                Ok(()) if noted => failures = 0,
                Ok(()) => {
                    (noted, failures) = (true, 0);
                    let size = words.size();
                    tracing::info!(target: "ui", runs = size.runs, bytes = size.bytes, elapsed = ?started.elapsed(), "search words noted");
                }
                Err(e) => {
                    failures += 1;
                    tracing::warn!(target: "ui", error = %e, retry_in = ?words_wait(failures), "the search words could not be read on; a search reads the rows they lack");
                }
            }
        }
    };
    tokio::select! {
        () = stop.cancelled() => tracing::info!(target: "ui", "search words stopped"),
        () = keep => {}
    }
}

/// ONE poller for all SSE clients: bridges the kernel's live
/// primitives into the broadcast channel; idles when nobody listens.
async fn sse_poller(
    kernel: Kernel,
    tx: broadcast::Sender<String>,
    stop: superx_kernel::supervise::CancelToken,
) {
    // One cursor per stream (#413), each a (time, id) position with a
    // look back for rows that commit late (#183).
    let now = chrono::Utc::now();
    let mut actions = crate::activity::LiveCursor::new("telemetry_stream", now);
    let mut messages = crate::activity::LiveCursor::new("message", now);
    loop {
        let poll = superx_ops::live_poll_secs(&kernel).await;
        tokio::time::sleep(Duration::from_secs(poll)).await;
        // A stopped module leaves no tasks behind (M0): the poll
        // boundary is the natural place to notice.
        if stop.is_cancelled() {
            tracing::info!(target: "ui", "sse poller stopped");
            return;
        }
        if tx.receiver_count() == 0 {
            // Nobody watching — skip ahead.
            let now = chrono::Utc::now();
            actions.skip_to(now);
            messages.skip_to(now);
            continue;
        }
        match actions.read::<superx_kernel::TelemetryRecord>(&kernel, SSE_BATCH).await {
            Ok(events) => broadcast_events(&tx, &events),
            Err(e) => tracing::warn!(target: "ui", error = %e, "live actions read failed"),
        }
        match messages.read::<superx_kernel::MessageRecord>(&kernel, SSE_BATCH).await {
            Ok(events) => broadcast_events(&tx, &events),
            Err(e) => tracing::warn!(target: "ui", error = %e, "live messages read failed"),
        }
    }
}

/// Send each event to every SSE client, as its JSON.
fn broadcast_events(tx: &broadcast::Sender<String>, events: &[SseEvent]) {
    for ev in events {
        if let Ok(json) = serde_json::to_string(ev) {
            let _receivers = tx.send(json);
        }
    }
}

/// Serve the dashboard: the exact asset when it exists, index.html as
/// the SPA fallback for route-shaped paths, and a 404 for a file that
/// is not there (#352).
async fn static_assets(uri: axum::http::Uri) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let serve = |name: &str| {
        Assets::get(name).map(|f| {
            let mime = mime_guess::from_path(name).first_or_octet_stream();
            // Cache policy (issue #255): index.html names the
            // content-hashed bundle, so it must ALWAYS be revalidated
            // — a cached entry point pins the browser to a stale
            // dashboard through every rebuild. The hashed assets it
            // points at are immutable by construction.
            let cache = if name.starts_with("assets/") {
                "public, max-age=31536000, immutable"
            } else {
                "no-store"
            };
            (
                [
                    (axum::http::header::CONTENT_TYPE, mime.to_string()),
                    (axum::http::header::CACHE_CONTROL, cache.to_string()),
                ],
                f.data.into_owned(),
            )
                .into_response()
        })
    };
    if let Some(found) = serve(path) {
        return found;
    }
    // The SPA fallback exists for client-side routes, which carry no
    // extension. A FILE request that misses — the bundle an older
    // index.html still names, in an open tab or a back/forward-cache
    // entry — must say so. Served index.html in its place, the browser
    // fails to parse HTML as a script and the tab keeps showing what
    // it last rendered, which the operator read as "the UI reverted"
    // when the truth was "the UI failed to load" (#352).
    if names_a_file(path) {
        return (StatusCode::NOT_FOUND, format!("no such asset: /{path}")).into_response();
    }
    serve("index.html").unwrap_or_else(|| {
        (StatusCode::NOT_FOUND, Html("dashboard not built — run npm run build in crates/superx-mod-ui/ui")).into_response()
    })
}

/// A request path that names a file rather than a route: anything
/// under `assets/`, or whose last segment carries an extension.
fn names_a_file(path: &str) -> bool {
    path.starts_with("assets/") || path.rsplit('/').next().is_some_and(|last| last.contains('.'))
}

/// Is every transcript line captured (#489)? Cached like the session list:
/// the answer moves slowly.
async fn api_capture(State(state): State<AppState>) -> axum::response::Response {
    let kernel = &state.live;
    let ttl = crate::resolved_cache_secs(kernel).await;
    if let Some(body) = state.cached("capture", ttl) {
        return json_body(body);
    }
    let stall_secs = i64::try_from(crate::resolved_stall_secs(kernel).await).unwrap_or(i64::MAX);
    let window = crate::resolved_watch_secs(kernel).await;
    let mut watch = state.capture_watch.lock().await;
    let files = match crate::completeness::check(kernel, &mut watch, chrono::Utc::now(), window).await {
        Ok(files) => Some(files),
        Err(e) => {
            tracing::warn!(target: "ui", error = %e, "capture completeness got no answer");
            None
        }
    };
    let body = serde_json::to_string(&crate::api::CaptureView { stall_secs, files }).unwrap_or_else(|_| "{}".to_string());
    state.remember("capture", &body);
    json_body(body)
}

async fn api_status(State(state): State<AppState>) -> Json<StatusResponse> {
    let kernel = &state.live;
    let mut modules = Vec::new();
    for kind in [NodeKind::KernelModule, NodeKind::Adapter] {
        if let Ok(list) = crate::answered("module list", || kernel.list_with_status(kind)).await {
            for s in list {
                let provisioned = crate::answered("module record", || kernel.latest_module_record(&s.name))
                    .await
                    .ok()
                    .flatten()
                    .map(|r| r.provisioned);
                // D-UI2: a module that serves its own UI publishes its
                // URL on its registry entity; never a link to ourselves,
                // and none to a module that is not active (#553).
                let ui_url = if s.name == crate::MODULE_NAME
                    || !matches!(s.lifecycle, superx_kernel::LifecycleState::Active { .. })
                {
                    None
                } else {
                    match crate::answered("module ui url", || {
                        kernel.get_parameter(s.entity_id.clone(), "attr_module_ui_url")
                    })
                    .await
                    {
                        Ok(Some(superx_kernel::types::Value::String(u))) => Some(u),
                        _ => None,
                    }
                };
                modules.push(ModuleView {
                    name: s.name,
                    kind: kind.type_uid().trim_start_matches("node_").to_string(),
                    lifecycle: s.lifecycle.short_tag().to_string(),
                    version: s.version,
                    module_id: superx_ops::record_uuid(&s.entity_id),
                    provisioned,
                    ui_url,
                });
            }
        }
    }
    let agents = crate::answered("agents", || kernel.list_named_entities("node_agent", "attr_agent_descriptor"))
        .await
        .map(|a| a.len())
        .unwrap_or(0);
    let default_range = crate::resolved_default_range(kernel).await;
    Json(StatusResponse {
        os: "running".into(),
        ui_version: env!("CARGO_PKG_VERSION").into(),
        agents,
        modules,
        default_range,
    })
}

async fn api_agents(State(state): State<AppState>) -> Json<Vec<AgentView>> {
    let kernel = &state.kernel;
    let mut out = Vec::new();
    let (Ok(agents), Ok(sessions), Ok(sources)) = (
        crate::answered("agents", || kernel.list_named_entities("node_agent", "attr_agent_descriptor")).await,
        crate::answered("sessions", || kernel.list_named_entities("node_session", "attr_session_descriptor")).await,
        crate::answered("sources", || kernel.list_named_entities("node_source", "attr_source_descriptor")).await,
    ) else {
        return Json(out);
    };
    let name_of = |payload: &superx_kernel::types::Value| -> Option<String> {
        match payload {
            superx_kernel::types::Value::Object(o) => match o.get("name") {
                Some(superx_kernel::types::Value::String(s)) => Some(s.clone()),
                _ => None,
            },
            _ => None,
        }
    };
    for a in &agents {
        let Some(name) = name_of(&a.payload) else { continue };
        let prefix = format!("{name}/");
        out.push(AgentView {
            agent_id: superx_ops::record_uuid(&a.entity_id),
            sources: sources
                .iter()
                .filter(|s| name_of(&s.payload).is_some_and(|n| n.starts_with(&prefix)))
                .count(),
            sessions: sessions
                .iter()
                .filter(|s| name_of(&s.payload).is_some_and(|n| n.starts_with(&prefix)))
                .count(),
            name,
        });
    }
    Json(out)
}

#[derive(serde::Deserialize)]
struct SessionsQuery {
    agent: Option<String>,
}

async fn api_sessions(
    State(state): State<AppState>,
    Query(q): Query<SessionsQuery>,
) -> axum::response::Response {
    // The small reads, the entity lists and the parameters, go over the
    // lamp's socket; every session's figures come from the running tally
    // (#576), kept by its own task: four reads for each session, one after
    // another, took 31 s. Two pollers within the cache bound share one
    // answer (#390).
    let kernel = &state.live;
    let ttl = crate::resolved_cache_secs(kernel).await;
    let key = format!("sessions:{}", q.agent.clone().unwrap_or_default());
    if let Some(body) = state.cached(&key, ttl) {
        return json_body(body);
    }
    if let Some(output) = state.unread("the sessions are") {
        return not_answered(StatusCode::SERVICE_UNAVAILABLE, &output);
    }
    let mut out = Vec::new();
    let sessions =
        match crate::answered("sessions", || kernel.list_named_entities("node_session", "attr_session_descriptor")).await {
            Ok(sessions) => sessions,
            Err(e) => {
                tracing::warn!(target: "ui", error = %e, "sessions read failed");
                return not_answered(StatusCode::BAD_GATEWAY, &format!("the sessions could not be listed: {e}"));
            }
        };
    // The context bar's denominator — resolved once per request.
    let window = crate::resolved_context_window(kernel).await;
    // Each label is told apart from EVERY session, whatever the filter, so
    // it reads as it does on the Status page (#426).
    let uuids: Vec<String> = sessions.iter().map(|s| superx_ops::record_uuid(&s.entity_id)).collect();
    let short = crate::short_ids(uuids.iter().map(String::as_str));
    // Resolve every agent ONCE — the per-session action count takes a
    // pre-resolved scope instead of re-reading descriptors and
    // re-resolving agents per row (review finding, issue #187).
    let mut agent_ids: std::collections::HashMap<String, superx_kernel::types::RecordId> =
        std::collections::HashMap::new();
    // Without them no session's events are matched by its source key: every
    // count would fall short, unsaid.
    let agents =
        match crate::answered("agents", || kernel.list_named_entities("node_agent", "attr_agent_descriptor")).await {
            Ok(agents) => agents,
            Err(e) => {
                tracing::warn!(target: "ui", error = %e, "agents read failed");
                return not_answered(StatusCode::BAD_GATEWAY, &format!("the agents could not be listed: {e}"));
            }
        };
    for a in &agents {
        if let superx_kernel::types::Value::Object(o) = &a.payload {
            if let Some(superx_kernel::types::Value::String(n)) = o.get("name") {
                agent_ids.insert(n.clone(), a.entity_id.clone());
            }
        }
    }
    // Every session's (agent, source key): what its action events are
    // matched by (#530).
    let scopes: Vec<_> = sessions
        .iter()
        .map(|s| {
            let name = match &s.payload {
                superx_kernel::types::Value::Object(o) => match o.get("name") {
                    Some(superx_kernel::types::Value::String(v)) => v.as_str(),
                    _ => "",
                },
                _ => "",
            };
            let scope = name
                .split_once('/')
                .filter(|(_, src)| !src.is_empty())
                .and_then(|(agent, src)| agent_ids.get(agent).map(|id| (id.clone(), src.to_string())));
            (s.entity_id.clone(), scope)
        })
        .collect();
    let tally = state.tally.lock().await;
    let actions = tally.actions(&scopes);
    for s in sessions {
        let name = match &s.payload {
            superx_kernel::types::Value::Object(o) => match o.get("name") {
                Some(superx_kernel::types::Value::String(v)) => v.clone(),
                _ => continue,
            },
            _ => continue,
        };
        let agent = name.split('/').next().unwrap_or("?").to_string();
        if let Some(want) = &q.agent {
            if agent != *want {
                continue;
            }
        }
        let src = name.split_once('/').map_or("", |(_, r)| r).to_string();
        // TOTAL activity — messages + the session's action events
        // (issue #187: the list counts everything the feed shows).
        let uuid = superx_ops::record_uuid(&s.entity_id);
        let count = tally.lines(&uuid) + actions.get(&uuid).copied().unwrap_or(0);
        let last_active = tally.last_active(&uuid).map(|t| t.to_rfc3339());
        // Token telemetry from the captured raw events (issue #200): a
        // session with no usage data shows nothing.
        let (context_tokens, output_tokens) = tally.tokens(&uuid);
        let context_pct = context_tokens.map(|c| ((c * 100) / window).clamp(0, 100));
        let (model, effort) = tally.model_effort(&uuid);
        out.push(SessionView {
            identity: format!("{agent}/{uuid}"),
            short_id: short.get(&uuid).cloned().unwrap_or_else(|| uuid.clone()),
            session_id: uuid,
            agent,
            src,
            actions: count,
            context_tokens,
            context_pct,
            output_tokens,
            last_active,
            model,
            effort,
        });
    }
    match serde_json::to_string(&out) {
        Ok(body) => {
            state.remember(&key, &body);
            json_body(body)
        }
        Err(e) => not_answered(StatusCode::INTERNAL_SERVER_ERROR, &format!("the sessions could not be written out: {e}")),
    }
}

#[derive(serde::Deserialize)]
struct ActivityQuery {
    limit: Option<u32>,
    /// Walk BACKWARDS from here (RFC3339): the newest page strictly
    /// older than this instant. Absent = the present (issue #241).
    before: Option<String>,
    /// The id of the row at `before`, which breaks a tie between rows
    /// captured in the same instant (#273).
    before_id: Option<String>,
    /// Keyword filter, matched in the engine against captured message
    /// text and action payloads — so it searches ALL history, not just
    /// the page the client happens to hold (issue #241).
    q: Option<String>,
}

/// A blank or whitespace-only keyword is NO filter, not a filter that
/// matches everything by accident.
fn keyword(raw: Option<&String>) -> Option<&str> {
    raw.map(|s| s.trim()).filter(|s| !s.is_empty())
}

/// Session-activity backlog page default and bound (issue #172).
const ACTIVITY_BACKLOG_DEFAULT: u32 = 500; // skill-allow: §9-const — render page default, query-param overridable
const ACTIVITY_BACKLOG_MAX: u32 = 2000; // skill-allow: §9-const — render page bound

/// Parse the backwards cursor. A malformed one is an error, never a
/// silent fall back to the present — that would serve the newest page
/// again and the feed would loop forever instead of paging back.
fn parse_before(
    raw: Option<&String>,
    raw_id: Option<&String>,
) -> std::result::Result<crate::activity::Before, String> {
    let Some(s) = raw else { return Ok(None) };
    let at = chrono::DateTime::parse_from_rfc3339(s)
        .map_err(|e| format!("before must be an RFC3339 timestamp: {e}"))?
        .with_timezone(&chrono::Utc);
    let id = match raw_id {
        None => None,
        Some(i) => Some(
            i.parse::<superx_kernel::types::Uuid>()
                .map_err(|e| format!("before_id must be a row's uuid: {e}"))?,
        ),
    };
    Ok(Some((at, id)))
}

/// Everything the OS captured for one session — messages + actions,
/// merged chronologically (issue #172). Same row shape as the SSE
/// bridge and the global feed (issue #187).
async fn api_session_activity(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<ActivityQuery>,
) -> Response<Vec<SseEvent>> {
    let kernel = &state.kernel;
    let session = match crate::activity::session_named(kernel, &id).await {
        Ok(s) => s,
        Err(e) => return Response::err(e),
    };
    let limit = q
        .limit
        .unwrap_or(ACTIVITY_BACKLOG_DEFAULT)
        .min(ACTIVITY_BACKLOG_MAX);
    let before = match parse_before(q.before.as_ref(), q.before_id.as_ref()) {
        Ok(b) => b,
        Err(e) => return Response::err(e),
    };
    let keyword = keyword(q.q.as_ref());
    match crate::activity::tallied_session_activity(kernel, &state.tally, session, limit, before, keyword).await {
        Ok(events) => Response::ok(events),
        Err(e) => Response::err(e.to_string()),
    }
}

/// The session export's choices (#460): the export panel's, as sent.
#[derive(serde::Deserialize)]
struct ExportQuery {
    include: Option<String>,
    tools: Option<String>,
    format: Option<String>,
    /// The reader's IANA zone; absent, the file carries no times.
    tz: Option<String>,
    /// Only the rows the session view's search matches.
    q: Option<String>,
}

/// One session as one file (#460), streamed as it is written. Choosing
/// the session answers within the request budget like every other read;
/// the file then streams page by page for as long as the session takes,
/// and a read that fails cuts it short of its count line.
async fn api_session_export(
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<ExportQuery>,
) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    let options = match crate::export::ExportOptions::parse(
        q.include.as_deref(),
        q.tools.as_deref(),
        q.format.as_deref(),
        q.tz.as_deref(),
        q.q.as_deref(),
    ) {
        Ok(o) => o,
        Err(e) => return err_response(&e).into_response(),
    };
    let session = match crate::activity::session_named(&state.kernel, &id).await {
        Ok(s) => s,
        Err(e) => return err_response(&e).into_response(),
    };
    let media_type = options.format.media_type();
    let until = chrono::Utc::now();
    let known = match crate::export::Known::from_tally(&state.kernel, &state.tally, &session).await {
        Ok(known) => known,
        Err(e) => return err_response(&e.to_string()).into_response(),
    };
    let file = crate::export::known_session_export(
        state.kernel.clone(),
        session,
        options,
        until,
        crate::export::Pages::default(),
        known,
    );
    (
        [
            (axum::http::header::CONTENT_TYPE, media_type),
            (axum::http::header::CACHE_CONTROL, "no-store"),
        ],
        axum::body::Body::from_stream(file),
    )
        .into_response()
}

/// The Status page's aggregation (issue #228).
#[derive(serde::Deserialize)]
struct RangeQuery {
    range: Option<String>,
    /// The viewer's offset from UTC, in minutes east (#415 review).
    tz: Option<i32>,
}

/// The viewer's clock, for the hours and days the page buckets by: the
/// offset its browser reports, in minutes east of UTC. Absent or out of
/// range, UTC — a stale bookmark still renders.
fn viewer_clock(tz: Option<i32>) -> chrono::FixedOffset {
    tz.and_then(|m| m.checked_mul(60))
        .and_then(chrono::FixedOffset::east_opt)
        .unwrap_or_else(|| chrono::Offset::fix(&chrono::Utc))
}

/// The viewer's offset alone — for the endpoints that take nothing else.
#[derive(serde::Deserialize)]
struct ClockQuery {
    tz: Option<i32>,
}

async fn api_stats(
    State(state): State<AppState>,
    Query(q): Query<RangeQuery>,
) -> axum::response::Response {
    // The parameters over the lamp's socket: the page's may be busy with
    // the very recompute an older answer stands in for (#576).
    let kernel = &state.live;
    let window = crate::resolved_stats_window(kernel).await;
    // Scroll-back (#326): a named range replaces the fixed newest-N
    // read. Unknown values fall back to the window rather than
    // erroring, so a stale bookmark still renders.
    let range = q.range.unwrap_or_else(|| "window".to_string());
    let range = if crate::RANGES.contains(&range.as_str()) {
        range
    } else {
        "window".to_string()
    };
    let clock = viewer_clock(q.tz);
    let ttl = crate::resolved_cache_secs(kernel).await;
    let answer = |walk: &str| {
        let key = format!("stats:{walk}:{window}:{}", clock.local_minus_utc());
        let (kernel, walk, history) = (state.kernel.clone(), walk.to_string(), state.clone());
        let work = async move {
            let totals = history.history(crate::stats::Totals::of).await?;
            let s = crate::stats::stats_for_range_beside(&kernel, totals, window, &walk, clock)
                .await
                .map_err(|e| e.to_string())?;
            serde_json::to_string(&s).map_err(|e| e.to_string())
        };
        let answers = state.answers.clone();
        async move { answers.computed(&key, ttl, work).await }
    };
    match answer(&range).await {
        // What is happening now, from the range that is recomputed in
        // seconds (#591). When that one cannot be read the range's own
        // figures stand.
        Ok(body) if range != NOW_RANGE => match answer(NOW_RANGE).await {
            Ok(now) => json_body(with_now(body, &now)),
            Err(e) => {
                tracing::warn!(target: "ui", range = %range, error = %e, "the live figures could not be read");
                json_body(body)
            }
        },
        Ok(body) => json_body(body),
        Err(e) => {
            tracing::warn!(target: "ui", range = %range, error = %e, "stats read failed");
            not_answered(StatusCode::BAD_GATEWAY, &e)
        }
    }
}

/// The range whose answer says what is happening now: the shortest one.
const NOW_RANGE: &str = "1h";

/// What a stats answer says about now, whatever its range: the sessions
/// with a message inside the activity window, and the last hour's messages
/// and tokens.
const NOW_FIELDS: [&str; 4] = ["sessions_active", "live", "messages_last_hour", "tokens_last_hour"];

/// `body`, a range's stats answer, saying about now what `now`, the
/// [`NOW_RANGE`] answer, says (#591). A long range takes minutes to
/// recompute, and what it read about now at its start is that old when it
/// is served: on 24 hours the page showed no live session while two were
/// working. Either one unreadable leaves `body` as it is.
fn with_now(body: String, now: &str) -> String {
    let (Ok(serde_json::Value::Object(mut whole)), Ok(serde_json::Value::Object(now))) =
        (serde_json::from_str::<serde_json::Value>(&body), serde_json::from_str::<serde_json::Value>(now))
    else {
        return body;
    };
    for field in NOW_FIELDS {
        if let Some(value) = now.get(field) {
            whole.insert(field.to_string(), value.clone());
        }
    }
    serde_json::to_string(&serde_json::Value::Object(whole)).unwrap_or(body)
}

/// Deep statistics (issue #237) — all-history aggregates computed in
/// the engine. Separate from `/api/stats` so the live tiles keep their
/// fast refresh while these poll lazily.
async fn api_insights(State(state): State<AppState>, Query(q): Query<ClockQuery>) -> axum::response::Response {
    // Whole-history, and seconds to compute (#415 review): held for the
    // same while as the Status page's own figures, so two pilots — or two
    // tabs — pay for it once.
    let clock = viewer_clock(q.tz);
    let ttl = crate::resolved_cache_secs(&state.live).await;
    let key = format!("insights:{}", clock.local_minus_utc());
    let (kernel, history) = (state.kernel.clone(), state.clone());
    let work = async move {
        let folded = history.history(|h| crate::insights::fold(h, clock)).await?;
        let s = crate::insights::insights_from(&kernel, folded).await.map_err(|e| e.to_string())?;
        serde_json::to_string(&s).map_err(|e| e.to_string())
    };
    match state.answers.computed(&key, ttl, work).await {
        Ok(body) => json_body(body),
        Err(e) => {
            tracing::warn!(target: "ui", error = %e, "insights read failed");
            not_answered(StatusCode::BAD_GATEWAY, &e)
        }
    }
}

/// Model comparison (#406): the switches, and whether each model
/// stayed on the objective. Same cache lifetime and same reason as
/// [`THROWN_CACHE_SECS`] — it walks git, not the message stream. Computed
/// once however many ask, and an older answer served while the next is
/// computed (#576: a miss took 97 s).
async fn api_compare(State(state): State<AppState>) -> axum::response::Response {
    let kernel = state.kernel.clone();
    let work = async move {
        let runs = crate::thrown::model_runs(&kernel).await.map_err(|e| e.to_string())?;
        let mainlines = crate::resolved_mainline_refs(&kernel).await;
        let c = crate::compare::compare(&runs, &mainlines).await;
        let summary = crate::api::CompareSummary {
            handoffs: c.handoffs,
            deviations: c.deviations,
            repos: c.repos,
            unjudged: c.unjudged,
            computed_at: chrono::Utc::now().to_rfc3339(),
        };
        serde_json::to_string(&summary).map_err(|e| e.to_string())
    };
    match state.answers.computed("compare", held_secs(&state).await, work).await {
        Ok(body) => json_body(body),
        Err(e) => {
            tracing::warn!(target: "ui", error = %e, "model comparison read failed");
            not_answered(StatusCode::BAD_GATEWAY, &e)
        }
    }
}

/// The join (#434): every task, every commit matched to it, and the
/// operator's sittings. Cached for [`THROWN_CACHE_SECS`], as the comparison
/// is, and computed the same way: it walks git and every session.
async fn api_tasks(State(state): State<AppState>) -> axum::response::Response {
    let kernel = state.kernel.clone();
    let work = async move {
        let summary = crate::tasks::tasks(&kernel).await.map_err(|e| e.to_string())?;
        serde_json::to_string(&summary).map_err(|e| e.to_string())
    };
    match state.answers.computed("tasks", held_secs(&state).await, work).await {
        Ok(body) => json_body(body),
        Err(e) => {
            tracing::warn!(target: "ui", error = %e, "task join read failed");
            not_answered(StatusCode::BAD_GATEWAY, &e)
        }
    }
}

/// How long the comparison and the task join are held: [`THROWN_CACHE_SECS`],
/// or not at all when `attr_ui_cache_secs` turns the cache off.
async fn held_secs(state: &AppState) -> u64 {
    if crate::resolved_cache_secs(&state.live).await == 0 {
        0
    } else {
        THROWN_CACHE_SECS
    }
}

/// The GLOBAL feed backlog — everything the OS captured, merged
/// chronologically (issue #187): the Activity page's history.
async fn api_activity(
    State(state): State<AppState>,
    Query(q): Query<ActivityQuery>,
) -> Response<Vec<SseEvent>> {
    let kernel = &state.kernel;
    let limit = q
        .limit
        .unwrap_or(ACTIVITY_BACKLOG_DEFAULT)
        .min(ACTIVITY_BACKLOG_MAX);
    let before = match parse_before(q.before.as_ref(), q.before_id.as_ref()) {
        Ok(b) => b,
        Err(e) => return Response::err(e),
    };
    let read = match keyword(q.q.as_ref()) {
        Some(word) => crate::search::searched_activity(kernel, &state.words, limit, before, word).await,
        None => crate::activity::global_activity(kernel, limit, before, None).await,
    };
    match read {
        Ok(events) => Response::ok(events),
        Err(e) => Response::err(e.to_string()),
    }
}

async fn api_events(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = std::result::Result<Event, Infallible>>> {
    let mut rx = state.events.subscribe();
    let stream = async_stream::stream! {
        loop {
            match rx.recv().await {
                Ok(json) => yield Ok(Event::default().data(json)),
                // Too slow for the stream, this client missed frames. It is
                // told, so it reads the backlog again rather than silently
                // holding a gap (#183).
                Err(broadcast::error::RecvError::Lagged(missed)) => {
                    yield Ok(Event::default().event("resync").data(missed.to_string()))
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    };
    Sse::new(stream).keep_alive(KeepAlive::default())
}

#[derive(serde::Deserialize)]
struct CommandRequest {
    argv: Vec<String>,
}

async fn api_command(
    State(state): State<AppState>,
    Json(req): Json<CommandRequest>,
) -> (StatusCode, Json<serde_json::Value>) {
    let kernel = &state.kernel;
    let Some(cmd) = req.argv.first().map(String::as_str) else {
        return err_response("empty command");
    };
    if !COMMAND_WHITELIST.contains(&cmd) {
        return err_response(&format!(
            "'{cmd}' is not executable from the UI (allowed: {}) — lifecycle commands arrive in UI v1.1",
            COMMAND_WHITELIST.join(", ")
        ));
    }
    let result: std::result::Result<String, String> = match (cmd, req.argv.get(1).map(String::as_str)) {
        ("agents", _) => superx_ops::run_agents(kernel).await,
        ("sessions", agent) => superx_ops::run_sessions(kernel, agent).await,
        ("actions", _) => superx_ops::run_actions(kernel, 50, None).await.map(|(t, _)| t),
        ("read", Some(q)) => match superx_ops::resolve_session(kernel, q).await {
            Ok(id) => superx_ops::run_read(kernel, id).await.map(|(t, _)| t),
            Err(e) => Err(e),
        },
        ("read", None) => Err("usage: read <session fragment>".to_string()),
        ("modules", Some("list") | None) => superx_ops::run_modules_list(kernel).await,
        ("modules", Some(other)) => Err(format!(
            "'modules {other}' is not executable from the UI — use the terminal"
        )),
        _ => Err("unsupported".to_string()),
    };
    // Command history lives in the UI's OWN database (best-effort:
    // an unprovisioned ui db must never break command execution).
    let argv_line = req.argv.join(" ");
    let is_error = result.is_err();
    if let Ok(db) = kernel.module_db(crate::MODULE_NAME).await {
        let outcome = db
            .query("CREATE command_history SET argv = $argv, is_error = $is_error, valid_from = time::now()")
            .bind(("argv", argv_line))
            .bind(("is_error", is_error))
            .await;
        if let Err(e) = outcome {
            tracing::debug!(target: "ui", error = %e, "command history write skipped");
        }
    }
    match result {
        Ok(output) => (
            StatusCode::OK,
            Json(serde_json::json!({ "output": output, "is_error": false })),
        ),
        Err(e) => err_response(&e),
    }
}

fn err_response(msg: &str) -> (StatusCode, Json<serde_json::Value>) {
    (
        StatusCode::BAD_REQUEST,
        Json(serde_json::json!({ "output": msg, "is_error": true })),
    )
}

/// An answer the server could not give, and why (#576, the 2026-10-21
/// review's E1): a 502 when the substrate behind it failed, a 503 while it
/// is not ready, never a 400, which says the request was wrong.
fn not_answered(status: StatusCode, msg: &str) -> axum::response::Response {
    use axum::response::IntoResponse as _;
    (status, Json(serde_json::json!({ "output": msg, "is_error": true }))).into_response()
}

/// Tiny ok/err JSON envelope for endpoints that can fail resolution.
enum Response<T: serde::Serialize> {
    Ok(Json<T>),
    Err((StatusCode, Json<serde_json::Value>)),
}

impl<T: serde::Serialize> Response<T> {
    fn ok(value: T) -> Self {
        Self::Ok(Json(value))
    }
    fn err(msg: String) -> Self {
        Self::Err(err_response(&msg))
    }
}

impl<T: serde::Serialize> axum::response::IntoResponse for Response<T> {
    fn into_response(self) -> axum::response::Response {
        match self {
            Self::Ok(json) => json.into_response(),
            Self::Err(err) => err.into_response(),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_range_says_about_now_what_the_shortest_range_says() {
        let day = r#"{"range":"24h","messages_total":9,"sessions_active":0,"live":[],"messages_last_hour":1,"tokens_last_hour":2}"#;
        let hour = r#"{"range":"1h","messages_total":12,"sessions_active":2,"live":[{"short_id":"a"},{"short_id":"b"}],"messages_last_hour":7,"tokens_last_hour":8}"#;
        let v: serde_json::Value = serde_json::from_str(&super::with_now(day.to_string(), hour)).unwrap_or_default();
        assert_eq!(v["range"], "24h", "the range's own figures stay");
        assert_eq!(v["messages_total"], 9, "the range's own figures stay");
        assert_eq!(v["sessions_active"], 2);
        assert_eq!(v["live"].as_array().map(Vec::len), Some(2));
        assert_eq!((v["messages_last_hour"].clone(), v["tokens_last_hour"].clone()), (7.into(), 8.into()));
        assert_eq!(super::with_now(day.to_string(), "not json"), day, "an unreadable now leaves the range as it is");
    }

    use super::*;

    #[test]
    fn its_own_name_is_the_loopback_address_or_localhost_at_its_port() {
        for host in ["127.0.0.1:5150", "localhost:5150", "LOCALHOST:5150"] {
            assert!(super::is_its_own(host, 5150), "{host}");
        }
        for host in [
            "evil.example:5150",
            "127.0.0.1.evil.example:5150",
            "localhost.:5150",
            "127.0.0.1:5151",
            "127.0.0.1",
            "[::1]:5150",
            "0.0.0.0:5150",
            "127.0.0.1:",
            "",
        ] {
            assert!(!super::is_its_own(host, 5150), "{host}");
        }
        assert!(super::is_its_own("127.0.0.1", 80), "HTTP leaves out port 80");
    }

    #[test]
    fn the_viewers_clock_is_what_the_browser_reports_else_utc() {
        let utc = chrono::Offset::fix(&chrono::Utc);
        assert_eq!(viewer_clock(Some(-240)), chrono::FixedOffset::west_opt(4 * 3600).expect("UTC-4"));
        assert_eq!(viewer_clock(Some(330)), chrono::FixedOffset::east_opt(330 * 60).expect("UTC+5:30"));
        assert_eq!(viewer_clock(None), utc);
        assert_eq!(viewer_clock(Some(100_000)), utc, "past a day is no offset");
        assert_eq!(viewer_clock(Some(i32::MAX)), utc, "and never overflows");
    }

    /// An answer that never comes is a failure within the budget (#415
    /// QA); one inside it passes untouched, and no budget holds nothing.
    /// A route added after the layer, as the model comparison is, takes
    /// its time.
    #[tokio::test]
    async fn a_request_that_never_answers_fails_within_the_budget() {
        use tower::ServiceExt as _;
        // `get` in this module fetches a static asset; routes need axum's.
        use axum::routing::get as route_get;
        // A budget far shorter than any real one; the slow handlers take
        // twice as long, and the generous budget a hundred times.
        const BUDGET: Duration = Duration::from_millis(20); // skill-allow: §9-duration — test fixture, not a policy
        let slow = || async {
            tokio::time::sleep(BUDGET * 2).await;
            "late"
        };
        let app = |budget: Option<Duration>| {
            Router::new()
                .route("/never", route_get(std::future::pending::<&'static str>))
                .route("/slow", route_get(slow))
                .route_layer(axum::middleware::from_fn_with_state(budget, bounded))
                .route("/compare", route_get(slow))
        };
        let call = |app: Router, path: &'static str| {
            app.oneshot(axum::http::Request::get(path).body(axum::body::Body::empty()).expect("request"))
        };

        let never = call(app(Some(BUDGET)), "/never").await.expect("response");
        assert_eq!(never.status(), StatusCode::GATEWAY_TIMEOUT);
        let body = axum::body::to_bytes(never.into_body(), usize::MAX).await.expect("body");
        let body: serde_json::Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(body["is_error"], true);
        let output = body["output"].as_str().unwrap_or_default();
        assert!(
            output.contains(&format!("{BUDGET:?}")) && output.contains(crate::READ_TIMEOUT_SECS_PARAM),
            "{output}"
        );

        let within = call(app(Some(BUDGET * 100)), "/slow").await.expect("response");
        assert_eq!(within.status(), StatusCode::OK, "an answer inside the budget passes");
        let unbounded = call(app(None), "/slow").await.expect("response");
        assert_eq!(unbounded.status(), StatusCode::OK, "no budget, no bound");

        let cut = call(app(Some(BUDGET)), "/slow").await.expect("response");
        assert_eq!(cut.status(), StatusCode::GATEWAY_TIMEOUT, "slower than the budget, inside the layer");
        let compare = call(app(Some(BUDGET)), "/compare").await.expect("response");
        assert_eq!(compare.status(), StatusCode::OK, "the same wait, outside the layer, finishes");
    }

    /// A file that streams for longer than the budget is not cut (#460):
    /// the budget bounds the handler, which answers once the session is
    /// chosen, and the session export's body streams after it.
    #[tokio::test]
    async fn a_streamed_file_outlives_the_budget() {
        use axum::routing::get as route_get;
        use tower::ServiceExt as _;
        const BUDGET: Duration = Duration::from_millis(20); // skill-allow: §9-duration — test fixture, not a policy
        let streamed = || async {
            let body = async_stream::stream! {
                yield Ok::<_, Infallible>(axum::body::Bytes::from_static(b"first "));
                tokio::time::sleep(BUDGET * 5).await;
                yield Ok(axum::body::Bytes::from_static(b"last"));
            };
            axum::body::Body::from_stream(body)
        };
        let app = Router::new()
            .route("/file", route_get(streamed))
            .route_layer(axum::middleware::from_fn_with_state(Some(BUDGET), bounded));
        let response = app
            .oneshot(axum::http::Request::get("/file").body(axum::body::Body::empty()).expect("request"))
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX).await.expect("body");
        assert_eq!(&body[..], b"first last", "the whole file, five budgets long");
    }

    /// A substrate read that gets no answer is asked once more, and a second
    /// miss is an error, not a wait without end (#415 QA).
    #[tokio::test]
    async fn a_substrate_read_that_gets_no_answer_is_asked_again() {
        use std::sync::atomic::{AtomicU32, Ordering};
        const LIMIT: Duration = Duration::from_millis(20); // skill-allow: §9-duration — test fixture, not a policy
        let calls = AtomicU32::new(0);
        let first_hangs = || async {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                std::future::pending::<()>().await;
            }
            Ok(7)
        };
        let answer = crate::answered_within(Some(LIMIT), "test read", first_hangs).await;
        assert_eq!(answer.expect("answered on the retry"), 7);
        assert_eq!(calls.load(Ordering::SeqCst), 2, "asked twice");

        let never = crate::answered_within(Some(LIMIT), "test read", std::future::pending::<Result<i32>>).await;
        assert!(never.is_err_and(|e| e.to_string().contains("twice")));

        let unbounded = crate::answered_within(None, "test read", || async { Ok(1) }).await;
        assert_eq!(unbounded.expect("no bound, no timeout"), 1);
    }

    /// An answer is computed once however many ask, and kept when the one
    /// who started it gives up (#415 QA): under load a range outran the
    /// budget, and every poll began it again from nothing.
    #[tokio::test]
    async fn an_answer_is_computed_once_and_kept_when_its_asker_gives_up() {
        use std::sync::atomic::{AtomicU32, Ordering};
        const STEP: Duration = Duration::from_millis(30); // skill-allow: §9-duration — test fixture, not a policy
        let answers = Answers::default();
        let runs = std::sync::Arc::new(AtomicU32::new(0));
        let slow = |runs: std::sync::Arc<AtomicU32>| async move {
            runs.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(STEP * 2).await;
            Ok::<_, String>("body".to_string())
        };
        let gave_up = tokio::time::timeout(STEP, answers.computed("k", 60, slow(runs.clone()))).await;
        assert!(gave_up.is_err(), "the first asker gives up before the answer");
        let joined = answers.computed("k", 60, slow(runs.clone())).await;
        assert_eq!(joined.as_deref(), Ok("body"), "the next joins the computation under way");
        assert_eq!(runs.load(Ordering::SeqCst), 1, "computed once");
        let cached = answers.computed("k", 60, slow(runs.clone())).await;
        assert_eq!(cached.as_deref(), Ok("body"));
        assert_eq!(runs.load(Ordering::SeqCst), 1, "and then from the cache");
    }

    /// An older answer is served at once while the next is computed behind
    /// it (#576): the Status page waited 27 s on every recompute. Computed
    /// once however many ask meanwhile; with the cache off, nothing older is
    /// served.
    #[tokio::test]
    async fn an_older_answer_is_served_at_once_while_the_next_is_computed() {
        use std::sync::atomic::{AtomicU32, Ordering};
        const STEP: Duration = Duration::from_millis(60); // skill-allow: §9-duration — test fixture, not a policy
        const AGE: Duration = Duration::from_secs(120); // skill-allow: §9-duration — test fixture, not a policy
        let answers = Answers::default();
        let long_ago = std::time::Instant::now().checked_sub(AGE).expect("a clock past two minutes");
        answers.cache.lock().expect("cache").insert("k".to_string(), (long_ago, "old".to_string()));
        let runs = std::sync::Arc::new(AtomicU32::new(0));
        let slow = |runs: std::sync::Arc<AtomicU32>| async move {
            runs.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(STEP).await;
            Ok::<_, String>("new".to_string())
        };
        let at_once = tokio::time::timeout(STEP / 4, answers.computed("k", 60, slow(runs.clone()))).await;
        assert_eq!(at_once.expect("served without waiting").as_deref(), Ok("old"));
        let meanwhile = answers.computed("k", 60, slow(runs.clone())).await;
        assert_eq!(meanwhile.as_deref(), Ok("old"), "still the older while the next is computed");
        tokio::time::sleep(STEP * 3).await;
        let fresh = answers.computed("k", 60, slow(runs.clone())).await;
        assert_eq!(fresh.as_deref(), Ok("new"));
        assert_eq!(runs.load(Ordering::SeqCst), 1, "computed once");
        let off = answers.computed("k", 0, slow(runs.clone())).await;
        assert_eq!((off.as_deref(), runs.load(Ordering::SeqCst)), (Ok("new"), 2), "with the cache off, computed and awaited");

        // A recompute that fails is the answer, not the older body (#415 QA:
        // the page shows the failure and keeps its last good reading).
        answers.cache.lock().expect("cache").insert("f".to_string(), (long_ago, "old".to_string()));
        let fails = || async {
            tokio::time::sleep(STEP).await;
            Err::<String, _>("the substrate did not answer".to_string())
        };
        assert_eq!(answers.computed("f", 60, fails()).await.as_deref(), Ok("old"), "not known to fail yet");
        tokio::time::sleep(STEP * 3).await;
        assert_eq!(answers.computed("f", 60, fails()).await, Err("the substrate did not answer".to_string()));
        tokio::time::sleep(STEP * 3).await;
        let heals = || async { Ok::<_, String>("healed".to_string()) };
        let failing = answers.computed("f", 60, heals()).await;
        assert_eq!(failing, Err("the substrate did not answer".to_string()), "the failure stands while the next is computed");
        tokio::time::sleep(STEP).await;
        assert_eq!(answers.computed("f", 60, heals()).await.as_deref(), Ok("healed"), "a success clears the failure");
    }

    /// Until the tally has read all of history, and while its newest read
    /// fails, the sessions list says so, and why, instead of figures that are
    /// partial or have stopped moving (#576 review); once read, it lists.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_sessions_list_says_why_while_the_tally_is_not_read() {
        let db = surrealdb::engine::any::connect("mem://").await.expect("mem");
        db.use_ns("superx").use_db("kernel").await.expect("nsdb");
        let ddl = superx_kernel::SCHEMA_DDL.replace("$SUPERX_KERNEL_PASSWORD", "test-kernel-password-for-mem-engine");
        db.query(ddl).await.expect("ddl").check().expect("ddl ok");
        let kernel = Kernel::from_db(db);
        for t in superx_kernel::REQUIRED_METAMODEL_TYPES {
            kernel.ensure_type_definition(t.uid, t.category, t.memory_tier).await.expect("seed");
        }
        let state = AppState {
            kernel: kernel.clone(),
            live: kernel.clone(),
            tally: std::sync::Arc::default(),
            tally_read: std::sync::Arc::default(),
            words: std::sync::Arc::default(),
            events: broadcast::channel(1).0,
            answers: Answers::default(),
            capture_watch: std::sync::Arc::default(),
        };
        let list = || async {
            let r = api_sessions(State(state.clone()), Query(SessionsQuery { agent: None })).await;
            let status = r.status();
            let body = axum::body::to_bytes(r.into_body(), usize::MAX).await.expect("body");
            (status, String::from_utf8_lossy(&body).into_owned())
        };
        let (status, body) = list().await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body.contains("being read for the first time"), "{body}");
        *state.tally_read.lock().expect("state") = TallyRead::Failed("the substrate did not answer".to_string());
        let (status, body) = list().await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body.contains("could not be read: the substrate did not answer"), "{body}");
        state.tally.lock().await.refresh(&kernel).await.expect("read");
        *state.tally_read.lock().expect("state") = TallyRead::Read;
        assert_eq!(list().await, (StatusCode::OK, "[]".to_string()));
    }

    /// Noting that keeps failing is tried ever more rarely, up to a limit;
    /// the first success brings it back.
    #[test]
    fn noting_the_words_backs_off() {
        let waits: Vec<u64> = [0, 1, 2, 5, 6, 40].map(|failures| words_wait(failures).as_secs()).to_vec();
        assert_eq!(waits, [5, 10, 20, 160, 300, 300]);
    }

    async fn get(path: &str) -> axum::response::Response {
        static_assets(path.parse::<axum::http::Uri>().expect("uri")).await
    }

    fn content_type(r: &axum::response::Response) -> &str {
        r.headers()
            .get(axum::http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    }

    #[test]
    fn a_route_has_no_extension_and_a_file_has_one() {
        assert!(names_a_file("assets/index-Bca9TEJN.js"));
        assert!(names_a_file("logo.svg"));
        assert!(names_a_file("sessions/report.json"));
        assert!(!names_a_file("status"));
        assert!(!names_a_file("sessions/0199a1b2-7c3d-4e5f-8a9b-0c1d2e3f4a5b"));
        assert!(!names_a_file(""));
    }

    /// The bundle an older index.html still names is gone: the answer
    /// is a 404 that says so, not index.html wearing a script's name
    /// (#352).
    #[tokio::test]
    async fn a_missing_file_is_a_404_not_the_index_page() {
        let gone = get("/assets/index-Bca9TEJN.js").await;
        assert_eq!(gone.status(), StatusCode::NOT_FOUND);
        assert!(content_type(&gone).starts_with("text/plain"), "{}", content_type(&gone));
        let stray = get("/favicon.ico").await;
        assert_eq!(stray.status(), StatusCode::NOT_FOUND);
    }

    /// Everything the fallback was for still works: the root, a
    /// route-shaped path, and a real file with its own type and
    /// cache policy.
    #[tokio::test]
    async fn the_root_routes_and_real_files_still_serve() {
        for path in ["/", "/status", "/sessions/0199a1b2-7c3d-4e5f-8a9b-0c1d2e3f4a5b"] {
            let r = get(path).await;
            assert_eq!(r.status(), StatusCode::OK, "{path}");
            assert!(content_type(&r).starts_with("text/html"), "{path}: {}", content_type(&r));
            assert_eq!(
                r.headers().get(axum::http::header::CACHE_CONTROL).and_then(|v| v.to_str().ok()),
                Some("no-store"),
                "{path}"
            );
        }
        let logo = get("/logo.svg").await;
        assert_eq!(logo.status(), StatusCode::OK);
        assert!(content_type(&logo).starts_with("image/svg+xml"), "{}", content_type(&logo));
    }
}
