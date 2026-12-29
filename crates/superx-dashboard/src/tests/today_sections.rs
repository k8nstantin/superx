//! What each section says of a small made-up world, word for word; every number
//! is worked out by hand.

use super::*;
use crate::facts::{Act, Fact};
use crate::git::MainLine;
use crate::hub::{Became, Checks, Hub, Issue, Pull};
use crate::made::{asked, at, commit, done, on, zone, Made, DAY};
use crate::marks::Mark;
use crate::states::State;

fn page(made: &Made) -> Today {
    let going = Going::default();
    today(
        (at(0), zone()),
        (&made.facts, &going),
        &made.outside,
        &made.params,
    )
}

fn one_box(made: &Made, name: &str) -> (Tone, String, String) {
    let page = page(made);
    let found = page.boxes.into_iter().find(|one| one.name == name).unwrap();
    (found.tone, found.word, found.line)
}

fn is(tone: Tone, word: &str, line: &str) -> (Tone, String, String) {
    (tone, word.to_string(), line.to_string())
}

fn pull(number: u64, branch: &str, opened: i64) -> Pull {
    Pull {
        number,
        title: format!("pull {number}"),
        branch: branch.into(),
        opened: at(opened),
        is: Became::Open {
            is_draft: false,
            conflicts: false,
        },
        lines: (1_346, 1),
        checks: Checks {
            passed: 6,
            failed: 1,
            running: 0,
        },
    }
}

/// The task 7 of kite: 5,000 tokens, a landing of 30 lines, taken out by a
/// commit that has the tree before it.
fn taken_out() -> Made {
    let mut made = Made::new();
    made.products(&["kite"]);
    made.turn("one", -7_210, "make a tail");
    made.reply("one", ("r1", -7_200), |piece| {
        on("kite", "7-tail")(piece);
        piece.tokens.written = 5_000;
    });
    made.turn("one", -4_000, "no, the tail belongs in front");
    made.turn("one", -1_000, "again");
    let commits = vec![
        commit(("c3", "t1"), -3_600, "back", 0),
        commit(("c2", "t2"), -5_400, "a tail (#7)", 30),
        commit(("c1", "t1"), -9_000, "a kite", 10),
    ];
    made.main_line("kite", MainLine::made(commits));
    made
}

#[test]
fn work_that_was_taken_out_is_said_in_the_box_the_table_and_the_advice() {
    let made = taken_out();
    let name = "Tokens spent, nothing left";
    let gone = is(Tone::Look, "kite 7", "5.0k tokens, all lines taken out");
    assert_eq!(one_box(&made, name), gone);
    let page = page(&made);
    let advised = page
        .advice
        .iter()
        .find(|one| one.title == "Work that was taken out again");
    let advised = advised.unwrap();
    assert_eq!(advised.amount.counted, "5.0k tokens written, 0 read");
    assert_eq!(
        advised.text.counted,
        "kite 7 landed 30 lines at 10:30; all of it was taken out at 11:00."
    );
    let quote = "no, the tail belongs in front";
    assert_eq!(advised.quote.as_deref(), Some(quote));
    let row = &page.table.products[0].tasks[0];
    let said = [&row.stage, &row.since, &row.stayed, &row.lines].map(String::as_str);
    let expected = [
        "Taken out",
        "Landed 10:30, taken out 11:00",
        "0",
        "30 in, all out again",
    ];
    assert_eq!(said, expected);
}

#[test]
fn a_large_landing_without_a_test_run_needs_a_look() {
    let world = |lines, command: &str| {
        let mut made = Made::new();
        made.products(&["kite"]);
        made.reply("one", ("r1", -7_200), on("kite", "7-tail"));
        let mut ran = done(-7_100);
        ran.cargo = Some(crate::facts::Tests {
            passed: 3,
            failed: 0,
        });
        made.call("one", "c1", asked("r1", -7_150, command), Some(ran));
        let landed = commit(("c1", "t1"), -60, "a tail (#7)", lines);
        made.main_line("kite", MainLine::made(vec![landed]));
        one_box(&made, "Unchecked work")
    };
    let clear = is(
        Tone::Good,
        "None",
        "Every large landing of 24 hours has a check",
    );
    let line = "200 lines landed, no test run found";
    assert_eq!(world(200, "ls"), is(Tone::Look, "kite 7", line));
    assert_eq!(world(199, "ls"), clear);
    assert_eq!(world(200, "cargo test"), clear);
}

#[test]
fn what_waits_for_the_operator_is_pull_requests_then_sessions() {
    let name = "Waiting for you";
    let mut made = Made::new();
    made.products(&["kite"]);
    made.reply("one", ("r1", -7_200), on("kite", "main"));
    let nothing = is(
        Tone::Good,
        "Nothing",
        "No pull request and no session waits",
    );
    assert_eq!(one_box(&made, name), nothing);
    made.reply("two", ("r2", -60), |piece| {
        on("kite", "main")(piece);
        piece.ends_turn = true;
    });
    let session = is(
        Tone::Look,
        "1 session",
        "An agent asked, or its turn is over",
    );
    assert_eq!(one_box(&made, name), session);
    let hub = Hub {
        pulls: vec![pull(8, "8-bow", -DAY), pull(9, "9-knot", -2 * DAY)],
        ..Hub::default()
    };
    made.hub("kite", hub);
    let line = "kite, open since 24 December; 1 session too";
    let both = is(Tone::Look, "2 pull requests", line);
    assert_eq!(one_box(&made, name), both);
}

#[test]
fn a_full_context_and_a_shared_branch_need_a_look() {
    let world = |cached, branch| {
        let mut made = Made::new();
        made.products(&["kite"]);
        made.reply("one", ("r1", -20), |piece| {
            on("kite", "7-tail")(piece);
            piece.tokens.cached = cached;
        });
        made.reply("two", ("r2", -10), on("kite", branch));
        let names = ["Context", "Agents on the same branch"];
        names.map(|name| one_box(&made, name))
    };
    let shared = is(Tone::Look, "1 branch", "kite 7-tail: 2 sessions");
    let full = is(Tone::Look, "Filling up", "Fullest session 70%");
    assert_eq!(world(700_000, "7-tail"), [full, shared]);
    let clear = is(Tone::Good, "Clear", "Fullest session 69%");
    let alone = is(Tone::Good, "None", "One agent to a branch");
    assert_eq!(world(690_000, "8-bow"), [clear, alone]);
}

#[test]
fn a_card_says_what_its_session_does_now() {
    let card = |ends_turn, calls: &[(Act, &str, Option<&str>)], secs: i64| {
        let mut made = Made::new();
        made.reply("one", ("r1", secs), |piece| piece.ends_turn = ends_turn);
        for (n, (act, tool, about)) in calls.iter().enumerate() {
            let mut call = asked("r1", secs, "x");
            (call.act, call.tool) = (*act, (*tool).into());
            match act {
                Act::Run => call.said = about.map(Into::into),
                Act::Edit | Act::Read | Act::Other => call.file = about.map(Into::into),
            }
            made.call("one", &format!("c{n}"), call, None);
        }
        let running = page(&made).running;
        let card = running.cards.into_iter().next().unwrap();
        assert_eq!((running.none, &card.key), (None, &None));
        (card.state, card.hover)
    };
    let runs = |doing: &str| (State::Running, format!("{doing}\nNo task"));
    let paused = |doing: &str| (State::Paused, format!("{doing}\nNo task"));
    assert_eq!(card(false, &[], -5), runs("Writing"));
    let command = [(Act::Run, "Bash", Some("Count the tails"))];
    let said = "Running a command: Count the tails";
    assert_eq!(card(false, &command, -900), runs(said));
    let two = [
        (Act::Read, "Read", Some("/w/a.rs")),
        (Act::Read, "Read", Some("/w/b.rs")),
    ];
    assert_eq!(card(false, &two, -5), runs("Reading a.rs, b.rs"));
    let fetch = [(Act::Other, "WebFetch", None)];
    assert_eq!(card(false, &fetch, -5), runs("Using WebFetch"));
    let edit = [(Act::Edit, "MultiEdit", Some("/w/a.rs"))];
    assert_eq!(card(false, &edit, -5), runs("Editing a.rs"));
    assert_eq!(card(true, &[], -5), paused("Waiting for you"));
    assert_eq!(card(false, &[], -900), paused("Quiet"));
}

#[test]
fn a_session_that_ended_is_listed_from_five_replies_on() {
    let world = |replies: i64| {
        let mut made = Made::new();
        made.products(&["kite"]);
        for n in 0..replies {
            let place = on("kite", "7-tail");
            made.reply("one", (&format!("r{n}"), -7_200 + n), place);
        }
        page(&made).running.ended
    };
    assert!(world(4).is_empty());
    let ended = &world(5)[0];
    assert_eq!(
        (ended.product.as_str(), ended.line.as_str()),
        ("kite", "7-tail, last reply 10:00")
    );
}

/// The word, the line and the last bar of one of the operator's measures.
fn tile(made: &Made, name: &str) -> (String, String, String) {
    let tiles = page(made).operator.tiles;
    let tile = tiles.into_iter().find(|tile| tile.name == name).unwrap();
    let bar = tile.bars.last().unwrap();
    (tile.word, tile.line, format!("{}: {}", bar.when, bar.said))
}

fn tiled(word: &str, line: &str, bar: &str) -> (String, String, String) {
    (word.to_string(), line.to_string(), bar.to_string())
}

#[test]
fn the_usual_day_is_the_middle_one_of_29_the_empty_ones_among_them() {
    let world = |days: i64| {
        let mut made = Made::new();
        made.turn("one", -7_200, "a");
        made.turn("one", -5_400, "b");
        // An hour from the first to the last, and five minutes more.
        for day in 2..2 + days {
            for part in 0..3 {
                made.turn("one", -day * DAY + part * 1_800, "c");
            }
        }
        made
    };
    let made = world(15);
    let line = "Usual day 1.1 h · longest sitting 0.6 h";
    assert_eq!(
        tile(&made, "Your time"),
        tiled("0.6 h", line, "26 Dec: 0.6 h")
    );
    let turns = tiled("2", "Usual day 3", "26 Dec: 2");
    assert_eq!(tile(&made, "Your turns"), turns);
    let made = world(14);
    let (_, line, _) = tile(&made, "Your time");
    assert_eq!(line, "Usual day 0.0 h · longest sitting 0.6 h");
    let (_, line, _) = tile(&made, "Times you stopped an agent");
    assert_eq!(line, "Too few turns to compare · no usual day yet");
}

#[test]
fn bars_of_lines_stop_at_four_usual_days_and_other_landings_are_said() {
    let mut made = Made::new();
    made.products(&["kite"]);
    made.reply("one", ("r1", -60), on("kite", "main"));
    let mut other = commit(("c0", "t0"), -4 * DAY, "x", 7);
    other.author = "Bo".into();
    let commits = vec![
        commit(("c4", "t4"), -100, "x", 500),
        commit(("c3", "t3"), -2 * DAY, "x", 10),
        commit(("c2", "t2"), -3 * DAY, "x", 20),
        commit(("c1", "t1"), -4 * DAY, "x", 30),
        other,
    ];
    made.main_line("kite", MainLine::made(commits));
    let line = "Usual landing day 20 · bars stop at 80";
    let name = "Lines that landed and stayed";
    assert_eq!(tile(&made, name), tiled("500", line, "26 Dec: 500"));
    assert_eq!(tile(&made, "Landings").1, "Usual day 0");
    let operator = page(&made).operator;
    let lines = operator.tiles.iter().find(|tile| tile.name == name);
    assert_eq!(lines.unwrap().bars.last().unwrap().n, Some(80.0));
    assert_eq!(operator.notes, ["1 landing by another is not counted."]);
}

#[test]
fn a_model_is_judged_by_the_turns_it_answered() {
    let world = |turns: i64| {
        let mut made = Made::new();
        for n in 0..turns {
            made.turn("one", -5_000 + n * 60, &format!("turn {n}"));
            made.reply("one", (&format!("r{n}"), -4_994 + n * 60), |piece| {
                piece.tokens.written = 100;
            });
        }
        for secs in [-4_993, -4_933, -4_873] {
            made.say("one", secs, vec![Fact::Stopped(at(secs))]);
        }
        page(&made).quality.rows.remove(0)
    };
    assert!(world(29).is_too_few);
    let judged = world(30);
    assert_eq!(
        (
            judged.name.as_str(),
            judged.turns.as_str(),
            judged.is_too_few
        ),
        ("Opus 5.6, high", "30", false)
    );
    // Six seconds of work a turn; three stops in thirty turns are ten in 100.
    let said: Vec<&str> = judged.cells.iter().map(|cell| cell.said.as_str()).collect();
    let expected = ["no command", "10", "0.1", "6 s", "not captured", "100"];
    assert_eq!(said, expected);
    assert!(judged.cells.iter().all(|cell| cell.one.is_none()));
}

#[test]
fn the_four_sessions_that_stored_the_most_are_drawn() {
    let mut made = Made::new();
    made.products(&["kite"]);
    for n in 1..=5_u64 {
        let name = format!("s{n}");
        for reply in 0..2 {
            let id = format!("r{n}{reply}");
            made.reply(&name, (&id, -600 + reply), |piece| {
                on("kite", &format!("{n}-tail"))(piece);
                piece.tokens.stored_hour = n * 100_000;
            });
        }
    }
    made.say("s5", -599, vec![Fact::Mark(at(-599), Mark::Emptied(None))]);
    let contexts = page(&made).contexts;
    let names: Vec<&str> = contexts.sessions.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "kite 5, tail",
            "kite 4, tail",
            "kite 3, tail",
            "kite 2, tail"
        ]
    );
    let first = &contexts.sessions[0];
    let said = (first.emptied.as_str(), first.stored.counted.as_str());
    let expected = ("Emptied 1 time in 2 replies", "1.0M tokens stored");
    assert_eq!(said, expected);
    assert_eq!(first.replies[0].n, 500_000.0);
    assert_eq!(
        first.replies[0].hover,
        "11:50, Opus 5.6, high: 500k tokens read"
    );
    assert_eq!(contexts.legend[0].name, "Opus 5.6");
}

/// Eleven tasks of kite, the last of which runs, one that waits for the
/// operator, and work on its main line.
fn eleven_tasks() -> Made {
    let mut made = Made::new();
    made.products(&["kite"]);
    for n in 1..=11_i64 {
        let branch = format!("{n}-tail");
        made.reply(&format!("s{n}"), (&format!("r{n}"), -7_200 - n), |piece| {
            on("kite", &branch)(piece);
            piece.tokens.written = 1_000;
        });
    }
    made.reply("runs", ("run", -5), |piece| {
        on("kite", "11-tail")(piece);
        piece.tokens.written = 500;
    });
    made.reply("loose", ("loose", -9_000), |piece| {
        on("kite", "main")(piece);
        piece.tokens.written = 2_000;
    });
    let hub = Hub {
        pulls: vec![pull(20, "10-tail", -2 * DAY)],
        issues: vec![Issue {
            number: 11,
            title: "The longest tail".into(),
        }],
        is_part: false,
    };
    made.hub("kite", hub);
    made
}

#[test]
fn ten_tasks_are_shown_those_that_run_first_then_those_that_wait() {
    let made = eleven_tasks();
    let table = page(&made).table;
    assert_eq!(table.more.as_deref(), Some("Show 1 more task"));
    let kite = &table.products[0];
    assert_eq!(
        kite.line.counted,
        "14k tokens in 24 hours, of which 2.0k with no task, 1 agent running"
    );
    let keys: Vec<&str> = kite.tasks.iter().map(|row| row.key.as_str()).collect();
    let expected = ["11", "10", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    assert_eq!(keys, expected);
    assert!(kite.tasks[9].is_first && !kite.tasks[10].is_first);
    let (runs, waits) = (&kite.tasks[0], &kite.tasks[1]);
    assert_eq!(
        (
            runs.title.as_deref(),
            runs.written.short.as_str(),
            runs.branches.len()
        ),
        (Some("The longest tail"), "1.5k", 1)
    );
    assert_eq!(runs.branches[0].sessions.len(), 2);
    let said = [
        &waits.stage,
        &waits.since,
        &waits.checked_said,
        &waits.lines,
    ];
    let expected = [
        "Waiting for you",
        "Open since 24 December",
        "1 of 7 checks failed",
        "1,346 lines not landed",
    ];
    assert_eq!(said.map(String::as_str), expected);
    assert_eq!(waits.checked, Tone::Bad);
}

#[test]
fn what_was_used_is_told_by_its_time_and_tokens() {
    let mut made = Made::new();
    made.products(&["kite"]);
    made.turn("one", -7_260, "go");
    made.reply("one", ("r1", -7_200), |piece| {
        on("kite", "7-tail")(piece);
        piece.tokens.written = 30_000;
        piece.tokens.thinking = Some(12_000);
        piece.tokens.cached = 1_000_000;
        piece.tokens.stored_hour = 200_000;
    });
    made.call("one", "c", asked("r1", -7_200, "x"), Some(done(-7_080)));
    let consumption = page(&made).consumption;
    let day = &consumption.spans[0];
    let whole = "3 min of work, 30k tokens written, 1.2M read, 200k stored";
    assert_eq!(day.whole.counted, whole);
    let [row] = &day.tables[0][..] else {
        panic!("one model");
    };
    let said = [
        &row.time_said,
        &row.written_said,
        &row.read_said.counted,
        &row.stored_said,
    ];
    // 200,000 of the 1,200,000 read were put into the store.
    let expected = [
        "1 min model, 2 min commands",
        "40% thinking",
        "1.2M for each reply",
        "17% of what was read",
    ];
    assert_eq!(said.map(String::as_str), expected);
    assert_eq!(row.stored.short, "200k");
    assert_eq!(row.rows[0].name, "kite 7");
    assert_eq!(day.tables[4][0].name, "10:00");
    assert_eq!(row.written_parts[1].hover, "Thinking: 12k");
    assert_eq!(row.stored_parts[0].hover, "Stored: 200k");
}

#[test]
fn what_is_of_thirty_days_leaves_out_what_is_older() {
    let world = |with_old: bool| {
        let mut made = Made::new();
        made.params.days = 3_650;
        made.products(&["kite"]);
        made.reply("one", ("r1", -60), on("kite", "7-tail"));
        let mut commits = vec![commit(("c2", "t2"), -100, "x", 500)];
        if with_old {
            made.reply("one", ("r0", -90 * DAY), |piece| {
                on("kite", "7-tail")(piece);
                piece.model = Some("claude-opus-5".into());
                piece.tokens.written = 5_000;
            });
            let mut other = commit(("c1", "t1"), -90 * DAY, "x", 7);
            other.author = "Bo".into();
            commits.push(other);
        }
        made.main_line("kite", MainLine::made(commits));
        let page = page(&made);
        let legend = serde_json::to_value(&page.table.legend).unwrap();
        (page.operator.notes, legend)
    };
    assert_eq!(world(true), world(false));
}
