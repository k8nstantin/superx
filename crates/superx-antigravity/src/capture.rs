//! One pass (spec steps 7, 8 and 9): its parameters and switch, which
//! transcripts are tried, and what happens to one that failed. What a try
//! does is [`crate::follow`]'s.
//!
//! What the adapter knows of each transcript it holds in memory and reads
//! from the database once, the first time it sees that transcript. A pass
//! in which nothing grew makes the calls every pass makes (the parameters
//! and the switch) and no other.
//!
//! Every call and every file read runs under `attr_antigravity_call_secs`.
//! One transcript failing ends its try for this pass, is recorded once as
//! `capture_error`, and is not tried again before a wait that grows while
//! it keeps failing.

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use superx_kernel::types::{RecordId, Value};
use superx_kernel::KernelError;
use tokio::sync::watch;

use crate::follow::{follow, object, Held, On};
use crate::params::{self, Params, Source};
use crate::report::{Outcome, Report};
use crate::store::Store;
use crate::transcript::{self, Pattern, Place};
use crate::{registry, session_name, within, Error, Result, ADAPTER_NAME};

/// The telemetry event of a failed try, as the kernel's engine records a
/// poll that failed.
pub const CAPTURE_ERROR: &str = "capture_error";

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

/// What a pass is doing, for the line that says it was abandoned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InFlight {
    /// Reading the parameters and the switch.
    Settings,
    /// Listing the transcripts.
    Listing,
    /// On one transcript.
    Transcript(Place),
}

/// What a pass is given by its caller, and what it captures.
struct Given<'a> {
    store: &'a dyn Store,
    source: &'a Source,
    now: Duration,
    stop: &'a watch::Receiver<bool>,
}

/// The adapter's memory across passes. A new value is a restart.
pub struct Capture {
    entity: RecordId,
    agent: RecordId,
    params: Params,
    /// The refused values already said, by parameter.
    refused: BTreeMap<&'static str, Option<String>>,
    /// Where the transcripts held were found: the root and the pattern.
    found_by: Option<(PathBuf, Pattern)>,
    held: BTreeMap<PathBuf, Held>,
    failing: BTreeMap<PathBuf, Retry>,
    in_flight: Option<InFlight>,
}

impl Capture {
    /// What `run` does once when it starts, and a test before its first
    /// pass: registered and starting, the agent and the cursor type made.
    /// The kernel's own lookups by name, once.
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
            found_by: None,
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

    /// What a pass that was dropped before its end was doing.
    #[must_use]
    pub fn in_flight(&self) -> Option<&InFlight> {
        self.in_flight.as_ref()
    }

    /// One pass at `now`, a time its caller gives. A stop is honoured
    /// between transcripts and between lines: the lines written get their
    /// cursor first. Idle, it makes one call for each parameter and one for
    /// the switch.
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
        self.in_flight = Some(InFlight::Settings);
        let passed = self.pass_through(store, now, stop).await;
        self.in_flight = None;
        passed
    }

    async fn pass_through(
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
        let Some(source) = self.params.source.clone() else {
            return Ok(Report::of(Outcome::Refused));
        };
        self.note_where(&source);
        self.in_flight = Some(InFlight::Listing);
        let places = places(&source, self.params.call_limit()).await?;
        let given = Given {
            store,
            source: &source,
            now,
            stop,
        };
        let mut report = Report::of(Outcome::Ran);
        for place in &places {
            if *stop.borrow() {
                report.stopped = true;
                break;
            }
            self.one(&given, place, &mut report).await;
        }
        Ok(report)
    }

    /// When the root or the pattern is not the one of the pass before, a
    /// session's newest cursor may name another of its files: every one held
    /// is looked at again, one read by an index each, once.
    fn note_where(&mut self, source: &Source) {
        let now = (source.root.clone(), source.transcript.clone());
        if self.found_by.as_ref().is_some_and(|before| *before != now) {
            self.held.values_mut().for_each(Held::look_again);
        }
        self.found_by = Some(now);
    }

    /// The parameters, a value of the wrong shape logged once when it first
    /// appears.
    async fn read_params(&mut self, store: &dyn Store) -> Result<()> {
        let resolved = params::resolve(store, &self.entity, self.params.call_limit()).await?;
        for s in resolved.refused() {
            if self.refused.get(s.name) != Some(&s.given) {
                log_refused(s);
            }
        }
        self.refused = resolved
            .refused()
            .map(|s| (s.name, s.given.clone()))
            .collect();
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
        match value {
            Some(Value::String(s)) if s == "enabled" => Ok(true),
            Some(Value::String(s)) if s == "disabled" => Ok(false),
            Some(_) | None => Err(Error::Kernel(KernelError::Corrupt(
                "the adapter's switch holds neither enabled nor disabled".to_string(),
            ))),
        }
    }

    /// One place: left alone while its transcript waits, else tried.
    async fn one(&mut self, given: &Given<'_>, place: &Place, report: &mut Report) {
        if self.waits(place, given.now) {
            report.found += 1;
            return;
        }
        self.in_flight = Some(InFlight::Transcript(place.clone()));
        if let Err(e) = self.try_one(given, place, report).await {
            self.failed(given, place, &e, report).await;
        } else {
            self.failing.remove(&place.path);
        }
    }

    /// Whether the transcript at `place` is not looked at now: it waits for
    /// its next try, or at a line longer than the bound still in force.
    fn waits(&self, place: &Place, now: Duration) -> bool {
        self.failing.get(&place.path).is_some_and(|r| now < r.next)
            || self
                .held
                .get(&place.path)
                .is_some_and(|h| h.waits_at_a_long_line(self.params.line_bytes_max))
    }

    /// One try: its size, its session the first time it is seen, then what
    /// [`follow`] does. A place that holds no transcript is none.
    async fn try_one(
        &mut self,
        given: &Given<'_>,
        place: &Place,
        report: &mut Report,
    ) -> Result<()> {
        let limit = self.params.call_limit();
        let size = match size(&place.path, limit).await {
            Ok(None) => return Ok(()),
            Ok(Some(size)) => Ok(size),
            Err(e) => Err(e),
        };
        report.found += 1;
        let size = size?;
        let held = match self.held.entry(place.path.clone()) {
            Entry::Occupied(held) => held.into_mut(),
            Entry::Vacant(unseen) => {
                let file = place.path.to_string_lossy();
                let making = given
                    .store
                    .ensure_session(&self.agent, &place.conversation, &file);
                unseen.insert(Held::new(
                    within(limit, "making the session", making).await?,
                ))
            }
        };
        let on = On {
            store: given.store,
            params: &self.params,
            source: given.source,
            agent: &self.agent,
            place,
            stop: given.stop,
        };
        follow(&on, held, size, report).await
    }

    /// A failed try: logged, recorded once, and waited on before the next.
    /// One that met a line longer than the bound has no next try until the
    /// bound changes.
    async fn failed(&mut self, given: &Given<'_>, place: &Place, e: &Error, report: &mut Report) {
        report.failed += 1;
        let before = self.failing.remove(&place.path).map(|r| r.wait);
        if let Error::LineTooLong { .. } = e {
            log_too_long(place, e);
        } else {
            let wait = retry_wait(before, &self.params);
            let next = given.now.saturating_add(wait);
            self.failing
                .insert(place.path.clone(), Retry { next, wait });
            log_failed(place, e, wait);
        }
        let held = self.held.get(&place.path);
        let subject = held.map_or(&self.agent, Held::session);
        let source = session_name(&place.conversation);
        let payload = object([
            ("source", Value::String(source)),
            ("error", Value::String(e.to_string())),
        ]);
        let recorded = within(
            self.params.call_limit(),
            "recording a failed transcript",
            given
                .store
                .event(CAPTURE_ERROR, payload, subject, &self.agent),
        )
        .await;
        match recorded {
            Ok(()) => report.events += 1,
            Err(not) => log_unrecorded(place, &not),
        }
    }
}

/// Every place a transcript of `source` would be, inside `limit`.
///
/// # Errors
///
/// The folder they are in cannot be listed, or not inside `limit`.
pub(crate) async fn places(source: &Source, limit: Duration) -> Result<Vec<Place>> {
    let listing = async {
        let places = transcript::places(&source.root, &source.transcript).await;
        places.map_err(|e| Error::Io {
            path: source.root.clone(),
            source: e,
        })
    };
    within(limit, "listing the transcripts", listing).await
}

/// The size of the transcript at `path`, looked at inside `limit`; none
/// when there is none.
///
/// # Errors
///
/// It cannot be looked at, or not inside `limit`.
pub(crate) async fn size(path: &Path, limit: Duration) -> Result<Option<u64>> {
    let looking = async {
        let size = transcript::size(path).await;
        size.map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })
    };
    within(limit, "looking at a transcript", looking).await
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_refused(s: &params::Setting) {
    tracing::warn!(target: ADAPTER_NAME, parameter = s.name, wanted = s.wanted, stops_capture = s.stops, "a parameter's value of the wrong shape is refused");
}

fn log_failed(place: &Place, e: &Error, wait: Duration) {
    tracing::warn!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), error = %e, retry_in_secs = wait.as_secs(), "a transcript failed; it is tried again after retry_in_secs");
}

fn log_too_long(place: &Place, e: &Error) {
    tracing::warn!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), error = %e, parameter = params::LINE_BYTES_PARAM, "a transcript waits at a line longer than the parameter allows, until the parameter changes");
}

fn log_unrecorded(place: &Place, e: &Error) {
    tracing::warn!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), error = %e, "a capture_error could not be written");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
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
