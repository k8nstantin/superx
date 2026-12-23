//! Keeps the search words (#606): everything captured noted once, then the
//! newest rows, again and again until the module stops (M0). What fails is
//! tried ever more rarely.

use std::sync::Arc;
use std::time::{Duration, Instant};

use superx_kernel::supervise::CancelToken;

use crate::reads::Reads;
use crate::words::Words;

/// How often the newest rows are noted.
const POLL_SECS: u64 = 5; // skill-allow: §9-const — read-path bound, not a policy tunable

/// The most times the wait doubles while noting keeps failing: 64 times the
/// usual one, some minutes.
const MOST_DOUBLINGS: u32 = 6; // skill-allow: §9-const — read-path bound, not a policy tunable

/// How the keeper paces itself, read once, when it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pace {
    /// Between two readings of the newest rows. A row not noted yet is read
    /// by every search, so this moves its cost, never what it finds.
    pub poll: Duration,
    /// Between two pages of one reading: capture writes to the same database.
    pub pause: Duration,
}

impl Pace {
    /// The usual poll, with a `pause` between pages.
    pub(crate) fn every_poll(pause: Duration) -> Self {
        Self { poll: Duration::from_secs(POLL_SECS), pause }
    }

    /// How long until new rows are noted again, after `failures` in a row.
    fn wait(self, failures: u32) -> Duration {
        self.poll.saturating_mul(2_u32.saturating_pow(failures.min(MOST_DOUBLINGS)))
    }
}

/// Note what is captured, every [`Pace::poll`], until `stop`. Begun once
/// `ready` says so: the pages answered from the tally do not wait for this.
pub(crate) async fn keep<R: Reads>(reads: R, words: Arc<Words>, pace: Pace, ready: impl Fn() -> bool + Send, stop: CancelToken) {
    let reading = async {
        let mut failures = 0_u32;
        let mut noted = false;
        // bounded-by: the module's stop, below; every turn waits.
        loop {
            tokio::time::sleep(pace.wait(failures)).await;
            if !ready() {
                continue;
            }
            let started = Instant::now();
            match words.read_on(&reads, pace.pause).await {
                Ok(()) => {
                    if !noted || failures > 0 {
                        let size = words.size();
                        tracing::info!(
                            target: "ui", runs = size.runs, bytes = size.bytes, after_failures = failures,
                            elapsed = ?started.elapsed(), "search words noted"
                        );
                    }
                    (noted, failures) = (true, 0);
                }
                Err(e) => {
                    failures = failures.saturating_add(1);
                    tracing::warn!(
                        target: "ui", error = %e, failures, retry_in = ?pace.wait(failures),
                        "the search words could not be read on; a search reads the rows they lack"
                    );
                }
            }
        }
    };
    tokio::select! {
        () = stop.cancelled() => tracing::info!(target: "ui", "search words stopped"),
        () = reading => {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use superx_kernel::types::{RecordId, Uuid, Value};
    use superx_kernel::{Kernel, KernelError, MessageRecord, Result};
    use tokio::time::Instant as Clock;

    use super::*;
    use crate::activity::Before;
    use crate::api::SseEvent;
    use crate::reads::{Asked, Read};

        fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    /// A database that is down, or never answers: when each page was asked
    /// for.
    #[derive(Clone)]
    struct Down {
        asked: Arc<Mutex<Vec<Clock>>>,
        answers: bool,
    }

    impl Reads for Down {
        fn limit(&self, _read: Read) -> Option<Duration> {
            None
        }

        async fn page(&self, _sql: &str, _from: Uuid, _limit: i64) -> Result<Vec<Value>> {
            self.asked.lock().expect("asked").push(Clock::now());
            if self.answers {
                return Err(KernelError::Module("down".to_string()));
            }
            std::future::pending().await
        }

        async fn long_texts(&self, _sql: &str, _ids: &[RecordId]) -> Result<Vec<Value>> {
            Err(KernelError::Module("down".to_string()))
        }

        async fn matching(&self, _asked: &Asked<'_>) -> Result<Vec<Value>> {
            Err(KernelError::Module("down".to_string()))
        }

        async fn found(&self, _sql: &str, _ids: &[RecordId]) -> Result<Vec<Value>> {
            Err(KernelError::Module("down".to_string()))
        }

        async fn parsed(&self, rows: Vec<MessageRecord>) -> Result<Vec<MessageRecord>> {
            Ok(rows)
        }

        async fn everything(&self, _limit: u32, _before: Before, _word: &str) -> Result<Vec<SseEvent>> {
            Err(KernelError::Module("down".to_string()))
        }
    }

    /// A module's stop, and what asks for it: a kernel dropped is a stop.
    async fn stop() -> (Kernel, CancelToken) {
        let kernel = Kernel::from_db(surrealdb::engine::any::connect("mem://").await.expect("mem"));
        let token = kernel.module_token("ui");
        (kernel, token)
    }

    /// Noting that keeps failing is tried ever more rarely, up to a limit;
    /// nothing is read before it is ready.
    #[tokio::test]
    async fn noting_that_fails_is_tried_ever_more_rarely() {
        let (_kernel, token) = stop().await;
        tokio::time::pause();
        let down = Down { asked: Arc::default(), answers: true };
        let began = Clock::now();
        let ready = move || began.elapsed() > secs(12);
        let kept = keep(down.clone(), Arc::default(), Pace::every_poll(Duration::ZERO), ready, token);
        assert!(tokio::time::timeout(secs(1_300), kept).await.is_err(), "it goes on");
        let at: Vec<u64> = down.asked.lock().expect("asked").iter().map(|at| (*at - began).as_secs()).collect();
        assert_eq!(at, [15, 25, 45, 85, 165, 325, 645, 965, 1_285]);
    }

    /// The module's stop ends it while a read never answers.
    #[tokio::test]
    async fn a_stop_ends_it_whatever_a_read_does() {
        let (kernel, token) = stop().await;
        tokio::time::pause();
        let down = Down { asked: Arc::default(), answers: false };
        let kept = tokio::spawn(keep(down.clone(), Arc::default(), Pace::every_poll(Duration::ZERO), || true, token));
        tokio::time::sleep(secs(60)).await;
        assert_eq!(down.asked.lock().expect("asked").len(), 1, "asked, and waiting");
        assert!(!kept.is_finished());
        drop(kernel);
        tokio::time::timeout(secs(1), kept).await.expect("in time").expect("no crash");
    }
}
