//! One try of one transcript (spec steps 7 and 8): its first sight, its
//! read, its lines written in file order, its events and its cursor.
//!
//! Rows are written first, then the cursor. When a write fails the cursor
//! is written for the lines already written, so the next try starts at the
//! line that failed and writes none twice; when the cursor's own write
//! fails the cursor is owed, and the next try writes it before anything
//! else and reads no line again.

use std::path::Path;
use std::time::Duration;

use superx_kernel::message::{nesting_depth, parsed_copy};
use superx_kernel::types::{Object, RecordId, Value};
use superx_kernel::{Cursor, NewMessage};
use tokio::sync::watch;

use crate::line::{self, Written};
use crate::params::{whole, Params, Source};
use crate::report::Report;
use crate::store::Store;
use crate::transcript::{self, Line, Place, Read};
use crate::{within, Error, Result, ADAPTER_NAME};

/// The telemetry event of a line that is not a message, or of a transcript
/// replaced or moved.
pub const TRANSCRIPT_EVENT: &str = "transcript_event";
/// The kind of a line that is not a JSON object.
pub const UNPARSED: &str = "unparsed";
/// The kind of a transcript found shorter than the offset captured.
pub const REPLACED: &str = "transcript_replaced";
/// The kind of a transcript whose newest cursor names another file.
pub const MOVED: &str = "transcript_moved";

/// The cursor's metadata, and the events': the transcript's path.
const FILE: &str = "file";
/// The cursor's metadata, and the events': a byte offset.
const OFFSET: &str = "offset";
/// The cursor's metadata: the rows written since the offset was last 0.
const LINES: &str = "lines";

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
/// [`Error::BadCursor`] when its metadata holds no file with a whole offset
/// and lines: a cursor the adapter never writes, never taken for zero.
pub fn saved(cursor: &Cursor) -> Result<Saved> {
    let field = |name: &str| cursor.metadata.as_ref().and_then(|m| m.get(name));
    let (Some(Value::String(file)), Some(offset), Some(lines)) = (
        field(FILE),
        field(OFFSET).and_then(whole),
        field(LINES).and_then(whole),
    ) else {
        return Err(Error::BadCursor {
            id: Box::new(cursor.id.clone()),
        });
    };
    Ok(Saved {
        file: file.clone(),
        offset,
        lines,
    })
}

/// What is known of a session's newest cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sight {
    /// Nothing yet: it is read, and says where to start.
    None,
    /// It was read, but where transcripts are was changed since, so it may
    /// name another file now: it is read again, and what is held stands.
    Stale,
    /// It names this file, or there is none.
    Read,
}

/// What the adapter holds of one transcript while the process lives.
pub struct Held {
    session: RecordId,
    /// What is known of the session's newest cursor.
    sight: Sight,
    /// The offset captured up to.
    offset: u64,
    /// The offset the newest cursor in the database says.
    saved: u64,
    /// The rows written since the offset was last 0.
    lines: u64,
    /// Whether a cursor is owed whatever the offsets say: after a move or a
    /// replacement, at offset 0.
    owed: bool,
    /// The file's size when the last read reached its end.
    settled_bytes: Option<u64>,
    /// `attr_antigravity_line_bytes_max` when a line was found longer.
    too_long_at_bytes: Option<u64>,
}

impl Held {
    /// A transcript whose session was just made or found.
    #[must_use]
    pub fn new(session: RecordId) -> Self {
        Self {
            session,
            sight: Sight::None,
            offset: 0,
            saved: 0,
            lines: 0,
            owed: false,
            settled_bytes: None,
            too_long_at_bytes: None,
        }
    }

    /// Its session entity.
    #[must_use]
    pub fn session(&self) -> &RecordId {
        &self.session
    }

    /// Whether it waits at a line longer than the bound while the bound is
    /// `line_bytes_max`, the value it failed at.
    #[must_use]
    pub fn waits_at_a_long_line(&self, line_bytes_max: u64) -> bool {
        self.too_long_at_bytes == Some(line_bytes_max)
    }

    /// Where transcripts are was changed: the session's newest cursor is
    /// read again before anything else, and a line that waited is tried.
    pub fn look_again(&mut self) {
        if self.sight == Sight::Read {
            self.sight = Sight::Stale;
        }
        self.too_long_at_bytes = None;
    }

    fn owes_cursor(&self) -> bool {
        self.owed || self.offset != self.saved
    }

    /// Read again from the first byte, with a cursor that says so owed.
    fn start_over(&mut self) {
        (self.offset, self.lines, self.owed) = (0, 0, true);
    }
}

/// What a try works with.
pub struct On<'a> {
    /// The database.
    pub store: &'a dyn Store,
    /// The parameters of this pass.
    pub params: &'a Params,
    /// What is captured this pass, and as what.
    pub source: &'a Source,
    /// The agent entity.
    pub agent: &'a RecordId,
    /// The transcript.
    pub place: &'a Place,
    /// The stop, honoured between lines.
    pub stop: &'a watch::Receiver<bool>,
}

impl On<'_> {
    fn limit(&self) -> Duration {
        self.params.call_limit()
    }

    /// One `transcript_event` of `kind` about this transcript, with
    /// `fields` beside the ones every such event holds.
    async fn event<const N: usize>(
        &self,
        held: &Held,
        kind: &str,
        fields: [(&str, Value); N],
    ) -> Result<()> {
        let mut payload = object([
            ("kind", Value::String(kind.to_string())),
            ("session", Value::String(self.place.conversation.clone())),
            (FILE, path_value(&self.place.path)),
        ]);
        payload.extend(object(fields));
        within(
            self.limit(),
            "writing a transcript event",
            self.store
                .event(TRANSCRIPT_EVENT, payload, &held.session, self.agent),
        )
        .await
    }
}

/// One try: what `size` says the transcript holds past the offset held,
/// then its cursor. What it wrote is in `report`, a failed try's included.
/// A transcript wholly captured is neither read nor asked about.
///
/// # Errors
///
/// A call or the read failed, or a line is longer than the bound: the try
/// has failed.
pub async fn follow(on: &On<'_>, held: &mut Held, size: u64, report: &mut Report) -> Result<()> {
    if held.sight != Sight::Read {
        first_sight(on, held, size, report).await?;
    }
    if held.owes_cursor() {
        write_cursor(on, held, report).await?;
    }
    if held.settled_bytes == Some(size) {
        return Ok(());
    }
    held.settled_bytes = None;
    held.too_long_at_bytes = None;
    if size < held.offset {
        replaced(on, held, size, report).await?;
        write_cursor(on, held, report).await?;
    }
    if size > held.offset {
        return read_on(on, held, report).await;
    }
    held.settled_bytes = Some(size);
    Ok(())
}

/// The first sight of a transcript: its session's newest cursor, which is
/// this transcript's only when it names this file. What was captured of this
/// file while the process lived is held, and is not read again: a cursor
/// that came to name another file since is answered with one for this file,
/// at the offset held.
async fn first_sight(on: &On<'_>, held: &mut Held, size: u64, report: &mut Report) -> Result<()> {
    let cursor = within(
        on.limit(),
        "reading the cursor",
        on.store.latest_cursor(&held.session),
    )
    .await?;
    if let Some(cursor) = cursor {
        let was = saved(&cursor)?;
        let ours = was.file == on.place.path.to_string_lossy();
        if ours && held.sight == Sight::None {
            (held.offset, held.saved, held.lines) = (was.offset, was.offset, was.lines);
        } else if !ours {
            let fields = [
                ("saved_file", Value::String(was.file.clone())),
                ("saved_offset", number(was.offset)),
            ];
            on.event(held, MOVED, fields).await?;
            report.events += 1;
            if held.sight == Sight::None {
                log_moved(on.place, &was, size);
                held.start_over();
            } else {
                log_back(on.place, held.offset, &was, size);
                held.owed = true;
            }
        }
    }
    held.sight = Sight::Read;
    Ok(())
}

/// A transcript found shorter than the offset captured: recorded, and read
/// again from its start.
async fn replaced(on: &On<'_>, held: &mut Held, size: u64, report: &mut Report) -> Result<()> {
    let fields = [
        ("saved_offset", number(held.offset)),
        ("size", number(size)),
    ];
    on.event(held, REPLACED, fields).await?;
    report.events += 1;
    log_replaced(on.place, held.offset, size);
    held.start_over();
    Ok(())
}

/// How the lines of a read ended when none failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lines {
    /// Every one is written.
    All,
    /// A stop came before the last.
    Stopped,
}

/// One read from the offset held, its lines written, then their cursor.
async fn read_on(on: &On<'_>, held: &mut Held, report: &mut Report) -> Result<()> {
    let limits = transcript::Limits {
        chunk_bytes: on.params.pass_bytes,
        line_bytes_max: on.params.line_bytes_max,
    };
    let path = &on.place.path;
    let reading = async {
        let read = transcript::read(path, held.offset, limits).await;
        read.map_err(|source| Error::Io {
            path: path.clone(),
            source,
        })
    };
    let read = within(on.limit(), "reading a transcript", reading).await?;
    report.read += 1;
    report.bytes += read.read_bytes();
    let from = held.offset;
    let wrote = write_lines(on, held, &read, report).await;
    if held.owes_cursor() {
        if let Err(cursor) = write_cursor(on, held, report).await {
            // The line's failure is the one that ended the try; the cursor
            // stays owed, so its own failure loses nothing.
            let Err(line) = wrote else { return Err(cursor) };
            log_cursor_owed(on.place, held.offset, &cursor);
            return Err(line);
        }
    }
    if wrote? == Lines::Stopped {
        return Ok(());
    }
    if let Some(long) = read.too_long {
        held.too_long_at_bytes = Some(limits.line_bytes_max);
        return Err(Error::LineTooLong {
            offset: long.offset,
            seen_bytes: long.seen_bytes,
            max_bytes: limits.line_bytes_max,
        });
    }
    if read.more {
        report.more |= held.offset > from;
    } else {
        held.settled_bytes = Some(read.reached());
    }
    Ok(())
}

/// The lines of `read` written in file order, the offset held moved past
/// each one written. A stop ends it before the next line.
async fn write_lines(
    on: &On<'_>,
    held: &mut Held,
    read: &Read,
    report: &mut Report,
) -> Result<Lines> {
    for line in read.lines() {
        if *on.stop.borrow() {
            report.stopped = true;
            return Ok(Lines::Stopped);
        }
        match line::read(line.bytes, &on.source.roles) {
            Written::Nothing => report.blank += 1,
            Written::Message(m) => {
                write_message(on, held, line, m).await?;
                held.lines += 1;
                report.lines += 1;
            }
            Written::Unparsed(u) => {
                write_unparsed(on, held, line, u).await?;
                held.lines += 1;
                report.lines += 1;
            }
        }
        held.offset = line.end();
    }
    Ok(Lines::All)
}

/// A line that is not a JSON object, whole.
async fn write_unparsed(on: &On<'_>, held: &Held, line: Line<'_>, u: line::Unparsed) -> Result<()> {
    let (offset, text) = (
        (OFFSET, number(line.offset)),
        ("raw_text", Value::String(u.text)),
    );
    if u.lossy {
        let lossy = ("lossy", Value::Bool(true));
        on.event(held, UNPARSED, [offset, text, lossy]).await
    } else {
        on.event(held, UNPARSED, [offset, text]).await
    }
}

/// A message, its parsed copy kept only when it nests no deeper than
/// `attr_antigravity_parsed_depth_max`; its text is kept whole always.
async fn write_message(on: &On<'_>, held: &Held, line: Line<'_>, m: line::Message) -> Result<()> {
    let depth_max = usize::try_from(on.params.parsed_depth_max).unwrap_or(usize::MAX);
    let raw = parsed_copy(&m.object, depth_max);
    if raw.is_none() {
        log_text_alone(on.place, line.offset, nesting_depth(&m.object), depth_max);
    }
    // Held once while the row is written: its parsed copy is in the row.
    drop(m.object);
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

/// The session's cursor at the offset held.
async fn write_cursor(on: &On<'_>, held: &mut Held, report: &mut Report) -> Result<()> {
    let metadata = object([
        (FILE, path_value(&on.place.path)),
        (OFFSET, number(held.offset)),
        (LINES, number(held.lines)),
    ]);
    within(
        on.limit(),
        "writing the cursor",
        on.store
            .cursor(&held.session, held.offset.to_string(), metadata),
    )
    .await?;
    (held.saved, held.owed) = (held.offset, false);
    report.cursors += 1;
    Ok(())
}

/// An object of `fields`.
pub(crate) fn object<const N: usize>(fields: [(&str, Value); N]) -> Object {
    let mut out = Object::new();
    for (k, v) in fields {
        out.insert(k.to_string(), v);
    }
    out
}

/// A count as the database holds one. A file's size is an i64 to every
/// system this runs on, so none is ever cut to the bound.
fn number(n: u64) -> Value {
    Value::Number(i64::try_from(n).unwrap_or(i64::MAX).into())
}

fn path_value(path: &Path) -> Value {
    Value::String(path.to_string_lossy().into_owned())
}

fn log_moved(place: &Place, was: &Saved, size: u64) {
    tracing::info!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), saved_file = %was.file, offset = was.offset, size, "the cursor names another file: read from the start");
}

fn log_back(place: &Place, offset: u64, was: &Saved, size: u64) {
    tracing::info!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), saved_file = %was.file, offset, size, "the cursor names another file: this one is read on from where it was left");
}

fn log_replaced(place: &Place, offset: u64, size: u64) {
    tracing::info!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), offset, size, "the transcript is shorter than captured: read from the start");
}

fn log_cursor_owed(place: &Place, offset: u64, e: &Error) {
    tracing::debug!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), offset, error = %e, "the cursor of the lines before the one that failed was not written either: it is owed");
}

fn log_text_alone(place: &Place, offset: u64, depth: usize, depth_max: usize) {
    tracing::info!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), offset, depth, depth_max, "line kept as its text alone: nested deeper than the parsed copy allows");
}
