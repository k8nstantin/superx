//! From where on a number of the page Status is good, needs a look or is bad,
//! and how a branch is scored.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The ends of the bands, in percent, seconds or times as their names say.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Bands {
    /// Lines taken out of all lines changed: right up to here.
    pub churn_ok: f64,
    /// Broken from here.
    pub churn_bad: f64,
    /// Lines written again because the operator asked: broken up to here.
    pub directed_bad: f64,
    /// Right from here.
    pub directed_ok: f64,
    /// What passed of all: right from here.
    pub pass_ok: f64,
    /// Broken up to here.
    pub pass_bad: f64,
    /// Calls that failed: a look from here.
    pub tool_fail_warn: f64,
    /// Broken from here.
    pub tool_fail_bad: f64,
    /// A context that fills: a look from here.
    pub context_warn: f64,
    /// Broken from here.
    pub context_bad: f64,
    /// The last line is this old while a session runs: a look.
    #[ts(type = "number")]
    pub lag_warn: u64,
    /// Broken.
    #[ts(type = "number")]
    pub lag_bad: u64,
    /// Lines written again that nobody asked for: it circles from here.
    pub self_churn_bad: f64,
    /// Files it came back to: it circles from here.
    #[ts(type = "number")]
    pub revisited_bad: u64,
}

impl Bands {
    /// Whether each band begins where the one before ends.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        let percents = [
            (0.0, self.churn_ok),
            (self.churn_ok, self.churn_bad),
            (self.directed_bad, self.directed_ok),
            (self.pass_bad, self.pass_ok),
            (self.tool_fail_warn, self.tool_fail_bad),
            (self.context_warn, self.context_bad),
            (0.0, self.self_churn_bad),
        ];
        let is_ordered = |(low, high): (f64, f64)| 0.0 <= low && low <= high && high <= 100.0;
        percents.into_iter().all(is_ordered)
            && self.lag_warn <= self.lag_bad
            && self.revisited_bad >= 1
    }
}

/// How much each part weighs in the score of a branch.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Score {
    /// That what it wrote again was asked for.
    pub steering: f64,
    /// That what it wrote stayed.
    pub kept: f64,
    /// That its tests passed.
    pub tests: f64,
    /// That its calls worked.
    pub tools: f64,
}

impl Score {
    /// Whether something weighs, and nothing less than nothing.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        let all = [self.steering, self.kept, self.tests, self.tools];
        all.iter().all(|weight| *weight >= 0.0) && all.iter().sum::<f64>() > 0.0
    }

    /// The score of 100 of parts of 1, each with its weight: those that are
    /// not known weigh nothing. None when none is known.
    #[must_use]
    pub fn of(parts: [(f64, Option<f64>); 4]) -> Option<f64> {
        let known = parts
            .into_iter()
            .filter_map(|(weight, part)| Some((weight, part?)));
        let (weights, sum) = known.fold((0.0, 0.0), |(weights, sum), (weight, part)| {
            (weights + weight, sum + weight * part)
        });
        (weights > 0.0).then_some(100.0 * sum / weights)
    }
}

/// How many the lists of the page name; what is left out is said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lists {
    /// A list that has a card to itself.
    pub long: usize,
    /// One beside others.
    pub short: usize,
    /// The characters shown of a command line.
    pub line_chars: usize,
    /// The weeks of the section Worth, this one among them.
    pub weeks: u32,
    /// The minutes of the last picture of History.
    pub minutes: u32,
}

impl Lists {
    /// Whether each names something.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        self.long.min(self.short).min(self.line_chars) >= 1
            && (1..=8).contains(&self.weeks)
            && (1..=240).contains(&self.minutes)
    }
}

/// Files a change of which the operator wants to see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Guarded {
    /// Those whose path holds this.
    Holds(String),
    /// Those whose path ends in this.
    Ends(String),
}

impl Guarded {
    /// Whether `path` is one.
    #[must_use]
    pub fn has(&self, path: &str) -> bool {
        match self {
            Self::Holds(part) => path.contains(part),
            Self::Ends(end) => path.ends_with(end),
        }
    }

    /// Whether it finds only some paths.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        match self {
            Self::Holds(part) | Self::Ends(part) => !part.is_empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_that_is_not_known_weighs_nothing_in_a_score() {
        assert_eq!(
            Score::of([
                (30.0, Some(1.0)),
                (25.0, None),
                (20.0, None),
                (10.0, Some(0.0))
            ]),
            Some(75.0)
        );
        assert_eq!(
            Score::of([(1.0, None), (1.0, None), (1.0, None), (1.0, None)]),
            None
        );
    }

    #[test]
    fn a_guarded_file_is_known_by_a_part_or_by_its_end() {
        assert!(Guarded::Ends(".surql".into()).has("/w/kite/a.surql"));
        assert!(!Guarded::Holds("/core/".into()).has("/w/kite/score/a.rs"));
        assert!(!Guarded::Ends(String::new()).is_sound());
    }
}
