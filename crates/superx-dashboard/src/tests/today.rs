use super::*;
use crate::adapters::Stands;
use crate::facts::{Fact, Tokens};
use crate::made::{asked, at, done, on, zone, Made, DAY};

fn page(made: &Made, going: &Going) -> Today {
    today(
        (at(0), zone()),
        (&made.facts, going),
        &made.outside,
        &made.params,
    )
}

/// Three products, four models, a week of replies and one adapter that is up.
fn week() -> Made {
    let mut made = Made::new();
    made.products(&["kite", "string", "tail"]);
    let models = [
        "claude-opus-5-6",
        "claude-fable-5-2",
        "unheard-of",
        "gemini-4-argon",
    ];
    let places = [
        ("kite", "7-a"),
        ("string", "main"),
        ("kite", "8-b"),
        ("tail", "9"),
    ];
    for n in 0..40_i64 {
        let of = |all: &[&'static str]| all[usize::try_from(n).unwrap() % all.len()];
        let (product, branch) = places[usize::try_from(n / 3).unwrap() % 4];
        let model = of(&models);
        made.reply("one", (&format!("r{n}"), -n * 3_600 * 4), |piece| {
            on(product, branch)(piece);
            piece.model = Some(model.into());
            piece.tokens = Tokens {
                new: 1_000 + u64::try_from(n).unwrap(),
                cached: 200_000,
                stored_hour: 30_000,
                stored_five: 7,
                written: 5_000,
                thinking: (n % 2 == 0).then_some(900),
            };
        });
    }
    for adapter in made.params.adapters.clone() {
        let known = made.outside.adapters.entry(adapter.agent).or_default();
        known.take(Ok(Stands::UpToDate), at(-5), made.params.paces.adapters);
    }
    made
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9 * a.abs().max(1.0), "{a} is not {b}");
}

/// The cost of a row, whose parts and second level are each the whole of it.
fn adds_up(row: &consumption::Used) -> f64 {
    let cost = |row: &consumption::Used| row.cost.as_ref().map_or(0.0, |cost| cost.n);
    let inner = |n: fn(&consumption::Used) -> f64| row.rows.iter().map(n).sum::<f64>();
    let parts = |parts: &[Part]| parts.iter().map(|part| part.n).sum::<f64>();
    near(inner(|inner| inner.written.n), row.written.n);
    near(inner(|inner| inner.read.n), row.read.n);
    near(row.rows.iter().map(cost).sum(), cost(row));
    near(parts(&row.cost_parts), cost(row));
    near(parts(&row.written_parts), row.written.n);
    near(parts(&row.read_parts), row.read.n);
    near(parts(&row.time_parts), row.time.n);
    cost(row)
}

#[test]
fn the_parts_of_every_table_add_up_to_the_same_whole() {
    let made = week();
    let page = page(&made, &Going::default());
    for span in &page.consumption.spans {
        let sums = span.tables.iter().map(|rows| {
            let of = |n: fn(&consumption::Used) -> f64| rows.iter().map(n).sum::<f64>();
            let cost = rows.iter().map(adds_up).sum::<f64>();
            [of(|row| row.written.n), of(|row| row.read.n), cost]
        });
        let sums: Vec<_> = sums.collect();
        for (sum, first) in sums.iter().flat_map(|sum| sum.iter().zip(&sums[0])) {
            near(*sum, *first);
        }
    }
    let flow = &page.flow;
    let whole: Vec<f64> = flow
        .columns
        .iter()
        .map(|c| c.iter().map(|node| node.cost.n).sum())
        .collect();
    near(whole[0], whole[1]);
    near(whole[1], whole[2]);
    let bands = |column| {
        flow.bands
            .iter()
            .filter(|b| b.column == column)
            .map(|b| b.cost)
            .sum::<f64>()
    };
    near(bands(0), whole[0]);
    near(bands(1), whole[0]);
    let week = &page.consumption.spans[1].tables[1];
    near(
        week.iter()
            .filter_map(|row| row.cost.as_ref())
            .map(|cost| cost.n)
            .sum(),
        whole[0],
    );
    assert_eq!(
        flow.left_out.as_deref(),
        Some("Without 2.4M tokens of unheard-of, whose rates are not known.")
    );
}

fn one_box(page: &Today, name: &str) -> (Tone, String, String) {
    let found = page.boxes.iter().find(|one| one.name == name).unwrap();
    (found.tone, found.word.clone(), found.line.clone())
}

#[test]
fn a_quiet_world_is_not_broken_and_needs_no_look() {
    let made = week();
    let page = page(&made, &Going::default());
    assert_eq!(
        (page.headline.as_str(), page.tone),
        ("Nothing is broken. Nothing needs a look.", Tone::Good)
    );
    assert_eq!(page.running.title, "Running now: 1 session");
    assert_eq!(page.running.cards[0].bars.len(), 24);
    assert_eq!(page.running.cards[0].context_said, "23%");
    assert_eq!((page.boxes.len(), page.operator.tiles.len()), (8, 8));
    assert!(page.operator.tiles.iter().all(|tile| tile.bars.len() == 30));
}

#[test]
fn what_does_not_answer_is_said_and_never_up_to_date() {
    let mut made = week();
    let agent = made.params.adapters[0].agent.clone();
    let pace = made.params.paces.adapters;
    let known = made.outside.adapters.get_mut(&agent).unwrap();
    known.take(Err("no answer in 30 s".into()), at(-1), pace);
    let silent = page(&made, &Going::default());
    assert_eq!(one_box(&silent, "Capture").0, Tone::NotKnown);
    let adapters = (
        Tone::NotKnown,
        "1 of 2 running".into(),
        "Claude Code gives no answer".into(),
    );
    assert_eq!(one_box(&silent, "Adapters"), adapters);
    assert_eq!(
        silent.headline,
        "Nothing is broken. Nothing needs a look. Not known: Capture, Adapters."
    );
    let known = made.outside.adapters.get_mut(&agent).unwrap();
    known.take(Ok(Stands::Stopped), at(0), pace);
    let stopped = page(&made, &Going::default());
    assert_eq!(one_box(&stopped, "Adapters").2, "Claude Code does not run");
    assert_eq!(
        stopped.headline,
        "2 things are broken: Capture, Adapters. Nothing needs a look."
    );
    let behind = Stands::Behind {
        bytes: 1_234,
        since: at(-600),
        why: None,
    };
    made.outside
        .adapters
        .get_mut(&agent)
        .unwrap()
        .take(Ok(behind), at(0), pace);
    let late = page(&made, &Going::default());
    let expected = (
        Tone::Bad,
        "Behind".into(),
        "Claude Code: 1,234 bytes wait, since 11:50 today".into(),
    );
    assert_eq!(one_box(&late, "Capture"), expected);
    let going = Going {
        failing: Some((at(-60), "database".into())),
        ..Going::default()
    };
    let line = "The database gives no answer since 11:59 today: these numbers are old";
    assert_eq!(one_box(&page(&made, &going), "Capture").2, line);
}

#[test]
fn a_command_that_failed_is_not_one_that_was_refused() {
    let mut made = week();
    for (n, error) in [
        "exit 1",
        "Permission for this action was denied by x",
        "PreToolUse:Bash hook error: no",
        "PreToolUse:Bash x",
    ]
    .iter()
    .enumerate()
    {
        let mut done = done(-60);
        done.error = Some((*error).into());
        made.call("one", &format!("c{n}"), asked("r1", -70, "x"), Some(done));
    }
    made.call("one", "good", asked("r1", -70, "x"), Some(done(-60)));
    let page = page(&made, &Going::default());
    let expected = (
        Tone::Look,
        "67%".into(),
        "2 of 3; 2 more were refused".into(),
    );
    assert_eq!(one_box(&page, "Commands that failed"), expected);
}

fn titles(page: &Today) -> Vec<&str> {
    page.advice.iter().map(|one| one.title.as_str()).collect()
}

fn said(page: &Today, title: &str) -> (String, String, String) {
    let one = page.advice.iter().find(|one| one.title == title);
    let one = one.unwrap_or_else(|| panic!("{title} is not among {:?}", titles(page)));
    (one.amount.clone(), one.cost_said.clone(), one.text.clone())
}

#[test]
fn the_same_tokens_on_the_other_model_are_named_from_a_dollar_on() {
    let world = |written| {
        let mut made = Made::new();
        made.products(&["kite"]);
        made.reply("one", ("r1", -60), |piece| {
            on("kite", "7-a")(piece);
            piece.model = Some("claude-fable-5-2".into());
            piece.tokens.written = written;
        });
        page(&made, &Going::default())
    };
    // 40 dollars a million against 20: a dollar is saved from 50,000 on.
    assert!(titles(&world(49_999)).is_empty());
    let expected = (
        "50k tokens in 24 hours",
        "Estimated cost $2.0; the same tokens on Opus 5.6, $1.0",
        "It may need more or fewer tokens for this work, so try it on one part first.",
    );
    let said = said(&world(50_000), "Fable 5.2 on kite 7");
    assert_eq!(
        (said.0.as_str(), said.1.as_str(), said.2.as_str()),
        expected
    );
}

#[test]
fn a_context_filled_often_says_which_file_filled_it() {
    let world = |times: i64, chars: u64| {
        let mut made = Made::new();
        made.reply("one", ("r1", -500), |piece| {
            piece.tokens.stored_hour = 1_000_000
        });
        for n in 0..times {
            made.say("one", -400 + n, vec![Fact::Emptied(at(-400 + n))]);
        }
        for (id, file, chars) in [
            ("a", "/w/long.txt", chars),
            ("b", "/w/x.txt", 60),
            ("c", "/w/y.txt", 40),
        ] {
            let mut read = asked("r1", -500, "");
            (read.act, read.file) = (crate::facts::Act::Read, Some(file.into()));
            let mut done = done(-450);
            done.chars = chars;
            made.call("one", id, read, Some(done));
        }
        page(&made, &Going::default())
    };
    let title = "Filling a context again and again";
    assert!(!titles(&world(4, 100)).contains(&title));
    let (amount, cost, text) = said(&world(5, 100), title);
    assert_eq!(
        (amount.as_str(), cost.as_str()),
        ("1.0M tokens stored", "Estimated cost $8.0")
    );
    assert_eq!(text, "No product filled its context 5 times in 1 reply and stored 1.0M tokens. Most of what it read is long.txt, in 1 read. A session that needs one part should load one part.");
    let (_, _, text) = said(&world(5, 99), title);
    assert!(!text.contains("Most of what it read"), "{text}");
}

#[test]
fn coming_back_after_a_pause_and_long_contexts_are_said_with_their_cost() {
    let world = |pause: i64, stored: u64| {
        let mut made = Made::new();
        made.reply("one", ("r0", -3 * DAY), |_| {});
        made.reply("one", ("r1", -3 * DAY + 3_601), |piece| {
            piece.tokens.stored_hour = 50_001
        });
        made.reply("one", ("r2", -10_000), |_| {});
        made.reply("one", ("r3", -10_000 + pause), |piece| {
            piece.tokens.stored_hour = stored
        });
        page(&made, &Going::default())
    };
    let title = "Coming back after more than an hour";
    for (pause, stored) in [(3_600, 60_000), (3_601, 50_000)] {
        assert!(!titles(&world(pause, stored)).contains(&title));
    }
    let (amount, cost, text) = said(&world(3_601, 100_000), title);
    assert_eq!(
        (amount.as_str(), cost.as_str()),
        (
            "100k tokens stored again in 24 hours",
            "Estimated cost $0.8"
        )
    );
    assert_eq!(
        text,
        "2 times in 30 days. Empty the context before a long break."
    );
    assert!(!titles(&world(0, 150_000)).contains(&"Long contexts"));
    let mut made = Made::new();
    made.reply("one", ("r1", -60), |piece| piece.tokens.cached = 1_150_000);
    let (amount, cost, text) = said(&page(&made, &Going::default()), "Long contexts");
    assert_eq!(
        (amount.as_str(), cost.as_str()),
        (
            "1.0M tokens read above 150k in 24 hours",
            "Estimated cost $0.2"
        )
    );
    assert_eq!(text, "No context was emptied in that time.");
}

#[test]
fn a_product_waits_on_its_commands_from_two_hours_on_and_stands_last() {
    let world = |secs: i64| {
        let mut made = Made::new();
        made.products(&["kite"]);
        made.reply("one", ("r1", -20_000), on("kite", "main"));
        made.call(
            "one",
            "c1",
            asked("r1", -20_000, "make"),
            Some(done(-20_000 + secs)),
        );
        made.reply("one", ("r2", -50), |piece| piece.tokens.cached = 400_000);
        page(&made, &Going::default())
    };
    assert_eq!(titles(&world(7_199)), ["Long contexts"]);
    let page = world(7_200);
    assert_eq!(
        titles(&page),
        ["Long contexts", "kite waits on its commands"]
    );
    let expected = (
        "2 h in 7 days".into(),
        "Time, not tokens".into(),
        "They ran 2.0 hours, the models worked 0.0.".into(),
    );
    assert_eq!(said(&page, "kite waits on its commands"), expected);
}

#[test]
fn what_is_not_known_of_several_products_is_said_once() {
    let mut made = Made::new();
    made.products(&["kite", "string"]);
    made.reply("one", ("r1", -60), on("kite", "7-a"));
    made.reply("two", ("r2", -50), on("string", "8-b"));
    made.reply("two", ("r3", -40), on("lost", "8-b"));
    let page = page(&made, &Going::default());
    let expected = [
        "The product of 1 folder is not known yet: the work there stands under “No product”.",
        "kite, string: Its main line is not read yet.",
        "kite, string: Its pull requests are not read yet.",
    ];
    assert_eq!(page.not_known, expected);
}
