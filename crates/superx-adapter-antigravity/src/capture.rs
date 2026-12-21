//! One pass (spec steps 7, 8 and 9): every transcript that grew, its new
//! complete lines written in file order, then its cursor.
//!
//! What the adapter knows of each transcript (its session, the offset
//! captured up to, the lines captured, the size it had when last read to its
//! end) it holds in memory and reads from the database once, the first time
//! it sees that transcript. A pass in which nothing grew makes the calls
//! every pass makes (the parameters and the switch) and no other.
//!
//! Every call and every file read runs under `attr_antigravity_call_secs`.
//! One transcript failing ends its read for this pass, is recorded once as
//! `capture_error`, and is not tried again before a wait that grows while
//! it keeps failing. Rows are written first, then the cursor: when a write
//! fails the cursor is written for the lines already written, so its next
//! try starts at the line that failed and writes none twice.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use superx_kernel::message::{nesting_depth, parsed_copy};
use superx_kernel::types::{Object, RecordId, Value};
use superx_kernel::{Cursor, NewMessage};
use tokio::sync::watch;

use crate::line::{self, Written};
use crate::params::{self, Params};
use crate::store::Store;
use crate::transcript::{self, Line, Transcript};
use crate::{registry, within, Error, Result, ADAPTER_NAME, AGENT_NAME};

/// The telemetry event of a line that is not a message, or of a transcript
/// replaced or moved.
pub const TRANSCRIPT_EVENT: &str = "transcript_event";
/// The telemetry event of a failed try, as the kernel's engine records a
/// poll that failed.
pub const CAPTURE_ERROR: &str = "capture_error";
/// The kind of a line that is not a JSON object.
pub const UNPARSED: &str = "unparsed";
/// The kind of a transcript found shorter than the offset captured.
pub const REPLACED: &str = "transcript_replaced";
/// The kind of a transcript whose newest cursor names another file.
pub const MOVED: &str = "transcript_moved";

/// The cursor's metadata: the transcript's path.
pub const CURSOR_FILE: &str = "file";
/// The cursor's metadata: the byte offset captured up to.
pub const CURSOR_OFFSET: &str = "offset";
/// The cursor's metadata: the lines captured since the offset was last 0.
pub const CURSOR_LINES: &str = "lines";

/// The least wait there is but the catch-up pause: the code rules'
/// min-retry-secs, a bound and not a tunable. The loop's waits use it too.
pub const MIN_WAIT: Duration = Duration::from_secs(1); // skill-allow: §9-duration — specs/rules/code.xml min-retry-secs, a floor not a policy

/// How a pass went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It looked at every transcript it found.
    Ran,
    /// The operator switched the adapter off: it captured nothing.
    Disabled,
    /// `attr_antigravity_poll_secs` is 0: it captured nothing.
    Paused,
}

/// What one pass did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// How it went.
    pub outcome: Outcome,
    /// Transcripts whose file was read.
    pub read: u64,
    /// Rows written.
    pub lines: u64,
    /// Lines of white space only: captured past, never a row (step 5).
    pub blank: u64,
    /// Bytes captured.
    pub bytes: u64,
    /// Cursors written.
    pub cursors: u64,
    /// Transcripts whose try failed.
    pub failed: u64,
    /// Whether a read moved an offset and stopped at
    /// `attr_antigravity_pass_bytes`, leaving bytes unread.
    pub more: bool,
    /// Whether a stop ended it before every transcript was looked at.
    pub stopped: bool,
}

impl Report {
    fn of(outcome: Outcome) -> Self {
        Self {
            outcome,
            read: 0,
            lines: 0,
            blank: 0,
            bytes: 0,
            cursors: 0,
            failed: 0,
            more: false,
            stopped: false,
        }
    }

    fn add(&mut self, took: &Took) {
        self.read += took.read;
        self.lines += took.lines;
        self.blank += took.blank;
        self.bytes += took.bytes;
        self.cursors += took.cursors;
        self.more |= took.more && took.bytes > 0;
        self.stopped |= took.stopped;
    }

    /// Whether it wrote a row or a cursor.
    #[must_use]
    pub fn wrote(&self) -> bool {
        self.lines > 0 || self.cursors > 0
    }
}

/// The log line of a pass (spec step 13): info when it wrote, debug when it
/// did not, so an idle adapter is silent at info.
pub fn log_pass(report: &Report, elapsed: Duration) {
    if report.wrote() {
        log_wrote(report, elapsed.as_millis());
    } else {
        log_idle(report, elapsed.as_millis());
    }
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_wrote(report: &Report, elapsed_ms: u128) {
    tracing::info!(target: ADAPTER_NAME, transcripts = report.read, lines = report.lines, blank = report.blank, bytes = report.bytes, cursors = report.cursors, failed = report.failed, more = report.more, elapsed_ms, "pass");
}

fn log_idle(report: &Report, elapsed_ms: u128) {
    tracing::debug!(target: ADAPTER_NAME, outcome = ?report.outcome, failed = report.failed, blank = report.blank, elapsed_ms, "pass wrote nothing");
}

fn log_none_found(root: &Path) {
    tracing::debug!(target: ADAPTER_NAME, root = %root.display(), "no transcript found");
}

fn log_refused(s: &params::Setting) {
    tracing::warn!(target: ADAPTER_NAME, parameter = s.name, wanted = s.wanted, "a value of the wrong shape is refused; its fallback runs until it is set again");
}

fn log_failed(t: &Transcript, e: &Error, retry_in_secs: Option<u64>) {
    tracing::warn!(target: ADAPTER_NAME, conversation = %t.conversation, file = %t.path.display(), error = %e, retry_in_secs, "a transcript failed this pass; it is tried again after retry_in_secs, or when the parameter changes");
}

fn log_unrecorded(t: &Transcript, e: &Error) {
    tracing::warn!(target: ADAPTER_NAME, conversation = %t.conversation, error = %e, "the failure could not be recorded; the next try records it");
}

/// The wait before the next try of what failed (spec step 9): the poll,
/// never less than a second, after the first failure; twice the wait before
/// after each further one; never more than `attr_antigravity_retry_max_secs`.
#[must_use]
pub fn retry_wait(before: Option<Duration>, p: &Params) -> Duration {
    let wait = before.map_or(Duration::from_secs(p.poll_secs), |w| w.saturating_mul(2));
    wait.min(Duration::from_secs(p.retry_max_secs))
        .max(MIN_WAIT)
}

/// What a cursor this adapter wrote says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// The transcript it was written for.
    pub file: String,
    /// The byte offset captured up to.
    pub offset: u64,
    /// The lines captured.
    pub lines: u64,
}

/// What `cursor` says.
///
/// # Errors
///
/// [`Error::Corrupt`] when its metadata holds no file, offset and lines: a
/// cursor the adapter never writes, never taken for zero.
pub fn saved(cursor: &Cursor) -> Result<Saved> {
    let field = |name: &str| cursor.metadata.as_ref().and_then(|m| m.get(name));
    let count = |name: &str| match field(name) {
        Some(Value::Number(n)) => n.to_int().and_then(|i| u64::try_from(i).ok()),
        Some(_) | None => None,
    };
    let file = match field(CURSOR_FILE) {
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) | None => None,
    };
    match (file, count(CURSOR_OFFSET), count(CURSOR_LINES)) {
        (Some(file), Some(offset), Some(lines)) => Ok(Saved {
            file,
            offset,
            lines,
        }),
        (Some(_) | None, Some(_) | None, Some(_) | None) => Err(Error::Corrupt(format!(
            "cursor {:?} holds no file, offset and lines",
            cursor.id
        ))),
    }
}

/// What the adapter holds of one transcript while the process lives.
struct Held {
    conversation: String,
    session: RecordId,
    /// The offset captured up to.
    offset: u64,
    /// The offset the newest cursor in the database says.
    saved: u64,
    /// The rows written since the offset was last 0.
    lines: u64,
    /// The size when the last read reached the file's end.
    settled_bytes: Option<u64>,
    /// `attr_antigravity_line_bytes_max` when a line was found longer.
    too_long_at_bytes: Option<u64>,
}

impl Held {
    fn owes_cursor(&self) -> bool {
        self.offset != self.saved
    }
}

/// When a failing transcript may be tried next, and the wait before.
struct Retry {
    next: Duration,
    wait: Duration,
}

/// What one transcript's try did.
#[derive(Debug, Default)]
struct Took {
    read: u64,
    lines: u64,
    blank: u64,
    bytes: u64,
    cursors: u64,
    more: bool,
    stopped: bool,
}

/// What a step on one transcript works with.
struct On<'a> {
    store: &'a dyn Store,
    params: &'a Params,
    agent: &'a RecordId,
    t: &'a Transcript,
}

impl On<'_> {
    fn limit(&self) -> Duration {
        self.params.call_limit()
    }

    async fn event(
        &self,
        name: &str,
        payload: Object,
        subject: &RecordId,
        what: &'static str,
    ) -> Result<()> {
        within(
            self.limit(),
            what,
            self.store.event(name, payload, subject, self.agent),
        )
        .await
    }
}

/// The adapter's memory across passes. A new value is a restart.
pub struct Capture {
    entity: RecordId,
    agent: RecordId,
    params: Params,
    refused: BTreeMap<&'static str, Option<String>>,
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
            log_none_found(&root);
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
            let held = first_sight(&on).await?;
            self.held.insert(t.path.clone(), held);
        }
        let Some(held) = self.held.get_mut(&t.path) else {
            return Ok(());
        };
        read_on(&on, held, size, stop, took).await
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
        log_failed(t, e, retry_in_secs);
        let subject = self.held.get(&t.path).map_or(&self.agent, |h| &h.session);
        let payload = object([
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
            log_unrecorded(t, &not);
        }
    }
}

/// The first sight of a transcript: its session made or found and its
/// newest cursor read, used only when it names this file.
async fn first_sight(on: &On<'_>) -> Result<Held> {
    let file = on.t.path.to_string_lossy();
    let session = within(
        on.limit(),
        "making the session",
        on.store.ensure_session(on.agent, &on.t.conversation, &file),
    )
    .await?;
    let cursor = within(
        on.limit(),
        "reading the cursor",
        on.store.latest_cursor(&session),
    )
    .await?;
    let mut held = Held {
        conversation: on.t.conversation.clone(),
        session,
        offset: 0,
        saved: 0,
        lines: 0,
        settled_bytes: None,
        too_long_at_bytes: None,
    };
    let Some(cursor) = cursor else {
        return Ok(held);
    };
    let was = saved(&cursor)?;
    if was.file == file {
        (held.offset, held.saved, held.lines) = (was.offset, was.offset, was.lines);
        return Ok(held);
    }
    let payload = object([
        ("kind", Value::String(MOVED.to_string())),
        ("session", Value::String(held.conversation.clone())),
        ("file", path_value(&on.t.path)),
        ("saved_file", Value::String(was.file.clone())),
        ("saved_offset", number(was.offset)),
    ]);
    on.event(
        TRANSCRIPT_EVENT,
        payload,
        &held.session,
        "recording a moved transcript",
    )
    .await?;
    tracing::info!(target: ADAPTER_NAME, conversation = %held.conversation, file = %file, saved_file = %was.file, offset = was.offset, "the cursor names another file: read from the start");
    // Owed at once, so the cursor names this file from now on.
    held.saved = was.offset;
    Ok(held)
}

/// What a transcript holds past the offset held, then its cursor; what it
/// wrote is in `took`.
async fn read_on(
    on: &On<'_>,
    held: &mut Held,
    size: u64,
    stop: &watch::Receiver<bool>,
    took: &mut Took,
) -> Result<()> {
    let max = on.params.line_bytes_max;
    if held.too_long_at_bytes == Some(max) {
        return Ok(());
    }
    held.too_long_at_bytes = None;
    if held.owes_cursor() {
        write_cursor(on, held).await?;
        took.cursors += 1;
    }
    if held.settled_bytes == Some(size) {
        return Ok(());
    }
    held.settled_bytes = None;
    if size < held.offset {
        replaced(on, held, size).await?;
    }
    let failure = if size > held.offset {
        take(on, held, took, stop).await?
    } else {
        None
    };
    if held.owes_cursor() {
        if let Err(e) = write_cursor(on, held).await {
            return Err(failure
                .filter(|f| !matches!(f, Error::LineTooLong { .. }))
                .unwrap_or(e));
        }
        took.cursors += 1;
    }
    if let Some(e) = failure {
        if let Error::LineTooLong { .. } = e {
            held.too_long_at_bytes = Some(max);
        }
        return Err(e);
    }
    held.settled_bytes = (!took.more && !took.stopped).then_some(size);
    Ok(())
}

/// One read and its lines written, in file order: the failure that ended it
/// early, or the line found too long, is returned beside what it took.
async fn take(
    on: &On<'_>,
    held: &mut Held,
    took: &mut Took,
    stop: &watch::Receiver<bool>,
) -> Result<Option<Error>> {
    let p = on.params;
    let path = &on.t.path;
    let reading = async {
        let limits = transcript::Limits {
            chunk_bytes: p.pass_bytes,
            line_bytes_max: p.line_bytes_max,
        };
        transcript::read(path, held.offset, limits)
            .await
            .map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })
    };
    let read = within(on.limit(), "reading a transcript", reading).await?;
    let start = held.offset;
    took.read = 1;
    took.more = read.more;
    for line in &read.lines {
        if *stop.borrow() {
            took.stopped = true;
            break;
        }
        match write_line(on, held, line).await {
            Ok(wrote) => {
                held.lines += u64::from(wrote);
                took.lines += u64::from(wrote);
                took.blank += u64::from(!wrote);
                held.offset = line.end();
            }
            Err(e) => {
                took.bytes = held.offset.saturating_sub(start);
                took.more = false;
                return Ok(Some(e));
            }
        }
    }
    took.bytes = held.offset.saturating_sub(start);
    let too_long = read.too_long.filter(|_| !took.stopped);
    Ok(too_long.map(|tl| Error::LineTooLong {
        offset: tl.offset,
        seen_bytes: tl.seen_bytes,
        max_bytes: p.line_bytes_max,
    }))
}

/// One line written as step 5 turns it: `true` when it is a row.
async fn write_line(on: &On<'_>, held: &Held, line: &Line) -> Result<bool> {
    match line::read(&line.bytes, &on.params.roles) {
        Written::Nothing => Ok(false),
        Written::Message(m) => write_message(on, held, line, m).await.map(|()| true),
        Written::Unparsed(u) => {
            let mut payload = object([
                ("kind", Value::String(UNPARSED.to_string())),
                ("session", Value::String(held.conversation.clone())),
                ("file", path_value(&on.t.path)),
                ("offset", number(line.offset)),
                ("raw_text", Value::String(u.text)),
            ]);
            if u.lossy {
                payload.insert("lossy".to_string(), Value::Bool(true));
            }
            on.event(
                TRANSCRIPT_EVENT,
                payload,
                &held.session,
                "writing an unparsed line",
            )
            .await
            .map(|()| true)
        }
    }
}

/// A message, its parsed copy kept only when it nests no deeper than
/// `attr_antigravity_parsed_depth_max`; its text is kept whole always.
async fn write_message(on: &On<'_>, held: &Held, line: &Line, m: line::Message) -> Result<()> {
    let depth_max = usize::try_from(on.params.parsed_depth_max).unwrap_or(usize::MAX);
    let raw = parsed_copy(&m.object, depth_max);
    if raw.is_none() {
        let depth = nesting_depth(&m.object);
        tracing::info!(target: ADAPTER_NAME, conversation = %held.conversation, offset = line.offset, depth, depth_max, "line kept as its text alone: nested deeper than the parsed copy allows");
    }
    let message = NewMessage {
        session: held.session.clone(),
        agent: on.agent.clone(),
        role: m.role,
        content: m.content,
        raw,
        seq: m.seq,
        emitted_at: m.emitted_at,
    };
    within(
        on.limit(),
        "writing a message",
        on.store.message(message, m.text),
    )
    .await
}

/// A transcript found shorter than the offset captured: recorded, and read
/// again from its start.
async fn replaced(on: &On<'_>, held: &mut Held, size: u64) -> Result<()> {
    let payload = object([
        ("kind", Value::String(REPLACED.to_string())),
        ("session", Value::String(held.conversation.clone())),
        ("file", path_value(&on.t.path)),
        ("saved_offset", number(held.offset)),
        ("size", number(size)),
    ]);
    on.event(
        TRANSCRIPT_EVENT,
        payload,
        &held.session,
        "recording a replaced transcript",
    )
    .await?;
    tracing::info!(target: ADAPTER_NAME, conversation = %held.conversation, offset = held.offset, size, "the transcript is shorter than captured: read from the start");
    (held.offset, held.lines) = (0, 0);
    Ok(())
}

/// The session's cursor at the offset held.
async fn write_cursor(on: &On<'_>, held: &mut Held) -> Result<()> {
    let metadata = object([
        (CURSOR_FILE, path_value(&on.t.path)),
        (CURSOR_OFFSET, number(held.offset)),
        (CURSOR_LINES, number(held.lines)),
    ]);
    within(
        on.limit(),
        "writing the cursor",
        on.store
            .cursor(&held.session, held.offset.to_string(), metadata),
    )
    .await?;
    held.saved = held.offset;
    Ok(())
}

fn object<const N: usize>(fields: [(&str, Value); N]) -> Object {
    let mut out = Object::new();
    for (k, v) in fields {
        out.insert(k.to_string(), v);
    }
    out
}

fn number(n: u64) -> Value {
    Value::Number(i64::try_from(n).unwrap_or(i64::MAX).into())
}

fn path_value(path: &Path) -> Value {
    Value::String(path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECS: fn(u64) -> Duration = Duration::from_secs;

    fn p(poll_secs: u64, retry_max_secs: u64) -> Params {
        Params {
            poll_secs,
            retry_max_secs,
            ..params::fallback(None).params
        }
    }

    #[test]
    fn a_failure_waits_the_poll_then_twice_as_long_each_time_up_to_the_most() {
        assert_eq!(retry_wait(None, &p(5, 300)), SECS(5));
        assert_eq!(retry_wait(Some(SECS(5)), &p(5, 300)), SECS(10));
        assert_eq!(
            retry_wait(Some(SECS(160)), &p(5, 300)),
            SECS(300),
            "never more than the most"
        );
        assert_eq!(retry_wait(Some(SECS(300)), &p(5, 300)), SECS(300));
        assert_eq!(
            retry_wait(Some(Duration::MAX), &p(5, 300)),
            SECS(300),
            "no overflow"
        );
    }

    #[test]
    fn a_failure_never_waits_less_than_a_second() {
        assert_eq!(
            retry_wait(None, &p(0, 300)),
            SECS(1),
            "paused, a failure still waits a second"
        );
        assert_eq!(retry_wait(Some(Duration::ZERO), &p(0, 300)), SECS(1));
        assert_eq!(retry_wait(None, &p(5, 1)), SECS(1), "the most is the most");
    }

    #[test]
    fn a_report_wrote_when_it_wrote_a_row_or_a_cursor() {
        let mut r = Report::of(Outcome::Ran);
        assert!(!r.wrote());
        r.add(&Took {
            cursors: 1,
            ..Took::default()
        });
        assert!(r.wrote());
        assert!(!r.more);
        r.add(&Took {
            read: 1,
            lines: 2,
            bytes: 10,
            more: true,
            ..Took::default()
        });
        assert_eq!(
            (r.read, r.lines, r.bytes, r.cursors, r.more),
            (1, 2, 10, 1, true)
        );
    }
}
