//! One pass (spec steps 8 and 9): the parameters and the switch read, every
//! transcript found tried in turn, and what happens to one that failed.
//!
//! What the adapter knows of each transcript it holds in memory and reads
//! from the database once, the first time it sees that transcript. A pass
//! in which nothing grew makes the calls every pass makes (the parameters
//! and the switch) and no other.
//!
//! One transcript failing ends its read for this pass, is recorded once as
//! `capture_error`, and is not tried again before a wait that grows while
//! it keeps failing. One try of one transcript is [`crate::follow`].

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use superx_kernel::types::{RecordId, Value};
use tokio::sync::watch;

use crate::follow::{self, Held, On, Took, CAPTURE_ERROR};
use crate::params::{self, Params};
use crate::report::{self, Outcome, Report};
use crate::store::Store;
use crate::transcript::{self, Transcript};
use crate::{registry, within, Error, Result, AGENT_NAME};

/// The least wait there is but the catch-up pause: the code rules'
/// min-retry-secs, a bound and not a tunable. The loop's waits use it too.
pub const MIN_WAIT: Duration = Duration::from_secs(1); // skill-allow: §9-duration — specs/rules/code.xml min-retry-secs, a floor not a policy

/// The wait before the next try of what failed (spec step 9): the poll,
/// never less than a second, after the first failure; twice the wait before
/// after each further one; never more than `attr_antigravity_retry_max_secs`.
#[must_use]
pub fn retry_wait(before: Option<Duration>, p: &Params) -> Duration {
    let wait = before.map_or(Duration::from_secs(p.poll_secs), |w| w.saturating_mul(2));
    wait.min(Duration::from_secs(p.retry_max_secs))
        .max(MIN_WAIT)
}

/// When a failing transcript may be tried next, and the wait before.
struct Retry {
    next: Duration,
    wait: Duration,
}

/// The adapter's memory across passes. A new value is a restart.
pub struct Capture {
    entity: RecordId,
    agent: RecordId,
    params: Params,
    refused: BTreeMap<&'static str, Option<String>>,
    /// Whether a refused value stops capture (spec step 11).
    stopped_by_refusal: bool,
    held: BTreeMap<PathBuf, Held>,
    failing: BTreeMap<PathBuf, Retry>,
    in_flight: Option<String>,
}

impl Capture {
    /// What `run` does once when it starts, and a test before its first
    /// pass: registered and starting, the agent and the cursor type made.
    ///
    /// # Errors
    ///
    /// A call failed or ran past the fallback's time limit.
    pub async fn begin(store: &dyn Store) -> Result<Self> {
        let params = params::fallback(params::home().as_deref()).params;
        let limit = params.call_limit();
        let entity = registry::starting(store, limit).await?;
        let agent = within(limit, "making the agent", store.ensure_agent()).await?;
        within(limit, "making the cursor type", store.ensure_cursor_type()).await?;
        Ok(Self {
            entity,
            agent,
            params,
            refused: BTreeMap::new(),
            stopped_by_refusal: false,
            held: BTreeMap::new(),
            failing: BTreeMap::new(),
            in_flight: None,
        })
    }

    /// The adapter's registry entity.
    #[must_use]
    pub fn entity(&self) -> &RecordId {
        &self.entity
    }

    /// The parameters the last pass read; the fallbacks before one did.
    #[must_use]
    pub fn params(&self) -> &Params {
        &self.params
    }

    /// The conversation a pass was on when it last stopped short.
    #[must_use]
    pub fn in_flight(&self) -> Option<&str> {
        self.in_flight.as_deref()
    }

    /// One pass at `now`, a time its caller gives. A stop is honoured
    /// between transcripts and between lines: the lines written get their
    /// cursor first.
    ///
    /// # Errors
    ///
    /// The pass failed whole: the parameters, the switch or the list of
    /// transcripts could not be read. One transcript failing is no error of
    /// the pass; it is in the report.
    pub async fn pass(
        &mut self,
        store: &dyn Store,
        now: Duration,
        stop: &watch::Receiver<bool>,
    ) -> Result<Report> {
        self.read_params(store).await?;
        if !self.enabled(store).await? {
            return Ok(Report::of(Outcome::Disabled));
        }
        if self.params.poll_secs == 0 {
            return Ok(Report::of(Outcome::Paused));
        }
        if self.stopped_by_refusal {
            return Ok(Report::of(Outcome::Refused));
        }
        let root = self.params.root.clone();
        let listing = async {
            transcript::find(&root, &self.params.transcript)
                .await
                .map_err(|source| Error::Io {
                    path: root.clone(),
                    source,
                })
        };
        let found = within(self.params.call_limit(), "listing the transcripts", listing).await?;
        if found.is_empty() {
            report::log_none_found(&root);
        }
        let mut report = Report::of(Outcome::Ran);
        for t in &found {
            if *stop.borrow() {
                report.stopped = true;
                break;
            }
            if self.failing.get(&t.path).is_some_and(|r| now < r.next) {
                continue;
            }
            self.in_flight = Some(t.conversation.clone());
            let mut took = Took::default();
            let tried = self.transcript(store, t, stop, &mut took).await;
            self.in_flight = None;
            report.add(&took);
            match tried {
                Ok(()) => {
                    self.failing.remove(&t.path);
                }
                Err(e) => self.failed(store, t, &e, now, &mut report).await,
            }
        }
        Ok(report)
    }

    /// The parameters, a value of the wrong shape logged once when it first
    /// appears.
    async fn read_params(&mut self, store: &dyn Store) -> Result<()> {
        let resolved = params::resolve(store, &self.entity, self.params.call_limit()).await?;
        for s in resolved.refused() {
            if self.refused.get(s.name) != Some(&s.given) {
                report::log_refused(s);
            }
        }
        self.refused = resolved
            .refused()
            .map(|s| (s.name, s.given.clone()))
            .collect();
        self.stopped_by_refusal = resolved.stopped_by().next().is_some();
        self.params = resolved.params;
        Ok(())
    }

    /// The operator's switch, read by the registry entity, as the kernel's
    /// `module_status` reads it: no value is enabled.
    async fn enabled(&self, store: &dyn Store) -> Result<bool> {
        let state = within(
            self.params.call_limit(),
            "reading the switch",
            store.switch(&self.entity),
        )
        .await?;
        let Some(state) = state else { return Ok(true) };
        let value = if let Value::Object(o) = &state {
            o.get("value")
        } else {
            None
        };
        let text = value.and_then(|v| {
            if let Value::String(s) = v {
                Some(s.as_str())
            } else {
                None
            }
        });
        match text {
            Some("enabled") => Ok(true),
            Some("disabled") => Ok(false),
            Some(_) | None => Err(Error::Corrupt(format!(
                "the switch holds neither enabled nor disabled: {state:?}"
            ))),
        }
    }

    /// One transcript's try; what it wrote is in `took`, a failed try's
    /// included.
    async fn transcript(
        &mut self,
        store: &dyn Store,
        t: &Transcript,
        stop: &watch::Receiver<bool>,
        took: &mut Took,
    ) -> Result<()> {
        let size = match &t.look {
            Ok(size) => *size,
            Err(e) => {
                return Err(Error::Io {
                    path: t.path.clone(),
                    source: std::io::Error::new(e.kind(), e.to_string()),
                })
            }
        };
        let on = On {
            store,
            params: &self.params,
            agent: &self.agent,
            t,
        };
        if !self.held.contains_key(&t.path) {
            let held = follow::first_sight(&on).await?;
            self.held.insert(t.path.clone(), held);
        }
        let Some(held) = self.held.get_mut(&t.path) else {
            return Ok(());
        };
        follow::read_on(&on, held, size, stop, took).await
    }

    /// A failed try: logged, recorded once, and waited on before the next.
    async fn failed(
        &mut self,
        store: &dyn Store,
        t: &Transcript,
        e: &Error,
        now: Duration,
        report: &mut Report,
    ) {
        report.failed += 1;
        let before = self.failing.remove(&t.path).map(|r| r.wait);
        let retry_in_secs = if let Error::LineTooLong { .. } = e {
            None
        } else {
            let wait = retry_wait(before, &self.params);
            self.failing.insert(
                t.path.clone(),
                Retry {
                    next: now.saturating_add(wait),
                    wait,
                },
            );
            Some(wait.as_secs())
        };
        report::log_failed(t, e, retry_in_secs);
        let subject = self.held.get(&t.path).map_or(&self.agent, |h| &h.session);
        let payload = follow::object([
            (
                "source",
                Value::String(format!("{AGENT_NAME}/{}", t.conversation)),
            ),
            ("error", Value::String(e.to_string())),
        ]);
        let recorded = within(
            self.params.call_limit(),
            "recording a failed transcript",
            store.event(CAPTURE_ERROR, payload, subject, &self.agent),
        )
        .await;
        if let Err(not) = recorded {
            report::log_unrecorded(t, &not);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test's expected wait, in seconds.
    fn secs(n: u64) -> Duration {
        Duration::from_secs(n) // skill-allow: §9-duration — a test's expected wait, not a policy
    }

    fn p(poll_secs: u64, retry_max_secs: u64) -> Params {
        Params {
            poll_secs,
            retry_max_secs,
            ..params::fallback(None).params
        }
    }

    #[test]
    fn a_failure_waits_the_poll_then_twice_as_long_each_time_up_to_the_most() {
        assert_eq!(retry_wait(None, &p(5, 300)), secs(5));
        assert_eq!(retry_wait(Some(secs(5)), &p(5, 300)), secs(10));
        assert_eq!(
            retry_wait(Some(secs(160)), &p(5, 300)),
            secs(300),
            "never more than the most"
        );
        assert_eq!(retry_wait(Some(secs(300)), &p(5, 300)), secs(300));
        assert_eq!(
            retry_wait(Some(Duration::MAX), &p(5, 300)),
            secs(300),
            "no overflow"
        );
    }

    #[test]
    fn a_failure_never_waits_less_than_a_second() {
        assert_eq!(
            retry_wait(None, &p(0, 300)),
            secs(1),
            "paused, a failure still waits a second"
        );
        assert_eq!(retry_wait(Some(Duration::ZERO), &p(0, 300)), secs(1));
        assert_eq!(retry_wait(None, &p(5, 1)), secs(1), "the most is the most");
    }
}
