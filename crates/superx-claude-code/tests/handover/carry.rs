//! The positions the capture before handed over, taken at a start: what is
//! captured afterwards, whenever the taking ended, and what is refused.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::common::gate::Act;
use super::common::rig::{of, pass_at, version_of, Rig};
use super::common::*;
use chrono::DateTime;
use superx_claude_code::capture::Capture;
use superx_claude_code::carry::Carry;
use superx_claude_code::daemon::PidFile;
use superx_claude_code::params::ROOT_PARAM;
use superx_claude_code::rows::{Reach, Reaches, Versions};
use superx_claude_code::serve::{start_up, StartFiles};
use superx_claude_code::tree::{key, Owner};
use superx_claude_code::Error;
use superx_jeffe::{Call, Table};
use tokio::sync::watch;

fn len(s: &str) -> u64 {
    u64::try_from(s.len()).expect("small")
}

/// The adapter started as `run` starts it, with its files in `home`.
async fn started(rig: &Rig, home: &Root) -> Result<Capture, Error> {
    let kernel = rig.connected().await;
    let pid = PidFile::at(home.0.join("adapter.pid"));
    let files = StartFiles {
        pid: &pid,
        carry: &home.0.join("carry.json"),
    };
    let (_never, mut stop) = watch::channel(false);
    let begun = start_up(&kernel, files, &mut stop, &|| Duration::ZERO).await?;
    let capture = begun.expect("no stop came");
    let root = string(&rig.root.0.to_string_lossy());
    rig.set(&capture, ROOT_PARAM, root).await;
    Ok(capture)
}

/// Two sessions, one with a subagent, and side files of a session and of none:
/// all captured up to a place by the capture before, and grown since.
struct Before {
    rig: Rig,
    home: Root,
    carry: Carry,
    changed: PathBuf,
}

impl Before {
    async fn new() -> Self {
        let rig = Rig::on_the_engine().await;
        let root = &rig.root;
        let transcripts = [
            (root.transcript(S1), 0),
            (root.subagent(S1, "agent-1"), 10),
            (root.transcript(S2), 20),
        ];
        let mut reaches = Reaches::new();
        for (path, first) in &transcripts {
            put(path, steps(*first, 5).as_bytes());
            let offset = len(&steps(*first, 3));
            reaches.insert(key(path), Reach { offset, lines: 3 });
        }
        let mut versions = Versions::new();
        let changed = root.memory("changed.md");
        for path in [
            &root.side(S1, "same.txt"),
            &root.memory("same.md"),
            &changed,
        ] {
            put(path, b"as it was");
            versions.insert(key(path), version_of(path));
        }
        put(&changed, b"another since");
        let gone = root.side(S2, "gone.txt");
        versions.insert(key(&gone), version_of(&changed));
        let carry = Carry {
            taken_at: DateTime::from_timestamp(1_798_000_000, 0).expect("a time"),
            transcripts: reaches,
            files: versions,
        };
        let home = Root::new();
        let before = Self {
            rig,
            home,
            carry,
            changed,
        };
        before.hand_over();
        before
    }

    fn hand_over(&self) {
        let bytes = serde_json::to_vec(&self.carry).expect("JSON");
        put(&self.file("carry.json"), &bytes);
    }

    fn file(&self, name: &str) -> PathBuf {
        self.home.0.join(name)
    }

    /// Only what is behind the positions handed over is there, once.
    async fn goes_on_behind(&self, capture: &mut Capture) {
        assert!(!self.file("carry.json").exists());
        assert!(self.file("carry.json.taken").exists());
        assert!(
            self.rig.rows(Table::Message).await.is_empty(),
            "nothing yet"
        );
        let report = pass_at(capture, 0).await;
        assert_eq!((report.lines, report.side_files, report.failed), (6, 1, 0));
        self.each_line_behind_is_there().await;
        self.each_version_is_the_newest().await;
        assert!(!pass_at(capture, 5).await.wrote());
    }

    async fn each_line_behind_is_there(&self) {
        let of_s1 = format!("{}{}", steps(3, 2), steps(13, 2));
        assert_eq!(self.rig.texts(S1).await, lines_of(&of_s1));
        assert_eq!(self.rig.texts(S2).await, lines_of(&steps(23, 2)));
        assert_eq!(self.rig.reach(S1).await.lines, 5);
    }

    async fn each_version_is_the_newest(&self) {
        let versions = self.rig.versions(&Owner::Agent).await;
        assert_eq!(versions.len(), 2);
        let now = version_of(&self.changed);
        assert_eq!(versions.get(&key(&self.changed)), Some(&now));
        assert!(self.rig.versions(&of(S2)).await.is_empty(), "it is gone");
    }
}

/// Each owner has its positions as the file says, only what is behind them is
/// captured, and it cost the calls the spec names: the new sessions, then one
/// write for each owner and type.
#[tokio::test]
async fn the_first_line_captured_is_the_one_after_the_last_handed_over() {
    let before = Before::new().await;
    std::fs::remove_file(before.file("carry.json")).expect("not yet");
    drop(started(&before.rig, &before.home).await.expect("started"));
    before.rig.gate.made();
    before.hand_over();
    let mut capture = started(&before.rig, &before.home).await.expect("started");
    let made = before.rig.gate.made();
    let writes = made.iter().filter(|c| **c == Call::Write).count();
    // Starting, active and the root's value; the sessions; S1 twice, S2, the agent.
    assert_eq!(writes, 3 + 1 + 4);
    assert!(!made.contains(&Call::Positions));
    before.goes_on_behind(&mut capture).await;
}

/// Ended at each of the calls of the start in turn, made or not, and started
/// again: the same.
#[tokio::test(flavor = "multi_thread")]
async fn ended_at_any_call_of_the_taking_the_next_start_takes_it_again_to_the_same() {
    let calls = {
        let before = Before::new().await;
        started(&before.rig, &before.home).await.expect("started");
        before.rig.gate.made().len()
    };
    // The first call is made as the kernel connects.
    let cases = (2..=calls).flat_map(|nth| [(nth, Act::Hold), (nth, Act::HoldAnswer)]);
    let cases = cases.map(|(nth, act)| goes_on_after_the_end_at(nth, act));
    let mut running: tokio::task::JoinSet<()> = cases.collect();
    while let Some(done) = running.join_next().await {
        done.expect("the case holds");
    }
}

async fn goes_on_after_the_end_at(nth: usize, act: Act) {
    let before = Before::new().await;
    before.rig.gate.at_any(nth, act);
    tokio::select! {
        _ = started(&before.rig, &before.home) => panic!("not ended at {nth}"),
        () = before.rig.gate.holds() => {}
    }
    before.rig.gate.forget();
    let again = started(&before.rig, &before.home).await;
    before.goes_on_behind(&mut again.expect("started")).await;
}

/// Handed over a second time, with positions of the adapter's own there: the
/// file's are in force, those further on and those further back.
#[tokio::test]
async fn a_second_hand_over_is_in_force_in_place_of_the_positions_there() {
    let mut before = Before::new().await;
    let mut capture = started(&before.rig, &before.home).await.expect("started");
    pass_at(&mut capture, 0).await;
    let s2 = before.rig.root.transcript(S2);
    append(&s2, steps(25, 4).as_bytes());
    let further = Reach {
        offset: len(&steps(20, 7)),
        lines: 7,
    };
    before.carry.transcripts.insert(key(&s2), further);
    before.hand_over();
    let mut again = started(&before.rig, &before.home).await.expect("started");
    pass_at(&mut again, 0).await;
    let of_s2 = format!("{}{}", steps(23, 2), steps(27, 2));
    assert_eq!(before.rig.texts(S2).await, lines_of(&of_s2));
    assert_eq!(before.rig.reach(S2).await.lines, 9);
}

/// A file that is not of the shape, and a write that fails: the start fails and
/// says so, no row of a file is written, no pid file, and the file stays.
#[tokio::test]
async fn a_hand_over_that_cannot_be_taken_fails_the_start_and_stays() {
    let before = Before::new().await;
    let path = before.file("carry.json");
    let whole = serde_json::to_value(&before.carry).expect("JSON");
    let mut more = whole.clone();
    more["more"] = serde_json::json!(1);
    let mut less = whole.clone();
    let taken = less.as_object_mut().expect("an object").remove("files");
    assert!(taken.is_some());
    let mut below = whole;
    let of_s2 = key(&before.rig.root.transcript(S2));
    below["transcripts"][of_s2]["offset"] = serde_json::json!(-1);
    let half = "{".to_string();
    for wrong in [more.to_string(), less.to_string(), below.to_string(), half] {
        put(&path, wrong.as_bytes());
        let refused = started(&before.rig, &before.home).await.map(drop);
        let refused = refused.expect_err("not of the shape");
        assert!(matches!(refused, Error::NotJson { .. }), "{refused}");
        nothing_was_taken(&before, &path).await;
    }
    before.hand_over();
    for (call, nth) in [(Call::Write, 3), (Call::Write, 4), (Call::Write, 5)] {
        before.rig.gate.at(call, nth, Act::Refuse);
        let refused = started(&before.rig, &before.home).await.map(drop);
        assert!(refused.expect_err("refused").is_refusal(), "{nth}");
        before.rig.gate.forget();
        nothing_was_taken(&before, &path).await;
    }
    let mut capture = started(&before.rig, &before.home).await.expect("put right");
    before.goes_on_behind(&mut capture).await;
}

async fn nothing_was_taken(before: &Before, path: &Path) {
    assert!(path.exists());
    assert!(!before.file("adapter.pid").exists());
    assert!(before.rig.rows(Table::Message).await.is_empty());
    let states = before.rig.states().await;
    assert_eq!(states.last().map(String::as_str), Some("failed"));
}
