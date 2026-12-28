//! The routes: the pages' answers, and the files of the page itself. It
//! answers GET alone, and only under its own name on this Mac.

mod files;
mod session;

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, Request, State};
use axum::http::uri::Authority;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::{from_fn, from_fn_with_state, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use tokio::net::TcpListener;
use tokio::sync::{watch, Semaphore};

use crate::answers::{Answers, Moment};
use crate::desk::Desk;
use crate::front::{status, Status};
use crate::held::Held;
use crate::looks::{unless_stopped, Clock};
use crate::range::Range;
use crate::sessions::{sessions, Sessions, OPENS_WITH, RANGES};
use crate::system::system;
use crate::time::Zone;
use crate::today::{today, Today};
use crate::{apart, MODULE_NAME};

/// The port HTTP leaves out of a request's Host.
const HTTP_DEFAULT_PORT: u16 = 80; // skill-allow: §9-const — HTTP's own default port (RFC 9110), not a policy tunable
/// The addresses of the pages, which are no files: Status, Sessions, and Today
/// until its sections have moved to their own pages.
const PAGES: [&str; 3] = ["/", "/sessions", "/today"];
/// The page's own file.
const INDEX: &str = "index.html";
/// The page loads nothing from any other address, and stands in no other page.
const CONTENT: &str =
    "default-src 'self'; style-src 'self' 'unsafe-inline'; frame-ancestors 'none'";

/// The built page, carried inside the program.
#[derive(rust_embed::RustEmbed)]
#[folder = "ui/dist/"]
struct Files;

/// What an answer is made from.
#[derive(Clone)]
pub struct Pages {
    held: Arc<Held>,
    desk: Arc<Desk>,
    answers: Arc<Answers>,
    /// The turn of the exports: one at a time.
    exporting: Arc<Semaphore>,
    zone: Zone,
    clock: Clock,
}

impl Pages {
    /// The pages of what is held, none asked for yet; the texts of a
    /// conversation are asked for at `desk`.
    #[must_use]
    pub fn new(held: Arc<Held>, desk: Arc<Desk>, zone: Zone, clock: Clock) -> Self {
        Self {
            held,
            desk,
            answers: Arc::default(),
            exporting: Arc::new(Semaphore::new(1)),
            zone,
            clock,
        }
    }

    /// The page Today, of the facts of one moment.
    fn today(&self, now: chrono::DateTime<chrono::Utc>) -> Today {
        let resolved = self.held.params();
        let going = self.held.going();
        let facts = self.held.facts();
        let outside = self.held.outside();
        let clock = (now, self.zone);
        today(clock, (&facts, &going), &outside, &resolved.params)
    }

    /// The page Status, of the facts of one moment and one range.
    fn status(&self, now: chrono::DateTime<chrono::Utc>, range: Range) -> Status {
        let resolved = self.held.params();
        let going = self.held.going();
        let facts = self.held.facts();
        let outside = self.held.outside();
        let clock = (now, self.zone);
        status(clock, (&facts, &going), &outside, &resolved.params, range)
    }

    /// The page Sessions, of the facts of one moment and one range.
    fn sessions(&self, now: chrono::DateTime<chrono::Utc>, range: Range) -> Sessions {
        let resolved = self.held.params();
        let going = self.held.going();
        let facts = self.held.facts();
        let outside = self.held.outside();
        let clock = (now, self.zone);
        sessions(clock, (&facts, &going), &outside, &resolved.params, range)
    }
}

/// A failure, as it is answered.
#[derive(serde::Serialize)]
struct Failed {
    error: String,
    /// How far the first read is, of 1, while it goes on.
    #[serde(skip_serializing_if = "Option::is_none")]
    first_read: Option<f64>,
}

fn failed(status: StatusCode, error: impl Into<String>) -> Response {
    let error = error.into();
    let first_read = None;
    (status, Json(Failed { error, first_read })).into_response()
}

/// Every route, for the server at `port`.
pub fn router(pages: Pages, port: u16) -> Router {
    Router::new()
        .route("/api/status", get(status_page))
        .route("/api/sessions", get(sessions_page))
        .route("/api/today", get(today_page))
        .route("/api/system", get(system_page))
        .route("/api/session/{agent}/{key}", get(session::head_answer))
        .route("/api/session/{agent}/{key}/talk", get(session::talk_answer))
        .route(
            "/api/session/{agent}/{key}/export",
            get(files::export_answer),
        )
        .route("/api/find", get(files::find_answer))
        .route("/api/line/{row}", get(session::line_answer))
        .route("/session/{agent}/{key}/talk", get(session::page))
        .route("/api/{*rest}", any(no_such_answer))
        .fallback(file)
        .layer(from_fn(only_get))
        .layer(from_fn_with_state(port, only_its_own_name))
        .with_state(pages)
}

/// Serves `router` on `listener` until `stop`; answers under way then get
/// `bound`.
pub async fn serve(
    listener: TcpListener,
    router: Router,
    mut stop: watch::Receiver<bool>,
    bound: Duration,
) {
    let mut asked = stop.clone();
    let stopped = async move {
        unless_stopped(&mut asked, std::future::pending::<()>()).await;
    };
    let serving = axum::serve(listener, router).with_graceful_shutdown(stopped);
    let serving = std::future::IntoFuture::into_future(serving);
    tokio::pin!(serving);
    let ended = match unless_stopped(&mut stop, &mut serving).await {
        Some(ended) => ended,
        None => match tokio::time::timeout(bound, serving).await {
            Ok(ended) => ended,
            Err(_) => return log_cut(bound),
        },
    };
    if let Err(e) = ended {
        log_ended(&e);
    }
}

/// Every request, before any route: answered only when it names this server,
/// refused otherwise. The server holds the operator's conversations, and a page
/// from anywhere else could read them by pointing a name of its own at
/// 127.0.0.1 (DNS rebinding); the browser sends that name as the request's
/// Host. Written from `only_its_own_name` of crates/superx-mod-ui/src/server.rs
/// on 2026-12-26.
async fn only_its_own_name(State(port): State<u16>, request: Request, next: Next) -> Response {
    let named = request.headers().get(header::HOST);
    let named = named.and_then(|host| host.to_str().ok());
    let named = named.or_else(|| request.uri().authority().map(Authority::as_str));
    if !named.is_some_and(|host| is_its_own(host, port)) {
        let own = format!("this page is at http://127.0.0.1:{port} and nowhere else");
        return failed(StatusCode::FORBIDDEN, own);
    }
    let mut answer = next.run(request).await;
    let headers = answer.headers_mut();
    let safe = [
        (header::CONTENT_SECURITY_POLICY, CONTENT),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "no-cache"),
    ];
    headers.extend(safe.map(|(name, value)| (name, HeaderValue::from_static(value))));
    answer
}

/// Whether a request's Host names this server: `127.0.0.1` or `localhost`, at
/// `port`, which HTTP leaves out when it is 80.
#[must_use]
pub fn is_its_own(host: &str, port: u16) -> bool {
    let (name, named) = match host.rsplit_once(':') {
        Some((name, named)) => (name, named.parse().ok()),
        None => (host, Some(HTTP_DEFAULT_PORT)),
    };
    named == Some(port) && (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
}

async fn only_get(request: Request, next: Next) -> Response {
    if request.method() == Method::GET {
        next.run(request).await
    } else {
        failed(StatusCode::METHOD_NOT_ALLOWED, "it answers GET alone")
    }
}

async fn no_such_answer() -> Response {
    failed(StatusCode::NOT_FOUND, "there is no such answer")
}

async fn system_page(State(pages): State<Pages>) -> Response {
    Json(system(&pages.held, (pages.clock)())).into_response()
}

async fn today_page(State(pages): State<Pages>, headers: HeaderMap) -> Response {
    let page = PageOf {
        held_as: ("today", ""),
        said: "the page Today",
    };
    computed_page(pages, &headers, page, Pages::today).await
}

/// What a page of a range is asked for.
#[derive(serde::Deserialize)]
struct Asked {
    range: Option<String>,
}

impl Asked {
    /// The range asked for, `else_it` without one; none when it is none of `of`.
    fn range(&self, of: &[Range], else_it: Range) -> Option<Range> {
        let Some(name) = self.range.as_deref() else {
            return Some(else_it);
        };
        Range::named(name).filter(|range| of.contains(range))
    }
}

/// The answer to a range that is none of `of`.
fn no_such_range(of: &[Range]) -> Response {
    let names: Vec<&str> = of.iter().map(|range| range.name()).collect();
    let error = format!("a range is one of {}", names.join(", "));
    failed(StatusCode::BAD_REQUEST, error)
}

async fn status_page(
    State(pages): State<Pages>,
    Query(asked): Query<Asked>,
    headers: HeaderMap,
) -> Response {
    let opens_with = pages.held.params().params.default_range;
    let Some(range) = asked.range(&Range::EVERY, opens_with) else {
        return no_such_range(&Range::EVERY);
    };
    let made = move |pages: &Pages, now| pages.status(now, range);
    let page = PageOf {
        held_as: ("status", range.name()),
        said: "the page Status",
    };
    computed_page(pages, &headers, page, made).await
}

async fn sessions_page(
    State(pages): State<Pages>,
    Query(asked): Query<Asked>,
    headers: HeaderMap,
) -> Response {
    let Some(range) = asked.range(&RANGES, OPENS_WITH) else {
        return no_such_range(&RANGES);
    };
    let made = move |pages: &Pages, now| pages.sessions(now, range);
    let page = PageOf {
        held_as: ("sessions", range.name()),
        said: "the page Sessions",
    };
    computed_page(pages, &headers, page, made).await
}

/// Which page is computed.
struct PageOf {
    /// What its answer is held under: its name, and its range.
    held_as: (&'static str, &'static str),
    /// What an error calls it.
    said: &'static str,
}

/// A page's answer, computed once for each state of the facts and held; while the first read goes on, how far it is.
async fn computed_page<T: serde::Serialize>(
    pages: Pages,
    headers: &HeaderMap,
    page: PageOf,
    made: impl FnOnce(&Pages, chrono::DateTime<chrono::Utc>) -> T + Send + 'static,
) -> Response {
    if let first_read @ Some(_) = pages.held.going().first_read {
        let error = "the lines are being read".to_string();
        let still = Json(Failed { error, first_read });
        return (StatusCode::SERVICE_UNAVAILABLE, still).into_response();
    }
    let resolved = pages.held.params();
    let (limit, most) = (resolved.params.command, resolved.params.page);
    let computing = move || {
        let changes = pages.held.changes();
        let now = (pages.clock)();
        let moment = Moment { changes, now };
        let made = || made(&pages, now);
        pages.answers.of(page.held_as, (moment, most), made)
    };
    let answer = match apart(limit, page.said, computing).await {
        Ok(Ok(answer)) => answer,
        Ok(Err(e)) => return failed(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        Err(e) => return not_computed(&e),
    };
    let asked = headers.get(header::IF_NONE_MATCH);
    let mark = [(header::ETAG, answer.mark.clone())];
    if asked.is_some_and(|asked| asked.as_bytes() == answer.mark.as_bytes()) {
        return (StatusCode::NOT_MODIFIED, mark).into_response();
    }
    let json = [(header::CONTENT_TYPE, "application/json")];
    (mark, json, answer.body).into_response()
}

fn not_computed(e: &crate::Error) -> Response {
    log_failed(e);
    failed(StatusCode::INTERNAL_SERVER_ERROR, e.said())
}

/// A file of the page, or the page itself at its addresses.
async fn file(uri: Uri) -> Response {
    let path = uri.path();
    let name = if PAGES.contains(&path) {
        INDEX
    } else {
        path.trim_start_matches('/')
    };
    built(name)
}

/// The built file of this name.
fn built(name: &str) -> Response {
    let Some(file) = Files::get(name) else {
        return failed(StatusCode::NOT_FOUND, "there is no such page");
    };
    let kind = mime_guess::from_path(name).first_or_octet_stream();
    let kind = [(header::CONTENT_TYPE, kind.to_string())];
    (kind, file.data.into_owned()).into_response()
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_failed(e: &crate::Error) {
    tracing::warn!(target: MODULE_NAME, error = %e.said(), "a page could not be computed; it is computed again when it is asked for");
}

fn log_cut(bound: Duration) {
    tracing::warn!(target: MODULE_NAME, limit_ms = bound.as_millis(), "answers under way were cut at the stop");
}

fn log_ended(e: &std::io::Error) {
    tracing::error!(target: MODULE_NAME, error = %e, "the server of the pages ended; the program ends");
}
