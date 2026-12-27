//! You, today against your usual day: for each of the eight measures, the last
//! 24 hours as so many usual days, on a spoke.

use serde::Serialize;
use ts_rs::TS;

use crate::board::USUAL_TIMES;
use crate::doors::Door;
use crate::today::operator::Taken;

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct You {
    /// A spoke for each measure, from the top and to the right.
    pub spokes: Vec<Spoke>,
    /// What the dashed ring is: one usual day, as a share of a spoke.
    pub usual_at: f64,
    /// What a click opens.
    pub opens: Door,
}

/// One measure.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Spoke {
    /// Its name.
    pub name: String,
    /// The last 24 hours.
    pub word: String,
    /// The last 24 hours as usual days, as shown; or why it has no point.
    pub said: String,
    /// Where its point stands, as a share of the spoke; none without a point.
    pub at: Option<f64>,
    /// Whether it is more than the spoke holds, and stands at its edge.
    pub is_over: bool,
    /// Both numbers.
    pub hover: String,
}

pub(super) fn you(taken: &[Taken]) -> You {
    You {
        spokes: taken.iter().map(spoke).collect(),
        usual_at: 1.0 / USUAL_TIMES,
        opens: Door::you(),
    }
}

fn spoke(of: &Taken) -> Spoke {
    let last = of.last.as_ref();
    // A usual day of nothing has no share to take.
    let usual = of.usual.as_ref().filter(|(n, _)| *n > 0.0);
    let times = last.zip(usual).map(|((last, _), (usual, _))| last / usual);
    let said = match (usual, times) {
        (None, _) => "no usual day".to_string(),
        (Some(_), None) => "too little to say".to_string(),
        (Some(_), Some(times)) => format!("{times:.1}×"),
    };
    let in_words = |taken: Option<&(f64, String)>, none: &str| {
        taken.map_or_else(|| none.to_string(), |(_, said)| said.clone())
    };
    Spoke {
        name: of.name.to_string(),
        word: of.word.clone(),
        said,
        at: times.map(|times| times.clamp(0.0, USUAL_TIMES) / USUAL_TIMES),
        is_over: times.is_some_and(|times| times > USUAL_TIMES),
        hover: format!(
            "{}: {} in the last 24 hours, {} on the usual day",
            of.name,
            in_words(last, "too little to say"),
            in_words(of.usual.as_ref(), "nothing")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn taken(last: Option<f64>, usual: Option<f64>) -> Taken {
        let said = |n: f64| (n, format!("{n:.1} h"));
        Taken {
            name: "Your time",
            word: last.map_or_else(|| "—".to_string(), |n| format!("{n:.1} h")),
            last: last.map(said),
            usual: usual.map(said),
        }
    }

    #[test]
    fn a_spoke_holds_three_usual_days_and_more_stands_at_its_edge() {
        let twice = spoke(&taken(Some(6.9), Some(3.45)));
        assert_eq!((twice.said.as_str(), twice.is_over), ("2.0×", false));
        assert_eq!(twice.at, Some(2.0 / 3.0));
        assert_eq!(
            twice.hover,
            "Your time: 6.9 h in the last 24 hours, 3.5 h on the usual day"
        );
        let edge = spoke(&taken(Some(9.0), Some(3.0)));
        assert_eq!((edge.at, edge.is_over), (Some(1.0), false));
        let over = spoke(&taken(Some(20.0), Some(4.0)));
        assert_eq!(
            (over.said.as_str(), over.at, over.is_over),
            ("5.0×", Some(1.0), true)
        );
        // What was taken out stands at the middle, with its number.
        let under = spoke(&taken(Some(-2.0), Some(4.0)));
        assert_eq!((under.said.as_str(), under.at), ("-0.5×", Some(0.0)));
    }

    #[test]
    fn a_measure_without_a_usual_day_or_a_value_has_no_point_and_says_so() {
        for usual in [None, Some(0.0)] {
            let none = spoke(&taken(Some(2.0), usual));
            assert_eq!((none.said.as_str(), none.at), ("no usual day", None));
        }
        let little = spoke(&taken(None, Some(3.0)));
        assert_eq!(
            (little.said.as_str(), little.at),
            ("too little to say", None)
        );
        assert_eq!(
            little.hover,
            "Your time: too little to say in the last 24 hours, 3.0 h on the usual day"
        );
        // The dashed ring is one usual day of the three a spoke holds.
        assert_eq!(you(&[]).usual_at, 1.0 / 3.0);
    }
}
