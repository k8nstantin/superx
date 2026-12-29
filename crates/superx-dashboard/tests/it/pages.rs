//! Proves 7 and 14 of specs/dashboard/631_dashboard.xml for the routes: each
//! answer and each error with its status, and to nobody else.

use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use axum::body::{to_bytes, Body};
use axum::http::{header, Request, Response, StatusCode};
use axum::Router;
use serde_json::{json, Value as Json};
use superx_dashboard::http::{router, Pages};
use superx_dashboard::looks::Clock;
use tower::ServiceExt as _;

use crate::rig::{at, clock, work, zone, Rig};

const HOST: &str = "127.0.0.1:6001";

pub fn pages(rig: &Rig, clock: Clock) -> Router {
    let desk = Arc::clone(&rig.desk);
    router(Pages::new(Arc::clone(&rig.held), desk, zone(), clock), 6001)
}

pub fn get(path: &str) -> Request<Body> {
    let request = Request::get(path).header(header::HOST, HOST);
    request.body(Body::empty()).unwrap()
}

pub async fn ask(router: &Router, request: Request<Body>) -> Response<Body> {
    router.clone().oneshot(request).await.unwrap()
}

pub async fn json_of(response: Response<Body>) -> Json {
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&body).unwrap()
}

pub async fn text_of(response: Response<Body>) -> String {
    let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    String::from_utf8(body.to_vec()).unwrap()
}

/// One session with one reply, read.
async fn read() -> Rig {
    let mut rig = Rig::new().await;
    rig.store.message(1, at(-100), &work("r1", -100));
    rig.begin().await.pass(at(0)).await.unwrap();
    rig
}

#[tokio::test(start_paused = true)]
async fn while_the_first_read_goes_on_it_says_how_far() {
    let mut rig = Rig::new().await;
    let _reading = rig.begin().await;
    rig.held.note(|going| going.first_read = Some(0.42));
    let router = pages(&rig, clock());
    let answer = ask(&router, get("/api/today")).await;
    assert_eq!(answer.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(json_of(answer).await["first_read"], json!(0.42));
    let answer = ask(&router, get("/api/status")).await;
    assert_eq!(answer.status(), StatusCode::SERVICE_UNAVAILABLE);
    let answer = ask(&router, get("/api/system")).await;
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(json_of(answer).await["first_read"], json!(0.42));
}

#[tokio::test(start_paused = true)]
async fn an_answer_is_sent_once_and_opening_a_page_asks_no_database() {
    let rig = read().await;
    rig.gate.made();
    let router = pages(&rig, clock());
    let answer = ask(&router, get("/api/today")).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let mark = answer.headers()[header::ETAG].clone();
    let page = json_of(answer).await;
    // One session runs, and nothing says that none does.
    assert_eq!(page["running"]["cards"].as_array().map(Vec::len), Some(1));
    assert_eq!(page["running"]["none"], json!(null));
    let not_known =
        "The product of 1 folder is not known yet: the work there stands under “No product”.";
    assert_eq!(page["not_known"], json!([not_known]));
    let mut again = get("/api/today");
    again.headers_mut().insert(header::IF_NONE_MATCH, mark);
    let again = ask(&router, again).await;
    assert_eq!(again.status(), StatusCode::NOT_MODIFIED);
    assert!(rig.gate.made().is_empty());
}

/// Proves 8 of specs/dashboard/637_running_now.xml.
#[tokio::test(start_paused = true)]
async fn status_answers_for_each_range_and_asks_no_database() {
    let rig = read().await;
    rig.gate.made();
    let router = pages(&rig, clock());
    let mut marks = Vec::new();
    for range in ["newest", "1h", "6h", "24h", "7d", "30d", "all"] {
        let path = format!("/api/status?range={range}");
        let answer = ask(&router, get(&path)).await;
        assert_eq!(answer.status(), StatusCode::OK, "{range}");
        marks.push(answer.headers()[header::ETAG].clone());
        let page = json_of(answer).await;
        assert_eq!(page["range"], json!(range));
        let rows = page["now"]["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["messages"], json!("1"), "one reply, one row");
        // The row opens the session's conversation, in this dashboard.
        assert_eq!(rows[0]["opens"], json!("/session/claude_code/one/talk"));
    }
    let mut again = get("/api/status?range=1h");
    let mark = marks[1].clone();
    again.headers_mut().insert(header::IF_NONE_MATCH, mark);
    let again = ask(&router, again).await;
    assert_eq!(again.status(), StatusCode::NOT_MODIFIED);
    let without = json_of(ask(&router, get("/api/status")).await).await;
    assert_eq!(without["range"], json!("24h"));
    for wrong in ["2h", "", "24H"] {
        let path = format!("/api/status?range={wrong}");
        let answer = ask(&router, get(&path)).await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{wrong}");
    }
    assert!(rig.gate.made().is_empty());
}

#[tokio::test(start_paused = true)]
async fn sessions_answers_for_each_of_its_ranges_and_asks_no_database() {
    let rig = read().await;
    rig.gate.made();
    let router = pages(&rig, clock());
    for range in ["24h", "7d", "30d", "all"] {
        // Asked first, so that an answer held for it would be seen here.
        let status = ask(&router, get(&format!("/api/status?range={range}"))).await;
        assert!(json_of(status).await["now"].is_object());
        let answer = ask(&router, get(&format!("/api/sessions?range={range}"))).await;
        assert_eq!(answer.status(), StatusCode::OK, "{range}");
        let page = json_of(answer).await;
        assert_eq!(page["range"], json!(range));
        let rows = page["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["opens"], json!("/session/claude_code/one/talk"));
    }
    let without = json_of(ask(&router, get("/api/sessions")).await).await;
    assert_eq!(without["range"], json!("7d"));
    for wrong in ["1h", "ever", ""] {
        let answer = ask(&router, get(&format!("/api/sessions?range={wrong}"))).await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{wrong}");
    }
    assert!(rig.gate.made().is_empty());
}

#[tokio::test(start_paused = true)]
async fn it_answers_get_alone_under_its_own_name_alone() {
    let rig = read().await;
    let router = pages(&rig, clock());
    for path in [
        "/",
        "/today",
        "/sessions",
        "/api/status",
        "/api/sessions",
        "/api/today",
        "/api/system",
        "/index.html",
    ] {
        for host in [
            "evil.example:6001",
            "127.0.0.1",
            "127.0.0.1:5150",
            "",
            "localhost:x",
        ] {
            let request = Request::get(path).header(header::HOST, host);
            let refused = ask(&router, request.body(Body::empty()).unwrap()).await;
            assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{path} {host}");
        }
        for method in ["POST", "PUT", "DELETE", "HEAD", "OPTIONS"] {
            let request = Request::builder().method(method).uri(path);
            let request = request.header(header::HOST, "localhost:6001");
            let refused = ask(&router, request.body(Body::empty()).unwrap()).await;
            assert_eq!(refused.status(), StatusCode::METHOD_NOT_ALLOWED, "{method}");
        }
    }
    let other = ask(&router, get("/today")).await;
    assert_eq!(other.status(), StatusCode::OK);
    let page = ask(&router, get("/")).await;
    assert_eq!(page.status(), StatusCode::OK);
    let content = page.headers()[header::CONTENT_SECURITY_POLICY]
        .to_str()
        .unwrap();
    assert!(content.starts_with("default-src 'self'"));
    assert!(page.headers()[header::CONTENT_TYPE]
        .to_str()
        .unwrap()
        .starts_with("text/html"));
    for path in ["/api/nothing", "/nothing", "/../Cargo.toml"] {
        assert_eq!(
            ask(&router, get(path)).await.status(),
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_page_whose_computing_fails_is_an_error_and_the_others_answer() {
    let rig = read().await;
    let times = Mutex::new(0);
    let breaks_once: Clock = Arc::new(move || {
        let mut times = times
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *times += 1;
        assert!(*times > 1, "the test's own fault");
        at(0)
    });
    let router = pages(&rig, breaks_once);
    let broken = ask(&router, get("/api/today")).await;
    assert_eq!(broken.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert!(json_of(broken).await["error"]
        .as_str()
        .unwrap()
        .contains("the page Today"));
    assert_eq!(
        ask(&router, get("/api/system")).await.status(),
        StatusCode::OK
    );
    assert_eq!(
        ask(&router, get("/api/today")).await.status(),
        StatusCode::OK
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_that_takes_too_long_is_an_error() {
    let rig = read().await;
    let (free, held) = mpsc::channel::<()>();
    let (begun, begins) = tokio::sync::oneshot::channel();
    let (held, begun) = (Mutex::new(held), Mutex::new(Some(begun)));
    let holds: Clock = Arc::new(move || {
        if let Some(begun) = begun.lock().unwrap().take() {
            begun.send(()).unwrap();
        }
        let ended = held.lock().unwrap().recv();
        assert!(ended.is_err(), "it is let go when the test ends");
        at(0)
    });
    let router = pages(&rig, holds);
    let asking = tokio::spawn(async move { ask(&router, get("/api/today")).await });
    begins.await.unwrap();
    tokio::time::advance(Duration::from_secs(31)).await;
    let late = asking.await.unwrap();
    drop(free);
    assert_eq!(late.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let error = json_of(late).await["error"].to_string();
    assert!(error.contains("took longer than 30000 ms"), "{error}");
}
