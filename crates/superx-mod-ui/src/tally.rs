//! The sessions list as a running tally (#576): every message and every
//! action event read once, in the order of their UUIDv7 ids, then only the
//! new ones, and each session's figures kept as they move. The list asked
//! the substrate four times for each session, one session after another, and
//! scanned the telemetry stream once per agent: 31 s before its first row
//! showed, and 13.5 s on every second poll (2026-11-07, 113 sessions).
//!
//! Each figure is the one the per-session reads of [`crate::activity`] give,
//! and the tests hold it to them:
//! - its lines: every message row of the session;
//! - when it last did anything: its newest row by `valid_from`, at its
//!   `emitted_at`, else its `valid_from`;
//! - its output: each reply's largest output tokens, a reply's rows told
//!   apart by [`crate::stats::REPLY_KEY_SQL`], summed;
//! - its context: the newest usage-bearing reply that is not `<synthetic>`
//!   and read a prompt, by `emitted_at` else `valid_from`;
//! - its model and its effort: the newest that names a real one, never a
//!   `<…>` marker;
//! - its actions: every event whose subject it is, or which its agent
//!   emitted for its source key, once.
//!
//! The per-session read of a context looks only at the newest 20 usage
//! rows; the tally looks at every row. They differ only where 20 newer ones
//! hold no prompt, and then the tally names the newest that does. Times are
//! compared in full here, where the substrate's datetime index orders within
//! one second wrongly (#486).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Utc};
use superx_kernel::types::{Object, RecordId};
use superx_kernel::{Kernel, Result};

use crate::newrows::{record_key, Cursor};
use crate::reach::Reach;
use crate::thrown::{key_of, obj, str_of, time_of};

/// Rows read at once from one table.
const PAGE: i64 = 5_000; // skill-allow: §9-const — read-path bound, not a policy tunable

/// What each event gives the tally: who emitted it, for which session, when
/// it was captured, and its kind and name, which all of history counts by.
const EVENT_FIELDS: &str =
    "id, valid_from, agent, subject, payload.session AS src, lifecycle_event AS kind, payload.name AS name, \
     payload.error AS error, payload.startup_duration_ms AS startup_ms";

/// Who emitted an action event, its subject and its source key.
type Emitted = (Option<String>, Option<String>, Option<String>);

/// The sessions' figures, and how far each table has been read.
#[derive(Debug, Default)]
pub struct Tally {
    messages: Cursor,
    events: Cursor,
    figures: Figures,
    /// All of history's figures, folded from the same rows (#587).
    history: crate::history::History,
    /// A read has reached the newest row of both tables.
    whole: bool,
    /// Every event captured before this has been read; `None` until a read
    /// has reached the newest.
    events_to: Option<DateTime<Utc>>,
}

#[derive(Debug, Default)]
struct Figures {
    sessions: HashMap<String, Session>,
    /// Action events by who emitted them, their subject and their source
    /// key: what [`crate::activity::action_counts`] groups them by.
    emitted: HashMap<Emitted, Events>,
}

/// How many events there are of one kind of [`Emitted`], and when the first
/// and the last were captured.
#[derive(Debug, Default)]
struct Events {
    count: i64,
    span: Option<(DateTime<Utc>, DateTime<Utc>)>,
}

impl Events {
    fn add(&mut self, at: Option<DateTime<Utc>>) {
        self.count += 1;
        self.span = joined(self.span, at.map(|at| (at, at)));
    }
}

/// The stretch of time that holds both.
fn joined(
    a: Option<(DateTime<Utc>, DateTime<Utc>)>,
    b: Option<(DateTime<Utc>, DateTime<Utc>)>,
) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
        (a, b) => a.or(b),
    }
}

/// One session's figures.
#[derive(Debug, Default)]
struct Session {
    lines: i64,
    /// The newest row's `valid_from`, and when it says it happened.
    newest: Option<(DateTime<Utc>, DateTime<Utc>)>,
    /// Each reply's largest output tokens.
    output: HashMap<String, i64>,
    /// The newest reply's prompt that read one, and when.
    context: Option<(DateTime<Utc>, i64)>,
    model: Option<(DateTime<Utc>, String)>,
    effort: Option<(DateTime<Utc>, String)>,
}

impl Tally {
    /// Read every row added since the last read: all of them the first time.
    ///
    /// # Errors
    ///
    /// [`superx_kernel::KernelError::Db`] when the substrate does not answer;
    /// the rows read before it are kept, and the next read goes on from them.
    pub async fn refresh(&mut self, kernel: &Kernel) -> Result<()> {
        let fields = format!(
            "id, session, agent, role, valid_from, emitted_at, {key} AS k, raw.message.usage AS cu, raw.tokens AS gu, \
             (raw.message.model ?? raw.model) AS model, raw.effort AS effort",
            key = crate::stats::REPLY_KEY_SQL,
        );
        let (figures, history) = (&mut self.figures, &mut self.history);
        let mut pass = self.messages.pass("sessions tally", "message", &fields, PAGE);
        while let Some(rows) = pass.page(kernel).await? {
            for o in &rows {
                figures.message(o);
                history.message(o);
            }
        }
        let mut pass = self.events.pass("sessions tally", "telemetry_stream", EVENT_FIELDS, PAGE);
        while let Some(rows) = pass.page(kernel).await? {
            for o in &rows {
                let key = (record_key(o.get("agent")), record_key(o.get("subject")), str_of(o, "src").map(str::to_string));
                figures.emitted.entry(key).or_default().add(time_of(o, "valid_from"));
                history.event(o);
            }
        }
        self.events_to = Some(pass.settled());
        self.whole = true;
        Ok(())
    }

    /// All of history's figures as of the newest read, once one has reached
    /// the newest row of both tables: until then the tally holds part of
    /// history, and part is not shown as the whole. After that a read that
    /// fails leaves the figures as the read before it left them.
    #[must_use]
    pub fn history(&self) -> Option<&crate::history::History> {
        self.whole.then_some(&self.history)
    }

    /// A session's message rows.
    #[must_use]
    pub fn lines(&self, session: &str) -> i64 {
        self.figures.sessions.get(session).map_or(0, |s| s.lines)
    }

    /// When a session last did anything, on the agent's clock.
    #[must_use]
    pub fn last_active(&self, session: &str) -> Option<DateTime<Utc>> {
        self.figures.sessions.get(session).and_then(|s| s.newest).map(|(_, at)| at)
    }

    /// A session's `(context, output_total)`, each `None` where it has none.
    #[must_use]
    pub fn tokens(&self, session: &str) -> (Option<i64>, Option<i64>) {
        let Some(s) = self.figures.sessions.get(session) else { return (None, None) };
        let output: i64 = s.output.values().sum();
        (s.context.map(|(_, c)| c), (output > 0).then_some(output))
    }

    /// A session's current model and effort.
    #[must_use]
    pub fn model_effort(&self, session: &str) -> (Option<String>, Option<String>) {
        let Some(s) = self.figures.sessions.get(session) else { return (None, None) };
        (s.model.as_ref().map(|(_, m)| m.clone()), s.effort.as_ref().map(|(_, e)| e.clone()))
    }

    /// Each listed session's action events, matched as
    /// [`crate::activity::action_counts`] matches them: by subject, or by its
    /// agent and source key, an event both ways once. `sessions` pairs each
    /// session with its `(agent, source key)` scope; the counts are keyed by
    /// the session's uuid, and a session with none is absent.
    #[must_use]
    pub fn actions(&self, sessions: &[(RecordId, Option<(RecordId, String)>)]) -> HashMap<String, i64> {
        let listed: HashSet<String> = sessions.iter().map(|(s, _)| superx_ops::record_uuid(s)).collect();
        let mut by_agent: BTreeMap<String, HashMap<String, String>> = BTreeMap::new();
        for (session, scope) in sessions {
            if let Some((agent, src)) = scope {
                by_agent.entry(superx_ops::record_uuid(agent)).or_default().insert(src.clone(), superx_ops::record_uuid(session));
            }
        }
        let mut counts: HashMap<String, i64> = HashMap::new();
        for ((agent, subject, src), events) in &self.figures.emitted {
            let mut of: BTreeSet<&String> = BTreeSet::new();
            if let Some(subject) = subject.as_ref().filter(|s| listed.contains(*s)) {
                of.insert(subject);
            }
            // Only a listed agent's events count by their source key.
            if let (Some(by_src), Some(src)) = (agent.as_ref().and_then(|a| by_agent.get(a)), src) {
                if let Some(session) = by_src.get(src) {
                    of.insert(session);
                }
            }
            for session in of {
                *counts.entry(session.clone()).or_default() += events.count;
            }
        }
        counts
    }

    /// Where in time a session's action events lie, matched as
    /// [`Tally::actions`] matches them; `None` until every event has been
    /// read once.
    #[must_use]
    pub fn reach(&self, session: &RecordId, scope: Option<&(RecordId, String)>) -> Option<Reach> {
        let session = superx_ops::record_uuid(session);
        let scope = scope.map(|(agent, src)| (superx_ops::record_uuid(agent), src));
        let held = self
            .figures
            .emitted
            .iter()
            .filter(|((agent, subject, src), _)| {
                subject.as_ref() == Some(&session)
                    || scope.as_ref().is_some_and(|(a, s)| agent.as_ref() == Some(a) && src.as_ref() == Some(*s))
            })
            .fold(None, |held, (_, events)| joined(held, events.span));
        self.events_to.map(|read_to| Reach { held, read_to })
    }
}

impl Figures {
    fn message(&mut self, o: &Object) {
        let Some(session) = record_key(o.get("session")) else { return };
        let Some(valid_from) = time_of(o, "valid_from") else { return };
        let at = time_of(o, "emitted_at").unwrap_or(valid_from);
        let s = self.sessions.entry(session).or_default();
        s.lines += 1;
        if s.newest.is_none_or(|(v, _)| valid_from >= v) {
            s.newest = Some((valid_from, at));
        }
        let model = str_of(o, "model");
        // A reply's usage rides every line written for it (#409).
        if let Some(usage) = crate::stats::usage_of(o.get("cu").and_then(obj), o.get("gu").and_then(obj)) {
            let largest = s.output.entry(key_of(o).unwrap_or_default()).or_insert(usage.out);
            *largest = (*largest).max(usage.out);
            // `<synthetic>` is the runtime's stand-in for an API error, all
            // zeros: it never sets the context bar.
            if model != Some("<synthetic>") && usage.context > 0 && s.context.is_none_or(|(when, _)| at >= when) {
                s.context = Some((at, usage.context));
            }
        }
        if let Some(m) = model.filter(|m| real(m)) {
            if s.model.as_ref().is_none_or(|(when, _)| valid_from >= *when) {
                s.model = Some((valid_from, m.to_string()));
            }
        }
        if let Some(e) = str_of(o, "effort").filter(|e| real(e)) {
            if s.effort.as_ref().is_none_or(|(when, _)| valid_from >= *when) {
                s.effort = Some((valid_from, e.to_string()));
            }
        }
    }
}

/// Not a marker the runtime writes for itself, `<synthetic>`, nor empty.
fn real(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('<')
}
