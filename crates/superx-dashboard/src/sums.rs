//! What several replies come to together.

use chrono::TimeDelta;

use crate::size::Scale;
use crate::work::Worked;

/// One number of tokens: as counted, and in one size.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Both {
    /// As counted.
    pub n: u64,
    /// In one size, of the models that have a size; none when none has.
    pub one: Option<f64>,
    /// The models without a size that it leaves out, each by its bit.
    pub without: u64,
}

impl Both {
    /// Adds `n` tokens of a reply whose tokens are `scale` against the one
    /// size.
    pub fn add(&mut self, n: u64, scale: Scale) {
        self.n += n;
        match scale {
            Scale::By(by) => self.one = Some(self.one.unwrap_or(0.0) + n as f64 * by),
            Scale::Without(bit) => self.without |= bit,
        }
    }
}

/// Tokens in one size, of the models that have a size.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct InOne {
    /// The replies of those models.
    pub replies: u64,
    /// Written.
    pub written: f64,
    /// Of those, the thinking, where the lines say it.
    pub thinking: f64,
    /// Read.
    pub read: f64,
    /// Put into the store.
    pub stored: f64,
}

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
    /// The same tokens in one size, without those of models that have none.
    pub one: InOne,
    /// The models without a size among them, each by its bit.
    pub without: u64,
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
        match worked.scale {
            Scale::By(by) => {
                let thinking = tokens.thinking.map_or(0, |n| n.min(tokens.written));
                self.one.replies += 1;
                self.one.written += tokens.written as f64 * by;
                self.one.thinking += thinking as f64 * by;
                self.one.read += tokens.read() as f64 * by;
                self.one.stored += tokens.stored() as f64 * by;
            }
            Scale::Without(bit) => self.without |= bit,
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
        self.one.replies += other.one.replies;
        self.one.written += other.one.written;
        self.one.thinking += other.one.thinking;
        self.one.read += other.one.read;
        self.one.stored += other.one.stored;
        self.without |= other.without;
        self.model_time += other.model_time;
        self.command_time += other.command_time;
    }

    /// `n` of this sum's tokens, which are `one` in one size: none when no
    /// reply of it is of a model with a size.
    #[must_use]
    pub fn both(&self, n: u64, one: f64) -> Both {
        Both {
            n,
            one: (self.one.replies > 0).then_some(one),
            without: self.without,
        }
    }

    /// The tokens written.
    #[must_use]
    pub fn written_both(&self) -> Both {
        self.both(self.written, self.one.written)
    }

    /// Of those, the thinking.
    #[must_use]
    pub fn thinking_both(&self) -> Both {
        self.both(self.thinking, self.one.thinking)
    }

    /// Of those, the text and code: what was no thinking.
    #[must_use]
    pub fn text_both(&self) -> Both {
        let text = self.written.saturating_sub(self.thinking);
        self.both(text, (self.one.written - self.one.thinking).max(0.0))
    }

    /// The tokens read.
    #[must_use]
    pub fn read_both(&self) -> Both {
        self.both(self.read, self.one.read)
    }

    /// Of those, what was not put into the store: new and cached.
    #[must_use]
    pub fn reading_both(&self) -> Both {
        let reading = self.read.saturating_sub(self.stored);
        self.both(reading, (self.one.read - self.one.stored).max(0.0))
    }

    /// The tokens put into the store.
    #[must_use]
    pub fn stored_both(&self) -> Both {
        self.both(self.stored, self.one.stored)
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
