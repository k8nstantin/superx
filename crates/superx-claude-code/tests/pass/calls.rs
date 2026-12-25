//! What the adapter costs the database: its calls, counted at the seam.

use std::time::Duration;

use super::common::gate::Act;
use super::common::rig::{pass_at, Rig};
use super::common::*;
use superx_claude_code::daemon::PidFile;
use superx_claude_code::serve::{start_up, StartFiles};
use superx_jeffe::{Call, Table};
use tokio::sync::watch;

fn count(made: &[Call], call: Call) -> usize {
    made.iter().filter(|c| **c == call).count()
}

/// The calls of a start, the first on a database and one after it: every name
/// is asked for once, and nothing is made that is there.
#[tokio::test]
async fn a_start_makes_the_calls_named_and_no_other() {
    let rig = Rig::on_the_engine().await;
    std::fs::create_dir_all(rig.root.0.join("run")).expect("folder");
    let pid = PidFile::at(rig.root.0.join("run/adapter.pid"));
    let mut starts = Vec::new();
    for _ in 0..2 {
        let kernel = rig.connected().await;
        let (_never, mut stop) = watch::channel(false);
        let files = StartFiles {
            pid: &pid,
            carry: &rig.root.0.join("run/carry.json"),
        };
        let started = start_up(&kernel, files, &mut stop, &|| Duration::ZERO).await;
        assert!(started.expect("started").is_some());
        starts.push(rig.gate.made());
    }
    let first = [
        Call::Types,
        Call::TypesNamed,
        Call::Write, // the types
        Call::Names,
        Call::Write, // its own entity
        Call::ModuleRecord,
        Call::Ledger,
        Call::Write, // starting
        Call::Write, // the agent
        Call::CursorType,
        Call::Write, // the type of the transcripts' positions
        Call::CursorType,
        Call::Write, // that of the side files'
        Call::Write, // active
    ];
    assert_eq!(starts[0], first);
    let next = [
        Call::Types,
        Call::Names,
        Call::Write, // its descriptor
        Call::ModuleRecord,
        Call::Ledger,
        Call::Write, // starting
        Call::CursorType,
        Call::CursorType,
        Call::Write, // active
    ];
    assert_eq!(starts[1], next);
    let states = ["enabled", "starting", "active", "starting", "active"];
    assert_eq!(rig.states().await, states);
}

/// A thousand new sessions: their entities 166 to a write, their positions of
/// each type 500 to a read. Idle, a pass makes one call, with one transcript
/// and with a thousand; with one grown, two.
#[tokio::test]
async fn a_thousand_transcripts_cost_an_idle_pass_one_call() {
    let rig = Rig::on_the_engine().await;
    let one = rig.root.write("conv-0000", steps(0, 1).as_bytes());
    let mut capture = rig.begin().await;
    pass_at(&mut capture, 0).await;
    rig.gate.made();
    assert!(!pass_at(&mut capture, 5).await.wrote());
    assert_eq!(rig.gate.made(), [Call::Values]);
    for i in 1..1_001 {
        rig.root
            .write(&format!("conv-{i:04}"), steps(i, 1).as_bytes());
    }
    let first = pass_at(&mut capture, 10).await;
    assert_eq!((first.lines, first.failed), (1_000, 0));
    let made = rig.gate.made();
    assert_eq!(count(&made, Call::Write), 7 + 1_000);
    assert_eq!(count(&made, Call::Positions), 4);
    assert_eq!(made.len(), 1 + 7 + 4 + 1_000);
    assert!(!pass_at(&mut capture, 15).await.wrote());
    assert_eq!(rig.gate.made(), [Call::Values], "with a thousand");
    append(&one, steps(1, 1).as_bytes());
    assert_eq!(pass_at(&mut capture, 20).await.lines, 1);
    assert_eq!(rig.gate.made(), [Call::Values, Call::Write]);
    assert_eq!(rig.rows(Table::Entity).await.len(), 1_001 + 2);
}

/// The ask for new sessions, or for their positions, failing: the ones known
/// go on, the set is asked for again at its waits, and each session is there
/// once.
#[tokio::test]
async fn a_set_of_first_sights_that_fails_waits_together_and_the_others_go_on() {
    for (call, act) in [
        (Call::Write, Act::Conflict),
        (Call::Write, Act::Refuse),
        (Call::Positions, Act::Refuse),
    ] {
        let rig = Rig::on_the_engine().await;
        let known = rig.root.write("conv-a", steps(0, 1).as_bytes());
        let mut capture = rig.begin().await;
        pass_at(&mut capture, 0).await;
        for new in ["conv-b", "conv-c", "conv-d"] {
            rig.root.write(new, steps(0, 2).as_bytes());
        }
        rig.gate.made();
        for (t, i, tried) in [(5, 1, true), (7, 2, true), (10, 3, false)] {
            append(&known, steps(i, 1).as_bytes());
            rig.gate.next(call, tried.then(|| act.clone()));
            let report = pass_at(&mut capture, t).await;
            let failed = u64::from(tried) * 3;
            assert_eq!((report.failed, report.lines), (failed, 1), "at {t}");
            let made = rig.gate.made();
            assert_eq!(made.len() > 2, tried, "asked for or not at {t}: {made:?}");
        }
        let last = pass_at(&mut capture, 11).await;
        assert_eq!((last.failed, last.found, last.lines), (0, 4, 6));
        for new in ["conv-b", "conv-c", "conv-d"] {
            assert_eq!(rig.texts(new).await, lines_of(&steps(0, 2)));
        }
        assert_eq!(rig.rows(Table::Entity).await.len(), 4 + 2);
    }
}

/// Files beside the transcripts cost an idle pass nothing, however many; one
/// that changed costs a write, and so does one transcript of many of a session.
#[tokio::test]
async fn many_files_of_one_session_cost_an_idle_pass_one_call() {
    let rig = Rig::on_the_engine().await;
    for i in 0..60 {
        put(&rig.root.side(S1, &format!("{i}.txt")), b"saved");
        put(&rig.root.memory(&format!("{i}.md")), b"remembered");
        let subagent = rig.root.subagent(S1, &format!("agent-{i}"));
        put(&subagent, steps(i, 1).as_bytes());
    }
    let mut capture = rig.begin().await;
    let first = pass_at(&mut capture, 0).await;
    assert_eq!(
        (first.lines, first.side_files, first.batches),
        (60, 120, 62)
    );
    let made = rig.gate.made();
    // The agent's entity is there; its positions are asked with the session's.
    assert_eq!(count(&made, Call::Positions), 2);
    assert_eq!(made.len(), 1 + 1 + 2 + 62);
    assert!(!pass_at(&mut capture, 5).await.wrote());
    assert_eq!(rig.gate.made(), [Call::Values]);
    put(&rig.root.side(S1, "7.txt"), b"saved again");
    append(&rig.root.subagent(S1, "agent-7"), steps(99, 1).as_bytes());
    pass_at(&mut capture, 10).await;
    assert_eq!(rig.gate.made(), [Call::Values, Call::Write, Call::Write]);
}
