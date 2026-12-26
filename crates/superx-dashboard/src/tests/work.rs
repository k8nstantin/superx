use super::*;
use crate::facts::{Fact, Given, Line, Tokens};
use crate::made::{asked, at, done, on, piece, Made, DAY};

fn secs(span: TimeDelta) -> i64 {
    span.num_seconds()
}

#[test]
fn a_reply_took_from_what_asked_for_it_to_its_last_block_and_its_calls_from_there() {
    let mut made = Made::new();
    made.turn("one", 0, "go");
    made.reply("one", ("r1", 10), |_| {});
    made.reply("one", ("r1", 14), |_| {});
    made.call("one", "c1", asked("r1", 14, "ls"), Some(done(20)));
    made.call("one", "c2", asked("r1", 14, "ls"), Some(done(50)));
    made.reply("one", ("r2", 53), |_| {});
    let work = made.work(100);
    let times: Vec<_> = work
        .replies
        .iter()
        .map(|w| (secs(w.model_time), secs(w.command_time)))
        .collect();
    assert_eq!(times, [(14, 36), (3, 0)]);
    assert_eq!(secs(work.replies[0].working_time()), 50);
}

#[test]
fn the_wait_for_the_operators_yes_and_a_sleeping_mac_are_no_work() {
    let mut made = Made::new();
    made.turn("one", 0, "go");
    made.reply("one", ("r1", 700), |piece| piece.tokens.written = 100);
    let mut edit = asked("r1", 700, "");
    edit.tool = "Edit".into();
    made.call("one", "c1", edit, Some(done(900)));
    made.reply("one", ("r2", 1501), |piece| piece.tokens.written = 5_000);
    let work = made.work(2000);
    let of = |n: usize| {
        let worked: &Worked<'_> = &work.replies[n];
        (
            secs(worked.model_time),
            secs(worked.command_time),
            worked.slept,
        )
    };
    assert_eq!(of(0), (0, 0, true));
    assert_eq!(of(1), (601, 0, false), "it wrote all that time");
}

#[test]
fn two_replies_did_not_take_the_same_time_and_a_helper_has_its_own() {
    let mut made = Made::new();
    made.turn("one", 0, "go");
    made.reply("one", ("r1", 10), |_| {});
    made.reply("one", ("r2", 30), |_| {});
    let helper: Option<Text> = Some("h".into());
    made.say("one", 12, vec![Fact::Prompted(helper.clone(), at(12))]);
    made.reply("one", ("h1", 20), |piece| piece.helper = helper);
    let work = made.work(100);
    let times: Vec<_> = work.replies.iter().map(|w| secs(w.model_time)).collect();
    assert_eq!(times, [10, 8, 20]);
}

#[test]
fn a_reply_is_of_the_product_of_its_folder_and_the_task_of_its_branch() {
    let mut made = Made::new();
    made.products(&["kite", "string"]);
    made.reply("one", ("r1", 0), on("kite", "feat/7-tail"));
    made.reply("one", ("r2", 1), on("string", "main"));
    made.reply("one", ("r3", 2), |piece| {
        piece.folders = ["/w/kite", "/w/string", "/w/string", "/w/nowhere"]
            .map(Text::from)
            .to_vec();
    });
    made.reply("one", ("r4", 3602), |_| {});
    made.reply("one", ("r5", 3603), |_| {});
    made.turn("one", -5, "go");
    let work = made.work(4000);
    let places: Vec<_> = work.replies.iter().map(|w| w.place.clone()).collect();
    let place = |product: &str, task: Option<&str>| Place {
        product: Some(product.into()),
        task: task.map(Into::into),
    };
    assert_eq!(
        places[..2],
        [place("kite", Some("7")), place("string", None)]
    );
    assert_eq!(places[2], place("string", None), "the most frequent");
    assert_eq!(places[3], place("string", None), "an hour from the nearest");
    assert_eq!(places[4], Place::default(), "more than an hour");
    assert_eq!(
        work.turns[0].place, places[0],
        "a turn is of what answers it"
    );
}

#[test]
fn a_result_that_names_no_call_is_of_the_newest_reply_before_it() {
    let mut made = Made::new();
    let name = SessionName::parse("antigravity/one").unwrap();
    let call = |reply: &str, step: i64, nth: usize| {
        let mut asked = asked(reply, step, "x");
        asked.place = Some((step, nth));
        Fact::Asked(format!("{step}-{nth}").into(), asked)
    };
    let mut second = done(9);
    second.error = Some("ERROR".into());
    let facts = vec![
        Fact::Reply(Piece {
            model: Some("m".into()),
            ..piece("r1", 1)
        }),
        call("r1", 1, 0),
        call("r1", 1, 1),
        call("r1", 1, 2),
        call("r1", 1, 3),
        // The first still runs, the second did, the last was broken off.
        Fact::Loose(3, Given::Final(done(5))),
        Fact::Loose(3, Given::Running(at(4))),
        Fact::Loose(2, Given::Running(at(2))),
        Fact::Loose(4, Given::Final(second)),
        Fact::Reply(Piece {
            model: None,
            ..piece("r2", 10)
        }),
        call("r2", 10, 0),
        Fact::Loose(11, Given::Final(done(12))),
        Fact::Loose(12, Given::Final(done(13))),
    ];
    made.facts.put(
        &name,
        Line {
            mark: None,
            at: Some(at(10)),
            facts,
        },
    );
    let work = made.work(20);
    let results = |reply: usize| -> Vec<_> {
        let calls = work.replies[reply].calls.iter();
        calls
            .map(|c| c.done.map(|done| (done.at, done.error.is_some())))
            .collect()
    };
    let first = [None, Some((at(5), false)), Some((at(9), true)), None];
    assert_eq!(results(0), first);
    assert_eq!(results(1), [Some((at(12), false))]);
    assert_eq!(
        work.replies[1].mind, work.replies[0].mind,
        "of the model before it"
    );
    assert_eq!(work.replies[1].cost, None, "a model without a row");
}

#[test]
fn a_session_runs_waits_or_has_ended() {
    let mut made = Made::new();
    let state = |made: &Made, now: i64| made.work(now).sessions[0].state;
    made.turn("one", 0, "go");
    assert_eq!(state(&made, 10), State::Running, "no answer yet");
    made.reply("one", ("r1", 10), |_| {});
    made.call("one", "c1", asked("r1", 10, "make"), None);
    assert_eq!(state(&made, 3000), State::Running, "a command runs");
    made.say("one", 3000, vec![Fact::Stopped(at(3000))]);
    assert_eq!(state(&made, 3300), State::Paused, "the operator stopped it");
    made.turn("one", 3400, "again");
    made.reply("one", ("r2", 3410), |_| {});
    let mut question = asked("r2", 3410, "");
    question.tool = "AskUserQuestion".into();
    made.call("one", "c2", question.clone(), None);
    assert_eq!(state(&made, 3411), State::Paused, "it asks");
    made.call("one", "c2", question, Some(done(3420)));
    assert_eq!(state(&made, 3421), State::Running);
    made.reply("one", ("r3", 3430), |piece| piece.ends_turn = true);
    assert_eq!(state(&made, 3431), State::Paused, "its turn is over");
    made.turn("one", 3440, "more");
    assert_eq!(state(&made, 3441), State::Running);
    assert_eq!(state(&made, 3440 + DAY), State::Ended);
}

#[test]
fn a_reply_costs_by_its_models_row() {
    let mut made = Made::new();
    made.reply("one", ("r1", 0), |piece| {
        piece.tokens = Tokens {
            new: 1_000_000,
            cached: 1_000_000,
            stored_hour: 1_000_000,
            stored_five: 1_000_000,
            written: 1_000_000,
            thinking: Some(250_000),
        };
    });
    let work = made.work(1);
    let cost = work.replies[0].cost.unwrap();
    let expected = Cost {
        storing: 13.0,
        writing: 15.0,
        thinking: 5.0,
        reading: 4.2,
    };
    assert_eq!(cost, expected);
}
