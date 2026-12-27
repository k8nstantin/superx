//! The answer of the page System: as yet how the reading goes, which `status`
//! shows too.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::held::Held;

/// How the reading of the database goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct System {
    /// When this is of.
    #[ts(type = "string")]
    pub as_of: DateTime<Utc>,
    /// How far the first read is, of 1; none once it ended.
    pub first_read: Option<f64>,
    /// When the last pass that read to the end began.
    #[ts(type = "string | null")]
    pub last_pass: Option<DateTime<Utc>>,
    /// Since when passes fail, and why the last one did.
    pub failing: Option<Failing>,
    /// Lines left out for now, to be asked for again.
    #[ts(type = "number")]
    pub left: u64,
    /// The parameters whose values are refused.
    pub refused: Vec<String>,
}

/// What fails.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Failing {
    /// Since when.
    #[ts(type = "string")]
    pub since: DateTime<Utc>,
    /// Why, the last time.
    pub why: String,
}

/// The page at `now`.
#[must_use]
pub fn system(held: &Held, now: DateTime<Utc>) -> System {
    let going = held.going();
    System {
        as_of: now,
        first_read: going.first_read,
        last_pass: going.last_pass,
        failing: going.failing.map(|(since, why)| Failing { since, why }),
        left: going.left,
        refused: held.params().refused.keys().cloned().collect(),
    }
}
