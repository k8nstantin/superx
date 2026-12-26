//! A number as the pages show it: short, and whole for the hover. Written here
//! and nowhere else, so that one number reads the same everywhere.

use chrono::{DateTime, TimeDelta, Utc};
use serde::Serialize;
use ts_rs::TS;

use crate::time::Zone;

/// A number, short and whole.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Amount {
    /// The number itself, for the length of a bar.
    pub n: f64,
    /// As it is shown.
    pub short: String,
    /// With every digit.
    pub whole: String,
}

/// The moment an answer is of, on the clock on the wall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    /// The moment.
    pub now: DateTime<Utc>,
    /// The clock.
    pub zone: Zone,
}

/// A time as it is spoken of at `now`: `18:59 today`, `17:22 yesterday`,
/// `24 December`.
#[must_use]
pub fn when(at: DateTime<Utc>, now: DateTime<Utc>, zone: Zone) -> String {
    let (wall, day, today) = (zone.wall(at), zone.day(at), zone.day(now));
    if day == today {
        format!("{} today", wall.format("%H:%M"))
    } else if Some(day) == today.pred_opt() {
        format!("{} yesterday", wall.format("%H:%M"))
    } else {
        wall.format("%-d %B").to_string()
    }
}

/// A whole number with its thousands parted.
#[must_use]
pub fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut parted = String::new();
    for (place, digit) in digits.chars().enumerate() {
        if place > 0 && (digits.len() - place).is_multiple_of(3) {
            parted.push(',');
        }
        parted.push(digit);
    }
    parted
}

/// A number of lines more or less: `+26,918`, `0`, `-3`.
#[must_use]
pub fn change(n: i64) -> String {
    let sign = match n {
        1.. => "+",
        0 => "",
        i64::MIN..0 => "-",
    };
    format!("{sign}{}", count(n.unsigned_abs()))
}

/// `1 session`, `3 sessions`.
#[must_use]
pub fn many(n: u64, one: &str, more: &str) -> String {
    format!("{} {}", count(n), if n == 1 { one } else { more })
}

/// Tokens: 987, 1.2k, 12k, 1.2M.
#[must_use]
pub fn tokens(n: u64) -> String {
    let n = n as f64;
    // Each step begins where the one before would round to it.
    if n < 999.5 {
        format!("{n:.0}")
    } else if n < 9_950.0 {
        format!("{:.1}k", n / 1e3)
    } else if n < 999_500.0 {
        format!("{:.0}k", n / 1e3)
    } else {
        format!("{:.1}M", n / 1e6)
    }
}

/// An estimated cost: $0.05, $4.0, $47, $1,042.
#[must_use]
pub fn cost(usd: f64) -> String {
    if usd < 0.095 {
        format!("${usd:.2}")
    } else if usd < 9.95 {
        format!("${usd:.1}")
    } else {
        format!("${}", count(whole(usd)))
    }
}

/// `n`, which is not negative, to the nearest whole number.
fn whole(n: f64) -> u64 {
    // A float has no checked way to a whole number; its text has.
    format!("{:.0}", n.max(0.0)).parse().unwrap_or(u64::MAX)
}

/// A time: 12 s, 34 min, 2.5 h.
#[must_use]
pub fn time(span: TimeDelta) -> String {
    let secs = span.as_seconds_f64().max(0.0);
    if secs < 59.5 {
        format!("{secs:.0} s")
    } else if secs < 59.5 * 60.0 {
        format!("{:.0} min", secs / 60.0)
    } else {
        format!("{:.1} h", secs / 3600.0)
    }
}

/// A time with nothing left out: `1 h 23 min 4 s`.
#[must_use]
pub fn whole_time(span: TimeDelta) -> String {
    let secs = whole(span.as_seconds_f64());
    let (hours, minutes, secs) = (secs / 3600, secs / 60 % 60, secs % 60);
    match (hours, minutes) {
        (0, 0) => format!("{secs} s"),
        (0, _) => format!("{minutes} min {secs} s"),
        (_, _) => format!("{hours} h {minutes} min {secs} s"),
    }
}

/// A share of 1, in percent: 0.4%, 12%. One of nothing is none.
#[must_use]
pub fn percent(share: f64) -> String {
    let percent = share * 100.0;
    if percent > 0.0 && percent < 9.95 {
        format!("{percent:.1}%")
    } else {
        format!("{percent:.0}%")
    }
}

impl Amount {
    /// An amount of tokens.
    #[must_use]
    pub fn tokens(n: u64) -> Self {
        Self {
            n: n as f64,
            short: tokens(n),
            whole: format!("{} tokens", count(n)),
        }
    }

    /// An estimated cost.
    #[must_use]
    pub fn cost(usd: f64) -> Self {
        Self {
            n: usd,
            short: cost(usd),
            whole: format!("estimated cost ${usd:.2}"),
        }
    }

    /// A time.
    #[must_use]
    pub fn time(span: TimeDelta) -> Self {
        Self {
            n: span.as_seconds_f64(),
            short: time(span),
            whole: whole_time(span),
        }
    }

    /// A count of things.
    #[must_use]
    pub fn count(n: u64) -> Self {
        Self {
            n: n as f64,
            short: count(n),
            whole: count(n),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_costs_and_times_as_the_pages_show_them() {
        let shown = [
            0,
            987,
            999,
            1_000,
            1_234,
            9_949,
            9_950,
            12_345,
            999_499,
            999_500,
            1_234_567,
            226_400_000,
        ];
        let expected = [
            "0", "987", "999", "1.0k", "1.2k", "9.9k", "10k", "12k", "999k", "1.0M", "1.2M",
            "226.4M",
        ];
        assert_eq!(shown.map(tokens), expected);
        let costs = [0.0, 0.05, 0.1, 4.0, 9.94, 9.95, 47.4, 1042.2].map(cost);
        assert_eq!(
            costs,
            ["$0.00", "$0.05", "$0.1", "$4.0", "$9.9", "$10", "$47", "$1,042"]
        );
        let times = [0, 12, 59, 60, 2040, 3569, 3570, 9000].map(|s| time(TimeDelta::seconds(s)));
        assert_eq!(
            times,
            ["0 s", "12 s", "59 s", "1 min", "34 min", "59 min", "1.0 h", "2.5 h"]
        );
        assert_eq!(whole_time(TimeDelta::seconds(4984)), "1 h 23 min 4 s");
        assert_eq!(whole_time(TimeDelta::seconds(64)), "1 min 4 s");
        assert_eq!(
            [0.0, 0.014, 0.0995, 0.55, 1.0].map(percent),
            ["0%", "1.4%", "10%", "55%", "100%"]
        );
        assert_eq!(
            [0, 999, 1000, 1_234_567].map(count),
            ["0", "999", "1,000", "1,234,567"]
        );
        assert_eq!([26_918, 0, -3].map(change), ["+26,918", "0", "-3"]);
        assert_eq!(
            (many(1, "turn", "turns"), many(2, "turn", "turns")),
            ("1 turn".into(), "2 turns".into())
        );
    }
}
