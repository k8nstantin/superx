//! The operator's eight measures: the last 24 hours, the usual day, and a bar
//! for each of thirty days.

use chrono::NaiveDate;
use serde::Serialize;
use ts_rs::TS;

use crate::board::month;
use crate::days::{stop_at, Day, Days};
use crate::ground::Ground;
use crate::say;
use crate::today::{Bar, Page};

/// The section "You, the operator".
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Operator {
    /// The eight measures.
    pub tiles: Vec<Tile>,
    /// What landed and is not counted, or not known.
    pub notes: Vec<String>,
}

/// One measure.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Tile {
    /// Its name.
    pub name: String,
    /// The last 24 hours.
    pub word: String,
    /// The usual day, and what else belongs to it.
    pub line: String,
    /// A bar for each day.
    pub bars: Vec<Bar>,
}

/// One measure: how it is taken from a day and how it is written.
struct Measure {
    name: &'static str,
    /// What the middle day is called.
    usual: &'static str,
    /// Its value; none for a day that has none.
    of: fn(&Day) -> Option<f64>,
    say: fn(f64) -> String,
    /// What a bar's number is counted for.
    each: &'static str,
    /// The number shown, when that is not the value itself.
    word: Option<fn(&Day) -> String>,
    /// What stands before and after the usual day.
    before: fn(&Day) -> String,
    after: fn(&Day) -> String,
    /// Whether a day far above the usual one is cut.
    is_cut: bool,
}

fn hours(secs: f64) -> String {
    format!("{:.1} h", secs / 3600.0)
}

fn minutes(secs: f64) -> String {
    format!("{:.1} min", secs / 60.0)
}

fn whole(n: f64) -> String {
    let text = format!("{:.0}", n.abs());
    let digits = text.parse().map_or(text, say::count);
    if n < 0.0 {
        format!("-{digits}")
    } else {
        digits
    }
}

/// A measure without anything of its own beside the usual day.
const PLAIN: Measure = Measure {
    name: "",
    usual: "Usual day",
    of: |_| None,
    say: whole,
    each: "",
    word: None,
    before: |_| String::new(),
    after: |_| String::new(),
    is_cut: false,
};

const MEASURES: [Measure; 8] = [
    Measure {
        name: "Your time",
        of: |day| Some(day.yours.as_seconds_f64()),
        say: hours,
        after: |day| format!(" · longest sitting {}", hours(day.longest.as_seconds_f64())),
        ..PLAIN
    },
    Measure {
        name: "Your agents’ time",
        of: |day| Some(day.agents.as_seconds_f64()),
        say: hours,
        ..PLAIN
    },
    Measure {
        name: "Agent hours for each of yours",
        of: Day::for_each_of_yours,
        say: |n| format!("{n:.1}"),
        ..PLAIN
    },
    Measure {
        name: "Lines that landed and stayed",
        usual: "Usual landing day",
        of: |day| day.stayed.map(|lines| lines as f64),
        is_cut: true,
        ..PLAIN
    },
    Measure {
        name: "Your turns",
        of: |day| Some(day.turns as f64),
        ..PLAIN
    },
    Measure {
        name: "Work for each of your turns",
        of: Day::work_for_a_turn,
        say: minutes,
        after: |_| " · model and commands".to_string(),
        ..PLAIN
    },
    Measure {
        name: "Times you stopped an agent",
        usual: "usual day",
        of: Day::stops_for_a_hundred,
        each: " for 100 turns",
        word: Some(|day| say::count(day.stops)),
        before: |day| match day.stops_for_a_hundred() {
            Some(stops) => format!("{stops:.0} for 100 turns · "),
            None => "Too few turns to compare · ".to_string(),
        },
        ..PLAIN
    },
    Measure {
        name: "Landings",
        of: |day| Some(day.landings as f64),
        after: |day| match day.takers {
            0 => String::new(),
            takers => format!(" · {takers} only took out another"),
        },
        ..PLAIN
    },
];

/// One measure, taken: the last 24 hours and the usual day.
pub(super) struct Taken {
    /// Its name.
    pub name: &'static str,
    /// The last 24 hours, as shown.
    pub word: String,
    /// The last 24 hours, as its value is written; none when it has none.
    pub last: Option<(f64, String)>,
    /// The usual day, the same.
    pub usual: Option<(f64, String)>,
}

/// The eight measures, taken.
pub(super) fn taken(page: &Page<'_, '_>) -> Vec<Taken> {
    let days = page.days;
    let said = |measure: &Measure, n: f64| (n, format!("{}{}", (measure.say)(n), measure.each));
    let taken = MEASURES.iter().map(|measure| Taken {
        name: measure.name,
        word: word(measure, &days.last),
        last: (measure.of)(&days.last).map(|n| said(measure, n)),
        usual: days.usual(measure.of).map(|n| said(measure, n)),
    });
    taken.collect()
}

pub(super) fn operator(page: &Page<'_, '_>) -> Operator {
    let days = page.days;
    Operator {
        tiles: MEASURES.iter().map(|measure| tile(measure, days)).collect(),
        notes: notes(page),
    }
}

/// The last 24 hours of a measure, as shown.
fn word(measure: &Measure, last: &Day) -> String {
    let value = (measure.of)(last).map_or_else(|| "—".to_string(), measure.say);
    measure.word.map_or(value, |word| word(last))
}

fn tile(measure: &Measure, days: &Days) -> Tile {
    let of = |(_, day): &(NaiveDate, Day)| (measure.of)(day);
    let usual = days.usual(measure.of);
    let limit = usual.filter(|_| measure.is_cut).and_then(stop_at);
    let usual = match usual {
        Some(value) => format!("{} {}", measure.usual, (measure.say)(value)),
        None => "no usual day yet".to_string(),
    };
    let last = &days.last;
    let mut line = format!("{}{usual}{}", (measure.before)(last), (measure.after)(last));
    if let Some(limit) = limit.filter(|limit| days.each.iter().filter_map(of).any(|n| n > *limit)) {
        line.push_str(&format!(" · bars stop at {}", whole(limit)));
    }
    Tile {
        name: measure.name.to_string(),
        word: word(measure, last),
        line,
        bars: days
            .each
            .iter()
            .map(|day| bar(measure, day, limit))
            .collect(),
    }
}

fn bar(measure: &Measure, (day, values): &(NaiveDate, Day), limit: Option<f64>) -> Bar {
    let value = (measure.of)(values);
    let said = match value {
        Some(value) => format!("{}{}", (measure.say)(value), measure.each),
        None => "too little to say".to_string(),
    };
    Bar {
        n: value.map(|n| limit.map_or(n, |limit| n.min(limit)).max(0.0)),
        when: day.format("%-d %b").to_string(),
        said,
    }
}

/// What of the landings is not in the numbers.
fn notes(page: &Page<'_, '_>) -> Vec<String> {
    let landings = page
        .grounds
        .iter()
        .flat_map(|ground: &Ground<'_>| ground.landings.iter().flatten());
    let from = month(page.work.zone, page.work.now);
    let others = landings.filter(|landing| !landing.is_own && landing.at >= from);
    let others = crate::len64(others.count());
    let mut notes = Vec::new();
    match others {
        0 => {}
        1 => notes.push("1 landing by another is not counted.".to_string()),
        _ => notes.push(format!(
            "{} landings by others are not counted.",
            say::count(others)
        )),
    }
    let unknown = page
        .grounds
        .iter()
        .filter(|ground| ground.landings.is_none());
    let unknown: Vec<&str> = unknown.map(|ground| &*ground.product).collect();
    if !unknown.is_empty() {
        notes.push(format!(
            "What landed is not known of {}.",
            unknown.join(", ")
        ));
    }
    notes
}
