//! However a try, a pass or the process ends, each line is there once: ended
//! at each call in turn, an answer lost, a write refused, a connection gone.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use common::gate::Act;
use common::rig::{pass_at, saved_at, try_pass_at, Rig};
use common::*;
use superx_antigravity::params::{PASS_BYTES_PARAM, TRANSCRIPT_PARAM};
use superx_antigravity::report::Cut;
use superx_antigravity::rows::{CAPTURE_ERROR, MOVED, REPLACED, TRANSCRIPT_EVENT};
use superx_jeffe::Call;

fn len(s: &str) -> u64 {
    u64::try_from(s.len()).expect("small")
}

/// The kinds of the transcripts' events, in the order written.
async fn kinds(rig: &Rig) -> Vec<String> {
    let events = rig.events(TRANSCRIPT_EVENT).await;
    events.iter().filter_map(|e| text_of(e, "kind")).collect()
}

/// A life of the adapter from its start until nothing is left to do.
async fn live(rig: &Rig) {
    let mut capture = rig.begin_as_it_is().await;
    // bounded-by: 60 passes; each that wrote moved an offset.
    for t in 0..60 {
        if !pass_at(&mut capture, t).await.wrote() {
            return;
        }
    }
    panic!("not done in 60 passes");
}

/// A database on which the next life has everything to do: `conv-a` is new
/// and longer than a read, `conv-b` was captured and is shorter now, and the
/// position of `conv-c` names another file.
async fn much_to_do() -> Rig {
    let rig = Rig::on_the_engine().await;
    let b = rig.root.write("conv-b", steps(0, 3).as_bytes());
    rig.root.write("conv-c", steps(0, 2).as_bytes());
    let mut capture = rig.begin().await;
    pass_at(&mut capture, 0).await;
    rig.set(&capture, PASS_BYTES_PARAM, int(256)).await;
    put(&b, steps(9, 1).as_bytes());
    let elsewhere = saved_at(std::path::Path::new("made-up/other.jsonl"), 7, 1);
    rig.set_position("conv-c", elsewhere.reached()).await;
    rig.root.write("conv-a", steps(0, 6).as_bytes());
    rig
}

/// Every one of `cases`, each a task of its own and all at once.
async fn all<F: std::future::Future<Output = ()> + Send + 'static>(
    cases: impl IntoIterator<Item = F>,
) {
    let mut running: tokio::task::JoinSet<()> = cases.into_iter().collect();
    while let Some(done) = running.join_next().await {
        done.expect("the case holds");
    }
}

/// The process ended by `act` at the `nth` call of its life, then started
/// anew: the rows are those of a life never ended.
async fn ended_at(nth: usize, act: Act) {
    let rig = much_to_do().await;
    rig.gate.at_any(nth, act);
    tokio::select! {
        () = live(&rig) => panic!("not ended at {nth}"),
        () = rig.gate.holds() => {}
    }
    rig.gate.forget();
    live(&rig).await;
    each_is_there_once(&rig, nth).await;
}

async fn each_is_there_once(rig: &Rig, nth: usize) {
    let both = |one: &str, other: &str| lines_of(&format!("{one}{other}"));
    let (three, two, new) = (steps(0, 3), steps(0, 2), steps(9, 1));
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 6)), "{nth}");
    assert_eq!(rig.texts("conv-b").await, both(&three, &new), "{nth}");
    assert_eq!(rig.texts("conv-c").await, both(&two, &two), "{nth}");
    assert_eq!(kinds(rig).await, [REPLACED, MOVED], "{nth}");
    let a = rig.root.transcript("conv-a");
    let at_end = saved_at(&a, len(&steps(0, 6)), 6);
    assert_eq!(rig.position("conv-a").await, at_end, "{nth}");
}

/// The process ended at each call of its life in turn, before the call was
/// made and after it was done but not answered; then started anew: each line
/// and each event is there once.
#[tokio::test(flavor = "multi_thread")]
async fn ended_at_any_call_the_next_start_has_each_line_and_event_once() {
    let rig = much_to_do().await;
    rig.gate.made();
    live(&rig).await;
    let calls = rig.gate.made().len();
    assert!(calls > 12, "{calls} calls in a life");
    let cases = (1..=calls).flat_map(|nth| [(nth, Act::Hold), (nth, Act::HoldAnswer)]);
    all(cases.map(|(nth, act)| ended_at(nth, act))).await;
}

/// A write that landed and lost its answer, one that never landed, and one
/// another write came before: each line once. Meanwhile the other conversation
/// is captured, and nothing else of this one is written.
#[tokio::test]
async fn a_write_not_known_to_be_done_is_sent_again_first_and_its_lines_are_there_once() {
    for (act, answered) in [
        (Act::LoseAnswer, false),
        (Act::Lose, false),
        (Act::Conflict, true),
    ] {
        let rig = Rig::on_the_engine().await;
        let a = rig.root.write("conv-a", steps(0, 3).as_bytes());
        rig.root.write("conv-b", steps(0, 2).as_bytes());
        let mut capture = rig.begin().await;
        rig.gate.at(Call::Write, 2, act); // the first makes the sessions
        let first = pass_at(&mut capture, 0).await;
        assert_eq!((first.failed, first.cut.is_none()), (1, answered));
        append(&a, steps(3, 1).as_bytes());
        pass_at(&mut capture, 1).await;
        assert_eq!(rig.texts("conv-b").await, lines_of(&steps(0, 2)));
        assert!(rig.texts("conv-a").await.len() <= 3, "nothing else of it");
        rig.gate.made();
        let next = pass_at(&mut capture, 5).await;
        assert_eq!((next.failed, next.lines, next.batches), (0, 4, 2));
        let made = rig.gate.made();
        assert_eq!(made, [Call::Values, Call::Write, Call::Write]);
        assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 4)));
        assert_eq!(rig.position("conv-a").await.to.lines, 4);
        assert_eq!(rig.events(CAPTURE_ERROR).await.len(), 0);
    }
}

/// A batch not known to be written is sent though its file is gone meanwhile,
/// and though the pattern changed: its lines are not lost and not twice.
#[tokio::test]
async fn a_batch_kept_is_written_though_its_file_is_gone_or_the_pattern_changed() {
    let rig = Rig::on_the_engine().await;
    let a = rig.root.write("conv-a", steps(0, 3).as_bytes());
    let mut capture = rig.begin().await;
    rig.gate.at(Call::Write, 2, Act::Conflict);
    assert_eq!(pass_at(&mut capture, 0).await.failed, 1);
    std::fs::remove_file(&a).expect("gone");
    let next = pass_at(&mut capture, 5).await;
    assert_eq!((next.lines, next.batches, next.failed), (3, 1, 0));
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 3)));

    rig.root.write("conv-b", steps(0, 3).as_bytes());
    rig.gate.at(Call::Write, 2, Act::Conflict);
    assert_eq!(pass_at(&mut capture, 10).await.failed, 1);
    let same = string("brain/*/./.system_generated/logs/transcript_full.jsonl");
    rig.set(&capture, TRANSCRIPT_PARAM, same).await;
    let next = pass_at(&mut capture, 15).await;
    assert_eq!((next.lines, next.batches, next.failed), (3, 1, 0));
    assert!(!pass_at(&mut capture, 20).await.wrote());
    assert_eq!(rig.texts("conv-b").await, lines_of(&steps(0, 3)));
}

/// While a batch of a session is not known to be written, nothing else is
/// written for it, though the pattern names another file now: the batch goes
/// first, then the move, then the lines of the new file; and a restart finds
/// nothing to do.
#[tokio::test]
async fn a_batch_kept_goes_before_the_file_the_pattern_names_now() {
    for act in [Act::Conflict, Act::LoseAnswer] {
        let rig = Rig::on_the_engine().await;
        rig.root.write("conv-a", steps(0, 3).as_bytes());
        let other = rig.root.0.join("brain/conv-a/other.jsonl");
        put(&other, steps(10, 2).as_bytes());
        let mut capture = rig.begin().await;
        rig.gate.at(Call::Write, 2, act);
        assert_eq!(pass_at(&mut capture, 0).await.failed, 1);
        let there = string("brain/*/other.jsonl");
        rig.set(&capture, TRANSCRIPT_PARAM, there).await;
        assert_eq!(pass_at(&mut capture, 1).await.lines, 0, "it waits");
        for t in [5, 10] {
            pass_at(&mut capture, t).await;
        }
        let texts = lines_of(&format!("{}{}", steps(0, 3), steps(10, 2)));
        assert_eq!(rig.texts("conv-a").await, texts);
        assert_eq!(kinds(&rig).await, [MOVED]);
        let at_end = saved_at(&other, len(&steps(10, 2)), 2);
        assert_eq!(rig.position("conv-a").await, at_end);
        assert!(!pass_at(&mut rig.begin_as_it_is().await, 0).await.wrote());
    }
}

/// A write that fails in the middle of a read: the batches before it stand
/// with their position, and it and those after are captured by the next try.
#[tokio::test]
async fn a_write_that_fails_mid_read_resumes_at_the_line_that_failed() {
    let rig = Rig::on_the_engine().await;
    let path = rig.root.write("conv-a", steps(0, 1_200).as_bytes());
    let mut capture = rig.begin().await;
    rig.gate.at(Call::Write, 3, Act::Conflict);
    let failed = pass_at(&mut capture, 0).await;
    assert_eq!((failed.failed, failed.lines, failed.batches), (1, 500, 1));
    let so_far = saved_at(&path, len(&steps(0, 500)), 500);
    assert_eq!(rig.position("conv-a").await, so_far);
    assert_eq!(pass_at(&mut capture, 5).await.lines, 700);
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 1_200)));
}

/// A call without an answer ends the pass; the next begins with a new
/// connection, once. When that fails the pass has failed whole. The database
/// answering again, capture goes on.
#[tokio::test]
async fn after_a_call_without_an_answer_the_next_pass_begins_on_a_new_connection() {
    let rig = Rig::on_the_engine().await;
    rig.root.write("conv-a", steps(0, 2).as_bytes());
    let mut capture = rig.begin().await;
    rig.gate.next(Call::Values, [Act::Lose]);
    try_pass_at(&mut capture, 0).await.expect_err("whole");
    rig.gate.next(Call::Connect, [Act::Refuse, Act::Lose]);
    try_pass_at(&mut capture, 5).await.expect_err("whole");
    try_pass_at(&mut capture, 10).await.expect_err("whole");
    let made = [Call::Values, Call::Connect, Call::Connect];
    assert_eq!(rig.gate.made(), made);
    rig.gate.next(Call::Positions, [Act::Lose]);
    let cut = pass_at(&mut capture, 15).await;
    assert_eq!(
        (cut.cut, cut.failed, cut.lines),
        (Some(Cut::NoAnswer), 1, 0)
    );
    let made = [Call::Connect, Call::Values, Call::Write, Call::Positions];
    assert_eq!(rig.gate.made(), made);
    assert_eq!(pass_at(&mut capture, 20).await.lines, 2);
    let made = [Call::Connect, Call::Values, Call::Positions, Call::Write];
    assert_eq!(rig.gate.made(), made);
    pass_at(&mut capture, 25).await;
    assert_eq!(rig.gate.made(), [Call::Values], "one new connection, kept");
}

/// One line refused among many: those before it land, once; the transcript
/// waits at it; the other goes on. Accepted later, it and the rest land, once,
/// and then in batches again.
#[tokio::test]
async fn a_batch_refused_for_good_is_narrowed_down_to_the_line_refused() {
    let rig = Rig::on_the_engine().await;
    let a = rig.root.write("conv-a", steps(0, 10).as_bytes());
    rig.root.write("conv-b", steps(20, 2).as_bytes());
    let mut capture = rig.begin().await;
    rig.gate.refuse_text("made-up step 5");
    let first = pass_at(&mut capture, 0).await;
    assert_eq!((first.failed, first.lines, first.events), (1, 2, 1));
    assert_eq!(rig.texts("conv-a").await.len(), 0, "nothing of the batch");
    assert_eq!(rig.texts("conv-b").await.len(), 2);
    let second = pass_at(&mut capture, 5).await;
    assert_eq!((second.failed, second.lines, second.events), (1, 5, 1));
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 5)));
    let there = saved_at(&a, len(&steps(0, 5)), 5);
    assert_eq!(rig.position("conv-a").await, there);
    assert_eq!(pass_at(&mut capture, 10).await.failed, 0, "it waits");
    assert_eq!(pass_at(&mut capture, 15).await.lines, 0, "still refused");
    assert_eq!(rig.events(CAPTURE_ERROR).await.len(), 3, "as many as tries");
    rig.gate.forget();
    assert_eq!(pass_at(&mut capture, 35).await.lines, 5);
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 10)));
    append(&a, steps(10, 5).as_bytes());
    let after = pass_at(&mut capture, 40).await;
    assert_eq!((after.lines, after.batches), (5, 1), "in batches again");
}

/// The event of what happened to a transcript, its write not known to be done
/// or refused at first: there once, and no line before it.
#[tokio::test(flavor = "multi_thread")]
async fn what_happened_to_a_transcript_is_recorded_once_whatever_its_write_does() {
    async fn at_write(nth: usize, act: Act) {
        let rig = much_to_do().await;
        std::fs::remove_file(rig.root.transcript("conv-a")).expect("not here");
        let mut capture = rig.begin_as_it_is().await;
        rig.gate.at(Call::Write, nth, act);
        for t in (0..=20).step_by(5) {
            pass_at(&mut capture, t).await;
        }
        let mut kinds = kinds(&rig).await;
        kinds.sort();
        assert_eq!(kinds, [MOVED, REPLACED]);
        assert_eq!(rig.texts("conv-b").await.len(), 3 + 1);
        assert_eq!(rig.texts("conv-c").await.len(), 2 + 2);
    }
    // The first write is of conv-b, that it was replaced; the third is of
    // conv-c, that it was moved.
    let acts = [Act::Conflict, Act::LoseAnswer, Act::Refuse];
    let cases = acts
        .into_iter()
        .flat_map(|act| [(1, act.clone()), (3, act)]);
    all(cases.map(|(nth, act)| at_write(nth, act))).await;
}

/// A capture_error that cannot be written holds nothing up and is not sent
/// again.
#[tokio::test]
async fn a_failure_whose_record_fails_is_not_recorded_again_and_holds_nothing_up() {
    let rig = Rig::on_the_engine().await;
    let shut = rig.root.write("conv-a", steps(0, 2).as_bytes());
    rig.root.write("conv-b", steps(0, 2).as_bytes());
    let _mode = Mode::set(&shut, 0o000);
    let mut capture = rig.begin().await;
    rig.gate.at(Call::Write, 2, Act::Conflict); // the record of conv-a's failure
    let report = pass_at(&mut capture, 0).await;
    assert_eq!((report.failed, report.lines, report.events), (1, 2, 0));
    assert_eq!(rig.events(CAPTURE_ERROR).await.len(), 0);
    pass_at(&mut capture, 1).await;
    assert_eq!(rig.events(CAPTURE_ERROR).await.len(), 0, "not sent again");
}

/// A batch landed and lost its answer, and then its file cannot be looked at:
/// that failure writes no position, which would be the newest and behind the
/// batch's own. So a restart finds nothing to do.
#[tokio::test]
async fn a_failure_while_a_batch_is_kept_writes_no_position_behind_it() {
    let rig = Rig::on_the_engine().await;
    let a = rig.root.write("conv-a", steps(0, 3).as_bytes());
    let mut capture = rig.begin().await;
    rig.gate.at(Call::Write, 2, Act::LoseAnswer);
    assert_eq!(pass_at(&mut capture, 0).await.failed, 1);
    let shut = Mode::set(a.parent().expect("its folder"), 0o000);
    assert_eq!(pass_at(&mut capture, 5).await.failed, 1);
    assert_eq!(rig.events(CAPTURE_ERROR).await.len(), 0);
    drop(shut);
    assert!(!pass_at(&mut rig.begin_as_it_is().await, 0).await.wrote());
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 3)));
}

/// The event of a move is refused, and that failure is recorded: its position
/// still names the file before, so a restart records the move.
#[tokio::test]
async fn a_move_refused_is_still_owed_after_a_restart() {
    let rig = Rig::on_the_engine().await;
    rig.root.write("conv-a", steps(0, 3).as_bytes());
    let other = rig.root.0.join("brain/conv-a/other.jsonl");
    put(&other, steps(10, 2).as_bytes());
    let mut capture = rig.begin().await;
    pass_at(&mut capture, 0).await;
    let there = string("brain/*/other.jsonl");
    rig.set(&capture, TRANSCRIPT_PARAM, there).await;
    rig.gate.at(Call::Write, 1, Act::Refuse);
    let refused = pass_at(&mut capture, 5).await;
    assert_eq!((refused.failed, refused.events), (1, 1), "recorded");
    assert_eq!(kinds(&rig).await.len(), 0);
    pass_at(&mut rig.begin_as_it_is().await, 0).await;
    assert_eq!(kinds(&rig).await, [MOVED]);
}

/// A transcript that grew, failed half-way, and is back at the size it was
/// last read whole at: shorter than captured, so it was replaced.
#[tokio::test]
async fn a_transcript_back_at_its_old_size_is_still_seen_to_be_replaced() {
    let rig = Rig::on_the_engine().await;
    let before = format!("{}half", steps(0, 1));
    let a = rig.root.write("conv-a", before.as_bytes());
    let mut capture = rig.begin().await;
    assert_eq!(pass_at(&mut capture, 0).await.lines, 1);
    put(&a, steps(0, 1_200).as_bytes());
    rig.gate.at(Call::Write, 2, Act::Conflict);
    assert_eq!(pass_at(&mut capture, 5).await.failed, 1);
    put(&a, before.as_bytes());
    pass_at(&mut capture, 10).await;
    assert_eq!(kinds(&rig).await, [REPLACED]);
}
