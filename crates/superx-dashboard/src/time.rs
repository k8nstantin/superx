//! Days, hours and pauses: what a time is on this Mac's own clock.

use chrono::{
    DateTime, Days, FixedOffset, Local, NaiveDate, NaiveDateTime, Offset, TimeDelta, TimeZone,
    Timelike, Utc,
};

/// The clock on the wall a day is counted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// This Mac's own, its changes over the year among them.
    Here,
    /// A fixed one, as a test gives it.
    Fixed(FixedOffset),
}

impl Zone {
    /// What the clock on the wall shows at `at`.
    #[must_use]
    pub fn wall(self, at: DateTime<Utc>) -> NaiveDateTime {
        match self {
            Self::Here => at.with_timezone(&Local).naive_local(),
            Self::Fixed(zone) => at.with_timezone(&zone).naive_local(),
        }
    }

    /// How far that clock is from UTC at `at`.
    #[must_use]
    pub fn offset(self, at: DateTime<Utc>) -> FixedOffset {
        match self {
            Self::Here => at.with_timezone(&Local).offset().fix(),
            Self::Fixed(zone) => zone,
        }
    }

    /// The day `at` is in.
    #[must_use]
    pub fn day(self, at: DateTime<Utc>) -> NaiveDate {
        self.wall(at).date()
    }

    /// The hour of the day `at` is in, 0 to 23.
    #[must_use]
    pub fn hour(self, at: DateTime<Utc>) -> u32 {
        self.wall(at).hour()
    }

    /// The first moment of `day`. On a day whose midnight the clock skips, the
    /// first there is after it.
    #[must_use]
    pub fn start_of(self, day: NaiveDate) -> DateTime<Utc> {
        let midnight = day.and_time(chrono::NaiveTime::MIN);
        let first = |hours: i64| {
            let wall = midnight + TimeDelta::hours(hours);
            match self {
                Self::Here => Local
                    .from_local_datetime(&wall)
                    .earliest()
                    .map(|at| at.to_utc()),
                Self::Fixed(zone) => zone
                    .from_local_datetime(&wall)
                    .earliest()
                    .map(|at| at.to_utc()),
            }
        };
        first(0)
            .or_else(|| first(1))
            .unwrap_or_else(|| midnight.and_utc())
    }
}

/// The `count` days that end with the one `at` is in, the oldest first.
#[must_use]
pub fn last_days(zone: Zone, at: DateTime<Utc>, count: u64) -> Vec<NaiveDate> {
    let today = zone.day(at);
    (0..count)
        .rev()
        .filter_map(|back| today.checked_sub_days(Days::new(back)))
        .collect()
}

/// The first moment of the day `days` days before the one `now` is in: from
/// when on lines and landings are read.
#[must_use]
pub fn window(zone: Zone, now: DateTime<Utc>, days: u32) -> DateTime<Utc> {
    let today = zone.day(now);
    let first = today.checked_sub_days(Days::new(u64::from(days)));
    zone.start_of(first.unwrap_or(today))
}

/// `times`, which are in order, parted where two are more than `pause` apart:
/// the first and the last of each part.
#[must_use]
pub fn sittings(
    times: impl IntoIterator<Item = DateTime<Utc>>,
    pause: TimeDelta,
) -> Vec<(DateTime<Utc>, DateTime<Utc>)> {
    let mut parts: Vec<(DateTime<Utc>, DateTime<Utc>)> = Vec::new();
    for at in times {
        match parts.last_mut() {
            Some((_, last)) if at - *last <= pause => *last = at,
            Some(_) | None => parts.push((at, at)),
        }
    }
    parts
}

/// The middle value of `values`, the lower one of two; none of none.
#[must_use]
pub fn middle(mut values: Vec<f64>) -> Option<f64> {
    values.sort_by(f64::total_cmp);
    let at = values.len().checked_sub(1)? / 2;
    values.get(at).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().expect("a time")
    }

    fn west() -> Zone {
        Zone::Fixed(FixedOffset::west_opt(4 * 3600).expect("a zone"))
    }

    #[test]
    fn a_day_is_the_one_on_the_wall_and_begins_at_its_midnight() {
        let late = at("2026-12-26T03:59:59Z");
        assert_eq!(west().day(late).to_string(), "2026-12-25");
        assert_eq!(west().hour(late), 23);
        let day = west().day(at("2026-12-26T04:00:00Z"));
        assert_eq!(west().start_of(day), at("2026-12-26T04:00:00Z"));
        let days = last_days(west(), late, 3);
        let days: Vec<String> = days.iter().map(ToString::to_string).collect();
        assert_eq!(days, ["2026-12-23", "2026-12-24", "2026-12-25"]);
        assert_eq!(Zone::Here.day(Zone::Here.start_of(day)), day);
    }

    #[test]
    fn a_sitting_ends_at_a_pause_longer_than_the_one_given() {
        let half_hour = TimeDelta::seconds(1800);
        let times = ["10:00:00", "10:30:00", "11:00:01", "11:10:00"]
            .map(|t| at(&format!("2026-12-26T{t}Z")));
        assert_eq!(
            sittings(times, half_hour),
            [(times[0], times[1]), (times[2], times[3])]
        );
        assert!(sittings([], half_hour).is_empty());
    }

    #[test]
    fn the_middle_value_is_one_of_the_values() {
        assert_eq!(middle(vec![3.0, 1.0, 2.0]), Some(2.0));
        assert_eq!(middle(vec![4.0, 1.0, 2.0, 3.0]), Some(2.0));
        assert_eq!(middle(Vec::new()), None);
    }
}
