//! One pass: its parameters, which files are there, the owners seen for the
//! first time, then each owner's turn.
//!
//! What the adapter knows of each file it holds in memory. A pass in which
//! nothing changed makes one call, however many files there are.
//!
//! A call that gets no answer ends the pass, and the next one begins on a new
//! connection. What failed is not tried again before a wait that grows while
//! it keeps failing; the others go on.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use superx_jeffe::value::RecordId;
use superx_jeffe::Kernel;
use tokio::sync::watch;

use crate::disk::{Disk, Files};
use crate::first;
use crate::going::{Going, InFlight};
use crate::names::Names;
use crate::owner::{Held, On};
use crate::params::{self, Params, Resolved, Setting};
use crate::progress::{Moment, Progress};
use crate::report::{Cut, Outcome, Report};
use crate::tree::{self, Owner, Theirs, Walk, Walked};
use crate::turn;
use crate::waits::Waits;
use crate::{len64, Result, ADAPTER_NAME};

/// The adapter's memory across passes. A new value is a restart.
pub struct Capture {
    kernel: Kernel,
    names: Names,
    files: Arc<dyn Files>,
    /// Whether a call got no answer on the connection held.
    unanswered: bool,
    params: Params,
    settings: Vec<Setting>,
    /// The refused values already said, by parameter.
    refused: BTreeMap<&'static str, Option<String>>,
    held: BTreeMap<Owner, Held>,
    waits: Waits,
    /// What the last whole walk found.
    walked: Walked,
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
            files: Arc::new(Disk),
            unanswered: false,
            params,
            settings,
            refused: BTreeMap::new(),
            held: BTreeMap::new(),
            waits: Waits::default(),
            walked: Walked::default(),
            in_flight: None,
        }
    }

    /// The same, its files looked at through `files`.
    #[must_use]
    pub fn over(self, files: Arc<dyn Files>) -> Self {
        Self { files, ..self }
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

    /// How far everything is captured, and what waits.
    #[must_use]
    pub fn progress(&self) -> Progress {
        let moment = Moment {
            held: &self.held,
            waits: &self.waits,
            walked: &self.walked,
        };
        moment.progress()
    }

    /// One pass at `now`, a time its caller gives. A stop is honoured between
    /// files and between lines. Idle, it makes one call.
    ///
    /// # Errors
    ///
    /// The pass failed whole: no new connection, or the parameters or the
    /// switch could not be read. A file, a folder or an owner failing is no
    /// error of the pass; it is in the report.
    pub async fn pass(&mut self, now: Duration, stop: &watch::Receiver<bool>) -> Result<Report> {
        self.in_flight = Some(InFlight::Settings);
        let passed = self.pass_through(now, stop).await;
        self.unanswered |= match &passed {
            Ok(report) => report.cut == Some(Cut::NoAnswer),
            Err(e) => e.is_unanswered(),
        };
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
            return Ok(Report {
                cut: Some(Cut::Stop),
                ..Report::of(Outcome::Ran)
            });
        }
        if !self.read_params().await? {
            return Ok(Report::of(Outcome::Disabled));
        }
        if self.params.poll_secs == 0 {
            return Ok(Report::of(Outcome::Paused));
        }
        let Some(roots) = &self.params.roots else {
            return Ok(Report::of(Outcome::Refused));
        };
        let mut report = Report::of(Outcome::Ran);
        self.in_flight = Some(InFlight::Listing);
        let walk = Walk {
            roots,
            folder_depth_max: self.params.folder_depth_max,
            limit: self.params.call_limit(),
            left_alone: &self.waits.left_alone(now),
            stop,
        };
        let walked = tree::walk(&self.files, walk).await;
        let mut going = Going {
            on: On {
                kernel: &self.kernel,
                ids: &self.names.ids,
                params: &self.params,
                stop,
            },
            now,
            waits: &mut self.waits,
            report: &mut report,
            in_flight: &mut self.in_flight,
        };
        if going.is_cut() {
            return Ok(report);
        }
        going.report.found = len64(walked.len());
        failed_in_the_walk(&mut going, &walked, &self.held).await;
        let directory = &mut self.names.directory;
        first::sights(&mut going, directory, &walked.by_owner(), &mut self.held).await;
        turns(&mut going, &walked, &mut self.held).await;
        going.is_cut();
        self.walked = walked;
        Ok(report)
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
}

/// What is gone, or under no root any more, waits for nothing, and nor does a
/// folder that was listed; one that could not be listed and a file that could
/// not be looked at have failed.
async fn failed_in_the_walk(going: &mut Going<'_>, walked: &Walked, held: &BTreeMap<Owner, Held>) {
    let is_over = |path: &Path| walked.is_gone(path) || !walked.is_looked_for(path);
    going.waits.end_where(is_over);
    for (path, e) in &walked.failed_folders {
        going.folder_failed(path, e);
    }
    for (place, e) in &walked.failed_files {
        going.file_failed(held.get(&place.owner), place, e).await;
    }
}

/// Each owner in turn that is known and does not wait: those with files, and
/// those still owed a batch.
async fn turns(going: &mut Going<'_>, walked: &Walked, held: &mut BTreeMap<Owner, Held>) {
    let mut by_owner = walked.by_owner();
    for (owner, held) in held {
        let theirs = by_owner.remove(owner);
        if theirs.is_none() && !held.is_owed_a_batch() || going.is_owner_waiting(owner) {
            continue;
        }
        if going.is_cut() {
            return;
        }
        // An owner whose files are gone has none, and may be owed a batch.
        let theirs = theirs.unwrap_or(Theirs::NONE);
        turn::take(going, (owner, &theirs), held, walked).await;
    }
}

fn log_refused(s: &Setting) {
    tracing::warn!(target: ADAPTER_NAME, parameter = s.name, wanted = s.wanted, stops_capture = s.stops, "a parameter's value of the wrong shape is refused");
}
