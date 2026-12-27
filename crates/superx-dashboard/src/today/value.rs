//! Is the work worth the tokens: for each of thirty days the lines that landed
//! and stayed, over the tokens written that day, by model; and the lines that
//! stayed for a million tokens written, now and on the usual day.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use serde::Serialize;
use ts_rs::TS;

use crate::board::month;
use crate::days::{stop_at, Day};
use crate::doors::Door;
use crate::labels;
use crate::say::{self, Amount};
use crate::sums::Sum;
use crate::today::{by_model, Kind, Page};

/// What the measure holds against what.
const HOLDS: &str = "The lines of a day's landings that stayed, for a million tokens written that day, whenever those lines were written.";

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Value {
    /// The lines that stayed for a million tokens written, in the last 24
    /// hours.
    pub now: Worth,
    /// The same on the usual day.
    pub usual: Worth,
    /// What the measure holds against what.
    pub hover: String,
    /// Each day, the oldest first.
    pub days: Vec<Dayed>,
    /// The models, the most tokens first: the order of a day's parts.
    pub legend: Vec<Kind>,
    /// What a click opens.
    pub opens: Door,
}

/// The measure of one span.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Worth {
    /// The number, for the length of its bar; none when there is too little
    /// to say.
    pub n: Option<f64>,
    /// As it is shown.
    pub said: String,
    /// With every digit.
    pub whole: String,
    /// The same with the tokens in one size; none while nothing is in one size.
    pub one: Option<Box<Worth>>,
}

/// One day.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Dayed {
    /// The day.
    pub when: String,
    /// The lines that landed and stayed, for the length of its bar: cut where
    /// the bars stop. None when nothing landed, and when more was taken out
    /// than added.
    pub lines: Option<f64>,
    /// Whether its bar is cut.
    pub is_cut: bool,
    /// Whether it took out more than it added.
    pub is_out: bool,
    /// Its lines, whole.
    pub lines_said: String,
    /// The tokens written that day.
    pub written: Amount,
    /// Those of each model, in the order of the legend.
    pub wrote: Vec<Wrote>,
    /// The day, its lines and its tokens, then each model's.
    pub hover: String,
}

/// What one model wrote on one day.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Wrote {
    /// The model.
    pub name: String,
    /// Its colour.
    pub colour: String,
    /// Its tokens written.
    pub tokens: Amount,
}

/// A number of lines, short: `6.5k`, `-1.2k`.
fn lines(n: f64) -> String {
    let short = format!("{:.0}", n.abs())
        .parse()
        .map_or_else(|_| format!("{:.0}", n.abs()), say::tokens);
    if n < -0.5 {
        format!("-{short}")
    } else {
        short
    }
}

/// A number of lines with every digit: `6,512`, `-1,204`.
fn every_line(n: f64) -> String {
    let digits = format!("{:.0}", n.abs());
    let digits = digits.parse().map_or(digits, say::count);
    if n < -0.5 {
        format!("-{digits}")
    } else {
        digits
    }
}

fn worth(taken: Option<(f64, Option<f64>)>, is_sized: bool, span: &str) -> Worth {
    let said = |n: Option<f64>, in_one: &str| Worth {
        n,
        said: n.map_or_else(|| "too little to say".to_string(), lines),
        whole: match n {
            Some(n) => format!(
                "{} lines stayed for a million tokens written{in_one}, {span}",
                every_line(n)
            ),
            None => format!("too little written{in_one} to say, {span}"),
        },
        one: None,
    };
    let one = taken.and_then(|(_, one)| one);
    Worth {
        one: is_sized.then(|| Box::new(said(one, " in one size"))),
        ..said(taken.map(|(n, _)| n), "")
    }
}

/// The models with their colours and tokens, the most first.
type Models = [(String, (String, Sum))];
/// What each model wrote on each day.
type WroteByDay = BTreeMap<(NaiveDate, String), Sum>;

pub(super) fn value(page: &Page<'_, '_>) -> Value {
    let work = page.work;
    let least = work.params.limits.value_tokens;
    let is_sized = work.sizes.one.is_some();
    let of = |day: &Day| day.lines_for_a_million(least);
    let usual = page.days.usual(|day| of(day).map(|(n, _)| n));
    let usual_one = page.days.usual(|day| of(day).and_then(|(_, one)| one));
    let from = month(work.zone, work.now);
    let models = by_model(page, work.since(from));
    let mut wrote: WroteByDay = BTreeMap::new();
    for worked in work.since(from) {
        let model = labels::mind(work, &worked.mind).model;
        let at = (work.zone.day(worked.at()), model);
        wrote.entry(at).or_default().add(worked);
    }
    let stop = page.days.usual(stayed).and_then(stop_at);
    let today = page.days.each.last().map(|(day, _)| *day);
    let days = page.days.each.iter().map(|(date, day)| {
        let when = if Some(*date) == today {
            "today".to_string()
        } else {
            date.format("%-d %b").to_string()
        };
        dayed(
            page,
            (when, *date),
            (&models, &wrote),
            landing(stayed(day), stop),
        )
    });
    Value {
        now: worth(of(&page.days.last), is_sized, "in the last 24 hours"),
        usual: worth(usual.map(|n| (n, usual_one)), is_sized, "on the usual day"),
        hover: HOLDS.to_string(),
        days: days.collect(),
        legend: models
            .iter()
            .map(|(name, (colour, _))| Kind {
                name: name.clone(),
                colour: colour.clone(),
            })
            .collect(),
        opens: Door::you(),
    }
}

/// The lines that landed and stayed on a day; none when nothing landed.
fn stayed(day: &Day) -> Option<f64> {
    day.stayed.map(|lines| lines as f64)
}

/// One day: what landed, and what each model wrote.
fn dayed(
    page: &Page<'_, '_>,
    (when, date): (String, NaiveDate),
    (models, wrote): (&Models, &WroteByDay),
    landed: Landed,
) -> Dayed {
    let mut all = Sum::default();
    let mut parts = Vec::new();
    for (name, (colour, _)) in models {
        if let Some(sum) = wrote.get(&(date, name.clone())) {
            all.join(sum);
            parts.push(Wrote {
                name: name.clone(),
                colour: colour.clone(),
                tokens: page.work.amount(sum.written_both()),
            });
        }
    }
    let written = page.work.amount(all.written_both());
    let mut hover = format!(
        "{when}: {} · {} tokens written{}",
        landed.said,
        written.short,
        written.beside()
    );
    for part in &parts {
        let tokens = &part.tokens;
        hover.push_str(&format!(
            "\n{}: {}{}",
            part.name,
            tokens.short,
            tokens.beside()
        ));
    }
    Dayed {
        when,
        lines: landed.lines,
        is_cut: landed.is_cut,
        is_out: landed.is_out,
        lines_said: landed.said,
        written,
        wrote: parts,
        hover,
    }
}

/// What landed and stayed on a day, as its bar shows it.
#[derive(Debug, PartialEq)]
struct Landed {
    /// The length of its bar; none without one.
    lines: Option<f64>,
    is_cut: bool,
    is_out: bool,
    /// Its lines, whole.
    said: String,
}

/// The bar of a day, where bars stop at `stop`.
fn landing(stayed: Option<f64>, stop: Option<f64>) -> Landed {
    let is_out = stayed.is_some_and(|lines| lines < 0.0);
    let cut = |lines: f64| stop.map_or(lines, |stop| lines.min(stop));
    Landed {
        lines: stayed.filter(|_| !is_out).map(cut),
        is_cut: stayed.zip(stop).is_some_and(|(lines, stop)| lines > stop),
        is_out,
        said: match stayed {
            None => "nothing landed".to_string(),
            Some(lines) if is_out => format!(
                "{} more lines taken out than added",
                every_line(lines.abs())
            ),
            Some(lines) => format!("{} lines landed and stayed", every_line(lines)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bar_of_lines_stops_where_the_bars_stop_and_says_its_whole_number() {
        let cut = landing(Some(15_253.0), Some(8_000.0));
        assert_eq!(
            (cut.lines, cut.is_cut, cut.is_out),
            (Some(8_000.0), true, false)
        );
        assert_eq!(cut.said, "15,253 lines landed and stayed");
        let at = landing(Some(8_000.0), Some(8_000.0));
        assert_eq!((at.lines, at.is_cut), (Some(8_000.0), false));
        let whole = landing(Some(120.0), None);
        assert_eq!((whole.lines, whole.is_cut), (Some(120.0), false));
    }

    #[test]
    fn a_day_that_took_out_more_than_it_added_has_no_bar_and_says_its_number() {
        let out = landing(Some(-1_204.0), Some(8_000.0));
        assert_eq!((out.lines, out.is_cut, out.is_out), (None, false, true));
        assert_eq!(out.said, "1,204 more lines taken out than added");
        let none = landing(None, Some(8_000.0));
        assert_eq!((none.lines, none.is_out), (None, false));
        assert_eq!(none.said, "nothing landed");
    }

    #[test]
    fn the_measure_is_said_in_each_size_and_too_little_is_said_as_that() {
        let both = worth(Some((6_512.4, Some(5_300.0))), true, "in the last 24 hours");
        assert_eq!((both.n, both.said.as_str()), (Some(6_512.4), "6.5k"));
        assert_eq!(
            both.whole,
            "6,512 lines stayed for a million tokens written, in the last 24 hours"
        );
        let one = both.one.expect("in one size");
        assert_eq!((one.n, one.said.as_str()), (Some(5_300.0), "5.3k"));
        assert_eq!(
            one.whole,
            "5,300 lines stayed for a million tokens written in one size, in the last 24 hours"
        );
        let little = worth(None, true, "on the usual day");
        assert_eq!(
            (little.n, little.said.as_str()),
            (None, "too little to say")
        );
        assert_eq!(little.whole, "too little written to say, on the usual day");
        // While nothing is in one size, nothing is said in it.
        assert_eq!(worth(Some((12.0, None)), false, "x").one, None);
        assert_eq!(lines(-1_204.0), "-1.2k");
    }
}
