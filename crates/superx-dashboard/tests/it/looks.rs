//! Proves 7, 14 and 15 of specs/dashboard/631_dashboard.xml: when each source
//! is asked, and that one that fails or never answers holds no other.

use serde_json::json;
use superx_dashboard::adapters::Stands;
use superx_dashboard::facts::Text;
use superx_dashboard::looks;
use superx_jeffe::Call;
use tokio::sync::watch;
use tokio::task::JoinSet;

use crate::gate::Act;
use crate::programs::{Program, Programs};
use crate::rig::{at, work, Rig};

/// The four loops, ended with the test.
struct Running {
    loops: JoinSet<()>,
    _stop: watch::Sender<bool>,
}

async fn run(rig: &mut Rig, programs: &Programs) -> Running {
    let started = rig.started(programs).await;
    let (asked, stop) = watch::channel(false);
    let mut loops = JoinSet::new();
    for (_, look) in started.looks {
        loops.spawn(looks::run(look, started.clock.clone(), stop.clone()));
    }
    Running {
        loops,
        _stop: asked,
    }
}

/// Lets so many seconds go by, one at a time.
async fn wait(secs: u64) {
    let second = std::time::Duration::from_secs(1);
    let mut ticks = tokio::time::interval(second);
    for _ in 0..=secs {
        ticks.tick().await;
    }
}

#[tokio::test(start_paused = true)]
async fn each_source_is_asked_at_its_own_times_and_its_answer_is_held() {
    let mut rig = Rig::new().await;
    rig.store.message(1, at(-100), &work("r1", -100));
    let programs = Programs::default();
    let _running = run(&mut rig, &programs).await;
    wait(10).await;
    let git = programs.asked(Program::Git);
    assert_eq!(git.iter().filter(|args| args.starts_with("log")).count(), 1);
    assert_eq!(programs.asked(Program::Gh).len(), 4);
    let adapters = programs.asked(Program::Adapter);
    let own = ["superx-claude-code", "superx-antigravity"];
    assert_eq!(adapters, own.map(|name| format!("/h/.local/bin/{name}")));
    {
        let outside = rig.held.outside();
        let line = outside.lines.values().next().unwrap().last().unwrap();
        assert_eq!((line.tip.as_str(), line.commits.len()), ("c", 1));
        assert_eq!(outside.hubs["ann/kite"].last().unwrap().pulls.len(), 1);
        let stands = outside.adapters.values().map(|known| known.last().unwrap());
        assert!(stands.clone().count() == 2 && stands.clone().all(|s| *s == Stands::UpToDate));
    }
    // 10 to 70 s: the adapters every 15 s, the main line's newest commit once
    // a minute, GitHub every five.
    rig.gate.made();
    wait(60).await;
    assert_eq!(programs.asked(Program::Adapter).len(), 8);
    let git = programs.asked(Program::Git);
    assert_eq!(git.len(), 1, "its newest commit is the same: {git:?}");
    assert!(git[0].starts_with("rev-parse -q --verify"));
    assert!(programs.asked(Program::Gh).is_empty());
    assert!(rig
        .gate
        .made()
        .iter()
        .all(|c| [Call::Values, Call::Heads].contains(c)));
    programs.moves_to("2");
    wait(60).await;
    let line = rig
        .held
        .outside()
        .lines
        .values()
        .next()
        .unwrap()
        .last()
        .unwrap()
        .tip
        .clone();
    assert_eq!(line, "c2");
}

const ALL: [Program; 3] = [Program::Git, Program::Gh, Program::Adapter];

#[tokio::test(start_paused = true)]
async fn a_source_that_fails_or_never_answers_holds_no_other() {
    for bad in ALL {
        for act in [Act::Refuse, Act::Hold] {
            one_bad_source(bad, act).await;
        }
    }
}

async fn one_bad_source(bad: Program, act: Act) {
    let mut rig = Rig::new().await;
    rig.store.message(1, at(-100), &work("r1", -100));
    let programs = Programs::default();
    programs.always(bad, act);
    let mut running = run(&mut rig, &programs).await;
    wait(70).await;
    rig.store.message(1, at(70), &work("r2", 70));
    wait(3).await;
    let outside = rig.held.outside().clone();
    let replies = rig.held.facts().sessions().next().unwrap().1.replies.len();
    assert_eq!(replies, 2, "{bad:?}: the passes go on");
    let is_known = |program: Program| match program {
        Program::Git => outside.lines.values().any(|known| known.last().is_some()),
        Program::Gh => outside.hubs.values().any(|known| known.last().is_some()),
        Program::Adapter => outside
            .adapters
            .values()
            .any(|known| known.last().is_some()),
    };
    for program in ALL {
        // GitHub is asked for repositories git found.
        let is_blind = program == bad || (bad, program) == (Program::Git, Program::Gh);
        assert_eq!(is_known(program), !is_blind, "{bad:?} bad, {program:?}");
    }
    assert!(running.loops.try_join_next().is_none(), "none ended");
}

#[tokio::test(start_paused = true)]
async fn a_folder_without_an_answer_holds_no_other_and_is_tried_ever_more_rarely() {
    let mut rig = Rig::new().await;
    let silent = std::env::temp_dir();
    let folder = json!(silent).to_string();
    let in_silence = work("r1", -100).replace("\"/w/kite\"", &folder);
    assert!(in_silence.contains(&folder));
    rig.store.message(1, at(-100), &in_silence);
    let below = json!(silent.join("below")).to_string();
    let below = work("r0", -200).replace("\"/w/kite\"", &below);
    rig.store.message(1, at(-200), &below);
    rig.store.message(1, at(-50), &work("r2", -50));
    let programs = Programs::default();
    programs.holds(silent.clone());
    let _running = run(&mut rig, &programs).await;
    wait(40).await;
    assert_eq!(
        rig.held.outside().lines.len(),
        1,
        "the other folder's line is known"
    );
    let git = programs.asked(Program::Git);
    let held = git.iter().filter(|args| *args == "held").count();
    assert_eq!(held, 1, "what is below it waits with it");
    let since: Vec<Text> = rig.held.outside().unanswered.keys().cloned().collect();
    assert_eq!(since, [Text::from(silent.to_str().unwrap())]);
    let mut tried = Vec::new();
    for secs in 41..=1000 {
        wait(1).await;
        let git = programs.asked(Program::Git);
        if git.iter().any(|args| args == "held") {
            tried.push(secs);
        }
    }
    let waits: Vec<i32> = tried.windows(2).map(|two| two[1] - two[0]).collect();
    assert_eq!(waits, [120, 240, 300], "tried again at {tried:?}");
}

#[tokio::test(start_paused = true)]
async fn what_keeps_failing_is_tried_ever_more_rarely() {
    let mut rig = Rig::new().await;
    rig.set("page_secs", json!(1)).await;
    let programs = Programs::default();
    let _running = run(&mut rig, &programs).await;
    wait(1).await;
    rig.gate.made();
    // The passes begin at 2 s, and their first call is refused from there on.
    rig.gate.next(Call::Values, [Act::Refuse; 12]);
    let mut tried = Vec::new();
    for secs in 2..=1420 {
        wait(1).await;
        if rig.gate.made().contains(&Call::Values) {
            tried.push(secs);
        }
    }
    let waits: Vec<i32> = tried.windows(2).map(|two| two[1] - two[0]).collect();
    assert_eq!(waits[..10], [2, 4, 8, 16, 32, 64, 128, 256, 300, 300]);
}

#[tokio::test(start_paused = true)]
async fn what_still_stands_is_asked_once_for_each_newest_commit() {
    let mut rig = Rig::new().await;
    rig.store.message(1, at(-100), &work("r1", -100));
    let programs = Programs::default();
    let _running = run(&mut rig, &programs).await;
    let blames = |git: Vec<String>| {
        let own = git.into_iter().filter(|args| args.starts_with("blame"));
        own.count()
    };
    wait(10).await;
    assert_eq!(blames(programs.asked(Program::Git)), 1);
    {
        let outside = rig.held.outside();
        let standing = outside.standings.values().next().unwrap().last().unwrap();
        let stood = standing.landings["c"];
        assert_eq!((stood.landed, stood.kept), (9, 2));
        assert_eq!((standing.files, standing.left_out), (1, 0));
    }
    wait(180).await;
    assert_eq!(blames(programs.asked(Program::Git)), 0, "nothing moved");
    programs.moves_to("2");
    wait(70).await;
    assert_eq!(blames(programs.asked(Program::Git)), 1);
    let outside = rig.held.outside();
    let standing = outside.standings.values().next().unwrap().last().unwrap();
    assert_eq!(standing.basis.tip, "c2");
}
