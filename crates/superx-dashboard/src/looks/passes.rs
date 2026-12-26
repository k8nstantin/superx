//! The passes over the database, and the waits between them.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use tokio::time::Instant;

use crate::first::Amount;
use crate::held::Held;
use crate::looks::Look;
use crate::read::Reading;
use crate::waits::{wait_after, Ended};
use crate::{Error, MODULE_NAME};

/// The reading, pass after pass.
pub struct Passes {
    reading: Reading,
    held: Arc<Held>,
    /// The wait after the pass before, when that one failed.
    before: Option<Duration>,
}

impl Passes {
    /// The passes of `reading`, which reads into `held`.
    #[must_use]
    pub fn new(reading: Reading, held: Arc<Held>) -> Self {
        Self {
            reading,
            held,
            before: None,
        }
    }
}

#[async_trait]
impl Look for Passes {
    async fn turn(&mut self, now: DateTime<Utc>) -> Duration {
        let began = Instant::now();
        let passed = self.reading.pass(now).await;
        let ended = if passed.is_ok() {
            Ended::Done
        } else {
            Ended::Failed
        };
        let pace = self.held.params().params.paces.passes;
        let wait = wait_after(ended, self.before, pace);
        self.before = passed.is_err().then_some(wait);
        match passed {
            Ok(amount) => log_pass(amount, began.elapsed()),
            Err(e) => log_failed(&e, wait),
        }
        wait
    }
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_pass(amount: Amount, elapsed: Duration) {
    tracing::debug!(target: MODULE_NAME, rows = amount.rows, texts = amount.texts, characters = amount.chars, elapsed_ms = elapsed.as_millis(), "pass");
}

fn log_failed(e: &Error, wait: Duration) {
    tracing::warn!(target: MODULE_NAME, error = %e.said(), retry_in_secs = wait.as_secs(), "a pass over the database failed: what it had read stays, and it goes on from there");
}
