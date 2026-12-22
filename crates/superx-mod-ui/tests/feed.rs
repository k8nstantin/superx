//! The activity feed's reads, held to every row there is: a session's
//! actions read where the tally saw them, and everyone's messages looked for
//! in wider and wider stretches of time.

use std::collections::BTreeSet;

use chrono::{DateTime, TimeDelta, TimeZone as _, Utc};
use superx_kernel::types::{Object, RecordId, Uuid, Value};
use superx_kernel::{Kernel, SCHEMA_DDL};
use superx_mod_ui::activity::{global_activity, session_activity, tallied_session_activity, Before, Query};
use superx_mod_ui::api::SseEvent;
use superx_mod_ui::tally::Tally;
use tokio::sync::Mutex;

/// A kernel on the in-memory engine, its schema applied and its types
/// seeded (written from `tests/ui.rs`, a test program of its own).
async fn fresh_kernel() -> Kernel {
    let db = surrealdb::engine::any::connect("mem://").await.expect("mem");
    db.use_ns("superx").use_db("kernel").await.expect("nsdb");
    let ddl = SCHEMA_DDL.replace("$SUPERX_KERNEL_PASSWORD", "test-kernel-password-for-mem-engine");
    db.query(ddl).await.expect("ddl").check().expect("ddl ok");
    let kernel = Kernel::from_db(db);
    for t in superx_kernel::REQUIRED_METAMODEL_TYPES {
        kernel.ensure_type_definition(t.uid, t.category, t.memory_tier).await.expect("seed");
    }
    kernel
}

/// A session and the ways an event names it.
struct Seeded {
    agent: RecordId,
    session: RecordId,
    src: &'static str,
}

async fn seeded(kernel: &Kernel, agent_name: &str, src: &'static str) -> Seeded {
    let agent = kernel.create_entity("node_agent").await.expect("agent");
    let mut d = Object::new();
    d.insert("name".to_string(), Value::String(agent_name.to_string()));
    kernel.supersede_state(agent.clone(), "attr_agent_descriptor", Value::Object(d)).await.expect("agent descriptor");
    let session = kernel.create_entity("node_session").await.expect("session");
    let mut d = Object::new();
    d.insert("name".to_string(), Value::String(format!("{agent_name}/{src}")));
    d.insert("session".to_string(), Value::String(src.to_string()));
    kernel.supersede_state(session.clone(), "attr_session_descriptor", Value::Object(d)).await.expect("session descriptor");
    Seeded { agent, session, src }
}

/// An id minted at `at`, as the kernel mints a row's an instant before it
/// stamps the row.
fn minted(at: DateTime<Utc>) -> Uuid {
    Uuid::new_v7_from_datetime(at.into())
}

/// One message, one event the session emitted and one its agent emitted for
/// its source key, all captured at `at`: a feed's three kinds of row.
async fn captured(kernel: &Kernel, s: &Seeded, at: DateTime<Utc>, word: &str) {
    kernel
        .db()
        .query(
            "CREATE $m CONTENT { session: $s, agent: $a, role: 'user', content: $word, valid_from: $at };
             CREATE $e CONTENT { lifecycle_event: 'message_captured', payload: {}, subject: $s, valid_from: $at };
             CREATE $t CONTENT { lifecycle_event: 'tool_call', payload: { session: $src, tool: $word }, agent: $a, valid_from: $at };",
        )
        .bind(("m", RecordId::new("message", minted(at))))
        .bind(("e", RecordId::new("telemetry_stream", minted(at))))
        .bind(("t", RecordId::new("telemetry_stream", minted(at))))
        .bind(("s", s.session.clone()))
        .bind(("a", s.agent.clone()))
        .bind(("src", s.src.to_string()))
        .bind(("word", word.to_string()))
        .bind(("at", at))
        .await
        .expect("rows")
        .check()
        .expect("rows written");
}

/// Where the page before the oldest row held starts.
fn older_than(rows: &[SseEvent]) -> Before {
    rows.first().map(|r| (r.valid_from.parse().expect("rfc3339"), r.id.parse().ok()))
}

fn ids(rows: &[SseEvent]) -> Vec<&str> {
    rows.iter().map(|r| r.id.as_str()).collect()
}

/// Walk a session's feed to its beginning both ways, page by page: each page
/// read by the tally is the page read from the whole stream. The rows read.
async fn same_pages(kernel: &Kernel, tally: &Mutex<Tally>, s: &Seeded, limit: u32, q: Query<'_>) -> usize {
    let mut before: Before = None;
    let mut read = 0;
    for _ in 0..500 {
        let whole = session_activity(kernel, s.session.clone(), limit, before, q).await.expect("whole");
        let tallied = tallied_session_activity(kernel, tally, s.session.clone(), limit, before, q).await.expect("tallied");
        assert_eq!(ids(&tallied), ids(&whole), "{} limit {limit} before {before:?} q {q:?}", s.src);
        if whole.is_empty() {
            return read;
        }
        read += whole.len();
        before = older_than(&whole);
    }
    panic!("the walk did not end");
}

/// A session's feed read where the tally saw its actions is, page for page,
/// the feed read from the whole stream: for a session long ended, one that
/// goes on, one with no action, with a keyword and without, before the tally
/// has read anything and with rows it has not read yet.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sessions_feed_is_the_same_read_where_the_tally_saw_it() {
    let kernel = fresh_kernel().await;
    let old = seeded(&kernel, "claude_code", "src-old").await;
    let live = seeded(&kernel, "gemini_cli", "src-live").await;
    // Shares its source key with another agent's session.
    let twin = seeded(&kernel, "antigravity", "src-live").await;
    let none = seeded(&kernel, "claude_desktop", "src-none").await;
    let now = Utc::now();
    // Inside one second the engine's index misorders `.178` and `.178501`.
    let second = Utc.timestamp_opt((now - TimeDelta::days(90)).timestamp(), 0).single().expect("a time");
    for micros in [0, 178_000, 178_501, 178_501, 999_999] {
        captured(&kernel, &old, second + TimeDelta::microseconds(micros), "needle").await;
        captured(&kernel, &live, second + TimeDelta::microseconds(micros), "hay").await;
    }
    for n in 1..8 {
        captured(&kernel, &old, second + TimeDelta::hours(n), "hay").await;
        captured(&kernel, &live, now - TimeDelta::days(10 * n), "needle").await;
        captured(&kernel, &twin, now - TimeDelta::hours(n), "hay").await;
    }

    let tally = Mutex::new(Tally::default());
    assert_eq!(same_pages(&kernel, &tally, &old, 5, None).await, 36, "before the tally has read: every row");
    tally.lock().await.refresh(&kernel).await.expect("read");
    // Captured after the tally read, by a session that was over.
    captured(&kernel, &old, Utc::now(), "needle").await;
    for limit in [1, 4, 100] {
        assert_eq!(same_pages(&kernel, &tally, &old, limit, None).await, 39);
        assert_eq!(same_pages(&kernel, &tally, &live, limit, None).await, 36);
        assert_eq!(same_pages(&kernel, &tally, &twin, limit, None).await, 21);
        assert_eq!(same_pages(&kernel, &tally, &none, limit, None).await, 0);
        // The session's own event holds no word: two rows of three match.
        assert_eq!(same_pages(&kernel, &tally, &old, limit, Some("needle")).await, 12);
    }
    captured(&kernel, &none, Utc::now(), "first").await;
    assert_eq!(same_pages(&kernel, &tally, &none, 2, None).await, 3, "rows the tally has not read yet");
}

/// The feed of everyone, walked back page by page over a hundred days with
/// quiet weeks between, reaches every message once, newest first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_feed_of_everyone_reaches_every_message_through_quiet_weeks() {
    let kernel = fresh_kernel().await;
    let s = seeded(&kernel, "claude_code", "src-all").await;
    let now = Utc::now();
    let mut written = 0;
    for back in [
        TimeDelta::seconds(1),
        TimeDelta::minutes(30),
        TimeDelta::hours(5),
        TimeDelta::days(3),
        TimeDelta::days(29),
        TimeDelta::days(60),
        TimeDelta::days(100),
    ] {
        for micros in [0, 178_000, 178_501] {
            captured(&kernel, &s, now - back + TimeDelta::microseconds(micros), "word").await;
            written += 1;
        }
    }
    for limit in [2, 7, 500] {
        let mut before: Before = None;
        let mut seen: Vec<(DateTime<Utc>, String)> = Vec::new();
        for _ in 0..200 {
            let rows = global_activity(&kernel, limit, before, None).await.expect("page");
            if rows.is_empty() {
                break;
            }
            before = older_than(&rows);
            let messages = rows.iter().rev().filter(|r| r.kind == "message");
            seen.extend(messages.map(|r| (r.valid_from.parse().expect("time"), r.id.clone())));
        }
        assert!(seen.windows(2).all(|w| w[0] > w[1]), "limit {limit}: newest first, none twice");
        assert_eq!(seen.iter().map(|(_, id)| id).collect::<BTreeSet<_>>().len(), written, "limit {limit}: every message");
    }
}
