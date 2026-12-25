//! Tests of what the running adapter writes down and `status` shows: with no
//! database there, on made-up transcripts. How it prints them is tested beside
//! status.rs.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use std::path::PathBuf;
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use common::rig::{pass_at, Rig};
use common::*;
use superx_claude_code::capture::Capture;
use superx_claude_code::instance::state_path;
use superx_claude_code::params::{POLL_SECS_PARAM, ROOT_PARAM, TRANSCRIPT_PARAM};
use superx_claude_code::state::{Keeper, State};
use superx_claude_code::status::{self, gather, Gathered};

const LIMIT: Duration = Duration::from_secs(120); // skill-allow: §9-duration — a test's own limit, never reached

/// The adapter on a root, its instance's home in a folder of the same root.
struct Kept {
    rig: Rig,
    capture: Capture,
    keeper: Keeper,
    home: PathBuf,
}

fn zero() -> DateTime<Utc> {
    DateTime::from_timestamp(1_798_000_000, 0).expect("a time")
}

impl Kept {
    async fn on(rig: Rig) -> Self {
        let home = rig.root.0.join("home");
        let path = state_path(&home);
        std::fs::create_dir_all(path.parent().expect("its folder")).expect("made");
        let capture = rig.begin().await;
        let keeper = Keeper::new(path, zero());
        Self {
            rig,
            capture,
            keeper,
            home,
        }
    }

    /// A pass at `secs`, and what it knows written down as the loop does.
    async fn turn(&mut self, secs: u64) {
        pass_at(&mut self.capture, secs).await;
        let now = Duration::from_secs(secs);
        self.keeper.note(&self.capture, None, now).await;
    }

    async fn status(&self) -> Gathered {
        gather(&self.home, LIMIT).await.expect("status")
    }

    /// Each transcript's conversation, offset, lines and bytes not captured.
    async fn rows(&self) -> Vec<(String, Option<u64>, Option<u64>, Option<u64>)> {
        let rows = self.status().await.transcripts.into_iter();
        rows.map(|r| (r.conversation.clone(), r.offset, r.lines, r.unread()))
            .collect()
    }
}

fn row(
    conversation: &str,
    (offset, lines, unread): (usize, u64, usize),
) -> (String, Option<u64>, Option<u64>, Option<u64>) {
    let n = |n: usize| Some(u64::try_from(n).expect("small"));
    (conversation.to_string(), n(offset), Some(lines), n(unread))
}

/// Status gives each transcript's size, offset, lines and what is not yet
/// captured, asks the database nothing and writes nothing; a transcript newer
/// than what was written down is captured up to 0.
#[tokio::test]
async fn status_says_how_far_each_transcript_is_captured_and_writes_nothing() {
    let rig = Rig::on_the_engine().await;
    let (a, b) = (steps(0, 2), steps(0, 3));
    let path = rig.root.write("conv-a", a.as_bytes());
    let mut kept = Kept::on(rig).await;
    kept.turn(0).await;
    kept.rig.root.write("conv-b", b.as_bytes());
    let before = kept.rig.counts().await;
    kept.rig.gate.made();
    let newer = [
        row("conv-a", (a.len(), 2, 0)),
        row("conv-b", (0, 0, b.len())),
    ];
    assert_eq!(kept.rows().await, newer);
    let shown = kept.status().await;
    let of_root = shown.parameters.iter().find(|s| s.name == ROOT_PARAM);
    assert!(of_root.is_some_and(|s| s.set && !s.refused));
    kept.turn(5).await;
    append(&path, steps(2, 1).as_bytes());
    let grown = [
        row("conv-a", (a.len(), 2, steps(2, 1).len())),
        row("conv-b", (b.len(), 3, 0)),
    ];
    assert_eq!(kept.rows().await, grown);
    let writes = kept.rig.counts().await;
    assert_eq!(writes[0], before[0] + 3, "the lines of conv-b, and no more");
    assert_eq!(kept.rig.gate.made().len(), 4, "the pass's own calls");
}

/// One transcript that cannot be looked at now, one whose try failed and one
/// whose position cannot be read carry their own error; the others their
/// numbers; and status as a whole does not fail.
#[tokio::test]
async fn a_transcript_with_an_error_carries_it_and_the_others_their_numbers() {
    let rig = Rig::on_the_engine().await;
    let one = steps(0, 1);
    for conversation in ["conv-a", "conv-b", "conv-c", "conv-d"] {
        rig.root.write(conversation, one.as_bytes());
    }
    let mut kept = Kept::on(rig).await;
    kept.turn(0).await;
    let foreign = superx_jeffe::Reached::default();
    kept.rig.set_position("conv-b", foreign).await;
    append(&kept.rig.root.transcript("conv-c"), one.as_bytes());
    let _shut = Mode::set(&kept.rig.root.transcript("conv-c"), 0o000);
    kept.capture = kept.rig.begin().await;
    kept.turn(0).await;
    let folder = kept.rig.root.0.join("brain/conv-a/.system_generated");
    let _mode = Mode::set(&folder, 0o000);
    let rows = kept.status().await.transcripts;
    let [a, b, c, d] = &rows[..] else {
        panic!("four transcripts: {rows:?}");
    };
    let starts =
        |t: &status::Row, with: &str| t.failed.as_ref().is_some_and(|f| f.error.starts_with(with));
    assert!(starts(a, "file: ") && a.size.is_none(), "{a:?}");
    assert!(starts(b, "position: ") && b.offset.is_none(), "{b:?}");
    assert!(starts(c, "file: ") && c.lines == Some(1), "{c:?}");
    let again = c.failed.as_ref().and_then(|f| f.retry_at);
    assert_eq!(again, Some(zero() + TimeDelta::seconds(5)));
    assert_eq!((d.lines, d.unread(), &d.failed), (Some(1), Some(0), &None));
}

/// While a refused value stops capture, no transcript is looked for, and the
/// parameter is said to stop it.
#[tokio::test]
async fn while_a_refused_value_stops_capture_status_looks_for_no_transcript() {
    let rig = Rig::on_the_engine().await;
    rig.root.write("conv-a", steps(0, 1).as_bytes());
    let mut kept = Kept::on(rig).await;
    kept.turn(0).await;
    let wrong = string("none");
    kept.rig.set(&kept.capture, TRANSCRIPT_PARAM, wrong).await;
    kept.turn(5).await;
    let shown = kept.status().await;
    assert!(shown.transcripts.is_empty());
    let stopping = shown.parameters.iter().filter(|s| s.stops);
    let stopping: Vec<_> = stopping.map(|s| s.name.as_str()).collect();
    assert_eq!(stopping, [TRANSCRIPT_PARAM]);
}

/// It is written when what it says changed and not otherwise, and says when
/// that was; a pass that failed whole is said until one does not.
#[tokio::test]
async fn it_is_written_when_what_it_says_changed_and_not_otherwise() {
    let rig = Rig::on_the_engine().await;
    let path = rig.root.write("conv-a", steps(0, 1).as_bytes());
    let mut kept = Kept::on(rig).await;
    let at = |secs| zero() + TimeDelta::seconds(secs);
    let mut seen = Vec::new();
    for t in [0, 5, 10, 15] {
        if t == 10 {
            append(&path, steps(1, 1).as_bytes());
        }
        kept.turn(t).await;
        seen.push(kept.status().await.changed_at);
    }
    assert_eq!(seen, [at(0), at(0), at(10), at(10)]);
    let failed = Some(("database: gone".to_string(), Duration::from_secs(25)));
    let now = Duration::from_secs(20);
    kept.keeper.note(&kept.capture, failed, now).await;
    let shown = kept.status().await;
    let said = shown.pass_failed.expect("said");
    assert_eq!(
        (said.error.as_str(), said.retry_at),
        ("database: gone", Some(at(25)))
    );
    assert_eq!(shown.transcripts.len(), 1, "with what was known");
    kept.turn(25).await;
    assert_eq!(kept.status().await.pass_failed, None);
}

/// A write of it that fails stops nothing: it is tried again at its growing
/// waits, and what is there stays whole.
#[tokio::test]
async fn a_write_of_it_that_fails_does_not_stop_capture() {
    let rig = Rig::on_the_engine().await;
    let path = rig.root.write("conv-a", steps(0, 1).as_bytes());
    let mut kept = Kept::on(rig).await;
    kept.turn(0).await;
    let was = kept.status().await;
    let folder = state_path(&kept.home);
    let shut = Mode::set(folder.parent().expect("its folder"), 0o500);
    append(&path, steps(1, 1).as_bytes());
    kept.turn(5).await;
    assert_eq!(kept.rig.texts("conv-a").await.len(), 2, "captured");
    assert_eq!(kept.status().await.changed_at, was.changed_at);
    drop(shut);
    kept.turn(9).await;
    assert_eq!(kept.status().await.changed_at, was.changed_at, "it waits");
    kept.turn(10).await;
    let now = kept.status().await;
    assert_eq!(now.transcripts[0].lines, Some(2));
    // A value set later is shown by the pass that reads it.
    kept.rig.set(&kept.capture, POLL_SECS_PARAM, int(7)).await;
    kept.turn(15).await;
    let shown = kept.status().await.parameters;
    let poll = shown.iter().find(|s| s.name == POLL_SECS_PARAM);
    assert_eq!(poll.map(|s| &s.value), Some(&serde_json::json!(7)));
}

/// An adapter that never ran wrote nothing down, and half a file is no answer:
/// status says which, as text and as JSON, and does not succeed.
#[tokio::test]
async fn with_nothing_written_down_or_half_of_it_status_says_so_and_fails() {
    let home = Root::new();
    let path = state_path(&home.0);
    let said = |json: bool| {
        let home = home.0.clone();
        async move {
            let mut out = Vec::new();
            let shown = status::run(&home, None, json, &mut out).await;
            assert!(!shown.expect("written"), "not a success");
            String::from_utf8(out).expect("text")
        }
    };
    let text = said(false).await;
    assert!(text.starts_with("running      no"), "{text}");
    assert!(
        text.contains("the adapter has not run on this instance"),
        "{text}"
    );
    put(&path, b"{\"changed_at\":\"2026-12-25T10:0");
    let object: serde_json::Value = serde_json::from_str(&said(true).await).expect("JSON");
    assert_eq!(object["running"], serde_json::json!(false));
    let error = object["error"].as_str().expect("an error");
    assert!(
        error.starts_with("file: ") && error.contains("state.json"),
        "{error}"
    );
    assert!(State::read(&path, LIMIT).await.is_err());
}
