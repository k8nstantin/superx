//! The loops of the process: each looks at one source, turn after turn, until
//! a stop. None waits for another.
//!
//! The reading of the database has its waits from its passes. Git, GitHub and
//! the adapters turn as often, and each turn asks what is due by then; when a
//! repository or an adapter is due is its own, after its own failures.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use tokio::sync::watch;

pub mod adapters;
pub mod hubs;
pub mod lines;
pub mod passes;
pub mod standings;

/// What time it is, as the loops are told it.
pub type Clock = Arc<dyn Fn() -> DateTime<Utc> + Send + Sync>;

/// One source.
#[async_trait]
pub trait Look: Send {
    /// One turn, begun at `now`: the wait after it. Dropped, as at a stop, it
    /// loses nothing that would have to be told.
    async fn turn(&mut self, now: DateTime<Utc>) -> Duration;
}

/// Turn after turn, with the wait after each, until `stop`. A stop ends a turn
/// where it is: its call is dropped, and its command is ended.
pub async fn run(mut look: Box<dyn Look>, clock: Clock, mut stop: watch::Receiver<bool>) {
    let turning = async {
        // bounded-by: the stop, before which this is dropped.
        loop {
            let wait = look.turn(clock()).await;
            tokio::time::sleep(wait).await;
        }
    };
    unless_stopped(&mut stop, turning).await;
}

/// `step`, unless a stop comes first: then `None`. The stop is looked at
/// first, so that nothing of `step` is begun once it is there.
pub async fn unless_stopped<T>(
    stop: &mut watch::Receiver<bool>,
    step: impl std::future::Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        _ = stop.wait_for(|stopped| *stopped) => None,
        out = step => Some(out),
    }
}
