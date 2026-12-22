//! Tests of status against the database (spec step 14, prove 20). What it
//! prints is tested beside status.rs, with no database.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use std::time::Duration;

use common::*;
use superx_adapter_antigravity::params::{ROOT_PARAM, TRANSCRIPT_PARAM};
use superx_adapter_antigravity::status::{gather, Row};
use superx_adapter_antigravity::{Error, CURSOR_TYPE};
use superx_kernel::types::Object;

const LIMIT: Duration = Duration::from_secs(120); // skill-allow: §9-duration — a test's own limit, never reached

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
            let p = t.progress.as_ref().expect("its numbers");
            (
                t.conversation.as_str(),
                p.size,
                p.offset,
                p.lines,
                p.unread(),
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
        .map(|t| {
            let p = t.progress.as_ref().expect("its numbers");
            (p.offset, p.lines, p.unread())
        })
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
            let p = t.progress.as_ref().expect("its numbers");
            (t.conversation.as_str(), p.offset, p.lines, p.unread())
        })
        .collect();
    assert_eq!(
        rows,
        [("conv-a", 0, 0, size(&a))],
        "its cursor names another file"
    );
}

/// Prove 20, its last part: one transcript that cannot be looked at, or
/// whose cursor is in a shape the adapter never writes, carries its own
/// error, the others their numbers, and status as a whole does not fail. An
/// error of a file names its path and is not called the database's.
#[tokio::test]
async fn a_transcript_with_an_error_carries_it_and_the_others_their_numbers() {
    let kernel = kernel().await;
    let root = Root::new();
    let shut = root.write("conv-a", steps(0, 1).as_bytes());
    root.write("conv-b", steps(0, 1).as_bytes());
    root.write("conv-c", steps(0, 1).as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    pass_at(&kernel, &mut capture, 0).await;
    let foreign = session(&kernel, "conv-b").await;
    kernel
        .write_cursor(foreign, CURSOR_TYPE, None, Some(Object::new()))
        .await
        .expect("a foreign cursor");
    let _mode = Mode::set(&root.0.join("brain/conv-a/.system_generated"), 0o000);
    let gathered = gather(&kernel, LIMIT).await.expect("status does not fail");
    let [a, b, c] = &gathered.transcripts[..] else {
        panic!("three transcripts: {:?}", gathered.transcripts);
    };
    let said = |row: &Row| row.progress.as_ref().err().map(Error::said);
    let file = format!("file: {}", shut.display());
    assert!(said(a).is_some_and(|e| e.starts_with(&file)), "{a:?}");
    assert!(said(b).is_some_and(|e| e.starts_with("cursor: ")), "{b:?}");
    let c = c.progress.as_ref().expect("its numbers");
    assert_eq!((c.lines, c.unread()), (1, 0));
}

/// Step 12: while a refused value stops capture, no transcript is looked
/// for, and the parameter is said to stop it.
#[tokio::test]
async fn while_a_refused_value_stops_capture_status_looks_for_no_transcript() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 1).as_bytes());
    let capture = adapter(&kernel, &kernel, &root).await;
    set(&kernel, capture.entity(), TRANSCRIPT_PARAM, string("none")).await;
    let seam = Seam::new(&kernel);
    let gathered = gather(&seam, LIMIT).await.expect("status");
    assert!(gathered.transcripts.is_empty());
    assert_eq!(seam.count("find_session"), 0);
    let stopping = gathered.parameters.iter().filter(|s| s.stops);
    assert_eq!(
        stopping.map(|s| s.name).collect::<Vec<_>>(),
        [TRANSCRIPT_PARAM]
    );
}

/// Step 12: each call of status that fails is an error of the database, not
/// an answer that there is nothing.
#[tokio::test]
async fn a_database_call_that_fails_fails_status_and_is_called_the_databases() {
    let kernel = kernel().await;
    let root = Root::new();
    root.write("conv-a", steps(0, 1).as_bytes());
    let mut capture = adapter(&kernel, &kernel, &root).await;
    pass_at(&kernel, &mut capture, 0).await;
    for call in ["find_module", "parameter", "find_session", "latest_cursor"] {
        let seam = Seam::new(&kernel);
        seam.at(call, 1, Act::Fail);
        let failed = gather(&seam, LIMIT).await.expect_err(call);
        assert!(failed.said().starts_with("database: "), "{call}: {failed}");
    }
}
