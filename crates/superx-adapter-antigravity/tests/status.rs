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
            (
                t.conversation.as_str(),
                t.size,
                t.offset,
                t.lines,
                t.unread(),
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
        .map(|t| (t.offset, t.lines, t.unread()))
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
        .map(|t| (t.conversation.as_str(), t.offset, t.lines, t.unread()))
        .collect();
    assert_eq!(
        rows,
        [("conv-a", 0, 0, size(&a))],
        "its cursor names another file"
    );
}
