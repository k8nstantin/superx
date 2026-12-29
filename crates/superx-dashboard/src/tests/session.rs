use super::*;
use crate::made::{at, on, Made};

fn strip_of(made: &Made, most: usize) -> Option<Strip> {
    let work = made.work(1000);
    strip(&work, &work.sessions[0], most)
}

/// Five replies, 100 s apart, each with more context than the one before.
fn five() -> Made {
    let mut made = Made::new();
    for n in 0..5 {
        let read = 1000 * (u64::try_from(n).unwrap() + 1);
        made.reply("one", (&format!("r{n}"), n * 100), |piece| {
            piece.tokens.new = read;
        });
    }
    made
}

#[test]
fn the_strip_has_a_bar_for_each_reply_and_a_turn_over_the_reply_after_it() {
    let mut made = five();
    made.turn("one", -5, "Go.");
    made.turn("one", 250, "And this.");
    made.turn("one", 900, "More.");
    let strip = strip_of(&made, 1000).unwrap();
    let contexts: Vec<f64> = strip.bars.iter().map(|bar| bar.context).collect();
    assert_eq!(contexts, [1000.0, 2000.0, 3000.0, 4000.0, 5000.0]);
    assert_eq!(strip.bars[1].at, at(100).timestamp_millis());
    let turns: Vec<_> = strip.turns.iter().map(|turn| turn.bar).collect();
    assert_eq!(turns, [0, 3, 4], "the last waits for its reply");
    assert_eq!((&*strip.from, &*strip.to), ("26 Dec, 12:00", "12:06"));
}

#[test]
fn with_more_replies_than_bars_neighbours_share_one_and_the_most_is_shown() {
    let mut made = five();
    made.turn("one", 250, "And this.");
    let strip = strip_of(&made, 2).unwrap();
    let contexts: Vec<f64> = strip.bars.iter().map(|bar| bar.context).collect();
    assert_eq!(contexts, [3000.0, 5000.0]);
    assert!(strip.bars[0]
        .said
        .starts_with("3 replies from 26 Dec, 12:00 on: "));
    assert_eq!(strip.turns[0].bar, 1);
}

#[test]
fn a_helpers_replies_are_not_on_the_strip_and_without_any_there_is_none() {
    let mut made = Made::new();
    made.reply("one", ("r1", 1), |piece| piece.helper = Some("h1".into()));
    assert_eq!(strip_of(&made, 1000), None);
    made.reply("one", ("r2", 2), on("kite", "7-tail"));
    assert_eq!(strip_of(&made, 1000).unwrap().bars.len(), 1);
}
