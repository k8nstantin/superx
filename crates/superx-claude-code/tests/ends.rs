//! However a try, a pass or the process ends, each line is there once: ended
//! at each call in turn, an answer lost, a write refused, a connection gone.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use std::sync::Arc;
use std::time::Duration;

use common::gate::Act;
use common::looks::Looks;
use common::rig::{of, pass_at, saved_at, try_pass_at, Rig};
use common::*;
use superx_claude_code::names::VERSION_TYPE;
use superx_claude_code::params::PASS_BYTES_PARAM;
use superx_claude_code::report::Cut;
use superx_claude_code::rows::{CAPTURE_ERROR, REPLACED, SIDE_FILE, TRANSCRIPT_EVENT};
use superx_jeffe::Call;
use tokio::sync::watch;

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
/// and longer than a read, `conv-b` was captured and is shorter now, S1 was
/// captured and each of its files grew, and so did one of no session.
async fn much_to_do() -> Rig {
    let rig = Rig::on_the_engine().await;
    let b = rig.root.write("conv-b", steps(0, 3).as_bytes());
    let grows = [rig.root.transcript(S1), rig.root.subagent(S1, "agent-1")];
    let sides = [rig.root.side(S1, "a.txt"), rig.root.memory("m.md")];
    for (path, first) in grows.iter().zip([10, 20]) {
        put(path, steps(first, 2).as_bytes());
    }
    for path in &sides {
        put(path, b"early");
    }
    let mut capture = rig.begin().await;
    pass_at(&mut capture, 0).await;
    rig.set(&capture, PASS_BYTES_PARAM, int(400)).await;
    put(&b, steps(9, 1).as_bytes());
    for (path, first) in grows.iter().zip([12, 22]) {
        append(path, steps(first, 1).as_bytes());
    }
    for path in &sides {
        put(path, b"and late");
    }
    rig.root.write("conv-a", steps(0, 6).as_bytes());
    rig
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
    let all = |parts: &[(i64, i64)]| {
        let text: String = parts.iter().map(|&(first, n)| steps(first, n)).collect();
        lines_of(&text)
    };
    assert_eq!(rig.texts("conv-a").await, all(&[(0, 6)]), "{nth}");
    assert_eq!(rig.texts("conv-b").await, all(&[(0, 3), (9, 1)]), "{nth}");
    let of_s1 = all(&[(10, 2), (20, 2), (12, 1), (22, 1)]);
    assert_eq!(rig.texts(S1).await, of_s1, "{nth}");
    let mut kinds = kinds(rig).await;
    kinds.retain(|kind| kind != SIDE_FILE);
    assert_eq!(kinds, [REPLACED], "{nth}");
    let sides: Vec<_> = rig.side_files().await;
    let sides: Vec<_> = sides
        .iter()
        .map(|(of, _, text)| (of.is_some(), text.as_deref()))
        .collect();
    let (early, late) = (Some("early"), Some("and late"));
    let wanted = [(true, early), (false, early), (true, late), (false, late)];
    assert_eq!(sides, wanted, "{nth}");
    let a = rig.root.transcript("conv-a");
    let at_end = saved_at(&a, len(&steps(0, 6)), 6);
    assert_eq!(rig.position("conv-a").await, at_end, "{nth}");
    let ends: Vec<u64> = rig.position(S1).await.values().map(|to| to.lines).collect();
    assert_eq!(ends, [3, 3], "{nth}");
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
    all_of(cases.map(|(nth, act)| ended_at(nth, act))).await;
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
        assert_eq!(rig.reach("conv-a").await.lines, 4);
        assert_eq!(rig.events(CAPTURE_ERROR).await.len(), 0);
    }
}

/// The same of a batch of side files; and while one of them is kept, neither
/// type of the session's files is written, and those of no session are.
#[tokio::test]
async fn while_a_batch_of_side_files_is_kept_nothing_else_of_its_session_is_written() {
    for act in [Act::LoseAnswer, Act::Lose, Act::Conflict] {
        let rig = Rig::on_the_engine().await;
        let own = rig.root.write(S1, steps(0, 1).as_bytes());
        put(&rig.root.side(S1, "a.txt"), b"saved");
        let mut capture = rig.begin().await;
        rig.gate.at(Call::Write, 3, act); // the session, its line, its side file
        assert_eq!(pass_at(&mut capture, 0).await.failed, 1);
        append(&own, steps(1, 1).as_bytes());
        put(&rig.root.side(S1, "b.txt"), b"later");
        put(&rig.root.memory("m.md"), b"remembered");
        let meanwhile = pass_at(&mut capture, 1).await;
        assert_eq!((meanwhile.lines, meanwhile.side_files), (0, 1));
        let next = pass_at(&mut capture, 5).await;
        assert_eq!((next.failed, next.lines, next.side_files), (0, 1, 2));
        assert_eq!(rig.texts(S1).await, lines_of(&steps(0, 2)));
        let mut texts: Vec<_> = rig.side_files().await.into_iter().map(|f| f.2).collect();
        texts.sort();
        let wanted = ["later", "remembered", "saved"].map(|t| Some(t.to_string()));
        assert_eq!(texts, wanted);
        assert_eq!(rig.versions(&of(S1)).await.len(), 2);
        assert!(!pass_at(&mut rig.begin().await, 0).await.wrote());
    }
}

/// A batch kept that fails again: still nothing else of its session is written,
/// and it is sent again only when its longer wait is over; then each line of
/// the session is there once, the kept ones first.
#[tokio::test(start_paused = true)]
async fn a_batch_kept_that_fails_again_still_goes_first_and_alone_at_its_waits() {
    let rig = Rig::in_memory().await;
    rig.root.write(S1, steps(0, 2).as_bytes());
    put(&rig.root.subagent(S1, "agent-1"), steps(2, 2).as_bytes());
    put(&rig.root.side(S1, "a"), b"saved a");
    let mut capture = rig.begin().await;
    rig.gate
        .next(Call::Write, [Act::Pass, Act::Conflict, Act::Conflict]);
    assert_eq!(pass_at(&mut capture, 0).await.failed, 1);
    rig.gate.made();
    assert_eq!(pass_at(&mut capture, 2).await.failed, 1);
    assert_eq!(rig.gate.made(), [Call::Values, Call::Write]);
    pass_at(&mut capture, 5).await;
    assert_eq!(rig.gate.made(), [Call::Values], "it waits 4 s now");
    assert!(rig.texts(S1).await.is_empty() && rig.side_files().await.is_empty());
    let report = pass_at(&mut capture, 6).await;
    let counts = (report.failed, report.lines, report.side_files);
    assert_eq!(counts, (0, 4, 1));
    assert_eq!(rig.texts(S1).await, lines_of(&steps(0, 4)));
}

/// A batch not known to be written is sent though its file is gone meanwhile:
/// its lines are not lost and not twice.
#[tokio::test]
async fn a_batch_kept_is_written_though_its_file_is_gone() {
    let rig = Rig::on_the_engine().await;
    let a = rig.root.write("conv-a", steps(0, 3).as_bytes());
    let mut capture = rig.begin().await;
    rig.gate.at(Call::Write, 2, Act::Conflict);
    assert_eq!(pass_at(&mut capture, 0).await.failed, 1);
    std::fs::remove_file(&a).expect("gone");
    let next = pass_at(&mut capture, 5).await;
    assert_eq!((next.lines, next.batches, next.failed), (3, 1, 0));
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 3)));
}

/// A batch kept that is refused for good when it is sent again is let go: its
/// transcript has failed, and the session's others go on in the same pass.
#[tokio::test]
async fn a_batch_kept_and_then_refused_fails_its_transcript_alone() {
    let rig = Rig::on_the_engine().await;
    rig.root.write(S1, steps(0, 3).as_bytes());
    put(&rig.root.subagent(S1, "agent-1"), steps(10, 2).as_bytes());
    let mut capture = rig.begin().await;
    rig.gate
        .next(Call::Write, [Act::Pass, Act::Conflict, Act::Refuse]);
    let first = pass_at(&mut capture, 0).await;
    assert_eq!((first.failed, first.lines), (1, 0));
    let second = pass_at(&mut capture, 5).await;
    assert_eq!((second.failed, second.lines, second.events), (1, 2, 1));
    assert_eq!(rig.texts(S1).await, lines_of(&steps(10, 2)));
    assert_eq!(pass_at(&mut capture, 10).await.lines, 3, "one to a batch");
    assert_eq!(rig.position(S1).await.len(), 2);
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
    let made = [
        Call::Connect,
        Call::Values,
        Call::Positions, // of the transcripts
        Call::Positions, // of the side files
        Call::Write,
    ];
    assert_eq!(rig.gate.made(), made);
    pass_at(&mut capture, 25).await;
    assert_eq!(rig.gate.made(), [Call::Values], "one new connection, kept");
}

/// One line refused among many: those before it land, once; the transcript
/// waits at it; the session's other transcript and its side file go on.
/// Accepted later, it and the rest land, once, and then in batches again.
#[tokio::test]
async fn a_batch_refused_for_good_is_narrowed_down_to_the_line_refused() {
    let rig = Rig::on_the_engine().await;
    let own = rig.root.write(S1, steps(0, 10).as_bytes());
    put(&rig.root.subagent(S1, "agent-1"), steps(20, 2).as_bytes());
    put(&rig.root.side(S1, "a.txt"), b"saved");
    let mut capture = rig.begin().await;
    rig.gate.refuse_text("made-up step 5");
    let first = pass_at(&mut capture, 0).await;
    let counts = (first.failed, first.lines, first.events, first.side_files);
    assert_eq!(counts, (1, 2, 1, 1), "nothing of the batch refused");
    let second = pass_at(&mut capture, 2).await;
    assert_eq!((second.failed, second.lines, second.events), (1, 5, 1));
    assert_eq!(rig.reach(S1).await.lines, 5);
    assert_eq!(rig.reach(S1).await.offset, len(&steps(0, 5)));
    assert_eq!(pass_at(&mut capture, 5).await.failed, 0, "it waits");
    let third = pass_at(&mut capture, 6).await;
    assert_eq!((third.failed, third.lines), (1, 0), "still refused");
    assert_eq!(rig.events(CAPTURE_ERROR).await.len(), 3, "as many as tries");
    rig.gate.forget();
    assert_eq!(pass_at(&mut capture, 14).await.lines, 5);
    let both = lines_of(&format!("{}{}", steps(20, 2), steps(0, 10)));
    assert_eq!(rig.texts(S1).await, both);
    append(&own, steps(10, 5).as_bytes());
    let after = pass_at(&mut capture, 20).await;
    assert_eq!((after.lines, after.batches), (5, 1), "in batches again");
}

/// The same of one side file refused among many: the others land, one to a
/// batch, and it waits alone; accepted later, it lands, once.
#[tokio::test]
async fn a_batch_of_side_files_refused_is_narrowed_down_to_the_one_refused() {
    let rig = Rig::on_the_engine().await;
    for name in ["a", "b", "c", "d"] {
        put(&rig.root.side(S1, name), format!("saved {name}").as_bytes());
    }
    let own = rig.root.write(S1, steps(0, 1).as_bytes());
    let mut capture = rig.begin().await;
    rig.gate.refuse_text("saved b");
    let first = pass_at(&mut capture, 0).await;
    let counts = (first.failed, first.side_files, first.lines, first.events);
    assert_eq!(counts, (4, 0, 1, 4), "each of the batch has failed its try");
    append(&own, steps(1, 1).as_bytes());
    let second = pass_at(&mut capture, 2).await;
    let counts = (second.failed, second.side_files, second.lines);
    assert_eq!(counts, (1, 3, 1));
    assert_eq!(rig.versions(&of(S1)).await.len(), 3);
    assert_eq!(pass_at(&mut capture, 6).await.failed, 1, "it waits alone");
    rig.gate.forget();
    assert_eq!(pass_at(&mut capture, 14).await.side_files, 1);
    let texts: Vec<_> = rig
        .side_files()
        .await
        .into_iter()
        .filter_map(|f| f.2)
        .collect();
    assert_eq!(texts, ["saved a", "saved c", "saved d", "saved b"]);
    let positions = rig.positions(&of(S1), &VERSION_TYPE).await;
    assert!(positions.len() > 4, "those of the failures among them");
    assert!(!pass_at(&mut rig.begin().await, 0).await.wrote());
}

/// A stop that comes during one write of side files begins no other, not even
/// for the file that is to go alone right after it.
#[tokio::test(start_paused = true)]
async fn a_stop_during_a_write_of_side_files_begins_no_other() {
    let rig = Rig::in_memory().await;
    for name in ["b", "c"] {
        put(&rig.root.side(S1, name), format!("saved {name}").as_bytes());
    }
    let mut capture = rig.begin().await;
    rig.gate.refuse_text("saved b");
    pass_at(&mut capture, 0).await;
    assert_eq!(pass_at(&mut capture, 2).await.side_files, 1, "b goes alone");
    rig.gate.forget();
    put(&rig.root.side(S1, "a"), b"saved a");
    rig.gate.made();
    let (stop, stopped) = watch::channel(false);
    rig.gate.next(Call::Write, [Act::Stop(stop)]);
    let report = capture.pass(Duration::from_secs(60), &stopped).await;
    let report = report.expect("ran");
    assert_eq!((report.cut, report.side_files), (Some(Cut::Stop), 1));
    assert_eq!(rig.gate.made(), [Call::Values, Call::Write]);
    assert_eq!(pass_at(&mut capture, 60).await.side_files, 1);
    let texts = rig.side_files().await.into_iter().filter_map(|f| f.2);
    assert_eq!(texts.collect::<Vec<_>>(), ["saved c", "saved a", "saved b"]);
}

/// The event that a transcript was replaced, its write not known to be done or
/// refused at first: there once, and no line before it.
#[tokio::test(flavor = "multi_thread")]
async fn that_a_transcript_was_replaced_is_recorded_once_whatever_its_write_does() {
    async fn at_first(act: Act) {
        let rig = Rig::on_the_engine().await;
        let b = rig.root.write("conv-b", steps(0, 3).as_bytes());
        pass_at(&mut rig.begin().await, 0).await;
        put(&b, steps(9, 1).as_bytes());
        let mut capture = rig.begin().await;
        rig.gate.at(Call::Write, 1, act);
        assert_eq!(pass_at(&mut capture, 0).await.lines, 0);
        for t in (5..=20).step_by(5) {
            pass_at(&mut capture, t).await;
        }
        assert_eq!(kinds(&rig).await, [REPLACED]);
        assert_eq!(rig.texts("conv-b").await.len(), 3 + 1);
    }
    let acts = [Act::Conflict, Act::LoseAnswer, Act::Lose, Act::Refuse];
    all_of(acts.map(at_first)).await;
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
    let files = Arc::new(Looks::default());
    files.fails(&a);
    capture = capture.over(files);
    assert_eq!(pass_at(&mut capture, 1).await.failed, 1);
    assert_eq!(rig.events(CAPTURE_ERROR).await.len(), 0);
    assert!(!pass_at(&mut rig.begin_as_it_is().await, 0).await.wrote());
    assert_eq!(rig.texts("conv-a").await, lines_of(&steps(0, 3)));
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
