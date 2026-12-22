//! Tests of a pass (spec step 14), against a kernel on the in-memory engine,
//! with fixture transcripts of made-up content in a scratch root. Each test
//! names the prove of the spec it is.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use common::*;
use superx_adapter_antigravity::capture::{Capture, CAPTURE_ERROR};
use superx_adapter_antigravity::follow::{MOVED, REPLACED, TRANSCRIPT_EVENT, UNPARSED};
use superx_adapter_antigravity::params::{
    LINE_BYTES_PARAM, PARSED_DEPTH_PARAM, PASS_BYTES_PARAM, POLL_SECS_PARAM, RETRY_MAX_PARAM,
    ROLES_PARAM, ROOT_PARAM, TRANSCRIPT_PARAM,
};
use superx_adapter_antigravity::report::Outcome;
use superx_adapter_antigravity::{session_name, ADAPTER_NAME, CURSOR_TYPE};
use superx_kernel::types::{Object, Value};
use superx_kernel::{Kernel, ModuleStatus, NodeKind};

fn len(s: &str) -> u64 {
    u64::try_from(s.len()).expect("small")
}

/// Prove 5: every line one row, once, in file order, its text exact; an
/// unparsed line between two is an event and both neighbours are captured;
/// a line that is not UTF-8 is marked lossy.
#[tokio::test]
async fn every_line_is_one_row_once_in_file_order_with_its_text_exact() {
    let kernel = kernel().await;
    let root = Root::new();
    let (a, b, c) = (
        step(0, "USER_INPUT", "made-up question"),
        step(1, "PLANNER_RESPONSE", "made-up answer"),
        step(2, "GENERIC", "made-up tool"),
    );
    let mut bytes = format!("{a}not json at all\n{b}  \t \n{c}").into_bytes();
    bytes.extend_from_slice(b"\xff\xfe not utf-8\n");
    let path = root.write("conv-a", &bytes);
    let mut capture = adapter(&kernel, &kernel, &root).await;
    let report = pass_at(&kernel, &mut capture, 0).await;
    assert_eq!(
        (
            report.outcome,
            report.read,
            report.lines,
            report.cursors,
            report.failed,
            report.blank
        ),
        (Outcome::Ran, 1, 5, 1, 0, 1)
    );
    let s = session(&kernel, "conv-a").await;
    assert_eq!(texts(&kernel, &s).await, [bare(&a), bare(&b), bare(&c)]);
    assert_eq!(roles(&kernel, &s).await, ["user", "assistant", "tool"]);
    let unparsed = events(&kernel, TRANSCRIPT_EVENT).await;
    assert_eq!(unparsed.len(), 2);
    assert!(unparsed
        .iter()
        .all(|e| text_of(e, "kind").as_deref() == Some(UNPARSED)
            && text_of(e, "session").as_deref() == Some("conv-a")));
    assert_eq!(
        text_of(&unparsed[0], "raw_text").as_deref(),
        Some("not json at all")
    );
    assert_eq!(
        count_of(&unparsed[0], "offset"),
        Some(i64::try_from(a.len()).expect("small"))
    );
    assert!(unparsed[0].get("lossy").is_none());
    assert_eq!(
        text_of(&unparsed[1], "raw_text").as_deref(),
        Some("\u{fffd}\u{fffd} not utf-8")
    );
    assert_eq!(unparsed[1].get("lossy"), Some(&Value::Bool(true)));
    let saved = cursor(&kernel, &s).await;
    assert_eq!(
        (saved.file, saved.offset, saved.lines),
        (
            path.to_string_lossy().into_owned(),
            u64::try_from(bytes.len()).expect("small"),
            5
        )
    );
}

/// Prove 6: a line left waiting is captured once, whole, after its newline
/// comes; while it waits at the same size the file is not read again. A
/// step appended a second time is captured a second time.
#[tokio::test]
async fn a_line_left_waiting_is_captured_once_whole_and_the_file_is_not_read_while_it_waits() {
    let kernel = kernel().await;
    let root = Root::new();
    let first = step(0, "USER_INPUT", "made-up first");
    let path = root.write(
        "conv-a",
        format!("{first}{{\"step_index\":1,\"content\":\"half").as_bytes(),
    );
    let seam = Seam::new(&kernel);
    let mut capture = adapter(&seam, &kernel, &root).await;
    assert_eq!(pass_at(&seam, &mut capture, 0).await.lines, 1);
    let waiting = pass_at(&seam, &mut capture, 5).await;
    assert_eq!(
        (waiting.read, waiting.lines, waiting.cursors),
        (0, 0, 0),
        "the same size: not read again"
    );
    append(&path, b" a line\"}\n");
    assert_eq!(pass_at(&seam, &mut capture, 10).await.lines, 1);
    let s = session(&kernel, "conv-a").await;
    assert_eq!(
        texts(&kernel, &s).await,
        [
            bare(&first),
            "{\"step_index\":1,\"content\":\"half a line\"}".to_string()
        ]
    );
    append(&path, first.as_bytes());
    assert_eq!(pass_at(&seam, &mut capture, 15).await.lines, 1);
    assert_eq!(
        texts(&kernel, &s)
            .await
            .iter()
            .filter(|t| **t == bare(&first))
            .count(),
        2,
        "appended twice, captured twice"
    );
}

/// Prove 7: a restart resumes at the saved offset: no row twice, none
/// missing, and the cursor's lines is the count of rows.
#[tokio::test]
async fn a_restart_resumes_at_the_saved_offset() {
    let kernel = kernel().await;
    let root = Root::new();
    let path = root.write("conv-a", steps(0, 3).as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    pass_at(&kernel, &mut capture, 0).await;
    append(&path, steps(3, 2).as_bytes());
    let mut restarted = adapter(&kernel, &kernel, &root).await;
    assert_eq!(pass_at(&kernel, &mut restarted, 0).await.lines, 2);
    let s = session(&kernel, "conv-a").await;
    assert_eq!(texts(&kernel, &s).await, lines_of(&steps(0, 5)));
    assert_eq!(cursor(&kernel, &s).await.lines, 5);
}

/// Prove 8, its first half: a transcript that shrank is recorded and read
/// again from its start.
#[tokio::test]
async fn a_transcript_that_shrank_is_recorded_as_replaced_and_read_from_its_start() {
    let kernel = kernel().await;
    let root = Root::new();
    let old = steps(0, 3);
    let path = root.write("conv-a", old.as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    pass_at(&kernel, &mut capture, 0).await;
    let new = step(9, "USER_INPUT", "made-up new start");
    put(&path, new.as_bytes());
    assert_eq!(pass_at(&kernel, &mut capture, 5).await.lines, 1);
    let replaced = events(&kernel, TRANSCRIPT_EVENT).await;
    assert_eq!(replaced.len(), 1);
    assert_eq!(text_of(&replaced[0], "kind").as_deref(), Some(REPLACED));
    assert_eq!(
        count_of(&replaced[0], "saved_offset"),
        Some(i64::try_from(old.len()).expect("small"))
    );
    assert_eq!(
        count_of(&replaced[0], "size"),
        Some(i64::try_from(new.len()).expect("small"))
    );
    let s = session(&kernel, "conv-a").await;
    assert_eq!(texts(&kernel, &s).await.last(), Some(&bare(&new)));
    let saved = cursor(&kernel, &s).await;
    assert_eq!((saved.offset, saved.lines), (len(&new), 1));
}

/// Prove 8, its second half: a cursor that names another file is recorded
/// as moved and the file is read from its start, not from the other file's
/// offset.
#[tokio::test]
async fn a_cursor_that_names_another_file_is_recorded_as_moved_and_the_file_read_from_its_start() {
    let kernel = kernel().await;
    let root = Root::new();
    let old = root.write("conv-a", steps(0, 4).as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    pass_at(&kernel, &mut capture, 0).await;
    let other = root.0.join("brain/conv-a/other.jsonl");
    put(&other, steps(10, 1).as_bytes());
    set(
        &kernel,
        capture.entity(),
        TRANSCRIPT_PARAM,
        string("brain/*/other.jsonl"),
    )
    .await;
    let mut restarted = adapter(&kernel, &kernel, &root).await;
    assert_eq!(
        pass_at(&kernel, &mut restarted, 0).await.lines,
        1,
        "read from its start, though shorter than the old file's offset"
    );
    let moved = events(&kernel, TRANSCRIPT_EVENT).await;
    assert_eq!(moved.len(), 1);
    assert_eq!(text_of(&moved[0], "kind").as_deref(), Some(MOVED));
    assert_eq!(
        text_of(&moved[0], "file"),
        Some(other.to_string_lossy().into_owned())
    );
    assert_eq!(
        text_of(&moved[0], "saved_file"),
        Some(old.to_string_lossy().into_owned())
    );
    assert_eq!(
        count_of(&moved[0], "saved_offset"),
        Some(i64::try_from(steps(0, 4).len()).expect("small"))
    );
    let saved = cursor(&kernel, &session(&kernel, "conv-a").await).await;
    assert_eq!(
        (saved.file, saved.lines),
        (other.to_string_lossy().into_owned(), 1)
    );
}

/// Step 7: the pattern set to another file of the same conversation and then
/// back, while the adapter runs. No line is written twice, the cursor names
/// the file followed each time, and a restart finds nothing to do.
#[tokio::test]
async fn a_pattern_changed_and_changed_back_writes_no_line_twice() {
    let (kernel, root) = (kernel().await, Root::new());
    let full = root.write("conv-a", steps(0, 3).as_bytes());
    put(
        &root.0.join("brain/conv-a/other.jsonl"),
        steps(10, 5).as_bytes(),
    );
    let mut capture = adapter(&kernel, &kernel, &root).await;
    let entity = capture.entity().clone();
    let first = pass_at(&kernel, &mut capture, 0).await;
    let there = string("brain/*/other.jsonl");
    set(&kernel, &entity, TRANSCRIPT_PARAM, there).await;
    let second = pass_at(&kernel, &mut capture, 5).await;
    append(&full, steps(3, 1).as_bytes());
    let back = string("brain/*/.system_generated/logs/transcript_full.jsonl");
    set(&kernel, &entity, TRANSCRIPT_PARAM, back).await;
    let third = pass_at(&kernel, &mut capture, 10).await;
    assert_eq!((first.lines, second.lines, third.lines), (3, 5, 1));
    assert_eq!((third.events, third.cursors), (1, 2));

    let s = session(&kernel, "conv-a").await;
    let saved = cursor(&kernel, &s).await;
    assert_eq!(
        (saved.file, saved.offset, saved.lines),
        (full.to_string_lossy().into_owned(), len(&steps(0, 4)), 4)
    );
    let idle = pass_at(&kernel, &mut capture, 15).await;
    let mut restarted = Capture::begin(&kernel).await.expect("begun");
    let after = pass_at(&kernel, &mut restarted, 20).await;
    assert!(!idle.wrote() && !after.wrote(), "{idle:?} {after:?}");
    assert_eq!(texts(&kernel, &s).await.len(), 9);
}

/// Step 7: a cursor owed when the pattern changes is not lost by the look
/// again: the lines it stood for are not written twice.
#[tokio::test]
async fn a_cursor_owed_when_the_pattern_changes_is_still_written() {
    let (kernel, root) = (kernel().await, Root::new());
    root.write("conv-a", steps(0, 3).as_bytes());
    let seam = Seam::new(&kernel);
    let mut capture = adapter(&seam, &kernel, &root).await;
    let entity = capture.entity().clone();
    seam.at("cursor", 1, Act::Fail);
    assert_eq!(pass_at(&seam, &mut capture, 0).await.failed, 1);
    let same = string("brain/*/./.system_generated/logs/transcript_full.jsonl");
    set(&kernel, &entity, TRANSCRIPT_PARAM, same).await;
    let next = pass_at(&seam, &mut capture, 5).await;
    assert_eq!((next.lines, next.cursors, next.failed), (0, 1, 0));
    let s = session(&kernel, "conv-a").await;
    assert_eq!(texts(&kernel, &s).await.len(), 3);
}

/// Prove 8, its last part: with the other file's cursor at offset 0 and the
/// new file empty, the move is recorded once in all, not at each start; and
/// when the new cursor's write fails, the next try writes it and records the
/// move no second time.
#[tokio::test]
async fn a_move_to_an_empty_file_is_recorded_once_in_all_not_once_for_each_start() {
    let kernel = kernel().await;
    let root = Root::new();
    let old = root.write("conv-a", steps(0, 2).as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    pass_at(&kernel, &mut capture, 0).await;
    put(&old, b"");
    pass_at(&kernel, &mut capture, 5).await;
    let s = session(&kernel, "conv-a").await;
    let was = cursor(&kernel, &s).await;
    assert_eq!((was.offset, was.lines), (0, 0), "replaced by an empty file");
    let new = root.0.join("brain/conv-a/other.jsonl");
    put(&new, b"");
    let pattern = string("brain/*/other.jsonl");
    set(&kernel, capture.entity(), TRANSCRIPT_PARAM, pattern).await;

    let seam = Seam::new(&kernel);
    seam.at("cursor", 1, Act::Fail);
    let mut restarted = Capture::begin(&seam).await.expect("begun");
    assert_eq!(pass_at(&seam, &mut restarted, 0).await.failed, 1);
    let next = pass_at(&seam, &mut restarted, 5).await;
    assert_eq!((next.failed, next.cursors, next.events), (0, 1, 0));
    for _ in 0..2 {
        let mut again = Capture::begin(&kernel).await.expect("begun");
        let report = pass_at(&kernel, &mut again, 0).await;
        assert!(!report.wrote(), "nothing to record: {report:?}");
    }
    let moved = events(&kernel, TRANSCRIPT_EVENT).await;
    let kinds: Vec<_> = moved.iter().filter_map(|e| text_of(e, "kind")).collect();
    assert_eq!(kinds, [REPLACED, MOVED]);
    assert_eq!(
        cursor(&kernel, &s).await.file,
        new.to_string_lossy().into_owned()
    );
}

/// Step 7: a cursor that holds no whole offset and lines is a failure of
/// its transcript, never taken for zero.
#[tokio::test]
async fn a_cursor_in_a_shape_the_adapter_never_writes_fails_its_transcript() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    pass_at(&kernel, &mut capture, 0).await;
    let s = session(&kernel, "conv-a").await;
    kernel
        .write_cursor(s.clone(), CURSOR_TYPE, None, Some(Object::new()))
        .await
        .expect("a foreign cursor");
    let mut restarted = adapter(&kernel, &kernel, &root).await;
    let report = pass_at(&kernel, &mut restarted, 0).await;
    assert_eq!((report.failed, report.lines), (1, 0));
    assert_eq!(texts(&kernel, &s).await.len(), 2, "no line twice");
}

/// Prove 9: two conversations, two sessions, each with its own cursor.
#[tokio::test]
async fn two_conversations_give_two_sessions_each_with_its_own_cursor() {
    let kernel = kernel().await;
    let root = Root::new();
    let a = root.write("conv-a", steps(0, 2).as_bytes());
    let b = root.write("conv-b", steps(0, 3).as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    assert_eq!(pass_at(&kernel, &mut capture, 0).await.cursors, 2);
    let (sa, sb) = (
        session(&kernel, "conv-a").await,
        session(&kernel, "conv-b").await,
    );
    assert_ne!(sa, sb);
    let (ca, cb) = (cursor(&kernel, &sa).await, cursor(&kernel, &sb).await);
    assert_eq!((ca.file, ca.lines), (a.to_string_lossy().into_owned(), 2));
    assert_eq!((cb.file, cb.lines), (b.to_string_lossy().into_owned(), 3));
    assert_eq!(
        texts(&kernel, &sa).await.len() + texts(&kernel, &sb).await.len(),
        5
    );
}

/// Prove 10: a transcript that cannot be read fails alone, and one
/// capture_error names it.
#[tokio::test]
async fn a_transcript_that_cannot_be_read_fails_alone() {
    let kernel = kernel().await;
    let root = Root::new();
    let shut = root.write("conv-a", steps(0, 2).as_bytes());
    root.write("conv-b", steps(0, 2).as_bytes());
    let _mode = Mode::set(&shut, 0o000);
    let mut capture = adapter(&kernel, &kernel, &root).await;
    let report = pass_at(&kernel, &mut capture, 0).await;
    assert_eq!((report.failed, report.lines), (1, 2));
    assert_eq!(
        texts(&kernel, &session(&kernel, "conv-b").await)
            .await
            .len(),
        2
    );
    let errors = events(&kernel, CAPTURE_ERROR).await;
    assert_eq!(errors.len(), 1);
    assert_eq!(text_of(&errors[0], "source"), Some(session_name("conv-a")));
    assert!(text_of(&errors[0], "error").is_some_and(|e| e.contains(&*shut.to_string_lossy())));
}

/// Prove 11, its first half: a write that fails mid-read: the lines before
/// it are not written again, and it and those after are captured next try.
#[tokio::test]
async fn a_write_that_fails_mid_read_resumes_at_the_line_that_failed() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 4).as_bytes());
    let seam = Seam::new(&kernel);
    seam.at("message", 2, Act::Fail);
    let mut capture = adapter(&seam, &kernel, &root).await;
    let failed = pass_at(&seam, &mut capture, 0).await;
    assert_eq!(
        (failed.failed, failed.lines, failed.cursors),
        (1, 1, 1),
        "the line before it written, with its cursor"
    );
    let s = session(&kernel, "conv-a").await;
    assert_eq!(cursor(&kernel, &s).await.offset, len(&steps(0, 1)));
    assert_eq!(pass_at(&seam, &mut capture, 5).await.lines, 3);
    assert_eq!(
        texts(&kernel, &s).await,
        lines_of(&steps(0, 4)),
        "no line twice, none missing"
    );
}

/// Prove 11, its second half: a cursor whose write fails is written by the
/// next try, which writes no line again.
#[tokio::test]
async fn a_cursor_that_fails_is_written_by_the_next_try_which_writes_no_line_again() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 3).as_bytes());
    let seam = Seam::new(&kernel);
    seam.at("cursor", 1, Act::Fail);
    let mut capture = adapter(&seam, &kernel, &root).await;
    let failed = pass_at(&seam, &mut capture, 0).await;
    assert_eq!((failed.failed, failed.lines, failed.cursors), (1, 3, 0));
    let mark = seam.made().len();
    let next = pass_at(&seam, &mut capture, 5).await;
    assert_eq!((next.failed, next.lines, next.cursors), (0, 0, 1));
    let made = seam.since(mark);
    assert_eq!(made.iter().filter(|c| **c == "cursor").count(), 1);
    assert_eq!(
        made.iter()
            .filter(|c| matches!(**c, "message" | "event"))
            .count(),
        0,
        "no line again"
    );
    let s = session(&kernel, "conv-a").await;
    assert_eq!(
        (
            texts(&kernel, &s).await.len(),
            cursor(&kernel, &s).await.lines
        ),
        (3, 3)
    );
}

/// Prove 12: a line nested deeper than the bound is a message with no raw
/// and its text whole; one nested exactly that deep has its raw.
#[tokio::test]
async fn a_line_nested_deeper_than_the_bound_keeps_its_text_alone() {
    let kernel = kernel().await;
    let root = Root::new();
    let exactly = "{\"type\":\"GENERIC\",\"content\":\"x\",\"d\":{\"e\":{\"f\":1}}}";
    let deeper = "{\"type\":\"GENERIC\",\"content\":\"y\",\"d\":{\"e\":{\"f\":{\"g\":1}}}}";
    root.write("conv-a", format!("{exactly}\n{deeper}\n").as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    set(&kernel, capture.entity(), PARSED_DEPTH_PARAM, int(3)).await;
    pass_at(&kernel, &mut capture, 0).await;
    let s = session(&kernel, "conv-a").await;
    assert_eq!(has_raw(&kernel, &s).await, [true, false]);
    assert_eq!(texts(&kernel, &s).await, [exactly, deeper]);
}

/// Prove 13: a transcript that keeps failing is tried at the waits of step
/// 9 and at no other time, as many capture_error rows as tries, never more
/// than the most apart; a try that does not fail ends the waiting.
#[tokio::test]
async fn a_transcript_that_keeps_failing_is_tried_ever_more_rarely_up_to_the_most() {
    let kernel = kernel().await;
    let root = Root::new();
    let path = root.write("conv-a", steps(0, 1).as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    set(&kernel, capture.entity(), RETRY_MAX_PARAM, int(20)).await;
    let mode = Mode::set(&path, 0o000);
    let mut tried = Vec::new();
    for t in (0..=60).step_by(5) {
        if pass_at(&kernel, &mut capture, t).await.failed == 1 {
            tried.push(t);
        }
    }
    assert_eq!(
        tried,
        [0, 5, 15, 35, 55],
        "waits of 5, 10, 20, then 20: never more than the most"
    );
    assert_eq!(events(&kernel, CAPTURE_ERROR).await.len(), tried.len());
    drop(mode);
    let mut fixed = Vec::new();
    for t in (60..=80).step_by(5) {
        let r = pass_at(&kernel, &mut capture, t).await;
        fixed.push((t, r.lines, r.failed));
    }
    assert_eq!(
        fixed,
        [(60, 0, 0), (65, 0, 0), (70, 0, 0), (75, 1, 0), (80, 0, 0)],
        "tried at its next try, which ends the waiting"
    );
    let _shut_again = Mode::set(&path, 0o000);
    grow_while_shut(&path);
    assert_eq!(pass_at(&kernel, &mut capture, 85).await.failed, 1);
    assert_eq!(
        pass_at(&kernel, &mut capture, 90).await.failed,
        1,
        "the wait starts again at the poll"
    );
}

/// The file grows, its mode opened for the append alone.
fn grow_while_shut(path: &std::path::Path) {
    let _open = Mode::set(path, 0o644);
    append(path, steps(1, 1).as_bytes());
}

/// Prove 15: quiet when idle: after a pass that captured everything, a
/// second makes exactly the 11 calls of every pass; no pass makes a lookup
/// by name but ensure_session's, once for each transcript.
#[tokio::test]
async fn an_idle_pass_makes_exactly_the_eleven_calls_of_every_pass() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    root.write("conv-b", steps(0, 2).as_bytes());
    let seam = Seam::new(&kernel);
    let mut capture = adapter(&seam, &kernel, &root).await;
    let begun = seam.made();
    assert_eq!(
        begun,
        [
            "register",
            "mark_starting",
            "ensure_agent",
            "ensure_cursor_type"
        ],
        "once, as run begins"
    );
    pass_at(&seam, &mut capture, 0).await;
    let first = seam.since(begun.len());
    assert_eq!(first.iter().filter(|c| **c == "ensure_session").count(), 2);
    assert!(
        first.iter().all(|c| !matches!(
            *c,
            "register" | "find_module" | "find_session" | "ensure_agent" | "ensure_cursor_type"
        )),
        "{first:?}"
    );
    let mark = seam.made().len();
    pass_at(&seam, &mut capture, 5).await;
    let mut idle = seam.since(mark);
    assert_eq!(idle.pop(), Some("switch"));
    assert_eq!(idle, ["parameter"; 10]);
}

/// Prove 16: disabled, a pass captures nothing; enabled again, it resumes at
/// the saved offset; paused, it captures nothing.
#[tokio::test]
async fn disabled_or_paused_a_pass_captures_nothing_and_enabled_it_resumes() {
    let kernel = kernel().await;
    let root = Root::new();
    let path = root.write("conv-a", steps(0, 2).as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    pass_at(&kernel, &mut capture, 0).await;
    append(&path, steps(2, 2).as_bytes());
    kernel
        .set_module_status(NodeKind::Adapter, ADAPTER_NAME, ModuleStatus::Disabled)
        .await
        .expect("disabled");
    let off = pass_at(&kernel, &mut capture, 5).await;
    assert_eq!((off.outcome, off.lines), (Outcome::Disabled, 0));
    kernel
        .set_module_status(NodeKind::Adapter, ADAPTER_NAME, ModuleStatus::Enabled)
        .await
        .expect("enabled");
    set(&kernel, capture.entity(), POLL_SECS_PARAM, int(0)).await;
    let paused = pass_at(&kernel, &mut capture, 10).await;
    assert_eq!((paused.outcome, paused.lines), (Outcome::Paused, 0));
    set(&kernel, capture.entity(), POLL_SECS_PARAM, int(5)).await;
    assert_eq!(pass_at(&kernel, &mut capture, 15).await.lines, 2);
    assert_eq!(
        texts(&kernel, &session(&kernel, "conv-a").await).await,
        lines_of(&steps(0, 4))
    );
}

/// Prove 19, its part against the database: a refused value runs on its
/// fallback; the roles changed move a type; the pattern changed finds the
/// transcripts under it.
#[tokio::test]
async fn the_parameters_steer_the_pass() {
    let kernel = kernel().await;
    let root = Root::new();
    let path = root.write("conv-a", step(0, "GENERIC", "made-up tool").as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    set(&kernel, capture.entity(), PASS_BYTES_PARAM, string("lots")).await;
    assert_eq!(
        pass_at(&kernel, &mut capture, 0).await.lines,
        1,
        "a refused value runs on its fallback"
    );
    let mut roles = Object::new();
    roles.insert("GENERIC".to_string(), string("assistant"));
    roles.insert("*".to_string(), string("system"));
    set(&kernel, capture.entity(), ROLES_PARAM, Value::Object(roles)).await;
    append(&path, step(1, "GENERIC", "made-up tool again").as_bytes());
    pass_at(&kernel, &mut capture, 5).await;
    assert_eq!(roles_of(&kernel, "conv-a").await, ["tool", "assistant"]);
    put(&root.0.join("convs/conv-z/t.jsonl"), steps(0, 2).as_bytes());
    set(
        &kernel,
        capture.entity(),
        TRANSCRIPT_PARAM,
        string("convs/*/t.jsonl"),
    )
    .await;
    assert_eq!(pass_at(&kernel, &mut capture, 10).await.lines, 2);
    assert_eq!(
        texts(&kernel, &session(&kernel, "conv-z").await)
            .await
            .len(),
        2
    );
}

/// Prove 19, for the three that decide what is captured, or as what: while
/// one is refused a pass writes nothing and makes the calls of every pass
/// and no other; set right again, the next captures from the saved offset.
#[tokio::test]
async fn a_refused_value_of_what_is_captured_stops_capture_until_it_is_right() {
    let kernel = kernel().await;
    let root = Root::new();
    let path = root.write("conv-a", steps(0, 2).as_bytes());
    let seam = Seam::new(&kernel);
    let mut capture = adapter(&seam, &kernel, &root).await;
    assert_eq!(pass_at(&seam, &mut capture, 0).await.lines, 2);
    let mut right = Object::new();
    right.insert("*".to_string(), string("system"));
    let of_this_root = string(&root.0.to_string_lossy());
    let pattern = string("brain/*/.system_generated/logs/transcript_full.jsonl");
    let mut written = 2;
    for (name, wrong, right) in [
        (ROOT_PARAM, int(7), of_this_root),
        (TRANSCRIPT_PARAM, string("brain/no-star.jsonl"), pattern),
        (ROLES_PARAM, string("user"), Value::Object(right)),
    ] {
        append(&path, steps(written, 1).as_bytes());
        set(&kernel, capture.entity(), name, wrong).await;
        let (rows, mark) = (counts(&kernel).await, seam.made().len());
        let refused = pass_at(&seam, &mut capture, 5).await;
        assert_eq!(refused.outcome, Outcome::Refused, "{name}");
        assert_eq!(
            seam.since(mark).len(),
            11,
            "{name}: the calls of every pass"
        );
        assert_eq!(counts(&kernel).await, rows, "{name}: no row, no cursor");
        set(&kernel, capture.entity(), name, right).await;
        assert_eq!(pass_at(&seam, &mut capture, 10).await.lines, 1, "{name}");
        written += 1;
    }
    let s = session(&kernel, "conv-a").await;
    assert_eq!(texts(&kernel, &s).await, lines_of(&steps(0, written)));
}

async fn roles_of(kernel: &Kernel, conversation: &str) -> Vec<String> {
    roles(kernel, &session(kernel, conversation).await).await
}

/// Prove 22: the adapter opens transcripts for reading only: a transcript
/// no one may write is captured and left byte for byte as it was.
#[tokio::test]
async fn transcripts_are_opened_for_reading_only() {
    let kernel = kernel().await;
    let root = Root::new();
    let bytes = steps(0, 3);
    let path = root.write("conv-a", bytes.as_bytes());
    let _read_only = Mode::set(&path, 0o444);
    let mut capture = adapter(&kernel, &kernel, &root).await;
    assert_eq!(pass_at(&kernel, &mut capture, 0).await.lines, 3);
    // bounded-by: one fixture of three lines.
    assert_eq!(std::fs::read(&path).expect("read"), bytes.as_bytes());
}

/// Prove 22, its second half: the scratch root holds nothing once its guard
/// is dropped.
#[test]
fn the_scratch_root_is_gone_once_its_guard_is_dropped() {
    let root = Root::new();
    root.write("conv-a", b"made-up\n");
    let path = root.0.clone();
    drop(root);
    assert!(!path.exists());
}

/// Prove 23: a line longer than the bound is neither written nor cut; the
/// lines before it are captured; one capture_error; then the transcript
/// waits in silence until the bound is raised.
#[tokio::test]
async fn a_line_longer_than_the_bound_waits_in_silence_until_the_bound_is_raised() {
    let kernel = kernel().await;
    let root = Root::new();
    let (short, after) = (
        step(0, "USER_INPUT", "made-up short"),
        step(2, "USER_INPUT", "made-up after"),
    );
    let long = step(1, "GENERIC", &"z".repeat(300));
    root.write("conv-a", format!("{short}{long}{after}").as_bytes());
    let seam = Seam::new(&kernel);
    let mut capture = adapter(&seam, &kernel, &root).await;
    set(&kernel, capture.entity(), LINE_BYTES_PARAM, int(200)).await;
    let first = pass_at(&seam, &mut capture, 0).await;
    assert_eq!((first.lines, first.cursors, first.failed), (1, 1, 1));
    let s = session(&kernel, "conv-a").await;
    assert_eq!(cursor(&kernel, &s).await.offset, len(&short));
    let errors = events(&kernel, CAPTURE_ERROR).await;
    assert_eq!(errors.len(), 1);
    assert!(
        text_of(&errors[0], "error").is_some_and(|e| e.contains(&format!("byte {}", short.len())))
    );
    for t in [5, 10, 300, 600] {
        let mark = seam.made().len();
        let r = pass_at(&seam, &mut capture, t).await;
        assert_eq!(
            (r.read, r.failed, r.lines),
            (0, 0, 0),
            "not read or tried at {t}"
        );
        assert_eq!(seam.since(mark).len(), 11, "nothing more recorded at {t}");
    }
    assert_eq!(events(&kernel, CAPTURE_ERROR).await.len(), 1);
    set(&kernel, capture.entity(), LINE_BYTES_PARAM, int(1000)).await;
    assert_eq!(pass_at(&seam, &mut capture, 605).await.lines, 2);
    assert_eq!(
        texts(&kernel, &s).await,
        [bare(&short), bare(&long), bare(&after)]
    );
}

/// Prove 23, its second half: a file many times the read's size is
/// captured whole over passes.
#[tokio::test]
async fn a_file_many_times_the_read_is_captured_whole_over_passes() {
    let kernel = kernel().await;
    let root = Root::new();
    let bytes = steps(0, 40);
    root.write("conv-a", bytes.as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    set(&kernel, capture.entity(), PASS_BYTES_PARAM, int(256)).await;
    let mut passes = 0;
    // bounded-by: 100 passes; each that wrote moved the offset.
    for t in 0..100 {
        if !pass_at(&kernel, &mut capture, t).await.wrote() {
            break;
        }
        passes += 1;
    }
    assert!(passes > 10, "{passes} passes");
    let s = session(&kernel, "conv-a").await;
    assert_eq!(texts(&kernel, &s).await, lines_of(&bytes));
    assert_eq!(cursor(&kernel, &s).await.offset, len(&bytes));
}
