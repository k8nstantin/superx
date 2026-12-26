//! What several replies come to together.

use chrono::TimeDelta;

use crate::rates::Cost;
use crate::work::Worked;

/// Replies added up.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Sum {
    /// How many there are.
    pub replies: u64,
    /// Tokens written.
    pub written: u64,
    /// Of those, the thinking, where the lines say it.
    pub thinking: u64,
    /// Tokens written by replies whose lines say the thinking.
    pub written_with_thinking: u64,
    /// Tokens read.
    pub read: u64,
    /// Tokens put into the store.
    pub stored: u64,
    /// The estimated cost, without that of models not in the table.
    pub cost: Cost,
    /// Tokens written and read by models not in the table.
    pub without_cost: u64,
    /// How long the models took.
    pub model_time: TimeDelta,
    /// How long the commands ran.
    pub command_time: TimeDelta,
}

impl Sum {
    /// The sum of `replies`.
    pub fn of<'a, 'b: 'a>(replies: impl IntoIterator<Item = &'a Worked<'b>>) -> Self {
        let mut sum = Self::default();
        for worked in replies {
            sum.add(worked);
        }
        sum
    }

    /// Adds a reply.
    pub fn add(&mut self, worked: &Worked<'_>) {
        let tokens = &worked.reply.piece.tokens;
        self.replies += 1;
        self.written += tokens.written;
        if let Some(thinking) = tokens.thinking {
            self.thinking += thinking.min(tokens.written);
            self.written_with_thinking += tokens.written;
        }
        self.read += tokens.read();
        self.stored += tokens.stored();
        match worked.cost {
            Some(cost) => self.cost += cost,
            None => self.without_cost += tokens.written + tokens.read(),
        }
        self.model_time += worked.model_time;
        self.command_time += worked.command_time;
    }

    /// Adds another sum.
    pub fn join(&mut self, other: &Self) {
        self.replies += other.replies;
        self.written += other.written;
        self.thinking += other.thinking;
        self.written_with_thinking += other.written_with_thinking;
        self.read += other.read;
        self.stored += other.stored;
        self.cost += other.cost;
        self.without_cost += other.without_cost;
        self.model_time += other.model_time;
        self.command_time += other.command_time;
    }

    /// Model time and command time.
    #[must_use]
    pub fn working_time(&self) -> TimeDelta {
        self.model_time + self.command_time
    }

    /// The share of the tokens written that was thinking; none when no line
    /// says it.
    #[must_use]
    pub fn thinking_share(&self) -> Option<f64> {
        share(self.thinking as f64, self.written_with_thinking as f64)
    }
}

/// `part` of `whole`, of 1; none of nothing.
#[must_use]
pub fn share(part: f64, whole: f64) -> Option<f64> {
    (whole > 0.0).then_some(part / whole)
}
