use super::*;
use crate::made::{at, on, zone, Made};

fn page(made: &Made, range: Range) -> Sessions {
    let read = (&made.facts, &Going::default());
    sessions((at(0), zone()), read, &made.outside, &made.params, range)
}

/// Each row of the page: its key and its state.
fn rows(made: &Made, range: Range) -> Vec<(String, State)> {
    let rows = page(made, range).rows.into_iter();
    let key = |session: &str| session.rsplit('/').next().unwrap().to_string();
    rows.map(|row| (key(&row.session), row.state)).collect()
}

fn are(rows: &[(&str, State)]) -> Vec<(String, State)> {
    let rows = rows.iter();
    rows.map(|(key, state)| (key.to_string(), *state)).collect()
}

const DAY: i64 = 24 * 3_600;

/// Two that run, two that are paused, and three that ended.
fn seven() -> Made {
    let mut made = Made::new();
    made.products(&["kite"]);
    for (session, secs, ends) in [
        ("gone-5-days", -5 * DAY, true),
        ("runs-less-new", -90, false),
        ("waits-less-new", -200, true),
        ("gone-2-days", -2 * DAY, true),
        ("runs", -30, false),
        ("waits", -100, true),
        ("gone-20-days", -20 * DAY, false),
    ] {
        made.reply(session, (session, secs), |piece| {
            on("kite", "7-tail")(piece);
            piece.ends_turn = ends;
        });
    }
    made
}

#[test]
fn every_session_is_there_those_that_run_then_paused_then_ended_the_newest_first() {
    let made = seven();
    let all = [
        ("runs", State::Running),
        ("runs-less-new", State::Running),
        ("waits", State::Paused),
        ("waits-less-new", State::Paused),
        ("gone-2-days", State::Ended),
        ("gone-5-days", State::Ended),
        ("gone-20-days", State::Ended),
    ];
    assert_eq!(rows(&made, Range::Month), are(&all));
    assert_eq!(rows(&made, Range::Week), are(&all[..6]));
    assert_eq!(rows(&made, Range::Day), are(&all[..4]));
    assert_eq!(page(&made, Range::Day).running, 2);
}

#[test]
fn one_that_ended_is_of_the_range_to_its_first_second() {
    let mut made = Made::new();
    made.reply("in", ("r1", -DAY), |_| {});
    made.reply("out", ("r2", -DAY - 1), |_| {});
    assert_eq!(rows(&made, Range::Day), are(&[("in", State::Ended)]));
}

#[test]
fn one_that_ended_waits_for_nobody_and_says_so() {
    let rows = page(&seven(), Range::Month).rows;
    let row = |key: &str| rows.iter().find(|row| row.session.ends_with(key)).unwrap();
    assert!(row("/waits").waits, "it is paused at the end of its turn");
    let gone = row("gone-5-days");
    assert!(!gone.waits);
    assert_eq!(gone.hover, "Ended\n7, tail\n7-tail");
    assert_eq!(gone.idle, "5 d");
    assert_eq!(gone.opens, "/session/claude_code/gone-5-days/talk");
}

#[test]
fn a_window_with_no_session_is_an_empty_page() {
    let page = page(&Made::new(), Range::Month);
    assert_eq!((page.rows.len(), page.running), (0, 0));
}

#[test]
fn how_long_ago_has_little_room() {
    let idle = |secs: i64| {
        let mut made = Made::new();
        made.reply("one", ("r1", -secs), |_| {});
        page(&made, Range::Month).rows[0].idle.clone()
    };
    let hour = 3_600;
    assert_eq!(idle(25 * 60), "25 m");
    assert_eq!(idle(3 * hour), "3.0 h");
    assert_eq!(idle(10 * hour), "10 h");
    assert_eq!(idle(48 * hour - 1), "47 h");
    assert_eq!(idle(48 * hour), "2 d");
}
