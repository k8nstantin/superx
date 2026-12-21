//! Tests of status against the database (spec step 14, prove 20). What it
//! prints is tested beside status.rs, with no database.
#![cfg(test)]

mod common;

use std::time::Duration;

use common::*;
use superx_adapter_antigravity::params::{ROOT_PARAM, TRANSCRIPT_PARAM};
use superx_adapter_antigravity::status::gather;

const LIMIT: Duration = Duration::from_secs(120);

/// Prove 20: on a fixture, status gives each transcript's size, offset,
/// lines and unread, unread 0 once it is captured, and writes no row; a
/// cursor that names another file is offset 0.
#[tokio::test]
async fn status_says_how_far_each_transcript_is_captured_and_writes_nothing() {
    let kernel = kernel().await;
    let root = Root::new();
    let a = steps(0, 2);
    let b = steps(0, 3);
    root.write("conv-a", a.as_bytes());
    root.write("conv-b", b.as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    let size = |s: &str| u64::try_from(s.len()).expect("small");

    let before = counts(&kernel).await;
    let fresh = gather(&kernel, LIMIT).await.expect("status");
    assert_eq!(counts(&kernel).await, before, "status writes no row");
    let rows: Vec<_> = fresh
        .transcripts
        .iter()
        .map(|t| {
            let n = t.captured.clone().expect("its numbers");
            (
                t.conversation.as_str(),
                n.size,
                n.offset,
                n.lines,
                n.unread(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("conv-a", size(&a), 0, 0, size(&a)),
            ("conv-b", size(&b), 0, 0, size(&b))
        ]
    );
    let root_setting = fresh
        .parameters
        .iter()
        .find(|s| s.name == ROOT_PARAM)
        .expect("the root");
    assert!(root_setting.set && !root_setting.refused);

    pass_at(&kernel, &mut capture, 0).await;
    let before = counts(&kernel).await;
    let captured = gather(&kernel, LIMIT).await.expect("status");
    assert_eq!(counts(&kernel).await, before, "status writes no row");
    let rows: Vec<_> = captured
        .transcripts
        .iter()
        .map(|t| t.captured.clone().expect("its numbers"))
        .map(|n| (n.offset, n.lines, n.unread()))
        .collect();
    assert_eq!(rows, [(size(&a), 2, 0), (size(&b), 3, 0)]);

    put(&root.0.join("brain/conv-a/other.jsonl"), a.as_bytes());
    set(
        &kernel,
        capture.entity(),
        TRANSCRIPT_PARAM,
        string("brain/*/other.jsonl"),
    )
    .await;
    let moved = gather(&kernel, LIMIT).await.expect("status");
    let rows: Vec<_> = moved
        .transcripts
        .iter()
        .map(|t| {
            (
                t.conversation.as_str(),
                t.captured.clone().expect("its numbers"),
            )
        })
        .map(|(c, n)| (c, n.offset, n.lines, n.unread()))
        .collect();
    assert_eq!(
        rows,
        [("conv-a", 0, 0, size(&a))],
        "its cursor names another file"
    );
}

/// Prove 20, the rest: one transcript that cannot be looked at carries its
/// own error, the other its numbers, and status as a whole is given.
#[tokio::test]
async fn one_transcript_that_cannot_be_looked_at_does_not_fail_status() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    let b = root.write("conv-b", steps(0, 3).as_bytes());
    let _capture = adapter(&kernel, &kernel, &root).await;
    let _shut = Mode::set(b.parent().expect("its folder"), 0o000);
    let got = gather(&kernel, LIMIT).await.expect("status is given");
    assert_eq!(got.transcripts.len(), 2);
    assert!(
        got.transcripts[0].captured.is_ok(),
        "conv-a has its numbers"
    );
    let error = got.transcripts[1]
        .captured
        .clone()
        .expect_err("conv-b has an error");
    assert!(
        error.starts_with("file: ") && error.contains("conv-b"),
        "{error}"
    );
}

/// Step 12 with step 11: while a refused value stops capture, status shows
/// the parameters and no transcript.
#[tokio::test]
async fn while_a_refused_value_stops_capture_status_shows_no_transcript() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 2).as_bytes());
    let capture = adapter(&kernel, &kernel, &root).await;
    set(
        &kernel,
        capture.entity(),
        TRANSCRIPT_PARAM,
        string("no star"),
    )
    .await;
    let got = gather(&kernel, LIMIT).await.expect("status");
    assert!(got.transcripts.is_empty());
    let refused: Vec<&str> = got
        .parameters
        .iter()
        .filter(|s| s.refused && s.stops_capture)
        .map(|s| s.name)
        .collect();
    assert_eq!(refused, [TRANSCRIPT_PARAM]);
}
