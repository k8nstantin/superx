//! One pass: every transcript that grew, its new complete lines written in
//! file order, then its cursor.
//!
//! What the adapter knows of each transcript (its session, the offset
//! captured up to and the lines captured) it holds in memory and reads from
//! the database once, the first time it sees that transcript. After that a
//! pass reads a transcript's size from the file system and touches the
//! database for it only when the size differs from the offset held, or a
//! cursor it could not write is still owed. A pass in which nothing grew
//! asks the database for its parameters and whether it is enabled, and
//! nothing more.
//!
//! Every kernel call and every file read runs under
//! `attr_antigravity_call_secs`. One transcript failing ends its read for
//! this pass and is recorded as `capture_error`; the pass goes on to the
//! next. Rows are written first, then the cursor: when a write fails the
//! cursor is written for the lines already written, so a later pass starts
//! at the line that failed and writes none twice.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use async_trait::async_trait;
use superx_kernel::capture::{ensure_agent, ensure_session, module_enabled, AgentAdapter, DiscoveredSource, SourceRef};
use superx_kernel::message::line_to_object;
use superx_kernel::types::{Object, RecordId, Value};
use superx_kernel::{Cursor, Kernel, NewMessage, NodeKind};
use tokio::sync::watch;

use crate::line::{self, Written};
use crate::params::{self, Params};
use crate::transcript::{self, Transcript};
use crate::{Error, Result, ADAPTER_NAME, AGENT_NAME, CURSOR_CATEGORY, CURSOR_DESCRIPTION, CURSOR_TYPE};

/// The telemetry event a line that is not a message, or a replaced
/// transcript, is recorded as.
pub const TRANSCRIPT_EVENT: &str = "transcript_event";
/// The telemetry event a transcript that failed a pass is recorded as, as
/// the kernel's engine records a poll that failed.
pub const CAPTURE_ERROR: &str = "capture_error";
/// The kind of a line that is not a JSON object.
pub const UNPARSED: &str = "unparsed";
/// The kind of a transcript found shorter than the offset captured.
pub const REPLACED: &str = "transcript_replaced";

/// The cursor's metadata: the transcript's path.
pub const CURSOR_FILE: &str = "file";
/// The cursor's metadata: the byte offset captured up to.
pub const CURSOR_OFFSET: &str = "offset";
/// The cursor's metadata: the lines captured so far.
pub const CURSOR_LINES: &str = "lines";

/// What a pass writes, and nothing else: the seam a test wraps to make a
/// write fail or to count the writes.
#[async_trait]
pub trait Writes: Send + Sync {
    /// One `message` row, with the line's text whole.
    async fn message(&self, message: NewMessage, raw_text: String) -> superx_kernel::Result<()>;
    /// One telemetry event about a session.
    async fn event(&self, event: &str, payload: Object, subject: RecordId, agent: RecordId) -> superx_kernel::Result<()>;
    /// One cursor of a session's transcript.
    async fn cursor(&self, session: RecordId, last_processed: String, metadata: Object) -> superx_kernel::Result<()>;
}

#[async_trait]
impl Writes for Kernel {
    async fn message(&self, message: NewMessage, raw_text: String) -> superx_kernel::Result<()> {
        self.log_message_line(message, Some(raw_text)).await.map(|_| ())
    }

    async fn event(&self, event: &str, payload: Object, subject: RecordId, agent: RecordId) -> superx_kernel::Result<()> {
        self.log_telemetry_for_agent(event, Value::Object(payload), Some(subject), Some(agent)).await.map(|_| ())
    }

    async fn cursor(&self, session: RecordId, last_processed: String, metadata: Object) -> superx_kernel::Result<()> {
        self.write_cursor(session, CURSOR_TYPE, Some(last_processed), Some(metadata)).await.map(|_| ())
    }
}

/// The adapter's two names, as `ensure_agent` takes them. It is never placed
/// in the kernel's `ADAPTERS`; nothing calls its discover or poll.
struct Identity;

#[async_trait]
impl AgentAdapter for Identity {
    fn name(&self) -> &'static str {
        ADAPTER_NAME
    }

    fn agent_name(&self) -> &'static str {
        AGENT_NAME
    }

    async fn discover(&self, _kernel: &Kernel) -> superx_kernel::Result<Vec<DiscoveredSource>> {
        Ok(Vec::new())
    }

    async fn poll(&self, _kernel: &Kernel, _source: &SourceRef) -> superx_kernel::Result<u64> {
        Ok(0)
    }
}

/// How a pass went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It read every transcript it found.
    Ran,
    /// The operator switched the adapter off: it captured nothing.
    Disabled,
    /// `attr_antigravity_poll_secs` is 0: it captured nothing.
    Paused,
}

/// What one pass did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub outcome: Outcome,
    /// Rows written.
    pub lines: u64,
    /// The conversations whose transcript failed this pass.
    pub failed: Vec<String>,
    /// Whether a transcript was left with bytes a pass at once would take.
    pub more: bool,
}

/// What the adapter holds of one transcript while the process lives.
struct Held {
    conversation: String,
    session: RecordId,
    agent: RecordId,
    /// The offset captured up to.
    offset: u64,
    /// The offset the newest cursor in the database says.
    saved: u64,
    /// The rows written so far.
    lines: u64,
}

/// What one transcript's read did.
#[derive(Debug, Default)]
struct Took {
    lines: u64,
    more: bool,
}

/// The adapter's memory across passes. A new value is a restart.
pub struct Capture {
    params: Params,
    agent: Option<RecordId>,
    cursor_type: bool,
    held: BTreeMap<PathBuf, Held>,
    first_sights: u64,
    refused: Vec<&'static str>,
}

impl Default for Capture {
    fn default() -> Self {
        Self::new()
    }
}

impl Capture {
    /// Nothing held yet; every parameter its fallback until the first pass.
    #[must_use]
    pub fn new() -> Self {
        Self {
            params: params::fallback(params::home().as_deref()).params,
            agent: None,
            cursor_type: false,
            held: BTreeMap::new(),
            first_sights: 0,
            refused: Vec::new(),
        }
    }

    /// The parameters the last pass read.
    #[must_use]
    pub fn params(&self) -> &Params {
        &self.params
    }

    /// How many transcripts were read from the database on first sight.
    #[must_use]
    pub fn first_sights(&self) -> u64 {
        self.first_sights
    }

    /// One pass. A stop is honored between transcripts and between lines:
    /// the lines written get their cursor first.
    ///
    /// # Errors
    ///
    /// The pass failed whole: its parameters, whether it is enabled, or the
    /// list of transcripts could not be read. One transcript failing is no
    /// error of the pass; it is in the report.
    pub async fn pass(&mut self, kernel: &Kernel, writes: &dyn Writes, stop: &watch::Receiver<bool>) -> Result<Report> {
        let resolved = within(self.params.call_secs, "reading the parameters", params::resolve(kernel)).await?;
        let refused: Vec<&'static str> = resolved.refused().map(|s| s.name).collect();
        if refused != self.refused {
            for s in resolved.refused() {
                tracing::warn!(target: ADAPTER_NAME, parameter = s.name, wanted = s.wanted, "a value of the wrong shape is refused; its fallback runs");
            }
            self.refused = refused;
        }
        self.params = resolved.params;
        let secs = self.params.call_secs;
        let mut report = Report { outcome: Outcome::Ran, lines: 0, failed: Vec::new(), more: false };
        if !within(secs, "asking whether it is enabled", module_enabled(kernel, NodeKind::Adapter, ADAPTER_NAME)).await? {
            report.outcome = Outcome::Disabled;
            return Ok(report);
        }
        if self.params.poll_secs == 0 {
            report.outcome = Outcome::Paused;
            return Ok(report);
        }
        let root = self.params.root.clone();
        let found = within_io(secs, "listing the transcripts", &root, transcript::find(&root, &self.params.transcript)).await?;
        if found.is_empty() {
            tracing::debug!(target: ADAPTER_NAME, root = %root.display(), "no transcript found");
        }
        for t in &found {
            if *stop.borrow() {
                break;
            }
            match self.transcript(kernel, writes, t, stop).await {
                Ok(took) => {
                    report.lines += took.lines;
                    report.more |= took.more;
                }
                Err(e) => {
                    tracing::warn!(target: ADAPTER_NAME, file = %t.path.display(), error = %e, "a transcript failed this pass");
                    report.failed.push(t.conversation.clone());
                    if let Err(not) = self.record_failure(kernel, writes, t, &e).await {
                        tracing::warn!(target: ADAPTER_NAME, file = %t.path.display(), error = %not, "the failure could not be recorded");
                    }
                }
            }
        }
        Ok(report)
    }

    /// One transcript: what it holds past the offset held, then its cursor.
    async fn transcript(&mut self, kernel: &Kernel, writes: &dyn Writes, t: &Transcript, stop: &watch::Receiver<bool>) -> Result<Took> {
        let secs = self.params.call_secs;
        let size = within_io(secs, "reading a transcript's size", &t.path, tokio::fs::metadata(&t.path)).await?.len();
        if !self.held.contains_key(&t.path) {
            let held = self.first_sight(kernel, t).await?;
            self.held.insert(t.path.clone(), held);
        }
        let Some(held) = self.held.get_mut(&t.path) else {
            return Ok(Took::default());
        };
        let mut took = Took::default();
        if size == held.offset && held.saved == held.offset {
            return Ok(took);
        }
        if size < held.offset {
            let payload = object([
                ("kind", Value::String(REPLACED.to_string())),
                ("session", Value::String(held.conversation.clone())),
                ("file", path_value(&t.path)),
                ("saved_offset", number(held.offset)),
                ("size", number(size)),
            ]);
            within(secs, "recording a replaced transcript", writes.event(TRANSCRIPT_EVENT, payload, held.session.clone(), held.agent.clone())).await?;
            held.offset = 0;
            held.lines = 0;
        }
        let mut failure = None;
        if size > held.offset {
            let read = within_io(secs, "reading a transcript", &t.path, transcript::read(&t.path, held.offset, self.params.pass_bytes)).await?;
            took.more = read.more;
            for line in read.lines {
                if *stop.borrow() {
                    took.more = true;
                    break;
                }
                let end = line.end();
                let wrote = match line::read(&line.bytes, &self.params.roles) {
                    Written::Nothing => None,
                    Written::Message(m) => {
                        let message = NewMessage {
                            session: held.session.clone(),
                            agent: held.agent.clone(),
                            role: m.role,
                            content: m.content,
                            raw: Some(line_to_object(&m.object)),
                            seq: m.seq,
                            emitted_at: m.emitted_at,
                        };
                        Some(within(secs, "writing a message", writes.message(message, m.text)).await)
                    }
                    Written::Unparsed(u) => {
                        let mut payload = object([
                            ("kind", Value::String(UNPARSED.to_string())),
                            ("session", Value::String(held.conversation.clone())),
                            ("file", path_value(&t.path)),
                            ("offset", number(line.offset)),
                            ("raw_text", Value::String(u.text)),
                        ]);
                        if u.lossy {
                            payload.insert("lossy".to_string(), Value::Bool(true));
                        }
                        Some(within(secs, "writing an unparsed line", writes.event(TRANSCRIPT_EVENT, payload, held.session.clone(), held.agent.clone())).await)
                    }
                };
                match wrote {
                    None => {}
                    Some(Ok(())) => {
                        held.lines += 1;
                        took.lines += 1;
                    }
                    Some(Err(e)) => {
                        failure = Some(e);
                        took.more = false;
                        break;
                    }
                }
                held.offset = end;
            }
        }
        if held.offset != held.saved {
            let metadata = object([
                (CURSOR_FILE, path_value(&t.path)),
                (CURSOR_OFFSET, number(held.offset)),
                (CURSOR_LINES, number(held.lines)),
            ]);
            let written = within(secs, "writing the cursor", writes.cursor(held.session.clone(), held.offset.to_string(), metadata)).await;
            match (written, &failure) {
                (Ok(()), _) => held.saved = held.offset,
                (Err(e), None) => return Err(e),
                (Err(e), Some(_)) => {
                    tracing::warn!(target: ADAPTER_NAME, file = %t.path.display(), error = %e, "the cursor is owed until a later pass writes it");
                }
            }
        }
        match failure {
            Some(e) => Err(e),
            None => Ok(took),
        }
    }

    /// The first sight of a transcript: its agent, the cursor type and its
    /// session made or found, and its newest cursor read.
    async fn first_sight(&mut self, kernel: &Kernel, t: &Transcript) -> Result<Held> {
        let secs = self.params.call_secs;
        let agent = self.agent(kernel).await?;
        if !self.cursor_type {
            within(secs, "making the cursor type", kernel.ensure_cursor_type(CURSOR_TYPE, CURSOR_CATEGORY, CURSOR_DESCRIPTION)).await?;
            self.cursor_type = true;
        }
        let locator = t.path.to_string_lossy();
        let session = within(secs, "making the session", ensure_session(kernel, &agent, AGENT_NAME, &t.conversation, &locator)).await?;
        let cursor = within(secs, "reading the cursor", kernel.latest_cursor(session.clone(), CURSOR_TYPE)).await?;
        let (offset, lines) = match cursor {
            Some(c) => position(&c)?,
            None => (0, 0),
        };
        self.first_sights += 1;
        Ok(Held { conversation: t.conversation.clone(), session, agent, offset, saved: offset, lines })
    }

    /// The agent entity, made once.
    async fn agent(&mut self, kernel: &Kernel) -> Result<RecordId> {
        if let Some(agent) = &self.agent {
            return Ok(agent.clone());
        }
        let agent = within(self.params.call_secs, "making the agent", ensure_agent(kernel, &Identity)).await?;
        self.agent = Some(agent.clone());
        Ok(agent)
    }

    /// A transcript that failed this pass, as `capture_error`: about its
    /// session when it has one, else about the agent.
    async fn record_failure(&mut self, kernel: &Kernel, writes: &dyn Writes, t: &Transcript, e: &Error) -> Result<()> {
        let (subject, agent) = match self.held.get(&t.path) {
            Some(held) => (held.session.clone(), held.agent.clone()),
            None => {
                let agent = self.agent(kernel).await?;
                (agent.clone(), agent)
            }
        };
        let payload = object([
            ("source", Value::String(format!("{AGENT_NAME}/{}", t.conversation))),
            ("error", Value::String(e.to_string())),
        ]);
        within(self.params.call_secs, "recording a failed transcript", writes.event(CAPTURE_ERROR, payload, subject, agent)).await
    }
}

/// The offset and the lines a cursor says.
///
/// # Errors
///
/// [`Error::Corrupt`] when its metadata holds no whole offset and lines: a
/// cursor the adapter never writes, which is never taken for zero.
pub fn position(cursor: &Cursor) -> Result<(u64, u64)> {
    let field = |name: &str| {
        cursor
            .metadata
            .as_ref()
            .and_then(|m| m.get(name))
            .and_then(|v| match v {
                Value::Number(n) => n.to_int(),
                _ => None,
            })
            .and_then(|i| u64::try_from(i).ok())
    };
    match (field(CURSOR_OFFSET), field(CURSOR_LINES)) {
        (Some(offset), Some(lines)) => Ok((offset, lines)),
        _ => Err(Error::Corrupt(format!("cursor {:?} holds no offset and lines", cursor.id))),
    }
}

/// `step`, unless it runs past `secs` seconds.
async fn within<T, E: Into<Error>>(secs: u64, what: &'static str, step: impl Future<Output = std::result::Result<T, E>>) -> Result<T> {
    match tokio::time::timeout(Duration::from_secs(secs), step).await {
        Ok(out) => out.map_err(Into::into),
        Err(_) => Err(Error::TimedOut { what, secs }),
    }
}

/// A file-system step, unless it runs past `secs` seconds; its error names
/// `path`.
async fn within_io<T>(secs: u64, what: &'static str, path: &Path, step: impl Future<Output = std::io::Result<T>>) -> Result<T> {
    within(secs, what, async { step.await.map_err(|source| Error::Io { path: path.to_path_buf(), source }) }).await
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
