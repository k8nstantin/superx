//! The pictures of the entrance over small made-up worlds, every number worked
//! out by hand; and that no answer holds a cost.

use super::*;
use crate::doors::Door;
use crate::facts::Fact;
use crate::git::MainLine;
use crate::made::{at, commit, on, text_alone, Made, DAY};
use ts_rs::TS;

use super::tests::page_of as page;

fn said(ticks: &[arena::Tick]) -> Vec<&str> {
    ticks.iter().map(|tick| tick.said.as_str()).collect()
}

/// Thirty turns that Opus 5.6 answered with 100 tokens each, three of them
/// stopped; and five that Fable 5.2 answers with 2,000 each, the last just now.
fn two_models() -> Made {
    let mut made = Made::new();
    for n in 0..30_i64 {
        made.turn("one", -5_000 + n * 60, "go");
        made.reply("one", (&format!("r{n}"), -4_994 + n * 60), |piece| {
            piece.tokens.written = 100;
        });
    }
    for secs in [-4_993, -4_933, -4_873] {
        made.say("one", secs, vec![Fact::Stopped(at(secs))]);
    }
    for n in 0..5_i64 {
        made.turn("two", -300 + n * 60, "go");
        made.reply("two", (&format!("f{n}"), -295 + n * 60), |piece| {
            piece.model = Some("claude-fable-5-2".into());
            piece.tokens.written = 2_000;
            piece.tokens.thinking = Some(500);
        });
    }
    made
}

#[test]
fn a_model_stands_by_its_tokens_for_a_turn_and_by_how_often_it_was_stopped() {
    let arena = page(&two_models()).arena;
    let [opus, fable] = &arena.marks[..] else {
        panic!("two marks, not {:?}", arena.marks);
    };
    assert_eq!(
        (opus.name.as_str(), opus.colour.as_str(), opus.tokens.n),
        ("Opus 5.6, high", "#8a63fe", 100.0)
    );
    // Three stops in thirty turns are ten in a hundred.
    assert_eq!((opus.stops, opus.turns, opus.thinking), (10.0, 30.0, None));
    assert_eq!((opus.is_too_few, opus.is_live), (false, false));
    assert_eq!(
        opus.hover,
        "Opus 5.6, high: 30 turns from you · commands that failed: no command · you stopped it, for 100 turns: 10 · minutes of work for a turn: 0.1 · time for one reply: 6 s · share spent thinking: not captured · tokens written for a turn: 100. The models got different work."
    );
    assert_eq!(
        (fable.tokens.n, fable.stops, fable.turns),
        (2_000.0, 0.0, 5.0)
    );
    assert_eq!(fable.thinking, Some(0.25));
    assert_eq!((fable.is_too_few, fable.is_live), (true, true));
    assert!(fable
        .hover
        .starts_with("Fable 5.2, high: 5 turns from you, too few to judge · "));
    let across = ["100", "200", "500", "1.0k", "2.0k", "5.0k", "10k"];
    assert_eq!(said(&arena.across), across);
    assert_eq!(said(&arena.up), ["0", "5", "10"]);
    assert_eq!(arena.opens, Door::models());
}

#[test]
fn a_mark_stands_in_both_sizes_and_the_scale_holds_both() {
    let mut made = two_models();
    // Opus 5.6 writes half a character a token, Fable 5.2 two and a half.
    for n in 0..20_i64 {
        let at = -2 * DAY + n;
        made.reply(
            "o",
            (&format!("o{n}"), at),
            text_alone("claude-opus-5-6", 75, 150),
        );
        made.reply(
            "t",
            (&format!("t{n}"), at),
            text_alone("claude-fable-5-2", 250, 100),
        );
    }
    // Fable 5.2 wrote the most, 12,000 tokens, so its token is the one size.
    // Opus 5.6 wrote 6,000 for 30 turns: 200 a turn, a fifth of that in one size.
    let arena = page(&made).arena;
    let [opus, fable] = &arena.marks[..] else {
        panic!("two marks, not {:?}", arena.marks);
    };
    let one = |mark: &arena::Mark| mark.tokens.one.as_ref().map(|one| one.n);
    assert_eq!((opus.tokens.n, one(opus)), (200.0, Some(40.0)));
    assert_eq!((fable.tokens.n, one(fable)), (2_400.0, Some(2_400.0)));
    assert!(opus.hover.ends_with(
        "tokens written for a turn: 200 (40 in one size). The models got different work."
    ));
    // The scale starts under the mark in one size.
    assert_eq!(arena.across.first().map(|tick| tick.n), Some(10.0));
}

#[test]
fn a_world_without_a_turn_has_no_mark_and_no_scale_across() {
    let mut made = Made::new();
    made.reply("one", ("r1", -60), |_| {});
    let arena = page(&made).arena;
    assert!(arena.marks.is_empty() && arena.across.is_empty());
    assert_eq!(said(&arena.up), ["0", "1"]);
}

/// Kite: 200,000 tokens and 500 lines today; before that a day of 1,000 lines
/// for a million tokens, one of 250, one with too few tokens to say, and one
/// that took out more than it added.
fn landings() -> Made {
    let mut made = Made::new();
    made.products(&["kite"]);
    let days = [(0, 200_000), (2, 100_000), (3, 400_000), (4, 50_000)];
    for (day, written) in days {
        made.reply("one", (&format!("r{day}"), -day * DAY - 60), |piece| {
            on("kite", "main")(piece);
            piece.tokens.written = written;
        });
    }
    let mut out = commit(("c5", "t5"), -5 * DAY, "x", 10);
    out.removed = 50;
    let commits = vec![
        commit(("c1", "t1"), -100, "x", 500),
        commit(("c2", "t2"), -2 * DAY, "x", 100),
        commit(("c3", "t3"), -3 * DAY, "x", 100),
        commit(("c4", "t4"), -4 * DAY, "x", 100),
        out,
    ];
    made.main_line("kite", MainLine::made(commits));
    made
}

#[test]
fn the_lines_that_stayed_are_held_against_the_tokens_of_their_day() {
    let value = page(&landings()).value;
    // 500 lines for 200,000 tokens; the usual day is the lower of 250 and 1,000.
    assert_eq!(
        (value.now.n, value.now.said.as_str()),
        (Some(2_500.0), "2.5k")
    );
    assert_eq!(
        value.now.whole,
        "2,500 lines stayed for a million tokens written, in the last 24 hours"
    );
    assert_eq!(
        (value.usual.n, value.usual.said.as_str()),
        (Some(250.0), "250")
    );
    assert_eq!(value.now.one, None, "nothing is in one size here");
    assert_eq!(value.legend[0].name, "Opus 5.6");
    assert_eq!(value.opens, Door::you());
}

#[test]
fn a_day_has_a_bar_for_its_lines_and_one_for_what_each_model_wrote() {
    let value = page(&landings()).value;
    assert_eq!(value.days.len(), 30);
    let day = |back: usize| &value.days[29 - back];
    // The usual day landed 100 lines, so a bar stops at 400.
    let today = day(0);
    assert_eq!(
        (today.when.as_str(), today.lines, today.is_cut),
        ("today", Some(400.0), true)
    );
    assert_eq!(today.lines_said, "500 lines landed and stayed");
    assert_eq!(today.written.n, 200_000.0);
    let [wrote] = &today.wrote[..] else {
        panic!("one model");
    };
    assert_eq!(
        (wrote.name.as_str(), wrote.tokens.n),
        ("Opus 5.6", 200_000.0)
    );
    assert_eq!(
        today.hover,
        "today: 500 lines landed and stayed · 200k tokens written\nOpus 5.6: 200k"
    );
    assert_eq!(day(1).hover, "25 Dec: nothing landed · 0 tokens written");
    assert_eq!(
        (day(1).lines, day(1).lines_said.as_str()),
        (None, "nothing landed")
    );
    assert_eq!(
        (day(2).when.as_str(), day(2).lines, day(2).is_cut),
        ("24 Dec", Some(100.0), false)
    );
    let out = day(5);
    assert_eq!((out.lines, out.is_out), (None, true));
    assert_eq!(out.lines_said, "40 more lines taken out than added");
}

#[test]
fn a_day_with_too_few_tokens_has_no_lines_for_a_million() {
    let mut made = landings();
    made.params.limits.value_tokens = 200_001;
    let value = page(&made).value;
    assert_eq!(
        (value.now.n, value.now.said.as_str()),
        (None, "too little to say")
    );
    assert_eq!(
        value.now.whole,
        "too little written to say, in the last 24 hours"
    );
    // Of the days before, the one of 400,000 tokens alone has a value.
    assert_eq!(value.usual.n, Some(250.0));
    made.params.limits.value_tokens = 400_001;
    assert_eq!(page(&made).value.usual.said, "too little to say");
}

#[test]
fn the_picture_of_the_operator_has_the_eight_measures_of_the_tiles() {
    let today = page(&landings());
    let spokes: Vec<&str> = today.you.spokes.iter().map(|s| s.name.as_str()).collect();
    let tiles: Vec<&str> = today
        .operator
        .tiles
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(spokes, tiles);
    assert_eq!(spokes.len(), 8);
    // 500 lines today against a usual landing day of 100: more than a spoke holds.
    let lines = &today.you.spokes[3];
    assert_eq!((lines.word.as_str(), lines.said.as_str()), ("500", "5.0×"));
    assert_eq!((lines.at, lines.is_over), (Some(1.0), true));
    assert_eq!(
        lines.hover,
        "Lines that landed and stayed: 500 in the last 24 hours, 100 on the usual day"
    );
    // No turn was written: a usual day of none has no share to take.
    let turns = &today.you.spokes[4];
    assert_eq!((turns.said.as_str(), turns.at), ("no usual day", None));
    assert_eq!(today.you.opens, Door::you());
}

/// Kite with a session that runs on Opus 5.6, string on Fable 5.2 an hour ago,
/// and two small products.
fn products() -> Made {
    let mut made = Made::new();
    made.products(&["kite", "string", "bow", "knot"]);
    let of = [
        ("kite", "claude-opus-5-6", 600_000, -5),
        ("string", "claude-fable-5-2", 400_000, -3_700),
        ("bow", "claude-fable-5-2", 5_000, -2 * DAY),
        ("knot", "claude-fable-5-2", 4_000, -2 * DAY),
    ];
    for (product, model, written, secs) in of {
        made.reply(product, (product, secs), |piece| {
            on(product, "main")(piece);
            piece.model = Some(model.into());
            piece.tokens.written = written;
            piece.tokens.thinking = Some(written / 4);
            piece.tokens.cached = 10 * written;
        });
    }
    made
}

#[test]
fn the_flow_has_a_side_for_what_was_written_and_one_for_what_was_read() {
    let flow = page(&products()).flow;
    let [written, read] = &flow.sides[..] else {
        panic!("two sides");
    };
    assert_eq!(
        (written.whole.short.as_str(), read.whole.short.as_str()),
        ("1.0M", "10.1M")
    );
    let names = |side: &flow::Side, column: usize| -> Vec<String> {
        let nodes = side.columns[column].iter();
        nodes
            .map(|node| format!("{} {} {}", node.name, node.tokens.short, node.said))
            .collect()
    };
    // The products under a hundredth of the sum stand together.
    let products = [
        "kite 600k 59%",
        "string 400k 40%",
        "bow and 1 more 9.0k 0.9%",
    ];
    assert_eq!(names(written, 0), products);
    assert_eq!(
        names(written, 1),
        ["Opus 5.6, high 600k 59%", "Fable 5.2, high 409k 41%"]
    );
    assert_eq!(
        names(written, 2),
        ["Writing text and code 757k 75%", "Thinking 252k 25%"]
    );
    assert_eq!(
        names(read, 2),
        ["Reading context 10.1M 100%", "Storing context 0 0%"]
    );
    let small = &written.columns[0][2];
    assert_eq!(
        small.hover,
        "bow: 5.0k tokens written, 50k read, 0 stored\nknot: 4.0k tokens written, 40k read, 0 stored"
    );
    let doors: Vec<_> = written.columns.iter().map(|c| c[0].opens.clone()).collect();
    let kite = Door::Find {
        find: "kite".into(),
    };
    assert_eq!(doors, [Some(kite), Some(Door::models()), None]);
    assert_eq!(small.opens, Some(Door::Find { find: "bow".into() }));
}

#[test]
fn light_runs_along_the_bands_that_a_running_session_feeds() {
    let flow = page(&products()).flow;
    for side in &flow.sides {
        let live = side.bands.iter().filter(|band| band.is_live);
        let live: Vec<(u8, u32, u32)> = live.map(|b| (b.column, b.from, b.to)).collect();
        // From kite to Opus 5.6, and from there to each kind it has tokens of.
        let kinds = side.bands.iter().filter(|b| b.column == 1 && b.from == 0);
        let mut expected = vec![(0, 0, 0)];
        expected.extend(kinds.map(|b| (1, 0, b.to)));
        assert_eq!(live, expected, "{}", side.name);
    }
    let band = &flow.sides[0].bands[0];
    assert_eq!(
        (band.tokens, band.hover.as_str()),
        (
            600_000.0,
            "kite, Opus 5.6, high: 600k tokens written, 6.0M read, 0 stored"
        )
    );
    let thinking = flow.sides[0]
        .bands
        .iter()
        .find(|b| b.column == 1 && b.to == 1);
    assert_eq!(
        thinking.map(|band| band.hover.as_str()),
        Some("Opus 5.6, high, thinking: 150k tokens")
    );
}

#[test]
fn each_light_and_each_tile_is_a_door() {
    let today = page(&products());
    let doors: Vec<&Door> = today.boxes.iter().map(|one| &one.opens).collect();
    let session = Door::Session {
        agent: "claude_code".into(),
        key: "kite".into(),
    };
    let expected = [
        Door::work(),
        Door::better(),
        Door::work(),
        session,
        Door::system(),
        Door::system(),
        Door::sessions(),
        Door::sessions(),
    ];
    assert_eq!(doors, expected.iter().collect::<Vec<_>>());
    let tile = &today.running.cards[0];
    let talk = Door::Talk {
        agent: "claude_code".into(),
        key: "kite".into(),
    };
    assert_eq!(
        (&tile.opens, tile.product.as_str(), &tile.key),
        (&talk, "kite", &None)
    );
    assert_eq!(tile.hover, "Writing\nNo task\nmain");
    assert_eq!(
        (tile.thinking.as_str(), tile.thinking_at),
        ("25% thinking", Some(0.25))
    );
    // Without a running session the light of the context opens the sessions.
    let mut made = Made::new();
    made.reply("one", ("r1", -DAY - 3_600), |_| {});
    let quiet = page(&made);
    assert_eq!(quiet.boxes[3].opens, Door::sessions());
    assert!(quiet.running.cards.is_empty());
    let none = "No session runs or is paused. The last one ended 11:00 yesterday.";
    assert_eq!(quiet.running.none.as_deref(), Some(none));
    let empty = page(&Made::new()).running.none;
    assert_eq!(empty.as_deref(), Some("No session runs or is paused."));
}

#[test]
fn a_tile_keeps_its_place_while_its_session_goes_on() {
    let mut made = Made::new();
    made.reply("early", ("e1", -600), |_| {});
    made.reply("early", ("e2", -20), |_| {});
    made.reply("late", ("l1", -300), |_| {});
    made.reply("late", ("l2", -10), |_| {});
    made.reply("paused", ("p1", -900), |piece| piece.ends_turn = true);
    let order = |made: &Made| -> Vec<String> {
        let cards = page(made).running.cards;
        cards.into_iter().map(|card| card.session).collect()
    };
    // Those that run before the one that is paused, though it began first;
    // of those that run, the one that began first, though the other's line
    // is the newest.
    let expected = [
        "claude_code/early",
        "claude_code/late",
        "claude_code/paused",
    ];
    assert_eq!(order(&made), expected);
    // The newest line is now of the other session, and no tile moves.
    made.reply("early", ("e3", -2), |_| {});
    assert_eq!(order(&made), expected);
}

/// The words that say money.
const MONEY: [&str; 9] = [
    "cost", "costs", "rate", "rates", "usd", "price", "prices", "currency", "dollar",
];

#[test]
fn no_answer_holds_a_cost_a_rate_or_a_currency() {
    // The types, as they are written for the page: every name in them.
    let written = [Today::inline(), crate::system::System::inline()].join(" ");
    let names = written.split(|c: char| !c.is_ascii_alphanumeric() && c != '_');
    for name in names.filter(|name| !name.is_empty()) {
        let name = name.to_lowercase();
        let money = name.split('_').find(|part| MONEY.contains(part));
        assert_eq!(money, None, "{name}");
    }
    // And every sentence of a page that has every section filled.
    let mut made = landings();
    for n in 0..20_i64 {
        made.reply(
            "o",
            (&format!("o{n}"), -900 + n),
            text_alone("claude-opus-5-6", 300, 100),
        );
    }
    let said = serde_json::to_string(&page(&made)).unwrap().to_lowercase();
    assert!(!said.contains('$'));
    for word in MONEY {
        let found = said
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(|w| w == word);
        assert!(!found, "{word}");
    }
}
