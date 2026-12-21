//! One try of one transcript (spec steps 7 and 8): its first sight, its
//! read, its lines written in file order, its events and its cursor.
//!
//! Rows are written first, then the cursor: when a write fails the cursor
//! is written for the lines already written, so the next try starts at the
//! line that failed and writes none twice.

use std::path::Path;
use std::time::Duration;

use superx_kernel::message::{nesting_depth, parsed_copy};
use superx_kernel::types::{Object, RecordId, Value};
use superx_kernel::{Cursor, NewMessage};
use tokio::sync::watch;

use crate::line::{self, Written};
use crate::params::Params;
use crate::store::Store;
use crate::transcript::{self, Line, Transcript};
use crate::{within, Error, Result, ADAPTER_NAME};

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
pub(crate) struct Held {
    pub(crate) conversation: String,
    pub(crate) session: RecordId,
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
    /// A cursor at this offset is owed whatever the database's says: after
    /// a transcript was moved or replaced, so its cursor names this file at
    /// 0 before any line is read.
    owed: bool,
}

impl Held {
    fn owes_cursor(&self) -> bool {
        self.owed || self.offset != self.saved
    }
}

/// What one transcript's try did.
#[derive(Debug, Default)]
pub(crate) struct Took {
    pub(crate) read: u64,
    pub(crate) lines: u64,
    pub(crate) blank: u64,
    pub(crate) bytes: u64,
    pub(crate) cursors: u64,
    pub(crate) more: bool,
    pub(crate) stopped: bool,
}

/// What a step on one transcript works with.
pub(crate) struct On<'a> {
    pub(crate) store: &'a dyn Store,
    pub(crate) params: &'a Params,
    pub(crate) agent: &'a RecordId,
    pub(crate) t: &'a Transcript,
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

/// The first sight of a transcript: its session made or found and its
/// newest cursor read, used only when it names this file.
pub(crate) async fn first_sight(on: &On<'_>) -> Result<Held> {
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
        owed: false,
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
    // Owed at once, whatever the other cursor's offset: the next start
    // finds a cursor that names this file and records nothing.
    held.owed = true;
    Ok(held)
}

/// What a transcript holds past the offset held, then its cursor; what it
/// wrote is in `took`.
pub(crate) async fn read_on(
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
        write_cursor(on, held).await?;
        took.cursors += 1;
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
    for line in &read.lines() {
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
async fn write_line(on: &On<'_>, held: &Held, line: &Line<'_>) -> Result<bool> {
    match line::read(line.bytes, &on.params.roles) {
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
async fn write_message(on: &On<'_>, held: &Held, line: &Line<'_>, m: line::Message) -> Result<()> {
    let depth_max = usize::try_from(on.params.parsed_depth_max).unwrap_or(usize::MAX);
    let raw = parsed_copy(&m.object, depth_max);
    if raw.is_none() {
        let depth = nesting_depth(&m.object);
        tracing::info!(target: ADAPTER_NAME, conversation = %held.conversation, file = %on.t.path.display(), offset = line.offset, depth, depth_max, "line kept as its text alone: nested deeper than the parsed copy allows");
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
    tracing::info!(target: ADAPTER_NAME, conversation = %held.conversation, file = %on.t.path.display(), offset = held.offset, size, "the transcript is shorter than captured: read from the start");
    (held.offset, held.lines) = (0, 0);
    // A cursor at 0 before any line is read: a kill after this does not
    // record the replacement again.
    held.owed = true;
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
    held.owed = false;
    Ok(())
}

pub(crate) fn object<const N: usize>(fields: [(&str, Value); N]) -> Object {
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
