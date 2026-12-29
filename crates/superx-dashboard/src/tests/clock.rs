//! The clock over small made-up worlds, every number worked out by hand. The
//! tests are at noon.

use crate::facts::Fact;
use crate::front::{status, Status};
use crate::held::Going;
use crate::made::{at, text_alone, zone, Made, DAY};
use crate::time::Zone;

use super::*;

const HOUR: i64 = 3_600;

/// What `model` wrote at `secs`.
fn wrote(made: &mut Made, (id, secs): (&str, i64), model: &str, written: u64) {
    let model = model.into();
    made.reply("one", (id, secs), |piece| {
        piece.model = Some(model);
        piece.tokens.written = written;
    });
}

/// The page Status of `made` at `now` by the clock on the wall of `zone`.
fn page_at(made: &Made, (now, zone): (DateTime<Utc>, Zone), range: Range) -> Status {
    let going = Going::default();
    let facts = (&made.facts, &going);
    status((now, zone), facts, &made.outside, &made.params, range)
}

/// The clock of `made` at noon.
fn clock_of(made: &Made, range: Range) -> DayClock {
    page_at(made, (at(0), zone()), range).stats.clock
}

/// That of the last 24 hours.
fn day(made: &Made) -> DayClock {
    clock_of(made, Range::Day)
}

const OPUS: &str = "claude-opus-5-6";
const FABLE: &str = "claude-fable-5-2";

#[test]
fn each_quarter_hour_holds_what_each_model_wrote_in_it() {
    let mut made = Made::new();
    // The first and the last second of 11:30 to 11:45, and the next one.
    wrote(&mut made, ("a", -1_800), FABLE, 100);
    wrote(&mut made, ("b", -901), OPUS, 2_000);
    wrote(&mut made, ("c", -900), OPUS, 30);
    // The first moment of the clock, the one before it, and this very one.
    wrote(&mut made, ("d", -DAY), OPUS, 7);
    wrote(&mut made, ("e", -DAY - 1), OPUS, 900_000);
    wrote(&mut made, ("f", 0), OPUS, 5);
    let clock = day(&made);
    let slots: Vec<(f64, &str, Vec<_>)> = clock
        .slots
        .iter()
        .map(|slot| {
            let parts = slot.parts.iter();
            let parts = parts.map(|part| (part.model.as_str(), part.said.as_str()));
            (slot.at * 96.0, slot.when.as_str(), parts.collect())
        })
        .collect();
    assert_eq!(
        slots,
        [
            (48.0, "12:00 to 12:15 yesterday", vec![("Opus 5.6", "7")]),
            (
                46.0,
                "11:30 to 11:45 today",
                vec![("Opus 5.6", "2.0k"), ("Fable 5.2", "100")]
            ),
            (47.0, "11:45 to 12:00 today", vec![("Opus 5.6", "35")]),
        ]
    );
    let ages: Vec<f64> = clock.slots.iter().map(|slot| slot.age * 95.0).collect();
    assert_eq!(ages, [0.0, 94.0, 95.0]);
    assert_eq!((clock.now, clock.now_said.as_str()), (0.5, "12:00"));
    assert_eq!(clock.slot, 1.0 / 96.0);
}

#[test]
fn what_the_bars_the_models_and_the_middle_say_is_one_sum() {
    let mut made = Made::new();
    wrote(&mut made, ("a", -20 * HOUR), FABLE, 400);
    wrote(&mut made, ("b", -HOUR), OPUS, 1_000);
    wrote(&mut made, ("c", -60), FABLE, 200);
    let clock = day(&made);
    let models: Vec<_> = clock
        .models
        .iter()
        .map(|m| (&*m.name, m.written.n))
        .collect();
    assert_eq!(models, [("Opus 5.6", 1_000.0), ("Fable 5.2", 600.0)]);
    let bars = clock.slots.iter().flat_map(|slot| &slot.parts);
    assert_eq!(bars.map(|part| part.n).sum::<f64>(), 1_600.0);
    assert_eq!(clock.written.n, 1_600.0);
}

#[test]
fn the_usual_day_is_the_middle_one_of_the_29_before_today_hour_by_hour() {
    let mut made = Made::new();
    // From 09:00 to 10:00: 800 on each of 14 days, more on one of the others,
    // none on 14, and none today: were today a day of it, the middle one of
    // 30 would have none.
    for day in 1..=14 {
        wrote(
            &mut made,
            (&format!("a{day}"), -day * DAY - 3 * HOUR),
            OPUS,
            500,
        );
        wrote(
            &mut made,
            (&format!("b{day}"), -day * DAY - 2 * HOUR - 1),
            FABLE,
            300,
        );
    }
    wrote(&mut made, ("c", -16 * DAY - 3 * HOUR), OPUS, 90_000);
    // From 10:00 on, on 14 days: the middle one of 29 has none.
    for day in 1..=14 {
        wrote(
            &mut made,
            (&format!("e{day}"), -day * DAY - 2 * HOUR),
            OPUS,
            4_000,
        );
    }
    let clock = day(&made);
    assert_eq!(clock.usual.len(), 24);
    let hours: Vec<_> = clock
        .usual
        .iter()
        .enumerate()
        .filter(|(_, written)| written.n > 0.0)
        .map(|(hour, written)| (hour, written.n, written.short.as_str()))
        .collect();
    // 800 in the hour are 200 in a quarter of it.
    assert_eq!(hours, [(9, 200.0, "200")]);
}

#[test]
fn the_middle_says_how_many_usual_days_were_written() {
    let mut made = Made::new();
    wrote(&mut made, ("now", -60), OPUS, 1_250);
    assert_eq!(day(&made).times.counted, "no usual day yet");
    // Every whole day before today wrote 500.
    for day in 1..=29 {
        wrote(
            &mut made,
            (&format!("r{day}"), -day * DAY - HOUR),
            OPUS,
            500,
        );
    }
    let times = day(&made).times;
    assert_eq!(times.counted, "2.5× your usual day");
    assert_eq!(times.one, None);
}

#[test]
fn a_day_of_two_models_is_said_in_each_size() {
    let mut made = Made::new();
    // Opus 5.6 writes half a character a token, Fable 5.2 two and a half.
    // Twenty replies of each on each day before today: 3,000 and 6,000 tokens.
    for n in 0..(20 * 29_i64) {
        let secs = -(n / 20 + 1) * DAY - 60 - n % 20;
        made.reply("o", (&format!("o{n}"), secs), text_alone(OPUS, 75, 150));
        made.reply("t", (&format!("t{n}"), secs), text_alone(FABLE, 750, 300));
    }
    made.reply("o", ("last", -60), text_alone(OPUS, 4_500, 9_000));
    let clock = day(&made);
    // Fable 5.2 wrote the most, so its token is the one size, in which one of
    // Opus 5.6 is a fifth: 6,600 on each day before, 1,800 in the last quarter hour.
    assert_eq!(clock.times.counted, "1.0× your usual day");
    assert_eq!(clock.times.one.as_deref(), Some("0.3× your usual day"));
    assert_eq!(clock.written.one.as_ref().map(|one| one.n), Some(1_800.0));
    let [slot] = &clock.slots[..] else {
        panic!("one quarter hour, not {:?}", clock.slots);
    };
    assert_eq!(slot.when, "11:45 to 12:00 today");
    assert_eq!(slot.parts[0].said, "9.0k (1.8k in one size)");
}

#[test]
fn a_day_that_has_no_size_is_not_said_to_have_no_usual_one() {
    let mut made = Made::new();
    for n in 0..(20 * 29_i64) {
        let secs = -(n / 20 + 1) * DAY - 60 - n % 20;
        made.reply("o", (&format!("o{n}"), secs), text_alone(OPUS, 75, 150));
    }
    // One reply is too few for a size of Fable 5.2.
    wrote(&mut made, ("t", -60), FABLE, 9_000);
    let clock = day(&made);
    assert_eq!(clock.written.one.as_ref().map(|one| &*one.short), Some("—"));
    assert_eq!(clock.times.counted, "3.0× your usual day");
    assert_eq!(clock.times.one.as_deref(), Some("not known in one size"));
}

#[test]
fn a_day_on_which_nothing_was_written_is_a_day_in_each_size() {
    let mut made = Made::new();
    // On 14 of the 29 days before today: the middle one has none.
    for n in 0..(20 * 14_i64) {
        let secs = -(n / 20 + 1) * DAY - 60 - n % 20;
        made.reply("o", (&format!("o{n}"), secs), text_alone(OPUS, 75, 150));
    }
    made.reply("o", ("last", -60), text_alone(OPUS, 75, 150));
    let times = day(&made).times;
    assert_eq!(times.counted, "no usual day yet");
    assert_eq!(times.one.as_deref(), Some("no usual day yet"));
}

#[test]
fn a_reply_without_a_token_has_no_bar() {
    let mut made = Made::new();
    wrote(&mut made, ("a", -2 * HOUR), OPUS, 0);
    wrote(&mut made, ("b", -60), OPUS, 0);
    wrote(&mut made, ("c", -30), FABLE, 10);
    let clock = day(&made);
    let bars = clock.slots.iter().flat_map(|slot| &slot.parts);
    let bars: Vec<_> = bars.map(|part| part.model.as_str()).collect();
    assert_eq!((clock.slots.len(), bars), (1, vec!["Fable 5.2"]));
}

#[test]
fn a_minute_in_which_nothing_happens_leaves_the_clock_as_it_was() {
    let mut made = Made::new();
    wrote(&mut made, ("a", -5 * HOUR), OPUS, 1_000);
    made.turn("one", -5 * HOUR - 90, "go");
    let clock = |secs| page_at(&made, (at(secs), zone()), Range::Day).stats.clock;
    assert_eq!(clock(1), clock(59));
    assert_ne!(clock(59).now, clock(60).now);
}

/// Where the clocks change, which is said to a process of its own: the
/// computer's own zone is read from its environment.
const CHANGING: &str = "America/New_York";

#[test]
fn on_a_day_the_clocks_change_no_bar_lies_on_another() {
    if std::env::var("TZ").as_deref() != Ok(CHANGING) {
        let name = "stats::clock::tests::on_a_day_the_clocks_change_no_bar_lies_on_another";
        let itself = std::env::current_exe().expect("this test's program");
        let run = std::process::Command::new(itself)
            .args(["--exact", name])
            .env("TZ", CHANGING)
            .output()
            .expect("it runs");
        let said = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success() && said.contains("1 passed"), "{said}");
        return;
    }
    // Noon of the days on which summer time begins and ends there.
    for noon in ["2026-03-08T16:00:00Z", "2026-11-01T17:00:00Z"] {
        let noon: DateTime<Utc> = noon.parse().expect("a time");
        let before = Zone::Here.offset(noon - LAST_DAY);
        assert_ne!(Zone::Here.offset(noon), before, "the clocks change");
        let mut made = Made::new();
        for slot in 0..96 {
            let secs = (noon - at(0)).num_seconds() - slot * 900 - 1;
            wrote(&mut made, (&format!("r{slot}"), secs), OPUS, 10);
        }
        let clock = page_at(&made, (noon, Zone::Here), Range::Day).stats.clock;
        let places: Vec<f64> = clock.slots.iter().map(|slot| slot.at * 96.0).collect();
        let wanted: Vec<f64> = (0..96).map(|slot| f64::from((48 + slot) % 96)).collect();
        assert_eq!(places, wanted);
    }
}

#[test]
fn a_tick_stands_for_each_turn_and_each_stop_of_the_last_day() {
    let mut made = Made::new();
    for secs in [-DAY - 1, -DAY, -6 * HOUR, 0] {
        made.turn("one", secs, "go");
    }
    for secs in [-DAY - 1, -HOUR] {
        made.say("one", secs, vec![Fact::Stopped(at(secs))]);
    }
    let clock = day(&made);
    let said = |ticks: &ClockTicks| -> Vec<(f64, String)> {
        let ticks = ticks.ticks.iter();
        ticks
            .map(|tick| (tick.at * 24.0, tick.when.clone()))
            .collect()
    };
    assert_eq!(clock.turns.said, "3 turns");
    assert_eq!(
        said(&clock.turns),
        [
            (12.0, "12:00 yesterday".to_string()),
            (6.0, "06:00 today".to_string()),
            (12.0, "12:00 today".to_string()),
        ]
    );
    assert_eq!(clock.stops.said, "1 stop");
    assert_eq!(said(&clock.stops), [(11.0, "11:00 today".to_string())]);
    let each = |ticks: &ClockTicks| (ticks.ticks[0].said.clone(), ticks.ticks[0].part);
    assert_eq!(each(&clock.turns), ("a turn of yours".to_string(), 1.0));
    assert_eq!(
        each(&clock.stops),
        ("you stopped an agent".to_string(), 1.0)
    );
    // The page's other picture of the day counts the same ones.
    let going = Going::default();
    let facts = (&made.facts, &going);
    let today = crate::today::today((at(0), zone()), facts, &made.outside, &made.params);
    let spoke = |name: &str| {
        let mut spokes = today.you.spokes.iter();
        spokes
            .find(|spoke| spoke.name == name)
            .map(|spoke| spoke.word.as_str())
    };
    assert_eq!(spoke("Your turns"), Some("3"));
    assert_eq!(spoke("Times you stopped an agent"), Some("1"));
}

#[test]
fn a_world_without_a_line_has_a_hand_and_nothing_else() {
    let clock = day(&Made::new());
    assert!(clock.slots.is_empty() && clock.models.is_empty());
    assert!(clock.turns.ticks.is_empty() && clock.stops.ticks.is_empty());
    assert!(clock.usual.iter().all(|written| written.n == 0.0));
    assert_eq!((clock.written.n, clock.now), (0.0, 0.5));
    assert_eq!(
        (clock.turns.said.as_str(), clock.stops.said.as_str()),
        ("0 turns", "0 stops")
    );
}

#[test]
fn each_range_has_its_own_tokens_and_says_which_it_is() {
    let mut made = Made::new();
    for (id, secs, written) in [
        ("a", -60, 1),
        ("b", -2 * HOUR, 10),
        ("c", -12 * HOUR, 100),
        ("d", -3 * DAY, 1_000),
        ("e", -20 * DAY, 10_000),
    ] {
        wrote(&mut made, (id, secs), OPUS, written);
    }
    let of = |range| {
        let clock = clock_of(&made, range);
        let bars = clock.slots.iter().flat_map(|slot| &slot.parts);
        let bars: f64 = bars.map(|part| part.n).sum();
        assert_eq!((bars, clock.models[0].written.n), (clock.written.n, bars));
        (clock.range, clock.said, clock.written.n)
    };
    let said = |range: &str, said: &str, n| (range.to_string(), said.to_string(), n);
    assert_eq!(of(Range::Hour), said("1H", "last hour", 1.0));
    assert_eq!(of(Range::SixHours), said("6H", "last 6 hours", 11.0));
    assert_eq!(of(Range::Day), said("24H", "last 24 hours", 111.0));
    assert_eq!(of(Range::Week), said("7D", "last 7 days", 1_111.0));
    assert_eq!(of(Range::Month), said("30D", "last 30 days", 11_111.0));
    assert_eq!(
        of(Range::All),
        said("ALL", "all 20 days, since 6 December 2026", 11_111.0)
    );
    let newest = clock_of(&made, Range::Newest);
    assert_eq!(
        (newest.range.as_str(), newest.written.n),
        ("NEWEST", 11_111.0)
    );
}

#[test]
fn the_days_of_a_long_range_lie_one_on_the_other() {
    let mut made = Made::new();
    // The first and the last second of 11:30 to 11:45, on three days, and the
    // first moment of the range, which is noon.
    wrote(&mut made, ("a", -1_800), OPUS, 1);
    wrote(&mut made, ("b", -DAY - 901), OPUS, 20);
    wrote(&mut made, ("c", -6 * DAY - 1_800), FABLE, 300);
    wrote(&mut made, ("d", -7 * DAY), OPUS, 4_000);
    wrote(&mut made, ("e", -7 * DAY - 1), OPUS, 900_000);
    let clock = clock_of(&made, Range::Week);
    let slots: Vec<(f64, f64, &str, Vec<_>)> = clock
        .slots
        .iter()
        .map(|slot| {
            let parts = slot.parts.iter();
            let parts = parts.map(|part| (part.model.as_str(), part.n));
            (
                slot.at * 96.0,
                slot.age,
                slot.when.as_str(),
                parts.collect(),
            )
        })
        .collect();
    assert_eq!(
        slots,
        [
            (
                48.0,
                1.0,
                "12:00 to 12:15, last 7 days",
                vec![("Opus 5.6", 4_000.0)]
            ),
            (
                46.0,
                1.0,
                "11:30 to 11:45, last 7 days",
                vec![("Opus 5.6", 21.0), ("Fable 5.2", 300.0)]
            ),
        ]
    );
    assert_eq!(clock.days, 7.0);
    assert_eq!(day(&made).days, 1.0);
    assert_eq!(clock_of(&made, Range::Hour).days, 1.0);
}

#[test]
fn a_long_range_is_measured_by_a_day_of_it() {
    let mut made = Made::new();
    for day in 0..=29 {
        wrote(
            &mut made,
            (&format!("r{day}"), -day * DAY - HOUR),
            OPUS,
            500,
        );
    }
    wrote(&mut made, ("more", -60), OPUS, 3_500);
    // Seven days of 500, and 3,500: 1,000 a day.
    let clock = clock_of(&made, Range::Week);
    assert_eq!(clock.written.n, 7_000.0);
    assert_eq!(clock.times.counted, "2.0× your usual day");
    assert_eq!(day(&made).times.counted, "8.0× your usual day");
}

#[test]
fn the_turns_of_a_long_range_are_counted_in_each_quarter_hour() {
    let mut made = Made::new();
    // Four from 11:30 to 11:45 on two days, one from 06:00 on.
    for secs in [
        -1_800,
        -1_000,
        -DAY - 1_800,
        -DAY - 901,
        -2 * DAY - 6 * HOUR,
    ] {
        made.turn("one", secs, "go");
    }
    made.turn("one", -7 * DAY - 1, "go");
    let turns = clock_of(&made, Range::Week).turns;
    assert_eq!(turns.said, "5 turns");
    assert_eq!(turns.hover, "What you wrote to an agent, last 7 days");
    let ticks = turns.ticks.iter();
    let ticks: Vec<_> = ticks
        .map(|tick| (tick.at * 1440.0, &*tick.when, &*tick.said, tick.part))
        .collect();
    assert_eq!(
        ticks,
        [
            // In the middle of the quarter hour, by the minute.
            (367.0, "06:00 to 06:15, last 7 days", "1 turn", 0.25),
            (697.0, "11:30 to 11:45, last 7 days", "4 turns", 1.0),
        ]
    );
}
