//! The spans of time a page can be asked for.

use chrono::{DateTime, TimeDelta, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::facts::Session;
use crate::work::{Work, Worked};

/// A span of time that ends now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub enum Range {
    /// The newest messages.
    #[serde(rename = "newest")]
    Newest,
    /// An hour.
    #[serde(rename = "1h")]
    Hour,
    /// Six hours.
    #[serde(rename = "6h")]
    SixHours,
    /// A day.
    #[serde(rename = "24h")]
    Day,
    /// Seven days.
    #[serde(rename = "7d")]
    Week,
    /// Thirty days.
    #[serde(rename = "30d")]
    Month,
    /// All that is held.
    #[serde(rename = "all")]
    All,
}

impl Range {
    /// Every one, in the order the page names them.
    pub const EVERY: [Self; 7] = [
        Self::Newest,
        Self::Hour,
        Self::SixHours,
        Self::Day,
        Self::Week,
        Self::Month,
        Self::All,
    ];

    /// Its name in an address.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Newest => "newest",
            Self::Hour => "1h",
            Self::SixHours => "6h",
            Self::Day => "24h",
            Self::Week => "7d",
            Self::Month => "30d",
            Self::All => "all",
        }
    }

    /// The one of this name; none when none has it.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::EVERY.into_iter().find(|range| range.name() == name)
    }

    /// How long it is; none for one that is not a length of time.
    fn long(self) -> Option<TimeDelta> {
        match self {
            Self::Hour => Some(TimeDelta::hours(1)),
            Self::SixHours => Some(TimeDelta::hours(6)),
            Self::Day => Some(TimeDelta::hours(24)),
            Self::Week => Some(TimeDelta::days(7)),
            Self::Month => Some(TimeDelta::days(30)),
            Self::Newest | Self::All => None,
        }
    }

    /// It in words: `last 24 hours`.
    #[must_use]
    pub fn said(self, work: &Work<'_>) -> String {
        match self {
            Self::Newest => format!("newest {} messages", work.params.newest_rows),
            Self::Hour => "last hour".to_string(),
            Self::SixHours => "last 6 hours".to_string(),
            Self::Day => "last 24 hours".to_string(),
            Self::Week => "last 7 days".to_string(),
            Self::Month => "last 30 days".to_string(),
            Self::All => {
                let since = work.zone.day(work.from).format("%-d %B %Y");
                format!("{}, since {since}", all(work))
            }
        }
    }

    /// Its first moment, never before the window of `work`.
    #[must_use]
    pub fn from(self, work: &Work<'_>) -> DateTime<Utc> {
        let from = match (self, self.long()) {
            (Self::Newest, _) => newest(work),
            (_, Some(long)) => Some(work.now - long),
            (_, None) => None,
        };
        from.map_or(work.from, |from| from.max(work.from))
    }
}

/// All that is held, in words: `all 30 days`.
#[must_use]
pub fn all(work: &Work<'_>) -> String {
    match work.days() {
        ..=1 => "the first day".to_string(),
        days => format!("all {days} days"),
    }
}

/// When the oldest of the newest messages was written; none when there are
/// fewer than are asked for.
fn newest(work: &Work<'_>) -> Option<DateTime<Utc>> {
    let mut times: Vec<(DateTime<Utc>, u64)> =
        work.replies.iter().map(|worked| (worked.at(), 1)).collect();
    for seen in &work.sessions {
        times.extend(seen.facts.messages.iter().map(|(at, n)| (*at, *n)));
    }
    times.sort_unstable_by_key(|(at, _)| std::cmp::Reverse(*at));
    let mut seen = 0_u64;
    let last = times.into_iter().find(|(_, n)| {
        seen = seen.saturating_add(*n);
        seen >= work.params.newest_rows
    });
    last.map(|(at, _)| at)
}

/// How many messages of a session there are from `from` on, a reply, whose
/// lines are many, counted once.
#[must_use]
pub fn messages(session: &Session, replies: &[&Worked<'_>], from: DateTime<Utc>) -> u64 {
    let others: u64 = session.messages.range(from..).map(|(_, n)| n).sum();
    others.saturating_add(crate::len64(replies.len()))
}

#[cfg(test)]
#[path = "tests/range.rs"]
mod tests;
