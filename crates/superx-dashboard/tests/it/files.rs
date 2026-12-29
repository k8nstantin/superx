//! Proves the answers of one session's pages on the tests' own database: what
//! each asks, what a call that fails or is never answered becomes, and that an
//! export holds every row (specs/dashboard/637_running_now.xml).

use axum::http::StatusCode;
use axum::Router;
use serde_json::{json, Value as Json};
use superx_jeffe::value::{Object, Uuid, Value};
use superx_jeffe::{Call, Lines};

use crate::gate::Act;
use crate::pages::{ask, get, json_of, pages, text_of};
use crate::rig::{at, clock, Rig};

/// How many messages the session has: more than three questions hold.
const MESSAGES: i64 = 17;

fn line(n: i64) -> String {
    json!({ "type": "assistant", "timestamp": at(n - 200), "message": { "id": format!("r{n}"),
        "model": "m-1", "usage": { "output_tokens": n },
        "content": [{ "type": "text", "text": format!("Line {n} of the KITE.") }] } })
    .to_string()
}

/// A session of 17 messages, one event of the conversation and one that is not,
/// read; and the ids of its messages.
async fn read() -> (Rig, Router, Vec<Uuid>) {
    read_with(&[]).await
}

/// The same with these parameters set.
async fn read_with(set: &[(&str, Json)]) -> (Rig, Router, Vec<Uuid>) {
    let mut rig = Rig::new().await;
    for (name, value) in set {
        rig.set(name, value.clone()).await;
    }
    let message = |n| rig.store.message(1, at(n - 200), &line(n));
    let ids: Vec<Uuid> = (1..=MESSAGES).map(message).collect();
    for (n, kind) in [(20, "system"), (21, "file-history-snapshot")] {
        let text = json!({ "type": kind, "content": "odd", "timestamp": at(n - 200) }).to_string();
        let kind = Some(kind);
        rig.store
            .row(Lines::Event, 1, at(n - 200), kind, Some(&text));
    }
    let mut reading = rig.begin().await;
    while rig.held.going().first_read.is_some() {
        reading.pass(at(0)).await.unwrap();
    }
    rig.gate.made();
    rig.store.asked();
    let router = pages(&rig, clock());
    (rig, router, ids)
}

const SESSION: &str = "/api/session/claude_code/one";

fn export(form: &str) -> String {
    format!("{SESSION}/export?include=everything&tools=full&form={form}")
}

async fn status(router: &Router, path: &str) -> StatusCode {
    ask(router, get(path)).await.status()
}

#[tokio::test(start_paused = true)]
async fn an_export_holds_every_row_byte_for_byte_a_question_at_a_time() {
    let (rig, router, _) = read().await;
    let answer = ask(&router, get(&export("jsonl"))).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let whole = text_of(answer).await;
    let mut lines: Vec<&str> = whole.lines().collect();
    let last: Json = serde_json::from_str(lines.pop().unwrap()).unwrap();
    assert!(last["end of export"]
        .as_str()
        .unwrap()
        .starts_with("19 rows · "));
    assert_eq!(lines.len(), 19);
    for (n, held) in (1..=MESSAGES).zip(&lines) {
        assert_eq!(*held, line(n));
    }
    // Five rows a question at most, and no table asked that has none in it.
    let asked: Vec<usize> = rig.store.asked().iter().map(|(_, rows)| *rows).collect();
    assert_eq!(asked, [5, 5, 5, 2, 2]);
    assert!(rig
        .gate
        .made()
        .iter()
        .all(|call| matches!(call, Call::Texts | Call::Connect)));
}

fn object(fields: &[(&str, Value)]) -> Object {
    let mut object = Object::new();
    for (name, value) in fields {
        object.insert(*name, value.clone());
    }
    object
}

#[tokio::test(start_paused = true)]
async fn a_file_beside_the_conversation_and_a_note_are_in_every_export_and_are_found() {
    let mut rig = Rig::new().await;
    rig.store.message(1, at(-200), &line(1));
    let text = |text: &str| Value::String(text.into());
    let file = |path: &str, content: Value| {
        let kept = object(&[("path", text(path)), ("content", content)]);
        object(&[("kind", text("file")), ("line", Value::Object(kept))])
    };
    let of_a_file = ("transcript_event", Some("file"));
    let long = "The whole OUTPUT.\n".repeat(1_000);
    rig.store
        .without_text(at(-150), of_a_file, file("a.txt", text(&long)));
    let bytes = Value::Bytes(vec![0, 1, 255].into());
    rig.store
        .without_text(at(-140), of_a_file, file("b.png", bytes));
    let note = object(&[("error", text("a cut line"))]);
    rig.store
        .without_text(at(-130), ("capture_error", None), note);
    let mut reading = rig.begin().await;
    while rig.held.going().first_read.is_some() {
        reading.pass(at(0)).await.unwrap();
    }
    assert_eq!(rig.held.facts().aside.without_text, 0);
    let router = pages(&rig, clock());
    for form in ["txt", "md", "jsonl"] {
        let whole = text_of(ask(&router, get(&export(form))).await).await;
        assert_eq!(whole.matches("The whole OUTPUT.").count(), 1_000, "{form}");
        for held in ["a.txt", "b.png", "AAH/", "a cut line"] {
            assert!(whole.contains(held), "{form} {held}");
        }
        let last = whole.lines().last().unwrap();
        assert!(
            last.contains("4 rows") && !last.contains("left out"),
            "{last}"
        );
    }
    let find = "/api/find?q=whole+output&everything=true&session=claude_code/one";
    let found = json_of(ask(&router, get(find)).await).await;
    assert_eq!(found["hits"].as_array().unwrap().len(), 1, "{found}");
}

#[tokio::test(start_paused = true)]
async fn each_form_is_whole_and_the_conversation_alone_says_what_it_leaves_out() {
    let (_rig, router, _) = read().await;
    for form in ["txt", "md"] {
        let whole = text_of(ask(&router, get(&export(form))).await).await;
        for n in 1..=MESSAGES {
            assert!(
                whole.contains(&format!("Line {n} of the KITE.")),
                "{form} {n}"
            );
        }
        let last = whole.lines().last().unwrap();
        assert!(
            last.contains("end of export") && last.contains("19 rows"),
            "{last}"
        );
        assert!(!last.contains("left out"), "{last}");
    }
    let talk = format!("{SESSION}/export?include=conversation&tools=full&form=txt&only=kite");
    let whole = text_of(ask(&router, get(&talk)).await).await;
    let last = whole.lines().last().unwrap();
    assert!(last.contains("17 rows"), "{last}");
    assert!(last.contains("1 without the words, 1 of kinds"), "{last}");
}

#[tokio::test(start_paused = true)]
async fn an_export_a_question_of_which_fails_or_hangs_says_that_it_is_not_whole() {
    let (rig, router, ids) = read().await;
    for act in [Act::Refuse, Act::Hold] {
        rig.store.always(ids[11], act);
        let whole = text_of(ask(&router, get(&export("txt"))).await).await;
        let last = whole.lines().last().unwrap();
        let said = format!(
            "export not whole · it stopped after 10 of 19 rows, at row {}",
            ids[10]
        );
        assert!(last.starts_with(&said), "{last}");
        assert!(!whole.contains("end of export"));
    }
    // The next one goes over a new connection, and is whole.
    rig.store.always(ids[11], Act::Pass);
    let whole = text_of(ask(&router, get(&export("txt"))).await).await;
    assert!(whole.contains("end of export · 19 rows"));
}

#[tokio::test(start_paused = true)]
async fn an_export_nobody_takes_holds_back_no_other() {
    let (_rig, router, _) = read().await;
    let first = ask(&router, get(&export("txt"))).await;
    let second = ask(&router, get(&export("txt"))).await;
    assert_eq!(second.status(), StatusCode::OK);
    let second = text_of(second).await;
    assert!(second.contains("\nend of export · "), "{second}");
    assert_eq!(
        text_of(first).await,
        second,
        "the first goes on when it is taken"
    );
}

#[tokio::test(start_paused = true)]
async fn a_search_looks_back_a_question_at_a_time_until_its_answer_is_full() {
    let seven = json!({ "hits": 7, "secs": 20, "around_chars": 9 });
    let (_rig, router, ids) = read_with(&[("find", seven)]).await;
    let path = "/api/find?q=of+the+kite&session=claude_code/one";
    let found = json_of(ask(&router, get(path)).await).await;
    let rows = |found: &Json| -> Vec<Json> {
        let hits = found["hits"].as_array().unwrap();
        hits.iter().map(|hit| hit["row"].clone()).collect()
    };
    let newest = |skip: usize| -> Vec<Json> {
        let ids = ids.iter().rev().skip(skip).take(7);
        ids.map(|id| json!(id.to_string())).collect()
    };
    assert_eq!(rows(&found), newest(0));
    assert_eq!(found["next"], json!(ids[10].to_string()));
    let on = format!("{path}&before={}", ids[10]);
    let on = json_of(ask(&router, get(&on)).await).await;
    assert_eq!(rows(&on), newest(7));
    let none = json_of(ask(&router, get("/api/find?q=xyz&session=claude_code/one")).await).await;
    assert_eq!((&none["hits"], &none["next"]), (&json!([]), &json!(null)));
    assert_eq!(none["looked"], json!(18));
}

#[tokio::test(start_paused = true)]
async fn a_search_ends_with_its_time_and_says_where_to_look_on() {
    let short = json!({ "hits": 7, "secs": 1, "around_chars": 9 });
    let set = [("find", short), ("catchup_pause_ms", json!(2_000))];
    let (_rig, router, _) = read_with(&set).await;
    let path = "/api/find?q=xyz&session=claude_code/one";
    let found = json_of(ask(&router, get(path)).await).await;
    assert_eq!(
        found["looked"],
        json!(5),
        "one question, and its time was over"
    );
    assert!(found["next"].is_string());
}

#[tokio::test(start_paused = true)]
async fn a_page_of_a_conversation_asks_each_table_once_and_nothing_when_nothing_is_new() {
    let (rig, router, _) = read().await;
    let path = format!("{SESSION}/talk?end");
    let page = json_of(ask(&router, get(&path)).await).await;
    assert_eq!(page["of"], json!(18));
    let lines = page["lines"].as_array().unwrap();
    let last = lines.last().unwrap()["row"].as_str().unwrap();
    assert_eq!(rig.store.asked().len(), 2);
    let path = format!("{SESSION}/talk?after={last}&n=17");
    let more = json_of(ask(&router, get(&path)).await).await;
    assert_eq!(more["lines"], json!([]));
    assert_eq!(status(&router, SESSION).await, StatusCode::OK);
    assert!(rig.store.asked().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_question_for_texts_that_fails_or_hangs_is_an_error_and_never_an_empty_page() {
    let (rig, router, ids) = read().await;
    let newest = ids[16];
    let page = format!("{SESSION}/talk?id={newest}");
    let line = format!("/api/line/{newest}");
    let find = "/api/find?q=kite&session=claude_code/one".to_string();
    for act in [Act::Refuse, Act::Hold] {
        rig.store.always(newest, act);
        for path in [&page, &line, &find] {
            let answer = ask(&router, get(path)).await;
            assert_eq!(answer.status(), StatusCode::INTERNAL_SERVER_ERROR, "{path}");
            assert!(json_of(answer).await["error"].is_string());
        }
    }
    rig.store.always(newest, Act::Pass);
    for path in [&page, &line, &find] {
        assert_eq!(status(&router, path).await, StatusCode::OK, "{path}");
    }
}

#[tokio::test(start_paused = true)]
async fn what_is_not_held_is_not_found_and_a_wrong_address_is_refused() {
    let (rig, router, _) = read().await;
    let strange = Uuid::new_v7();
    let none = "/api/session/claude_code/none";
    for path in [
        none.to_string(),
        format!("{none}/talk?end"),
        format!("{none}/export?include=everything&tools=full&form=txt"),
        format!("{SESSION}/talk?id={strange}"),
        format!("/api/line/{strange}"),
        "/api/find?q=x&session=claude_code/none".to_string(),
        format!("/api/find?q=x&session=claude_code/one&before={strange}"),
    ] {
        assert_eq!(
            status(&router, &path).await,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    for path in [
        format!("{SESSION}/talk?n=1&before=2"),
        format!("{SESSION}/talk?after={strange}"),
        format!("{SESSION}/talk?only=nobody"),
        format!("{SESSION}/export"),
        format!("{SESSION}/export?include=everything&tools=full&form=pdf"),
        "/api/line/1".to_string(),
        "/api/find?q=+&session=claude_code/one".to_string(),
    ] {
        assert_eq!(
            status(&router, &path).await,
            StatusCode::BAD_REQUEST,
            "{path}"
        );
    }
    assert!(rig.gate.made().is_empty(), "none of them asks the database");
    let page = ask(&router, get("/session/claude_code/one/talk")).await;
    assert_eq!(page.status(), StatusCode::OK);
}
