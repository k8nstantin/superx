//! Which model, which effort: a mark for each that answered a turn in thirty
//! days, by the tokens it writes for a turn and by how often it is stopped.

use std::collections::BTreeSet;

use serde::Serialize;
use ts_rs::TS;

use crate::board::{SCALE_MARKS, SCALE_STEPS, WIDE_SCALE};
use crate::doors::Door;
use crate::say;
use crate::states::State;
use crate::today::quality::{self, Measured};
use crate::today::Page;
use crate::work::Mind;

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Arena {
    /// A mark for each model and effort, the most turns first.
    pub marks: Vec<Mark>,
    /// The scale across, tokens written for a turn: its first mark is its
    /// start and its last its end, powers of ten that hold every mark.
    pub across: Vec<Tick>,
    /// The scale up, stops for 100 turns, from none on.
    pub up: Vec<Tick>,
    /// What a click opens.
    pub opens: Door,
}

/// One mark of a scale.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Tick {
    /// Its number.
    pub n: f64,
    /// As it is shown.
    pub said: String,
}

/// One model with one effort.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Mark {
    /// Its name.
    pub name: String,
    /// Its colour.
    pub colour: String,
    /// Tokens written for a turn: where it stands across, in each size.
    pub tokens: say::Amount,
    /// How often the operator stopped it, for 100 turns: where it stands up.
    pub stops: f64,
    /// The operator's turns it answered: its size, by their square root.
    pub turns: f64,
    /// The share of its written tokens spent thinking; none when that is not
    /// captured.
    pub thinking: Option<f64>,
    /// Whether its turns are too few to judge by.
    pub is_too_few: bool,
    /// Whether a session runs on it now.
    pub is_live: bool,
    /// Its seven numbers.
    pub hover: String,
}

pub(super) fn arena(page: &Page<'_, '_>, measured: &[Measured<'_>]) -> Arena {
    let work = page.work;
    let running = work
        .sessions
        .iter()
        .filter(|seen| seen.state == State::Running);
    let live: BTreeSet<&Mind> = running
        .filter_map(|seen| work.last_own(seen))
        .map(|last| &last.mind)
        .collect();
    let marks: Vec<Mark> = measured
        .iter()
        .map(|of| mark(of, live.contains(of.mind)))
        .collect();
    let stands = marks.iter().flat_map(|mark| {
        let one = mark.tokens.one.as_ref().map(|one| one.n);
        [Some(mark.tokens.n), one]
    });
    let stands: Vec<f64> = stands.flatten().filter(|n| *n > 0.0).collect();
    let most = marks.iter().map(|mark| mark.stops).fold(0.0, f64::max);
    Arena {
        across: across(&stands),
        up: up(most),
        marks,
        opens: Door::models(),
    }
}

fn mark(of: &Measured<'_>, is_live: bool) -> Mark {
    Mark {
        name: of.label.whole(),
        colour: of.label.colour.clone(),
        stops: of.stops,
        turns: of.turns as f64,
        thinking: of.thinking,
        is_too_few: of.is_too_few,
        is_live,
        hover: quality::hover(of),
        tokens: of.written.clone(),
    }
}

/// A whole power of ten, as the scale counts them.
fn power(of: f64) -> i32 {
    // A float has no checked way to a whole number; its text has.
    format!("{of:.0}").parse().unwrap_or(0)
}

fn tick(n: f64) -> Tick {
    Tick {
        n,
        said: format!("{n:.0}")
            .parse()
            .map_or_else(|_| format!("{n:.0}"), say::tokens),
    }
}

/// The scale that holds `stands`: from the power of ten at or under the least
/// to the one at or over the most, marked at 1, 2 and 5, or at each power alone
/// when it is wide.
fn across(stands: &[f64]) -> Vec<Tick> {
    let least = stands.iter().copied().fold(f64::INFINITY, f64::min);
    let most = stands.iter().copied().fold(0.0, f64::max);
    if stands.is_empty() {
        return Vec::new();
    }
    let from = power(least.log10().floor());
    let to = power(most.log10().ceil()).max(from + 1);
    let (first, _) = SCALE_MARKS.split_at(1);
    let steps: &[f64] = if to - from > WIDE_SCALE {
        first
    } else {
        &SCALE_MARKS
    };
    let mut ticks = Vec::new();
    for power in from..to {
        let ten = 10_f64.powi(power);
        ticks.extend(steps.iter().map(|step| tick(step * ten)));
    }
    ticks.push(tick(10_f64.powi(to)));
    ticks
}

/// The scale from none to at least `most`, in steps of 1, 2 or 5 times a power
/// of ten, as few as hold it.
fn up(most: f64) -> Vec<Tick> {
    let mut step = 1.0;
    let mut ten = 1.0;
    // It ends: the step grows until `most`, which is finite, is few steps of it.
    while most.is_finite() && most / (step * ten) > SCALE_STEPS {
        match SCALE_MARKS.iter().find(|next| **next > step) {
            Some(next) => step = *next,
            None => (step, ten) = (1.0, ten * 10.0),
        }
    }
    let step = step * ten;
    let marks = power((most / step).ceil()).max(1);
    (0..=marks)
        .map(|mark| Tick {
            n: f64::from(mark) * step,
            said: format!("{:.0}", f64::from(mark) * step),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(ticks: &[Tick]) -> Vec<&str> {
        ticks.iter().map(|tick| tick.said.as_str()).collect()
    }

    #[test]
    fn the_scale_across_is_of_powers_of_ten_and_holds_every_mark() {
        assert_eq!(
            said(&across(&[1_480.0, 61_000.0])),
            ["1.0k", "2.0k", "5.0k", "10k", "20k", "50k", "100k"]
        );
        // A mark on a power of ten is held by that power.
        assert_eq!(
            said(&across(&[1_000.0, 10_000.0])),
            ["1.0k", "2.0k", "5.0k", "10k"]
        );
        // One mark alone still has a scale with a width.
        assert_eq!(said(&across(&[100.0])), ["100", "200", "500", "1.0k"]);
        // Over more than three powers each power alone is marked.
        assert_eq!(
            said(&across(&[12.0, 900_000.0])),
            ["10", "100", "1.0k", "10k", "100k", "1.0M"]
        );
        assert!(across(&[]).is_empty());
    }

    #[test]
    fn the_scale_up_begins_at_none_and_holds_the_most() {
        assert_eq!(said(&up(0.0)), ["0", "1"]);
        assert_eq!(said(&up(3.2)), ["0", "1", "2", "3", "4"]);
        assert_eq!(said(&up(13.0)), ["0", "5", "10", "15"]);
        assert_eq!(said(&up(20.0)), ["0", "5", "10", "15", "20"]);
        assert_eq!(said(&up(21.0)), ["0", "10", "20", "30"]);
        assert_eq!(said(&up(100.0)), ["0", "50", "100"]);
    }
}
