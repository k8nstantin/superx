//! Proves 5 to 8 and 17 of specs/dashboard/631_dashboard.xml, and the failures
//! of the calls: every captured line read once, whatever the calls do.

use serde_json::json;
use superx_dashboard::marks::Mark;
use superx_jeffe::{Call, Limits, Lines};

use crate::gate::Act;
use crate::rig::{at, is_unanswered, reply, Rig};

/// The tokens written, over all replies.
fn written(rig: &Rig) -> u64 {
    let facts = rig.held.facts();
    let replies = facts
        .sessions()
        .flat_map(|(_, session)| session.replies.values());
    replies.map(|reply| reply.piece.tokens.written).sum()
}

fn replies(rig: &Rig) -> usize {
    rig.held
        .facts()
        .sessions()
        .map(|(_, session)| session.replies.len())
        .sum()
}

#[tokio::test(start_paused = true)]
async fn every_row_is_read_once_over_pages_and_batches_and_starts() {
    let mut rig = Rig::new().await;
    for n in 0..40 {
        // Rows of one moment, over the edges of pages of seven.
        rig.store
            .message(1, at(-2000 + n / 5), &reply(&format!("r{n}"), n, 1));
    }
    let mut reading = rig.begin().await;
    reading.pass(at(0)).await.unwrap();
    assert_eq!((replies(&rig), written(&rig)), (40, 40));
    assert_eq!(rig.held.facts().aside.twice, 0);
    assert!(rig.store.asked().iter().all(|(_, rows)| *rows <= 5));
    let whole = rig.held.facts().clone();
    // One by one, and with the program ended and started in between.
    rig.set("batch_chars", json!(1)).await;
    let mut again = rig.begin().await;
    again.pass(at(1)).await.unwrap();
    assert_eq!(*rig.held.facts(), whole);
}

#[tokio::test(start_paused = true)]
async fn a_row_that_lands_ten_seconds_late_behind_newer_ones_is_read_once() {
    let mut rig = Rig::new().await;
    let mut reading = rig.begin().await;
    rig.store.message(1, at(100), &reply("newer", 100, 1));
    reading.pass(at(100)).await.unwrap();
    rig.store.message(1, at(90), &reply("late", 90, 1));
    reading.pass(at(100)).await.unwrap();
    assert_eq!(replies(&rig), 2);
    for secs in 101..130 {
        reading.pass(at(secs)).await.unwrap();
    }
    assert_eq!((replies(&rig), rig.held.facts().aside.twice), (2, 0));
}

#[tokio::test(start_paused = true)]
async fn rows_from_the_first_moment_of_the_window_on_are_read_and_none_before() {
    let mut rig = Rig::new().await;
    rig.set("days", json!(30)).await;
    let first = at(-30 * 86_400 - 12 * 3600);
    rig.store.message(
        1,
        first - chrono::TimeDelta::milliseconds(1),
        &reply("before", 0, 1),
    );
    rig.store.message(1, first, &reply("first", 0, 1));
    let mut reading = rig.begin().await;
    reading.pass(at(0)).await.unwrap();
    assert_eq!(replies(&rig), 1);
}

#[tokio::test(start_paused = true)]
async fn an_idle_pass_is_three_calls_however_much_is_held() {
    const IDLE: [Call; 3] = [Call::Values, Call::Heads, Call::Heads];
    for sessions in [1, 1000] {
        let mut rig = Rig::with(Limits::default()).await;
        for n in 1..=sessions {
            rig.store.name(n, at(-9000), &format!("claude_code/s{n}"));
            rig.store
                .message(n, at(-5000), &reply(&format!("r{n}"), 0, 1));
        }
        let mut reading = rig.begin().await;
        reading.pass(at(0)).await.unwrap();
        assert_eq!(replies(&rig), usize::try_from(sessions).unwrap());
        rig.gate.made();
        reading.pass(at(2)).await.unwrap();
        assert_eq!(rig.gate.made(), IDLE);
        rig.store.message(1, at(3), &reply("new", 3, 1));
        reading.pass(at(4)).await.unwrap();
        assert_eq!(
            rig.gate.made(),
            [Call::Values, Call::Heads, Call::Texts, Call::Heads]
        );
        rig.store.name(5000, at(5), "claude_code/new");
        rig.store.message(5000, at(5), &reply("newer", 5, 1));
        reading.pass(at(6)).await.unwrap();
        let made = rig.gate.made();
        assert_eq!(made.len(), 5, "{made:?}");
        assert!(made.contains(&Call::SessionNames));
    }
}

#[tokio::test(start_paused = true)]
async fn no_question_is_for_more_than_eight_million_characters_but_for_one_line_alone() {
    let mut rig = Rig::with(Limits::default()).await;
    for (n, size) in [1, 1_000_000, 20_000_000, 1, 5_000_000, 4_000_000, 1]
        .into_iter()
        .enumerate()
    {
        rig.store.message(1, at(-100), &"x".repeat(size));
        rig.store
            .message(1, at(-50), &reply(&format!("r{n}"), 0, 1));
    }
    let mut reading = rig.begin().await;
    reading.pass(at(0)).await.unwrap();
    let asked = rig.store.asked();
    assert!(
        asked
            .iter()
            .all(|(chars, rows)| *chars <= 8_000_000 || *rows == 1),
        "{asked:?}"
    );
    assert_eq!(asked.iter().map(|(_, rows)| rows).sum::<usize>(), 14);
    assert_eq!(replies(&rig), 7);
    let aside = rig.held.facts().aside.clone();
    assert_eq!(
        aside.unreadable.into_iter().collect::<Vec<_>>(),
        [("claude_code, message".to_string(), 7)]
    );
}

#[tokio::test(start_paused = true)]
async fn of_the_events_the_lines_that_give_facts_are_read_and_a_row_without_text_is_counted() {
    let mut rig = Rig::new().await;
    let boundary = json!({ "type": "system", "subtype": "compact_boundary", "timestamp": at(-10) })
        .to_string();
    rig.store
        .row(Lines::Event, 1, at(-10), Some("system"), Some(&boundary));
    rig.store
        .row(Lines::Event, 1, at(-9), Some("progress"), Some("{}"));
    rig.store
        .row(Lines::Event, 1, at(-8), Some("attachment"), None);
    let mut reading = rig.begin().await;
    reading.pass(at(0)).await.unwrap();
    assert_eq!(rig.store.asked().len(), 1);
    let facts = rig.held.facts();
    let marks = &facts.sessions().next().unwrap().1.marks;
    let is_emptied = |mark: &Mark| matches!(mark, Mark::Emptied(_));
    assert_eq!(marks.count(chrono::DateTime::UNIX_EPOCH, is_emptied), 1);
    assert_eq!(facts.aside.without_text, 1);
}

#[tokio::test(start_paused = true)]
async fn a_pass_that_fails_goes_on_where_it_was_over_a_new_connection_after_no_answer() {
    let mut rig = Rig::new().await;
    for n in 0..20 {
        rig.store
            .message(1, at(-100), &reply(&format!("r{n}"), 0, 1));
    }
    let mut reading = rig.begin().await;
    // The second batch gets no answer: seven of the first page are in two.
    rig.gate.next(Call::Texts, [Act::Pass, Act::Hold]);
    assert!(is_unanswered(reading.pass(at(0)).await));
    let going = rig.held.going();
    assert_eq!(going.failing.as_ref().map(|(since, _)| *since), Some(at(0)));
    assert!(going.first_read.is_some() && going.last_pass.is_none());
    assert_eq!(replies(&rig), 5, "what was read stays");
    rig.gate.made();
    reading.pass(at(2)).await.unwrap();
    let made = rig.gate.made();
    assert_eq!(
        &made[..2],
        [Call::Connect, Call::Connect],
        "a fork and another reader"
    );
    assert_eq!((replies(&rig), rig.held.facts().aside.twice), (20, 0));
    assert_eq!(rig.held.going().failing, None);
    assert_eq!(rig.held.going().first_read, None);
    for call in [Call::Values, Call::Heads] {
        rig.gate.next(call, [Act::Refuse]);
        assert!(reading.pass(at(4)).await.is_err(), "{call}");
        assert_eq!(replies(&rig), 20);
        reading.pass(at(6)).await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn a_line_that_cannot_be_read_is_left_out_alone_and_asked_for_again_ever_more_rarely() {
    for (act, passes_that_fail) in [(Act::Refuse, 0), (Act::Hold, 4)] {
        one_bad_line(act, passes_that_fail).await;
    }
}

/// The passes, one a second, that ask for a line that `act`s, once it is left
/// out; and its being read in the end.
async fn one_bad_line(act: Act, passes_that_fail: usize) {
    let mut rig = Rig::new().await;
    let lines: Vec<_> = (0..10)
        .map(|n| reply(&format!("r{n}"), 0, 1))
        .map(|text| rig.store.message(1, at(-100), &text))
        .collect();
    let bad = lines[2];
    rig.store.always(bad, act);
    let mut reading = rig.begin().await;
    for _ in 0..passes_that_fail {
        assert!(is_unanswered(reading.pass(at(0)).await));
    }
    reading.pass(at(0)).await.unwrap();
    assert_eq!(
        (replies(&rig), rig.held.going().left),
        (9, 1),
        "the others are read"
    );
    let mut tried = Vec::new();
    for secs in 1..=70 {
        rig.store.asked();
        reading.pass(at(secs)).await.unwrap();
        if !rig.store.asked().is_empty() {
            tried.push(secs);
        }
    }
    assert_eq!(tried, [2, 6, 14, 30, 62]);
    rig.store.always(bad, Act::Pass);
    reading.pass(at(126)).await.unwrap();
    assert_eq!((replies(&rig), rig.held.going().left), (10, 0));
}

#[tokio::test(start_paused = true)]
async fn lines_of_a_session_without_a_name_are_kept_back_until_it_has_one() {
    let mut rig = Rig::new().await;
    rig.store.message(2, at(-100), &reply("r1", 0, 1));
    rig.store.message(1, at(-100), &reply("r2", 0, 1));
    let mut reading = rig.begin().await;
    reading.pass(at(0)).await.unwrap();
    assert_eq!((replies(&rig), rig.held.going().left), (1, 1));
    rig.store.name(2, at(1), "claude_code/two");
    reading.pass(at(1)).await.unwrap();
    assert_eq!(replies(&rig), 1, "not before its time");
    reading.pass(at(2)).await.unwrap();
    assert_eq!((replies(&rig), rig.held.going().left), (2, 0));
    assert_eq!(rig.held.facts().aside.twice, 0);
}

#[tokio::test(start_paused = true)]
async fn a_file_of_no_session_is_asked_for_twice_and_never_again() {
    let mut rig = Rig::new().await;
    let file = Some(r#"{"type":"file"}"#);
    rig.store.row(Lines::Event, 7, at(-100), Some("file"), file);
    let mut reading = rig.begin().await;
    reading.pass(at(0)).await.unwrap();
    assert_eq!(rig.held.going().left, 1);
    reading.pass(at(2)).await.unwrap();
    assert_eq!((rig.held.going().left, rig.store.asked().len()), (0, 2));
    for secs in [10, 100, 1_000, 5_000] {
        reading.pass(at(secs)).await.unwrap();
    }
    assert!(rig.store.asked().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_parameter_set_while_it_runs_is_in_force_from_the_next_pass_on() {
    let mut rig = Rig::new().await;
    rig.store
        .message(1, at(-20 * 86_400), &reply("old", -20 * 86_400, 1));
    rig.store.message(1, at(-100), &reply("new", -100, 1));
    let mut reading = rig.begin().await;
    reading.pass(at(0)).await.unwrap();
    assert_eq!(replies(&rig), 2);
    rig.set("days", json!(7)).await;
    reading.pass(at(2)).await.unwrap();
    assert_eq!(
        replies(&rig),
        1,
        "read again from the start, seven days of it"
    );
    rig.set("days", json!(0)).await;
    rig.set("poll_secs", json!("often")).await;
    reading.pass(at(4)).await.unwrap();
    let resolved = rig.held.params();
    assert_eq!((resolved.params.days, resolved.refused.len()), (3650, 2));
    assert_eq!(resolved.params.paces.passes.every.as_secs(), 2);
    assert_eq!(replies(&rig), 2);
}

#[tokio::test(start_paused = true)]
async fn everything_captured_is_read_while_no_days_are_set() {
    let mut rig = Rig::new().await;
    let old = -400 * 86_400;
    rig.store.message(1, at(old), &reply("old", old, 1));
    rig.store.message(1, at(-100), &reply("new", -100, 1));
    let mut reading = rig.begin().await;
    reading.pass(at(0)).await.unwrap();
    reading.pass(at(86_400)).await.unwrap();
    assert_eq!(replies(&rig), 2, "and nothing of it goes");
}

#[tokio::test(start_paused = true)]
async fn facts_older_than_the_window_go_within_an_hour() {
    let mut rig = Rig::new().await;
    rig.set("days", json!(30)).await;
    let old = -30 * 86_400;
    rig.store.message(1, at(old), &reply("old", old, 1));
    rig.store.message(1, at(-100), &reply("new", -100, 1));
    let mut reading = rig.begin().await;
    reading.pass(at(0)).await.unwrap();
    assert_eq!(replies(&rig), 2);
    reading.pass(at(86_400)).await.unwrap();
    assert_eq!(replies(&rig), 1);
}
