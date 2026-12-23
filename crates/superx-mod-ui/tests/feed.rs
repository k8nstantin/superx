//! The activity feed's reads, held to every row there is: a session's
//! actions read where the tally saw them, in its feed and in its export,
//! everyone's messages looked for in wider and wider stretches of time, and
//! a keyword only where the noted words say it can be.

use std::collections::BTreeSet;

use chrono::{DateTime, TimeDelta, TimeZone as _, Utc};
use superx_kernel::types::{Object, RecordId, Uuid, Value};
use superx_kernel::{Kernel, SCHEMA_DDL};
use superx_mod_ui::activity::{global_activity, session_activity, tallied_session_activity, Before, Query};
use superx_mod_ui::api::SseEvent;
use superx_mod_ui::export::{known_session_export, session_export, ExportOptions, Known, Pages};
use superx_mod_ui::search::searched_activity;
use superx_mod_ui::tally::Tally;
use superx_mod_ui::words::Words;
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

/// Walk everyone's feed for `word` to its beginning both ways, page by page:
/// each page of the search is the page read from the whole tables. The rows
/// found.
async fn same_found(kernel: &Kernel, words: &Words, limit: u32, word: &str) -> usize {
    let mut before: Before = None;
    let mut found = 0;
    for _ in 0..500 {
        let whole = global_activity(kernel, limit, before, Some(word)).await.expect("whole");
        let searched = searched_activity(kernel, words, limit, before, word).await.expect("searched");
        assert_eq!(ids(&searched), ids(&whole), "{word:?} limit {limit} before {before:?}");
        let lines = |rows: &[SseEvent]| rows.iter().map(|r| r.rendered.clone()).collect::<Vec<_>>();
        assert_eq!(lines(&searched), lines(&whole), "{word:?}: the rows as the page shows them");
        if whole.is_empty() {
            return found;
        }
        found += whole.len();
        before = older_than(&whole);
    }
    panic!("the walk did not end");
}

/// A keyword search finds, page for page, what the read of every row finds:
/// before anything is noted, once all is, with rows not noted yet, and for a
/// word in a long text, in two bytes, in another case and nowhere.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_search_finds_what_a_read_of_every_row_finds() {
    let kernel = fresh_kernel().await;
    let s = seeded(&kernel, "claude_code", "src-search").await;
    let now = Utc::now();
    let second = Utc.timestamp_opt((now - TimeDelta::days(40)).timestamp(), 0).single().expect("a time");
    for micros in [0, 178_000, 178_501, 178_501, 999_999] {
        captured(&kernel, &s, second + TimeDelta::microseconds(micros), "a Needle").await;
    }
    // Longer than a page brings: its end is noted after it.
    let long = format!("{} the long needle", "hay ".repeat(6_000));
    captured(&kernel, &s, now - TimeDelta::days(20), &long).await;
    for n in 1..6 {
        captured(&kernel, &s, now - TimeDelta::hours(7 * n), if n % 2 == 0 { "hay" } else { "ΣΊΣΥΦΟΣ needle" }).await;
    }
    let words = Words::default();
    // Every word is in a message and in the event its agent emitted.
    let found = [("needle", 18), ("NEEDLE", 18), ("long needle", 2), ("ne", 18), ("σίσυφος", 6), ("nowhere", 0), ("tool_call", 11)];
    for (word, n) in found {
        assert_eq!(same_found(&kernel, &words, 4, word).await, n, "{word}: before anything is noted");
    }
    words.refresh(&kernel, std::time::Duration::ZERO).await.expect("noted");
    assert!(words.size().runs > 0);
    for limit in [1, 100] {
        for (word, n) in found {
            assert_eq!(same_found(&kernel, &words, limit, word).await, n, "{word}: once all is noted");
        }
    }
    captured(&kernel, &s, Utc::now(), "a new needle").await;
    assert_eq!(same_found(&kernel, &words, 3, "new needle").await, 2, "rows not noted yet");
    words.refresh(&kernel, std::time::Duration::ZERO).await.expect("noted");
    words.refresh(&kernel, std::time::Duration::ZERO).await.expect("noted");
    // Just noted, and still inside the time a late row may commit in: the
    // same rows lie in a run and in what every search reads.
    for limit in [1, 2, 3, 100] {
        assert_eq!(same_found(&kernel, &words, limit, "needle").await, 20, "and once they are");
    }
    // An older client's cursor names a time and no id.
    let cut: Before = Some((second + TimeDelta::microseconds(178_501), None));
    let whole = global_activity(&kernel, 100, cut, Some("needle")).await.expect("whole");
    let searched = searched_activity(&kernel, &words, 100, cut, "needle").await.expect("searched");
    assert_eq!((whole.len(), ids(&searched)), (4, ids(&whole)), "a cursor that names no id");
    assert_eq!(searched_activity(&kernel, &words, 0, None, "needle").await.expect("none asked for").len(), 0);
}

/// A row the kernel did not write has no place in the order of ids: with one
/// in a table, a search still finds it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_search_finds_a_row_whose_id_is_no_uuid() {
    let kernel = fresh_kernel().await;
    let s = seeded(&kernel, "claude_code", "src-odd").await;
    captured(&kernel, &s, Utc::now() - TimeDelta::days(3), "needle").await;
    kernel
        .db()
        .query("CREATE telemetry_stream:odd CONTENT { lifecycle_event: 'odd', payload: { detail: 'a needle' }, valid_from: $at }")
        .bind(("at", Utc::now() - TimeDelta::days(2)))
        .await
        .expect("row")
        .check()
        .expect("row written");
    let words = Words::default();
    words.refresh(&kernel, std::time::Duration::ZERO).await.expect("noted");
    let rows = searched_activity(&kernel, &words, 10, None, "needle").await.expect("found");
    assert_eq!(rows.len(), 3);
}

/// The file an export stream writes.
async fn written(stream: impl futures_core::Stream<Item = superx_kernel::Result<axum::body::Bytes>>) -> String {
    let mut stream = std::pin::pin!(stream);
    let mut file = Vec::new();
    while let Some(piece) = std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await {
        file.extend_from_slice(&piece.expect("a piece"));
    }
    String::from_utf8(file).expect("utf-8")
}

/// An export that reads the actions where the tally saw them writes, byte
/// for byte, the file read from the whole stream: for a session long ended,
/// one that goes on and one with no action, with rows the tally has not read
/// yet, in small pages and with a keyword.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_export_is_the_same_file_read_where_the_tally_saw_it() {
    let kernel = fresh_kernel().await;
    let old = seeded(&kernel, "claude_code", "src-old").await;
    let live = seeded(&kernel, "gemini_cli", "src-live").await;
    let none = seeded(&kernel, "claude_desktop", "src-none").await;
    let now = Utc::now();
    let line = |s: &Seeded, at: DateTime<Utc>| {
        let (agent, src) = (s.agent.clone(), s.src.to_string());
        let kernel = kernel.clone();
        async move {
            let row = "CREATE $t CONTENT { lifecycle_event: 'transcript_event', agent: $a, valid_from: $at, \
                       payload: { session: $src, kind: 'system', raw_text: '{\"type\":\"system\",\"content\":\"a kept needle\"}' } }";
            let id = RecordId::new("telemetry_stream", minted(at));
            let asked = kernel.db().query(row).bind(("t", id)).bind(("a", agent)).bind(("src", src)).bind(("at", at));
            asked.await.expect("line").check().expect("line written");
        }
    };
    let second = Utc.timestamp_opt((now - TimeDelta::days(90)).timestamp(), 0).single().expect("a time");
    for micros in [0, 178_000, 178_501, 999_999] {
        captured(&kernel, &old, second + TimeDelta::microseconds(micros), "needle").await;
        line(&old, second + TimeDelta::microseconds(micros)).await;
    }
    for n in 1..5 {
        captured(&kernel, &live, now - TimeDelta::days(20 * n), "hay").await;
        line(&live, now - TimeDelta::days(20 * n)).await;
    }
    let tally = Mutex::new(Tally::default());
    let unread = Known::from_tally(&kernel, &tally, &old.session).await.expect("known");
    assert!(unread.reach.is_none() && unread.model_effort.is_none(), "nothing before the tally has read");
    tally.lock().await.refresh(&kernel).await.expect("read");
    captured(&kernel, &old, Utc::now(), "after the tally").await;
    line(&old, Utc::now()).await;

    let small = Pages { messages: 2, lines: 1, actions: 2 };
    for (session, rows) in [(&old, 20), (&live, 16), (&none, 0)] {
        for (include, format, matching) in
            [("everything", "md", None), ("everything", "jsonl", None), ("conversation", "txt", None), ("everything", "md", Some("needle"))]
        {
            let options = ExportOptions::parse(Some(include), Some("full"), Some(format), Some("UTC"), matching).expect("options");
            let until = Utc::now();
            let whole = written(session_export(kernel.clone(), session.session.clone(), options.clone(), until, small)).await;
            let known = Known::from_tally(&kernel, &tally, &session.session).await.expect("known");
            assert!(known.reach.is_some());
            let read = written(known_session_export(kernel.clone(), session.session.clone(), options, until, small, known)).await;
            assert_eq!(read, whole, "{} {include} {format} {matching:?}", session.src);
            if (include, format, matching) == ("everything", "md", None) {
                assert!(whole.contains(&format!("{rows} rows")), "every row of {}: {}", session.src, &whole[whole.len() - 200..]);
            }
        }
    }
}

/// Two writers can stamp two rows in the other order than their ids. Once
/// capture is quiet the tally counts each of them once, however often it
/// reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_row_stamped_out_of_order_is_counted_once() {
    let kernel = fresh_kernel().await;
    let s = seeded(&kernel, "claude_code", "src-order").await;
    let at = Utc::now() - TimeDelta::seconds(60);
    let mut ids = [minted(at), minted(at)];
    ids.sort();
    for (id, stamped) in ids.into_iter().zip([at + TimeDelta::microseconds(5), at]) {
        kernel
            .db()
            .query("CREATE $m CONTENT { session: $s, agent: $a, role: 'user', content: 'x', valid_from: $at }")
            .bind(("m", RecordId::new("message", id)))
            .bind(("s", s.session.clone()))
            .bind(("a", s.agent.clone()))
            .bind(("at", stamped))
            .await
            .expect("row")
            .check()
            .expect("row written");
    }
    let mut tally = Tally::default();
    for read in 1..=4 {
        tally.refresh(&kernel).await.expect("read");
        assert_eq!(tally.lines(&superx_ops::record_uuid(&s.session)), 2, "read {read}");
    }
}
