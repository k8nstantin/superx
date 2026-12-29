//! The first read of a start: how far it is, and what the log says of it.

use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use superx_jeffe::Lines;
use tokio::time::Instant;

use crate::batches::Wanted;
use crate::MODULE_NAME;

/// How much a pass, or the first read, has read.
#[derive(Debug, Clone, Copy, Default)]
pub struct Amount {
    /// Rows met.
    pub rows: u64,
    /// Texts asked for.
    pub texts: u64,
    /// Their characters.
    pub chars: u64,
}

impl Amount {
    /// Counts the texts of a batch.
    pub fn add(&mut self, batch: &[Wanted]) {
        self.texts += crate::len64(batch.len());
        self.chars += batch.iter().map(|wanted| wanted.chars).sum::<u64>();
    }
}

/// The first read, until it ends.
#[derive(Debug)]
pub struct First {
    began: Instant,
    /// How much it has read.
    pub amount: Amount,
    since: Option<DateTime<Utc>>,
    tenths: u32,
}

impl First {
    /// One that begins now.
    #[must_use]
    pub fn new() -> Self {
        Self {
            began: Instant::now(),
            amount: Amount::default(),
            since: None,
            tenths: 0,
        }
    }

    /// When the first row it met was written, `oldest` being the first of the
    /// page just read.
    pub fn since(&mut self, oldest: DateTime<Utc>) -> DateTime<Utc> {
        *self.since.get_or_insert(oldest)
    }

    /// Says in the log that another tenth is read, when one is.
    pub fn log_tenth(&mut self, far: f64, days: u32) {
        if far * 10.0 >= f64::from(self.tenths + 1) {
            self.tenths += 1;
            log_first(days, self.tenths * 10, self.amount, self.began.elapsed());
        }
    }

    /// Says in the log that it ended.
    pub fn log_end(&self, days: u32) {
        log_first_end(days, self.amount, self.began.elapsed());
    }
}

impl Default for First {
    fn default() -> Self {
        Self::new()
    }
}

/// How far the first read is, of 1, once a row of `lines` written at `at` is
/// read: each table is half of it, and is as far as that time is in `window`.
#[must_use]
pub fn how_far(lines: Lines, at: DateTime<Utc>, window: (DateTime<Utc>, DateTime<Utc>)) -> f64 {
    let (from, now) = window;
    let secs = |span: TimeDelta| span.as_seconds_f64().max(0.0);
    let share = (secs(at - from) / secs(now - from).max(1.0)).min(1.0) / 2.0;
    match lines {
        Lines::Message => share,
        Lines::Event => 0.5 + share,
    }
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_first(days: u32, percent: u32, amount: Amount, elapsed: Duration) {
    tracing::info!(target: MODULE_NAME, days, percent, rows = amount.rows, texts = amount.texts, characters = amount.chars, elapsed_ms = elapsed.as_millis(), "the first read goes on");
}

fn log_first_end(days: u32, amount: Amount, elapsed: Duration) {
    tracing::info!(target: MODULE_NAME, days, rows = amount.rows, texts = amount.texts, characters = amount.chars, elapsed_ms = elapsed.as_millis(), "the first read ended");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::at;

    #[test]
    fn each_table_is_half_of_the_first_read() {
        let window = (at(0), at(100));
        assert_eq!(how_far(Lines::Message, at(50), window), 0.25);
        assert_eq!(how_far(Lines::Event, at(50), window), 0.75);
        assert_eq!(how_far(Lines::Event, at(900), window), 1.0);
        assert_eq!(how_far(Lines::Message, at(-5), window), 0.0);
        assert_eq!(how_far(Lines::Message, at(0), (at(0), at(0))), 0.0);
    }

    #[test]
    fn how_far_it_is_counts_from_the_first_row_it_met() {
        let mut first = First::new();
        assert_eq!(first.since(at(100)), at(100));
        assert_eq!(first.since(at(500)), at(100));
    }
}
