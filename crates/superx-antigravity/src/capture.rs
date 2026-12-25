//! One pass: its parameters, which transcripts are there, those seen for the
//! first time, which are tried, and what becomes of one that failed. What a
//! try does is [`crate::follow`]'s.
//!
//! What the adapter knows of each transcript it holds in memory. A pass in
//! which nothing grew makes one call, however many transcripts there are.
//!
//! A call that gets no answer ends the pass, and the next one begins on a new
//! connection. What failed is not tried again before a wait that grows while
//! it keeps failing; the others go on.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

use superx_jeffe::value::RecordId;
use superx_jeffe::{Kernel, SessionName};
use tokio::sync::watch;

use crate::follow::{follow, record_failure, Held, On};
use crate::names::Names;
use crate::params::{self, Params, Resolved, Setting, Source};
use crate::report::{Cut, Outcome, Report};
use crate::rows::{Reach, Saved};
use crate::transcript::{self, Pattern, Place};
use crate::waits::Waits;
use crate::{Error, Result, ADAPTER_NAME};

/// What a pass is doing, for the line that says it was abandoned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InFlight {
    /// Opening a new connection, or reading the parameters and the switch.
    Settings,
    /// Listing the transcripts and looking at their sizes.
    Listing,
    /// Asking for the sessions and the positions of new transcripts.
    FirstSights,
    /// On one transcript.
    Transcript(Place),
}

/// How far one transcript is captured, for status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// The transcript.
    pub place: Place,
    /// How far it is captured; none while that is not known.
    pub captured: Option<Reach>,
    /// Why its last try failed, and when it is tried again: none when it waits
    /// at a line too long.
    pub failed: Option<(String, Option<Duration>)>,
}

/// A place looked at: its size, none when only a batch kept is left of it.
struct Seen {
    place: Place,
    size: Option<u64>,
}

/// What a pass is given by its caller.
#[derive(Clone, Copy)]
struct Given<'a> {
    source: &'a Source,
    now: Duration,
    stop: &'a watch::Receiver<bool>,
}

impl<'a> Given<'a> {
    fn on(&self, kernel: &'a Kernel, names: &'a Names, params: &'a Params) -> On<'a> {
        On {
            kernel,
            cursor_type: &names.cursor_type,
            agent: &names.agent,
            params,
            source: self.source,
            stop: self.stop,
        }
    }

    fn is_stopped(&self) -> bool {
        *self.stop.borrow()
    }
}

/// The adapter's memory across passes. A new value is a restart.
pub struct Capture {
    kernel: Kernel,
    names: Names,
    /// Whether a call got no answer on the connection held.
    unanswered: bool,
    params: Params,
    settings: Vec<Setting>,
    /// The refused values already said, by parameter.
    refused: BTreeMap<&'static str, Option<String>>,
    /// Where the transcripts held were found: the root and the pattern.
    found_by: Option<(PathBuf, Pattern)>,
    held: BTreeMap<PathBuf, Held>,
    waits: Waits,
    in_flight: Option<InFlight>,
}

impl Capture {
    /// Nothing seen yet, over the connection and the names of a start.
    #[must_use]
    pub fn new(kernel: Kernel, names: Names) -> Self {
        let Resolved { params, settings } = params::fallback(params::home().as_deref());
        Self {
            kernel,
            names,
            unanswered: false,
            params,
            settings,
            refused: BTreeMap::new(),
            found_by: None,
            held: BTreeMap::new(),
            waits: Waits::default(),
            in_flight: None,
        }
    }

    /// The adapter's registry entity.
    #[must_use]
    pub fn entity(&self) -> &RecordId {
        &self.names.entity
    }

    /// The connection in use.
    #[must_use]
    pub fn kernel(&self) -> &Kernel {
        &self.kernel
    }

    /// The parameters the last pass read; the fallbacks before one did.
    #[must_use]
    pub fn params(&self) -> &Params {
        &self.params
    }

    /// How each parameter stood in the last pass.
    #[must_use]
    pub fn settings(&self) -> &[Setting] {
        &self.settings
    }

    /// What a pass that was dropped before its end was doing.
    #[must_use]
    pub fn in_flight(&self) -> Option<&InFlight> {
        self.in_flight.as_ref()
    }

    /// Every transcript seen, with how far it is captured and why it waits.
    #[must_use]
    pub fn progress(&self) -> Vec<Progress> {
        let of = |place: &Place| Progress {
            place: place.clone(),
            captured: self.held.get(&place.path).map(Held::progress),
            failed: self.waits.of(&place.path),
        };
        let unseen = self.waits.places();
        let unseen = unseen.filter(|place| !self.held.contains_key(&place.path));
        let held = self.held.values().map(Held::place);
        held.chain(unseen).map(of).collect()
    }

    /// One pass at `now`, a time its caller gives. A stop is honoured between
    /// transcripts and between lines. Idle, it makes one call.
    ///
    /// # Errors
    ///
    /// The pass failed whole: no new connection, or the parameters, the switch
    /// or the list of transcripts could not be read. One transcript failing is
    /// no error of the pass; it is in the report.
    pub async fn pass(&mut self, now: Duration, stop: &watch::Receiver<bool>) -> Result<Report> {
        self.in_flight = Some(InFlight::Settings);
        let passed = self.pass_through(now, stop).await;
        if let Err(e) = &passed {
            self.unanswered |= e.is_unanswered();
        }
        self.in_flight = None;
        passed
    }

    async fn pass_through(
        &mut self,
        now: Duration,
        stop: &watch::Receiver<bool>,
    ) -> Result<Report> {
        if self.unanswered {
            self.kernel = self.kernel.fork().await?;
            self.unanswered = false;
        }
        if *stop.borrow() {
            let cut = Some(Cut::Stop);
            return Ok(Report {
                cut,
                ..Report::of(Outcome::Ran)
            });
        }
        if !self.read_params().await? {
            return Ok(Report::of(Outcome::Disabled));
        }
        if self.params.poll_secs == 0 {
            return Ok(Report::of(Outcome::Paused));
        }
        let Some(source) = self.params.source.clone() else {
            return Ok(Report::of(Outcome::Refused));
        };
        let given = Given {
            source: &source,
            now,
            stop,
        };
        let mut report = Report::of(Outcome::Ran);
        self.note_where(&source);
        self.in_flight = Some(InFlight::Listing);
        let seen = self.look(&given, &mut report).await?;
        self.in_flight = Some(InFlight::FirstSights);
        self.first_sights(&given, &seen, &mut report).await;
        for seen in &seen {
            if self.is_cut(&given, &mut report) {
                break;
            }
            self.one(&given, seen, &mut report).await;
        }
        self.is_cut(&given, &mut report);
        Ok(report)
    }

    /// Whether the pass ends here: a call got no answer, or a stop came.
    fn is_cut(&self, given: &Given<'_>, report: &mut Report) -> bool {
        if self.unanswered {
            report.cut = Some(Cut::NoAnswer);
        } else if given.is_stopped() {
            report.cut = Some(Cut::Stop);
        }
        report.cut.is_some()
    }

    /// When the root or the pattern is not the one of the pass before, a
    /// session's position may name another of its files: every one held is
    /// asked for again, and a line that waited is tried.
    fn note_where(&mut self, source: &Source) {
        let now = (source.root.clone(), source.transcript.clone());
        if self.found_by.as_ref().is_some_and(|before| *before != now) {
            self.held.values_mut().for_each(Held::look_again);
            self.waits.try_long_lines_again();
        }
        self.found_by = Some(now);
    }

    /// The parameters, a value of the wrong shape logged once when it first
    /// appears; and whether the operator's switch is on. One call.
    async fn read_params(&mut self) -> Result<bool> {
        let (resolved, on) = params::resolve(&self.kernel, &self.names.entity).await?;
        for s in resolved.refused() {
            if self.refused.get(s.name) != Some(&s.given) {
                log_refused(s);
            }
        }
        self.refused = resolved
            .refused()
            .map(|s| (s.name, s.given.clone()))
            .collect();
        (self.params, self.settings) = (resolved.params, resolved.settings);
        Ok(on)
    }

    /// Every transcript there is and does not wait, with its size; and those
    /// that are gone and still hold a batch not known to be written.
    async fn look(&mut self, given: &Given<'_>, report: &mut Report) -> Result<Vec<Seen>> {
        let limit = self.params.call_limit();
        let Source {
            root, transcript, ..
        } = given.source;
        let mut places = transcript::places_within(root, transcript, limit).await?;
        for owed in self.held.values().filter(|held| held.is_owed_a_batch()) {
            if !places.contains(owed.place()) {
                places.push(owed.place().clone());
            }
        }
        let mut seen = Vec::with_capacity(places.len());
        for place in places {
            if given.is_stopped() {
                break;
            }
            if self.waits.holds(&place.path, given.now) {
                report.found += 1;
                continue;
            }
            let held = self.held.get(&place.path);
            match transcript::size_within(&place.path, limit).await {
                Ok(None) if held.is_some_and(Held::is_owed_a_batch) => {
                    seen.push(Seen { place, size: None });
                }
                Ok(None) => self.waits.end(&place.path), // no transcript there: none to capture
                Ok(Some(size)) if self.waits.holds_at_line(&place.path, size, &self.params) => {
                    report.found += 1;
                }
                Ok(size) => {
                    report.found += 1;
                    seen.push(Seen { place, size });
                }
                Err(e) => {
                    report.found += 1;
                    self.failed(given, &place, &e, report).await;
                }
            }
        }
        Ok(seen)
    }

    /// The sessions and the positions of the transcripts whose position is not
    /// known, asked for as one set, but those whose session is owed a batch of
    /// another file: that one goes first. When that fails, the set waits together; a
    /// position of the wrong shape fails its transcript alone.
    async fn first_sights(&mut self, given: &Given<'_>, seen: &[Seen], report: &mut Report) {
        let owed = self.held.values().filter(|held| held.is_owed_a_batch());
        let owed: BTreeSet<&str> = owed.map(|h| h.place().conversation.as_str()).collect();
        let unknown = |seen: &&Seen| {
            let held = self.held.get(&seen.place.path);
            held.is_none_or(Held::asks_for_its_position)
                && !owed.contains(seen.place.conversation.as_str())
        };
        let set: Vec<&Place> = seen.iter().filter(unknown).map(|s| &s.place).collect();
        if set.is_empty() || self.is_cut(given, report) {
            return;
        }
        match self.ask(given, &set).await {
            Ok(found) => {
                for (place, (session, was)) in set.into_iter().zip(found) {
                    match was {
                        Ok(was) => self.sighted(place, session, was),
                        Err(e) => self.failed(given, place, &e, report).await,
                    }
                }
            }
            Err(e) => {
                self.unanswered |= e.is_unanswered();
                let waits = set
                    .iter()
                    .map(|place| self.waits.after(&e, place, given.now, &self.params));
                let next = waits.min().flatten();
                report.failed += crate::len64(set.len());
                log_unsighted(set.len(), &e, next);
            }
        }
    }

    /// The session of each of `set`, made when it is new, and what its newest
    /// position says; nothing of any when a stop comes between the two calls.
    async fn ask(
        &mut self,
        given: &Given<'_>,
        set: &[&Place],
    ) -> Result<Vec<(RecordId, Result<Option<Saved>>)>> {
        let names: Vec<SessionName> = set
            .iter()
            .map(|place| SessionName {
                key: place.conversation.clone(),
                locator: place.path.to_string_lossy().into_owned(),
            })
            .collect();
        let directory = &mut self.names.directory;
        let sessions = directory.sessions(&self.kernel, &names).await?;
        if given.is_stopped() {
            return Ok(Vec::new());
        }
        let positions = self
            .kernel
            .positions(&self.names.cursor_type, &sessions)
            .await?;
        let said = positions
            .iter()
            .map(|position| position.as_ref().map(Saved::of).transpose());
        Ok(sessions.into_iter().zip(said).collect())
    }

    fn sighted(&mut self, place: &Place, session: RecordId, was: Option<Saved>) {
        if let Some(held) = self.held.get_mut(&place.path) {
            held.sighted(was);
        } else {
            let held = Held::new(place.clone(), session, was);
            self.held.insert(place.path.clone(), held);
        }
    }

    /// One transcript, tried when its position is known.
    async fn one(&mut self, given: &Given<'_>, seen: &Seen, report: &mut Report) {
        let path = &seen.place.path;
        let Some(held) = self.held.get_mut(path) else {
            return;
        };
        if held.asks_for_its_position() {
            return;
        }
        self.in_flight = Some(InFlight::Transcript(seen.place.clone()));
        let on = given.on(&self.kernel, &self.names, &self.params);
        if let Err(e) = follow(&on, held, seen.size, report).await {
            self.failed(given, &seen.place, &e, report).await;
        } else {
            self.waits.end(path);
        }
    }

    /// A failed try: it waits, that is logged, and what failed because of the
    /// file or the line is recorded once. The database's own failures are not:
    /// they would be written into what fails.
    async fn failed(&mut self, given: &Given<'_>, place: &Place, e: &Error, report: &mut Report) {
        report.failed += 1;
        self.unanswered |= e.is_unanswered();
        match self.waits.after(e, place, given.now, &self.params) {
            Some(wait) => log_failed(place, e, wait),
            None => log_too_long(place, e),
        }
        let recorded = match e {
            Error::Kernel(_) => e.is_refusal(),
            Error::Io { .. } | Error::TimedOut { .. } | Error::LineTooLong { .. } => true,
            Error::BadPosition { .. }
            | Error::BadSwitch
            | Error::NotJson { .. }
            | Error::Command(_) => false,
        };
        let held = self.held.get(&place.path);
        let Some(held) = held.filter(|_| recorded && !given.is_stopped() && !self.unanswered)
        else {
            return;
        };
        let on = given.on(&self.kernel, &self.names, &self.params);
        if let Err(not) = record_failure(&on, held, e, report).await {
            self.unanswered |= not.is_unanswered();
            log_unrecorded(place, &not);
        }
    }
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_refused(s: &Setting) {
    tracing::warn!(target: ADAPTER_NAME, parameter = s.name, wanted = s.wanted, stops_capture = s.stops, "a parameter's value of the wrong shape is refused");
}

fn log_failed(place: &Place, e: &Error, wait: Duration) {
    tracing::warn!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), error = %e, retry_in_secs = wait.as_secs(), "a transcript failed; it is tried again after retry_in_secs");
}

fn log_unsighted(transcripts: usize, e: &Error, wait: Option<Duration>) {
    let retry_in_secs = wait.map(|w| w.as_secs());
    tracing::warn!(target: ADAPTER_NAME, transcripts, error = %e, retry_in_secs, "the sessions and positions of new transcripts could not be had; they are asked for again after retry_in_secs");
}

fn log_too_long(place: &Place, e: &Error) {
    tracing::warn!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), error = %e, parameter = params::LINE_BYTES_PARAM, "a transcript waits at a line longer than the parameter allows, until the parameter changes or its file is shorter");
}

fn log_unrecorded(place: &Place, e: &Error) {
    tracing::warn!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), error = %e, "a capture_error could not be written; it is not sent again");
}
