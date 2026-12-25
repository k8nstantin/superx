//! Tests of a pass, on the in-memory engine, with fixture transcripts of
//! made-up content in a scratch root: what is captured, from where, and what
//! the parameters change.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use common::rig::{pass_at, saved_at, try_pass_at, Rig};
use common::*;
use superx_antigravity::names::session_name;
use superx_antigravity::params::{
    LINE_BYTES_PARAM, PARSED_DEPTH_PARAM, PASS_BYTES_PARAM, POLL_SECS_PARAM, RETRY_MAX_PARAM,
    ROLES_PARAM, ROOT_PARAM, SWITCH, TRANSCRIPT_PARAM,
};
use superx_antigravity::report::Outcome;
use superx_antigravity::rows::{CAPTURE_ERROR, MOVED, REPLACED, TRANSCRIPT_EVENT, UNPARSED};
use superx_antigravity::Error;
use superx_jeffe::value::{Object, Value};
use superx_jeffe::{Call, Reached};

fn len(s: &str) -> u64 {
    u64::try_from(s.len()).expect("small")
}

fn int_len(s: &str) -> Option<i64> {
    Some(i64::try_from(s.len()).expect("small"))
}

/// Every line one row, once, in file order, its text exact; an unparsed line
/// between two is an event and both neighbours are captured; a line that is
/// not UTF-8 is marked lossy; blank ones move the position alone.
#[tokio::test]
async fn every_line_is_one_row_once_in_file_order_with_its_text_exact() {
    let rig = Rig::on_the_engine().await;
    let (a, b, c) = (
        step(0, "USER_INPUT", "made-up question"),
        step(1, "PLANNER_RESPONSE", "made-up answer"),
        step(2, "GENERIC", "made-up tool"),
    );
    let mut bytes = format!("{a}not json at all\n{b}  \t \n{c}").into_bytes();
    bytes.extend_from_slice(b"\xff\xfe not utf-8\n");
    let path = rig.root.write("conv-a", &bytes);
    let mut capture = rig.begin().await;
    let r = pass_at(&mut capture, 0).await;
    let counts = (r.outcome, r.read, r.lines, r.batches, r.failed, r.blank);
    assert_eq!(counts, (Outcome::Ran, 1, 5, 1, 0, 1));
    assert_eq!(rig.texts("conv-a").await, [bare(&a), bare(&b), bare(&c)]);
    assert_eq!(
        roles_of(&rig, "conv-a").await,
        ["user", "assistant", "tool"]
    );
    let unparsed = rig.events(TRANSCRIPT_EVENT).await;
    assert_eq!(unparsed.len(), 2);
    assert!(unparsed
        .iter()
        .all(|e| text_of(e, "kind").as_deref() == Some(UNPARSED)
            && text_of(e, "session").as_deref() == Some("conv-a")));
    let texts: Vec<_> = unparsed.iter().map(|e| text_of(e, "raw_text")).collect();
    assert_eq!(texts[0].as_deref(), Some("not json at all"));
    assert_eq!(texts[1].as_deref(), Some("\u{fffd}\u{fffd} not utf-8"));
    assert_eq!(count_of(&unparsed[0], "offset"), int_len(&a));
    assert!(unparsed[0].get("lossy").is_none());
    assert_eq!(unparsed[1].get("lossy"), Some(&Value::Bool(true)));
    let end = u64::try_from(bytes.len()).expect("small");
    assert_eq!(rig.position("conv-a").await, saved_at(&path, end, 5));
}

/// A line left waiting is captured once, whole, after its newline comes;
/// while it waits at the same size the file is not read again. A step
/// appended a second time is captured a second time.
#[tokio::test]
async fn a_line_left_waiting_is_captured_once_whole_and_the_file_is_not_read_while_it_waits() {
    let rig = Rig::on_the_engine().await;
    let first = step(0, "USER_INPUT", "made-up first");
    let half = format!("{first}{{\"step_index\":1,\"content\":\"half");
    let path = rig.root.write("conv-a", half.as_bytes());
    let mut capture = rig.begin().await;
    assert_eq!(pass_at(&mut capture, 0).await.lines, 1);
    let waiting = pass_at(&mut capture, 5).await;
    assert_eq!(
        (waiting.read, waiting.lines, waiting.batches),
        (0, 0, 0),
        "the same size: not read again"
    );
    append(&path, b" a line\"}\n");
    assert_eq!(pass_at(&mut capture, 10).await.lines, 1);
    let whole = "{\"step_index\":1,\"content\":\"half a line\"}".to_string();
    assert_eq!(rig.texts("conv-a").await, [bare(&first), whole.clone()]);
    append(&path, first.as_bytes());
    assert_eq!(pass_at(&mut capture, 15).await.lines, 1);
    assert_eq!(
        rig.texts("conv-a").await,
        [bare(&first), whole, bare(&first)],
        "appended twice, captured twice"
    );
}

/// A restart goes on at the saved offset: no row twice, none missing, and the
/// position's lines is the count of rows.
#[tokio::test]
async fn a_restart_resumes_at_the_saved_offset() {
    let rig = Rig::on_the_engine().await;
    let path = rig.root.write("conv-a", steps(0, 3).as_bytes());
    pass_at(&mut rig.begin().await, 0).await;
    append(&path, steps(3, 2).as_bytes());
    assert_eq!(pass_at(&mut rig.begin().await, 0).await.lines, 2);
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 5)));
    assert_eq!(rig.position("conv-a").await.to.lines, 5);
}

/// A transcript that shrank is recorded and read again from its start.
#[tokio::test]
async fn a_transcript_that_shrank_is_recorded_as_replaced_and_read_from_its_start() {
    let rig = Rig::on_the_engine().await;
    let old = steps(0, 3);
    let path = rig.root.write("conv-a", old.as_bytes());
    let mut capture = rig.begin().await;
    pass_at(&mut capture, 0).await;
    let new = step(9, "USER_INPUT", "made-up new start");
    put(&path, new.as_bytes());
    assert_eq!(pass_at(&mut capture, 5).await.lines, 1);
    let replaced = rig.events(TRANSCRIPT_EVENT).await;
    assert_eq!(replaced.len(), 1);
    assert_eq!(text_of(&replaced[0], "kind").as_deref(), Some(REPLACED));
    assert_eq!(count_of(&replaced[0], "saved_offset"), int_len(&old));
    assert_eq!(count_of(&replaced[0], "size"), int_len(&new));
    assert_eq!(rig.texts("conv-a").await.last(), Some(&bare(&new)));
    let expected = saved_at(&path, len(&new), 1);
    assert_eq!(rig.position("conv-a").await, expected);
}

/// A position that names another file is recorded as moved, and the file is
/// read from its start, not from the other file's offset.
#[tokio::test]
async fn a_cursor_that_names_another_file_is_recorded_as_moved_and_the_file_read_from_its_start() {
    let rig = Rig::on_the_engine().await;
    let old = rig.root.write("conv-a", steps(0, 4).as_bytes());
    let mut capture = rig.begin().await;
    pass_at(&mut capture, 0).await;
    let other = rig.root.0.join("brain/conv-a/other.jsonl");
    put(&other, steps(10, 1).as_bytes());
    let there = string("brain/*/other.jsonl");
    rig.set(&capture, TRANSCRIPT_PARAM, there).await;
    assert_eq!(
        pass_at(&mut rig.begin().await, 0).await.lines,
        1,
        "read from its start, though shorter than the old file's offset"
    );
    let moved = rig.events(TRANSCRIPT_EVENT).await;
    assert_eq!(moved.len(), 1);
    let text = |path: &std::path::Path| Some(path.to_string_lossy().into_owned());
    assert_eq!(text_of(&moved[0], "kind").as_deref(), Some(MOVED));
    assert_eq!(text_of(&moved[0], "file"), text(&other));
    assert_eq!(text_of(&moved[0], "saved_file"), text(&old));
    assert_eq!(count_of(&moved[0], "saved_offset"), int_len(&steps(0, 4)));
    let expected = saved_at(&other, len(&steps(10, 1)), 1);
    assert_eq!(rig.position("conv-a").await, expected);
}

/// The pattern set to another file of the same conversation and then back,
/// while the adapter runs: no line is written twice, the position names the
/// file followed each time, and a restart finds nothing to do.
#[tokio::test]
async fn a_pattern_changed_and_changed_back_writes_no_line_twice() {
    let rig = Rig::on_the_engine().await;
    let full = rig.root.write("conv-a", steps(0, 3).as_bytes());
    let other = rig.root.0.join("brain/conv-a/other.jsonl");
    put(&other, steps(10, 5).as_bytes());
    let mut capture = rig.begin().await;
    let first = pass_at(&mut capture, 0).await;
    let there = string("brain/*/other.jsonl");
    rig.set(&capture, TRANSCRIPT_PARAM, there).await;
    let second = pass_at(&mut capture, 5).await;
    append(&full, steps(3, 1).as_bytes());
    let back = string("brain/*/.system_generated/logs/transcript_full.jsonl");
    rig.set(&capture, TRANSCRIPT_PARAM, back).await;
    let third = pass_at(&mut capture, 10).await;
    assert_eq!((first.lines, second.lines, third.lines), (3, 5, 1));
    assert_eq!((third.events, third.batches), (1, 2));
    let expected = saved_at(&full, len(&steps(0, 4)), 4);
    assert_eq!(rig.position("conv-a").await, expected);
    let idle = pass_at(&mut capture, 15).await;
    let after = pass_at(&mut rig.begin().await, 20).await;
    assert!(!idle.wrote() && !after.wrote(), "{idle:?} {after:?}");
    assert_eq!(rig.texts("conv-a").await.len(), 9);
}

/// With the other file's position at offset 0 and the new file empty, the move
/// is recorded once in all, not at each start.
#[tokio::test]
async fn a_move_to_an_empty_file_is_recorded_once_in_all_not_once_for_each_start() {
    let rig = Rig::on_the_engine().await;
    let old = rig.root.write("conv-a", steps(0, 2).as_bytes());
    let mut capture = rig.begin().await;
    pass_at(&mut capture, 0).await;
    put(&old, b"");
    pass_at(&mut capture, 5).await;
    let emptied = saved_at(&old, 0, 0);
    assert_eq!(rig.position("conv-a").await, emptied);
    let new = rig.root.0.join("brain/conv-a/other.jsonl");
    put(&new, b"");
    let pattern = string("brain/*/other.jsonl");
    rig.set(&capture, TRANSCRIPT_PARAM, pattern).await;
    let first = pass_at(&mut rig.begin().await, 0).await;
    assert_eq!((first.failed, first.batches, first.events), (0, 1, 1));
    for _ in 0..2 {
        let report = pass_at(&mut rig.begin().await, 0).await;
        assert!(!report.wrote(), "nothing to record: {report:?}");
    }
    let moved = rig.events(TRANSCRIPT_EVENT).await;
    let kinds: Vec<_> = moved.iter().filter_map(|e| text_of(e, "kind")).collect();
    assert_eq!(kinds, [REPLACED, MOVED]);
    assert_eq!(rig.position("conv-a").await, saved_at(&new, 0, 0));
}

/// A position that holds no whole offset and lines is a failure of its
/// transcript, never taken for zero: no row and no position is written for its
/// session; put right, it goes on from there.
#[tokio::test]
async fn a_cursor_in_a_shape_the_adapter_never_writes_fails_its_transcript() {
    let rig = Rig::on_the_engine().await;
    let path = rig.root.write("conv-a", steps(0, 2).as_bytes());
    let mut capture = rig.begin().await;
    pass_at(&mut capture, 0).await;
    append(&path, steps(2, 1).as_bytes());
    let foreign = Reached {
        last_processed: None,
        metadata: Some(Object::new()),
    };
    rig.set_position("conv-a", foreign).await;
    let mut restarted = rig.begin().await;
    let before = rig.counts().await;
    let report = pass_at(&mut restarted, 0).await;
    assert_eq!((report.failed, report.lines), (1, 0));
    assert_eq!(rig.counts().await, before, "nothing written");
    let right = saved_at(&path, len(&steps(0, 2)), 2).reached();
    rig.set_position("conv-a", right).await;
    assert_eq!(pass_at(&mut restarted, 5).await.lines, 1);
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 3)));
}

/// Two conversations, two sessions, each with its own position.
#[tokio::test]
async fn two_conversations_give_two_sessions_each_with_its_own_cursor() {
    let rig = Rig::on_the_engine().await;
    let a = rig.root.write("conv-a", steps(0, 2).as_bytes());
    let b = rig.root.write("conv-b", steps(0, 3).as_bytes());
    assert_eq!(pass_at(&mut rig.begin().await, 0).await.batches, 2);
    let (sa, sb) = (rig.session("conv-a").await, rig.session("conv-b").await);
    assert_ne!(sa, sb);
    let (pa, pb) = (rig.position("conv-a").await, rig.position("conv-b").await);
    assert_eq!(pa, saved_at(&a, len(&steps(0, 2)), 2));
    assert_eq!(pb, saved_at(&b, len(&steps(0, 3)), 3));
    assert_eq!(rig.texts("conv-a").await.len(), 2);
    assert_eq!(rig.texts("conv-b").await.len(), 3);
}

/// A transcript that cannot be read fails alone, and one capture_error names
/// its session, its file and why.
#[tokio::test]
async fn a_transcript_that_cannot_be_read_fails_alone() {
    let rig = Rig::on_the_engine().await;
    let shut = rig.root.write("conv-a", steps(0, 2).as_bytes());
    rig.root.write("conv-b", steps(0, 2).as_bytes());
    let _mode = Mode::set(&shut, 0o000);
    let report = pass_at(&mut rig.begin().await, 0).await;
    assert_eq!((report.failed, report.lines), (1, 2));
    assert_eq!(rig.texts("conv-b").await.len(), 2);
    let errors = rig.events(CAPTURE_ERROR).await;
    assert_eq!(errors.len(), 1);
    let file = shut.to_string_lossy().into_owned();
    assert_eq!(text_of(&errors[0], "source"), Some(session_name("conv-a")));
    assert!(text_of(&errors[0], "error").is_some_and(|e| e.contains(&file)));
    assert_eq!(text_of(&errors[0], "file"), Some(file));
}

/// A transcript that cannot be looked at even once fails alone too, and is not
/// recorded: its session is not known. A folder that cannot be listed fails
/// the pass whole, never as one that found nothing.
#[tokio::test]
async fn what_cannot_be_looked_at_or_listed_is_a_failure_never_nothing_found() {
    let rig = Rig::on_the_engine().await;
    rig.root.write("conv-a", steps(0, 2).as_bytes());
    rig.root.write("conv-b", steps(0, 2).as_bytes());
    let mut capture = rig.begin().await;
    {
        let folder = rig.root.0.join("brain/conv-a/.system_generated");
        let _shut = Mode::set(&folder, 0o000);
        let report = pass_at(&mut capture, 0).await;
        assert_eq!((report.found, report.failed, report.lines), (2, 1, 2));
        assert_eq!(rig.events(CAPTURE_ERROR).await.len(), 0);
    }
    {
        let _shut = Mode::set(&rig.root.0.join("brain"), 0o000);
        let failed = try_pass_at(&mut capture, 5).await.expect_err("whole");
        assert!(matches!(failed, Error::Io { .. }), "{failed}");
    }
    assert_eq!(pass_at(&mut capture, 10).await.lines, 2);
}

/// A line nested deeper than the bound is a message with no parsed copy and
/// its text whole; one nested exactly that deep has its copy. The bound
/// itself is the most the kernel copies.
#[tokio::test]
async fn a_line_nested_deeper_than_the_bound_keeps_its_text_alone() {
    let rig = Rig::on_the_engine().await;
    let nested = |deep: usize| {
        let (open, close) = ("{\"d\":".repeat(deep - 1), "}".repeat(deep));
        format!("{open}{{\"n\":null,\"big\":18446744073709551615{close}")
    };
    let lines = [nested(3), nested(4), nested(15), nested(16)];
    let path = rig.root.write("conv-a", b"");
    let mut capture = rig.begin().await;
    rig.set(&capture, PARSED_DEPTH_PARAM, int(3)).await;
    append(&path, format!("{}\n{}\n", lines[0], lines[1]).as_bytes());
    pass_at(&mut capture, 0).await;
    rig.set(&capture, PARSED_DEPTH_PARAM, int(15)).await;
    append(&path, format!("{}\n{}\n", lines[2], lines[3]).as_bytes());
    pass_at(&mut capture, 5).await;
    let messages = rig.messages("conv-a").await;
    let copied: Vec<_> = messages.iter().map(|m| m.get("raw").is_some()).collect();
    assert_eq!(copied, [true, false, true, false]);
    assert_eq!(rig.texts("conv-a").await, lines);
    let mut inner = messages[0].get("raw").expect("a copy").clone();
    for _ in 0..2 {
        let Value::Object(outer) = inner else {
            panic!("an object: {inner:?}");
        };
        inner = outer.get("d").expect("nested").clone();
    }
    let Value::Object(inner) = inner else {
        panic!("an object: {inner:?}");
    };
    assert_eq!(inner.get("n"), Some(&Value::Null), "a null is kept");
    assert!(
        matches!(inner.get("big"), Some(Value::Number(n)) if n.to_string() == "18446744073709551615" || n.to_string().starts_with("18446744073709551615")),
        "a number above i64 is kept: {:?}",
        inner.get("big")
    );
}

/// A line of more parts than the kernel copies has its text alone.
#[tokio::test]
async fn a_line_of_too_many_parts_keeps_its_text_alone() {
    let rig = Rig::on_the_engine().await;
    let many = format!("{{\"content\":\"x\",\"d\":[0{}]}}", ",0".repeat(600_000));
    let path = rig.root.write("conv-a", format!("{many}\n").as_bytes());
    pass_at(&mut rig.begin().await, 0).await;
    let messages = rig.messages("conv-a").await;
    assert_eq!(messages.len(), 1);
    assert!(messages[0].get("raw").is_none());
    assert_eq!(rig.texts("conv-a").await, std::slice::from_ref(&many));
    let expected = saved_at(&path, len(&many) + 1, 1);
    assert_eq!(rig.position("conv-a").await, expected);
}

/// A transcript that keeps failing is tried at the growing waits and at no
/// other time, as many capture_error rows as tries, never more than the most
/// apart; a try that does not fail ends the waiting.
#[tokio::test]
async fn a_transcript_that_keeps_failing_is_tried_ever_more_rarely_up_to_the_most() {
    let rig = Rig::on_the_engine().await;
    let path = rig.root.write("conv-a", steps(0, 1).as_bytes());
    let mut capture = rig.begin().await;
    let mode = Mode::set(&path, 0o000);
    let mut tried = Vec::new();
    for t in (0..=1220).step_by(5) {
        if pass_at(&mut capture, t).await.failed == 1 {
            tried.push(t);
        }
    }
    assert_eq!(
        tried,
        [0, 5, 15, 35, 75, 155, 315, 615, 915, 1215],
        "waits of 5, 10, 20, 40, 80, 160, 300, 300 and 300"
    );
    assert_eq!(rig.events(CAPTURE_ERROR).await.len(), tried.len());
    drop(mode);
    assert_eq!(pass_at(&mut capture, 1510).await.lines, 0, "it waits");
    assert_eq!(pass_at(&mut capture, 1515).await.lines, 1, "tried again");
    rig.set(&capture, RETRY_MAX_PARAM, int(20)).await;
    append(&path, steps(1, 1).as_bytes());
    let _shut_again = Mode::set(&path, 0o000);
    let mut tried = Vec::new();
    for t in (1520..=1600).step_by(5) {
        if pass_at(&mut capture, t).await.failed == 1 {
            tried.push(t);
        }
    }
    assert_eq!(
        tried,
        [1520, 1525, 1535, 1555, 1575, 1595],
        "the wait starts again at the poll, and stops growing at the most"
    );
}

/// Switched off, a pass captures nothing; on again, it goes on at the saved
/// offset; paused, it captures nothing. A switch of neither value fails the
/// pass whole.
#[tokio::test]
async fn disabled_or_paused_a_pass_captures_nothing_and_enabled_it_resumes() {
    let rig = Rig::on_the_engine().await;
    let path = rig.root.write("conv-a", steps(0, 2).as_bytes());
    let mut capture = rig.begin().await;
    pass_at(&mut capture, 0).await;
    append(&path, steps(2, 2).as_bytes());
    rig.set(&capture, SWITCH, string("disabled")).await;
    let off = pass_at(&mut capture, 5).await;
    assert_eq!((off.outcome, off.lines), (Outcome::Disabled, 0));
    rig.set(&capture, SWITCH, string("perhaps")).await;
    let failed = try_pass_at(&mut capture, 5).await.expect_err("whole");
    assert!(matches!(failed, Error::BadSwitch), "{failed}");
    rig.set(&capture, SWITCH, string("enabled")).await;
    rig.set(&capture, POLL_SECS_PARAM, int(0)).await;
    let paused = pass_at(&mut capture, 10).await;
    assert_eq!((paused.outcome, paused.lines), (Outcome::Paused, 0));
    rig.set(&capture, POLL_SECS_PARAM, int(5)).await;
    assert_eq!(pass_at(&mut capture, 15).await.lines, 2);
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 4)));
}

/// A refused value runs on its fallback; the roles changed move a type; the
/// pattern changed finds the transcripts under it.
#[tokio::test]
async fn the_parameters_steer_the_pass() {
    let rig = Rig::on_the_engine().await;
    let first = step(0, "GENERIC", "made-up tool");
    let path = rig.root.write("conv-a", first.as_bytes());
    let mut capture = rig.begin().await;
    rig.set(&capture, PASS_BYTES_PARAM, string("lots")).await;
    assert_eq!(pass_at(&mut capture, 0).await.lines, 1, "the fallback runs");
    let mut roles = Object::new();
    roles.insert("GENERIC", string("assistant"));
    roles.insert("*", string("system"));
    rig.set(&capture, ROLES_PARAM, Value::Object(roles)).await;
    append(&path, step(1, "GENERIC", "made-up tool again").as_bytes());
    pass_at(&mut capture, 5).await;
    assert_eq!(roles_of(&rig, "conv-a").await, ["tool", "assistant"]);
    let other = rig.root.0.join("convs/conv-z/t.jsonl");
    put(&other, steps(0, 2).as_bytes());
    let pattern = string("convs/*/t.jsonl");
    rig.set(&capture, TRANSCRIPT_PARAM, pattern).await;
    assert_eq!(pass_at(&mut capture, 10).await.lines, 2);
    assert_eq!(rig.texts("conv-z").await.len(), 2);
}

/// The three that decide what is captured, or as what: while one is refused a
/// pass writes nothing and makes the call of every pass and no other; set
/// right again, the next captures from the saved offset.
#[tokio::test]
async fn a_refused_value_of_what_is_captured_stops_capture_until_it_is_right() {
    let rig = Rig::on_the_engine().await;
    let path = rig.root.write("conv-a", steps(0, 2).as_bytes());
    let mut capture = rig.begin().await;
    assert_eq!(pass_at(&mut capture, 0).await.lines, 2);
    let mut right = Object::new();
    right.insert("*", string("system"));
    let of_this_root = string(&rig.root.0.to_string_lossy());
    let pattern = string("brain/*/.system_generated/logs/transcript_full.jsonl");
    let mut written = 2;
    for (name, wrong, right) in [
        (ROOT_PARAM, int(7), of_this_root),
        (TRANSCRIPT_PARAM, string("brain/no-star.jsonl"), pattern),
        (ROLES_PARAM, string("user"), Value::Object(right)),
    ] {
        append(&path, steps(written, 1).as_bytes());
        rig.set(&capture, name, wrong).await;
        let rows = rig.counts().await;
        rig.gate.made();
        let refused = pass_at(&mut capture, 5).await;
        assert_eq!(refused.outcome, Outcome::Refused, "{name}");
        assert_eq!(rig.gate.made(), [Call::Values], "{name}");
        assert_eq!(rig.counts().await, rows, "{name}: no row, no position");
        rig.set(&capture, name, right).await;
        assert_eq!(pass_at(&mut capture, 10).await.lines, 1, "{name}");
        written += 1;
    }
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, written)));
}

async fn roles_of(rig: &Rig, conversation: &str) -> Vec<String> {
    let messages = rig.messages(conversation).await;
    messages.iter().filter_map(|m| text_of(m, "role")).collect()
}

/// The adapter opens transcripts for reading only: a transcript no one may
/// write is captured and left byte for byte as it was.
#[tokio::test]
async fn transcripts_are_opened_for_reading_only() {
    let rig = Rig::on_the_engine().await;
    let bytes = steps(0, 3);
    let path = rig.root.write("conv-a", bytes.as_bytes());
    let _read_only = Mode::set(&path, 0o444);
    assert_eq!(pass_at(&mut rig.begin().await, 0).await.lines, 3);
    // bounded-by: one fixture of three lines.
    assert_eq!(std::fs::read(&path).expect("read"), bytes.as_bytes());
}

/// The scratch root holds nothing once its guard is dropped.
#[test]
fn the_scratch_root_is_gone_once_its_guard_is_dropped() {
    let root = Root::new();
    root.write("conv-a", b"made-up\n");
    let path = root.0.clone();
    drop(root);
    assert!(!path.exists());
}

/// A line one byte longer than the bound is neither written nor cut; the
/// lines before it are captured; one capture_error; then the transcript waits
/// in silence until the bound is raised.
#[tokio::test]
async fn a_line_longer_than_the_bound_waits_in_silence_until_the_bound_is_raised() {
    let rig = Rig::on_the_engine().await;
    let (short, after) = (
        step(0, "USER_INPUT", "made-up short"),
        step(2, "USER_INPUT", "made-up after"),
    );
    let long = step(1, "GENERIC", &"z".repeat(300));
    let bytes = format!("{short}{long}{after}");
    let path = rig.root.write("conv-a", bytes.as_bytes());
    let bound = i64::try_from(bare(&long).len()).expect("small") - 1;
    let mut capture = rig.begin().await;
    rig.set(&capture, LINE_BYTES_PARAM, int(bound)).await;
    let first = pass_at(&mut capture, 0).await;
    assert_eq!((first.lines, first.batches, first.failed), (1, 1, 1));
    let before = saved_at(&path, len(&short), 1);
    assert_eq!(rig.position("conv-a").await, before);
    let errors = rig.events(CAPTURE_ERROR).await;
    assert_eq!(errors.len(), 1);
    let place = format!("byte {}", short.len());
    assert!(text_of(&errors[0], "error").is_some_and(|e| e.contains(&place)));
    rig.gate.made();
    for t in [5, 10, 300, 600] {
        let r = pass_at(&mut capture, t).await;
        assert_eq!((r.read, r.failed, r.lines), (0, 0, 0), "at {t}");
        assert_eq!(rig.gate.made(), [Call::Values], "nothing more at {t}");
    }
    rig.set(&capture, LINE_BYTES_PARAM, int(bound + 1)).await;
    assert_eq!(pass_at(&mut capture, 605).await.lines, 2);
    let whole = [bare(&short), bare(&long), bare(&after)];
    assert_eq!(rig.texts("conv-a").await, whole);
}

/// Waiting at a line too long, a transcript is read again without a parameter
/// changed when its file is another than the one that held the line: shorter
/// than it was, or gone and back. One that only grew still waits.
#[tokio::test]
async fn a_transcript_that_waits_at_a_line_is_read_again_once_its_file_is_another() {
    let long = step(1, "GENERIC", &"z".repeat(3_000));
    let short = steps(0, 1);
    let cases = [
        // What it is replaced by, whether it was gone between, the rows, the events.
        (steps(0, 5), false, 4, 0),
        ("{}\n".to_string(), false, 1, 1),
        (steps(0, 60), true, 59, 0),
    ];
    for (now, gone, lines, replaced) in cases {
        let rig = Rig::on_the_engine().await;
        let path = rig
            .root
            .write("conv-a", format!("{short}{long}").as_bytes());
        let mut capture = rig.begin().await;
        rig.set(&capture, LINE_BYTES_PARAM, int(2_000)).await;
        assert_eq!(pass_at(&mut capture, 0).await.failed, 1);
        append(&path, steps(2, 1).as_bytes());
        assert_eq!(pass_at(&mut capture, 5).await.read, 0, "it only grew");
        if gone {
            std::fs::remove_file(&path).expect("gone");
            pass_at(&mut capture, 10).await;
        }
        put(&path, now.as_bytes());
        let next = pass_at(&mut capture, 15).await;
        assert_eq!((next.lines, next.failed), (lines, 0), "{} bytes", now.len());
        assert_eq!(rig.position("conv-a").await.to.offset, len(&now));
        assert_eq!(rig.events(TRANSCRIPT_EVENT).await.len(), replaced);
    }
}

/// Waiting at a line too long, a transcript is tried once more when where
/// transcripts are was changed.
#[tokio::test]
async fn a_transcript_that_waits_at_a_line_is_tried_again_when_the_pattern_changed() {
    let rig = Rig::on_the_engine().await;
    let long = step(0, "GENERIC", &"z".repeat(3_000));
    rig.root.write("conv-a", long.as_bytes());
    let mut capture = rig.begin().await;
    rig.set(&capture, LINE_BYTES_PARAM, int(2_000)).await;
    assert_eq!(pass_at(&mut capture, 0).await.failed, 1);
    let same = string("brain/*/./.system_generated/logs/transcript_full.jsonl");
    rig.set(&capture, TRANSCRIPT_PARAM, same).await;
    assert_eq!(pass_at(&mut capture, 5).await.failed, 1, "tried");
    assert_eq!(pass_at(&mut capture, 10).await.read, 0, "and waits again");
}

/// A file many times the read's size, with a line longer than a read, is
/// captured whole over passes; every line that is not blank is one row.
#[tokio::test]
async fn a_file_many_times_the_read_is_captured_whole_over_passes() {
    let rig = Rig::on_the_engine().await;
    let long = step(40, "GENERIC", &"y".repeat(2_000));
    let bytes = format!("{}\n \n{long}not json\n{}", steps(0, 40), steps(41, 9));
    let paths = ["conv-a", "conv-b"].map(|c| rig.root.write(c, bytes.as_bytes()));
    let mut capture = rig.begin().await;
    rig.set(&capture, PASS_BYTES_PARAM, int(256)).await;
    let (mut passes, mut lines, mut blank) = (0, 0, 0);
    // bounded-by: 100 passes; each that wrote moved the offset.
    for t in 0..100 {
        let report = pass_at(&mut capture, t).await;
        if !report.wrote() {
            break;
        }
        (passes, lines, blank) = (passes + 1, lines + report.lines, blank + report.blank);
    }
    assert!(passes > 10, "{passes} passes");
    assert_eq!((lines, blank), (2 * 51, 2 * 2), "one row for each line");
    let messages = format!("{}{long}{}", steps(0, 40), steps(41, 9));
    for (conversation, path) in ["conv-a", "conv-b"].iter().zip(&paths) {
        assert_eq!(rig.texts(conversation).await, lines_of(&messages));
        let expected = saved_at(path, len(&bytes), 51);
        assert_eq!(rig.position(conversation).await, expected);
    }
    assert_eq!(rig.events(TRANSCRIPT_EVENT).await.len(), 2, "not json");
}
