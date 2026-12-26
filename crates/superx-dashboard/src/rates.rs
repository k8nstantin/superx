//! The table of models, and the estimated cost of a reply: what its tokens
//! would be at the public rates. It is not the bill.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};

use crate::facts::Tokens;

/// Dollars for a million tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rates {
    /// Sent and not in the store.
    pub r#in: f64,
    /// Written.
    pub out: f64,
    /// Read from the store.
    pub cached: f64,
}

/// The rates of a reply that read more than `tokens`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Over {
    /// More than this many tokens read.
    pub tokens: u64,
    /// Sent and not in the store.
    pub r#in: f64,
    /// Written.
    pub out: f64,
    /// Read from the store.
    pub cached: f64,
}

/// The rates that held before a day.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Until {
    /// The first day they no longer held, in UTC.
    pub day: NaiveDate,
    /// Sent and not in the store.
    pub r#in: f64,
    /// Written.
    pub out: f64,
    /// Read from the store.
    pub cached: f64,
}

/// One model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    /// The id the agents write.
    pub id: String,
    /// Its name on the pages.
    pub name: String,
    /// How many tokens its context takes, when that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    /// Sent and not in the store.
    pub r#in: f64,
    /// Written.
    pub out: f64,
    /// Read from the store.
    pub cached: f64,
    /// The rates of a reply that read much.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<Over>,
    /// The rates that held before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Until>,
    /// Its colour, `#RRGGBB`.
    pub colour: String,
    /// The model that could be tried in its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
}

/// What a store for an hour takes, of the rate of new tokens.
const STORED_HOUR: f64 = 2.0; // skill-allow: §9-const — the providers' rule for every model, not a rate of one
/// What a store for five minutes takes, of the rate of new tokens.
const STORED_FIVE: f64 = 1.25; // skill-allow: §9-const — the providers' rule for every model, not a rate of one

/// The estimated cost of a reply, by kind of token, in dollars.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cost {
    /// Putting into the store.
    pub storing: f64,
    /// Writing, without the thinking.
    pub writing: f64,
    /// Thinking.
    pub thinking: f64,
    /// Reading: new tokens and those from the store.
    pub reading: f64,
}

impl Cost {
    /// All of it.
    #[must_use]
    pub fn total(&self) -> f64 {
        self.storing + self.writing + self.thinking + self.reading
    }
}

impl std::ops::AddAssign for Cost {
    fn add_assign(&mut self, more: Self) {
        self.storing += more.storing;
        self.writing += more.writing;
        self.thinking += more.thinking;
        self.reading += more.reading;
    }
}

impl Model {
    /// Whether every rate, size and colour of the row can be one.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        let mut rates = vec![self.r#in, self.out, self.cached];
        rates.extend(self.over.iter().flat_map(|o| [o.r#in, o.out, o.cached]));
        rates.extend(self.until.iter().flat_map(|u| [u.r#in, u.out, u.cached]));
        let is_rate = |rate: &f64| rate.is_finite() && *rate >= 0.0;
        let digits = self.colour.strip_prefix('#').unwrap_or("");
        let is_colour = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
        rates.iter().all(is_rate)
            && is_colour
            && self.context != Some(0)
            && !self.id.is_empty()
            && !self.name.is_empty()
    }

    /// The rates that hold for a reply at `at` that read `read` tokens.
    #[must_use]
    pub fn rates(&self, at: DateTime<Utc>, read: u64) -> Rates {
        if let Some(until) = &self.until {
            if at < until.day.and_time(NaiveTime::MIN).and_utc() {
                return Rates {
                    r#in: until.r#in,
                    out: until.out,
                    cached: until.cached,
                };
            }
        }
        if let Some(over) = self.over.filter(|over| read > over.tokens) {
            return Rates {
                r#in: over.r#in,
                out: over.out,
                cached: over.cached,
            };
        }
        Rates {
            r#in: self.r#in,
            out: self.out,
            cached: self.cached,
        }
    }

    /// The estimated cost of a reply at `at` with these tokens.
    #[must_use]
    pub fn cost(&self, at: DateTime<Utc>, tokens: &Tokens) -> Cost {
        let rates = self.rates(at, tokens.read());
        // A rate is for a million tokens.
        let of = |count: u64, rate: f64| count as f64 * rate / 1e6;
        let thinking = tokens.thinking.unwrap_or(0).min(tokens.written);
        Cost {
            storing: of(tokens.stored_hour, rates.r#in * STORED_HOUR)
                + of(tokens.stored_five, rates.r#in * STORED_FIVE),
            writing: of(tokens.written - thinking, rates.out),
            thinking: of(thinking, rates.out),
            reading: of(tokens.new, rates.r#in) + of(tokens.cached, rates.cached),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(more: &str) -> Model {
        let text = format!(
            r##"{{"id":"m-1","name":"M 1","in":4,"out":20,"cached":0.2,"colour":"#8a63fe"{more}}}"##
        );
        serde_json::from_str(&text).expect("a row")
    }

    fn day(text: &str) -> DateTime<Utc> {
        format!("{text}Z").parse().expect("a day")
    }

    const TOKENS: Tokens = Tokens {
        new: 1_000_000,
        cached: 10_000_000,
        stored_hour: 500_000,
        stored_five: 200_000,
        written: 100_000,
        thinking: Some(40_000),
    };

    fn near(have: f64, want: f64) {
        assert!((have - want).abs() < 1e-9, "{have} is not {want}");
    }

    #[test]
    fn each_kind_of_token_costs_its_own_rate() {
        let cost = model("").cost(day("2026-12-26T00:00:00"), &TOKENS);
        near(cost.storing, 0.5 * 8.0 + 0.2 * 5.0);
        near(cost.writing, 0.06 * 20.0);
        near(cost.thinking, 0.04 * 20.0);
        near(cost.reading, 4.0 + 10.0 * 0.2);
        near(cost.total(), 5.0 + 2.0 + 6.0);
        let unsaid = Tokens {
            thinking: None,
            ..TOKENS
        };
        near(
            model("").cost(day("2026-12-26T00:00:00"), &unsaid).writing,
            2.0,
        );
    }

    #[test]
    fn a_reply_that_read_more_than_the_size_has_the_second_rates() {
        let m = model(r#","over":{"tokens":100,"in":8,"out":40,"cached":0.4}"#);
        let now = day("2026-12-26T00:00:00");
        near(m.rates(now, 100).out, 20.0);
        near(m.rates(now, 101).out, 40.0);
    }

    #[test]
    fn the_rates_change_at_the_first_moment_of_the_day() {
        let m = model(r#","until":{"day":"2026-12-01","in":2,"out":10,"cached":0.1}"#);
        near(m.rates(day("2026-11-30T23:59:59"), 0).out, 10.0);
        near(m.rates(day("2026-12-01T00:00:00"), 0).out, 20.0);
    }

    #[test]
    fn a_row_with_a_rate_below_nothing_or_no_colour_is_not_sound() {
        assert!(model("").is_sound());
        let with = |change: fn(&mut Model)| {
            let mut m = model("");
            change(&mut m);
            m.is_sound()
        };
        assert!(!with(|m| m.out = -1.0));
        assert!(!with(|m| m.colour = "blue".to_string()));
        assert!(!with(|m| m.context = Some(0)));
        assert!(!with(|m| m.id = String::new()));
    }
}
