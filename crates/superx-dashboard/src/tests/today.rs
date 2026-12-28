use super::*;
use crate::adapters::Stands;
use crate::facts::{Fact, Tokens};
use crate::made::{asked, at, done, on, text_alone, zone, Made, DAY};
use crate::marks::Mark;

/// The page of a world whose reading goes well.
pub(super) fn page_of(made: &Made) -> Today {
    page(made, &Going::default())
}

fn page(made: &Made, going: &Going) -> Today {
    today(
        (at(0), zone()),
        (&made.facts, going),
        &made.outside,
        &made.params,
    )
}

/// Three products, four models, a week of replies and one adapter that is up.
pub(super) fn week() -> Made {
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

/// Twenty replies of text alone for two of the models, two days ago: Opus 5.6
/// writes 3 characters a token in 100 tokens, Fable 5.2 writes 2.5 in 80.
pub(super) fn sized(made: &mut Made) {
    for n in 0..20_i64 {
        let at = -2 * DAY + n;
        made.reply(
            "o",
            (&format!("o{n}"), at),
            text_alone("claude-opus-5-6", 300, 100),
        );
        made.reply(
            "f",
            (&format!("f{n}"), at),
            text_alone("claude-fable-5-2", 200, 80),
        );
    }
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9 * a.abs().max(1.0), "{a} is not {b}");
}

/// A number of tokens, as counted and in one size.
fn both(amount: &crate::say::Amount) -> [f64; 2] {
    [amount.n, amount.one.as_ref().map_or(0.0, |one| one.n)]
}

/// Six numbers of each row, added up.
fn added(rows: impl Iterator<Item = [f64; 6]>) -> [f64; 6] {
    rows.fold([0.0; 6], |sum, row| {
        std::array::from_fn(|n| sum[n] + row[n])
    })
}

/// What a row used, whose parts and second level are each the whole of it:
/// written, read and stored, each as counted and in one size.
fn adds_up(row: &consumption::Used) -> [f64; 6] {
    let used = |row: &consumption::Used| {
        let (written, read, stored) = (both(&row.written), both(&row.read), both(&row.stored));
        [
            written[0], written[1], read[0], read[1], stored[0], stored[1],
        ]
    };
    let parts = |parts: &[Part]| parts.iter().map(|part| part.n).sum::<f64>();
    let inner = added(row.rows.iter().map(used));
    for (inner, whole) in inner.iter().zip(used(row)) {
        // What is in one size is rounded to a whole token in each row.
        assert!(
            (inner - whole).abs() <= row.rows.len() as f64,
            "{inner} is not {whole}"
        );
    }
    near(parts(&row.written_parts), row.written.n);
    near(parts(&row.read_parts), row.read.n);
    near(parts(&row.stored_parts), row.stored.n);
    near(parts(&row.time_parts), row.time.n);
    used(row)
}

#[test]
fn the_parts_of_every_table_add_up_to_the_same_whole() {
    let mut made = week();
    sized(&mut made);
    let page = page(&made, &Going::default());
    for span in &page.consumption.spans {
        let sums = span
            .tables
            .iter()
            .map(|rows| (added(rows.iter().map(adds_up)), rows.len() as f64));
        let sums: Vec<_> = sums.collect();
        for (sum, rows) in &sums {
            for (sum, first) in sum.iter().zip(sums[0].0) {
                assert!(
                    (sum - first).abs() <= rows + sums[0].1,
                    "{sum} is not {first}"
                );
            }
        }
    }
    let week = &page.consumption.spans[1].tables[1];
    let used = |of: fn(&consumption::Used) -> f64| week.iter().map(of).sum::<f64>();
    let wholes = [used(|row| row.written.n), used(|row| row.read.n)];
    for (side, whole) in page.flow.sides.iter().zip(wholes) {
        near(side.whole.n, whole);
        for column in &side.columns {
            near(column.iter().map(|node| node.tokens.n).sum(), whole);
        }
        for column in [0, 1] {
            let bands = side.bands.iter().filter(|band| band.column == column);
            near(bands.map(|band| band.tokens).sum(), whole);
        }
    }
    let names: Vec<&str> = page.flow.sides.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Written", "Read"]);
    // Thirty days of the chart of the days are the thirty days of the tables.
    let month = &page.consumption.spans[2].tables[1];
    let days = &page.value.days;
    near(
        days.iter().map(|day| day.written.n).sum(),
        month.iter().map(|row| row.written.n).sum(),
    );
    for day in days {
        near(
            day.wrote.iter().map(|part| part.tokens.n).sum(),
            day.written.n,
        );
    }
    let left_out = "In one size without Gemini 4 Argon, unheard-of: too few replies to size.";
    assert_eq!(page.flow.left_out.as_deref(), Some(left_out));
}

#[test]
fn a_sum_in_one_size_holds_the_models_with_a_size_and_names_the_others() {
    let mut made = week();
    sized(&mut made);
    let page = page(&made, &Going::default());
    // Opus 5.6 wrote the most, so its token is the one size.
    let said = "In one size: every token as a token of Opus 5.6, which holds 3.0 characters";
    assert_eq!(
        (page.one_size.is_known, page.one_size.said.as_str()),
        (true, said)
    );
    let written = &page.flow.sides[0];
    let model = |name: &str| {
        let found = written.columns[1].iter().find(|node| node.name == name);
        found
            .unwrap_or_else(|| panic!("{name} is no model of the flow"))
            .tokens
            .clone()
    };
    // In seven days each model has 10 replies of 5,000 tokens, Opus 5.6 20
    // more of 100 and Fable 5.2 20 more of 80.
    let opus = model("Opus 5.6, high");
    assert_eq!(
        (opus.n, opus.one.as_ref().map(|one| one.n)),
        (52_000.0, Some(52_000.0))
    );
    // A token of Fable 5.2 holds 2.5 characters: five sixths of one of 3.
    let fable = model("Fable 5.2, high");
    assert_eq!(
        (fable.n, fable.one.as_ref().map(|one| one.n)),
        (51_600.0, Some(43_000.0))
    );
    let argon = model("Gemini 4 Argon, high")
        .one
        .expect("what is said in its place");
    assert_eq!(
        (argon.short.as_str(), argon.whole.as_str()),
        ("—", "not in one size: too few replies of Gemini 4 Argon")
    );
    let all = written.whole.one.as_ref().expect("the sum in one size");
    assert_eq!(
        all.whole,
        "95,000 tokens in one size, without Gemini 4 Argon, unheard-of: too few replies"
    );
    // While no model has a size, nothing is in one size and the page says so.
    let none = page_of(&week());
    assert!(!none.one_size.is_known);
    assert_eq!(
        none.one_size.said,
        "Nothing is in one size: no model has a size, too few replies"
    );
    assert_eq!(
        (none.flow.sides[0].whole.one.clone(), &none.flow.left_out),
        (None, &None)
    );
}

/// How many boxes have each tone, the worst first.
fn counted(page: &Today) -> Vec<(Tone, u32)> {
    page.counts
        .iter()
        .map(|count| (count.tone, count.n))
        .collect()
}

fn one_box(page: &Today, name: &str) -> (Tone, String, String) {
    let found = page.boxes.iter().find(|one| one.name == name).unwrap();
    (found.tone, found.word.clone(), found.line.clone())
}

#[test]
fn a_quiet_world_is_not_broken_and_needs_no_look() {
    let made = week();
    let page = page(&made, &Going::default());
    assert_eq!(counted(&page), [(Tone::Good, 8)]);
    assert_eq!((page.running.cards.len(), &page.running.none), (1, &None));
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
    assert_eq!(counted(&silent), [(Tone::NotKnown, 2), (Tone::Good, 6)]);
    let known = made.outside.adapters.get_mut(&agent).unwrap();
    known.take(Ok(Stands::Stopped), at(0), pace);
    let stopped = page(&made, &Going::default());
    assert_eq!(one_box(&stopped, "Adapters").2, "Claude Code does not run");
    assert_eq!(counted(&stopped), [(Tone::Bad, 2), (Tone::Good, 6)]);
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

/// The amount and the sentence of one row, with the tokens as counted.
fn said(page: &Today, title: &str) -> (String, String) {
    let one = page.advice.iter().find(|one| one.title == title);
    let one = one.unwrap_or_else(|| panic!("{title} is not among {:?}", titles(page)));
    (one.amount.counted.clone(), one.text.counted.clone())
}

#[test]
fn a_context_filled_often_says_which_file_filled_it() {
    let world = |times: i64, chars: u64| {
        let mut made = Made::new();
        made.reply("one", ("r1", -500), |piece| {
            piece.tokens.stored_hour = 1_000_000
        });
        for n in 0..times {
            made.say(
                "one",
                -400 + n,
                vec![Fact::Mark(at(-400 + n), Mark::Emptied(None))],
            );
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
    let (amount, text) = said(&world(5, 100), title);
    assert_eq!(amount, "1.0M tokens stored");
    assert_eq!(text, "No product filled its context 5 times in 1 reply and stored 1.0M tokens. Most of what it read is long.txt, in 1 read. A session that needs one part should load one part.");
    let (_, text) = said(&world(5, 99), title);
    assert!(!text.contains("Most of what it read"), "{text}");
}

#[test]
fn coming_back_after_a_pause_and_long_contexts_are_said_with_their_tokens() {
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
    let (amount, text) = said(&world(3_601, 100_000), title);
    assert_eq!(amount, "100k tokens stored again in 24 hours");
    assert_eq!(
        text,
        "2 times in 30 days. Empty the context before a long break."
    );
    assert!(!titles(&world(0, 150_000)).contains(&"Long contexts"));
    let mut made = Made::new();
    made.reply("one", ("r1", -60), |piece| piece.tokens.cached = 1_150_000);
    made.reply("one", ("r2", -50), |piece| piece.tokens.cached = 150_000);
    made.reply("two", ("r3", -40), |piece| piece.tokens.cached = 400_000);
    let (amount, text) = said(&page(&made, &Going::default()), "Long contexts");
    // A million above the 150,000 in one reply, 250,000 in another, none in
    // the one that read just 150,000.
    assert_eq!(amount, "1.2M tokens read above 150k in 24 hours");
    assert_eq!(text, "In 2 replies of 2 sessions.");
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
