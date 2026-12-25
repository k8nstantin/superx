//! One try of one transcript: the batch kept from before, what happened to
//! the file, then one read of it, its lines written in file order.
//!
//! The rows and the position after them are one write of the kernel. What is
//! held of a transcript moves only when the kernel says that write is there,
//! so nothing is skipped and nothing is written twice, however a try ends. A
//! write not known to be done is kept as it is and is the first thing the next
//! try sends. One refused for good is let go, and its lines go one to a batch
//! until past its end, so that every line before the refused one is captured.

use superx_jeffe::value::RecordId;
use superx_jeffe::{Batch, Kernel, Landed, Line as Row, Pushed, Reached};
use tokio::sync::watch;

use crate::line::{self, Written};
use crate::params::{Params, Source};
use crate::report::Report;
use crate::rows::{Saved, Whose};
use crate::transcript::{self, Line, Place, Read};
use crate::{within, Error, Result, ADAPTER_NAME};

/// What a batch is of.
enum What {
    /// Lines of the transcript.
    Lines,
    /// The transcript was found with this many bytes, fewer than captured.
    Replaced { size: u64 },
    /// The session's position was this one, in another file.
    Moved(Saved),
}

/// A batch, and what is held of its transcript once it is written.
struct Ready {
    batch: Batch,
    what: What,
    offset: u64,
    lines: u64,
    /// The blank lines passed over: no row.
    blank: u64,
}

/// What the adapter holds of one transcript for as long as it lives.
pub struct Held {
    place: Place,
    session: RecordId,
    /// The offset captured up to.
    offset: u64,
    /// The rows written since the offset was last 0.
    lines: u64,
    /// Whether where transcripts are was changed since the session's position
    /// was read, so that it may name another file now.
    stale: bool,
    /// The session's newest position, when it names another file and that is
    /// not written yet.
    moved_from: Option<Saved>,
    /// A batch sent and not known to be written.
    kept: Option<Ready>,
    /// Lines that start before this offset go one to a batch: a batch that
    /// reached it was refused.
    one_by_one_to: Option<u64>,
    /// The file's size when the last read reached its end.
    settled_bytes: Option<u64>,
}

impl Held {
    /// A transcript seen for the first time: gone on with where `was` says
    /// when that names this file, else read from its start.
    #[must_use]
    pub fn new(place: Place, session: RecordId, was: Option<Saved>) -> Self {
        let mut held = Self {
            place,
            session,
            offset: 0,
            lines: 0,
            stale: false,
            moved_from: None,
            kept: None,
            one_by_one_to: None,
            settled_bytes: None,
        };
        if let Some(own) = was.as_ref().filter(|was| was.names(&held.place.path)) {
            (held.offset, held.lines) = (own.offset, own.lines);
        }
        held.sighted(was);
        held
    }

    /// The session's newest position was read: `was`. What is held stands;
    /// when `was` names another file, that is recorded by the next try.
    pub fn sighted(&mut self, was: Option<Saved>) {
        self.stale = false;
        self.moved_from = was.filter(|was| !was.names(&self.place.path));
    }

    /// Where transcripts are was changed.
    pub fn look_again(&mut self) {
        self.stale = true;
    }

    /// Whether the session's position is to be read before this transcript is
    /// read on. Not while a batch is kept: that one may be the newest.
    #[must_use]
    pub fn asks_for_its_position(&self) -> bool {
        self.stale && self.kept.is_none()
    }

    /// Whether it holds a batch not known to be written: that is sent even when
    /// the file is gone, and before anything else of its session.
    #[must_use]
    pub fn is_owed_a_batch(&self) -> bool {
        self.kept.is_some()
    }

    /// The transcript.
    #[must_use]
    pub fn place(&self) -> &Place {
        &self.place
    }

    /// The offset captured up to, and the rows written for it.
    #[must_use]
    pub fn progress(&self) -> (u64, u64) {
        (self.offset, self.lines)
    }

    /// The position as it stands, for an event that moves nothing: while a
    /// move is not recorded, still the other file's.
    fn position(&self) -> Reached {
        self.moved_from.as_ref().map_or_else(
            || Saved::at(&self.place.path, self.offset, self.lines).reached(),
            Saved::reached,
        )
    }

    fn ready(&self, on: &On<'_>, what: What, (offset, lines): (u64, u64)) -> Ready {
        Ready {
            batch: on
                .kernel
                .batch(&self.session, on.cursor_type, Reached::default()),
            what,
            offset,
            lines,
            blank: 0,
        }
    }

    /// An empty batch of lines, from the offset held.
    fn lines_from_here(&self, on: &On<'_>) -> Ready {
        self.ready(on, What::Lines, self.progress())
    }

    /// `ready` is in the database: what is held moves.
    fn landed(&mut self, ready: Ready, rows: u64, report: &mut Report) {
        let before = self.offset;
        (self.offset, self.lines) = (ready.offset, ready.lines);
        report.batches += 1;
        report.blank += ready.blank;
        match ready.what {
            What::Lines => report.lines += rows,
            What::Replaced { size } => {
                report.events += rows;
                self.one_by_one_to = None;
                self.settled_bytes = None;
                log_replaced(&self.place, before, size);
            }
            What::Moved(was) => {
                report.events += rows;
                self.moved_from = None;
                log_moved(&self.place, &was, self.offset);
            }
        }
        self.one_by_one_to = self.one_by_one_to.filter(|to| self.offset < *to);
    }
}

/// What a try works with.
pub struct On<'a> {
    /// The database.
    pub kernel: &'a Kernel,
    /// The cursor type of the adapter's positions.
    pub cursor_type: &'a RecordId,
    /// The agent's entity.
    pub agent: &'a RecordId,
    /// The parameters of this pass.
    pub params: &'a Params,
    /// What is captured this pass, and as what.
    pub source: &'a Source,
    /// The stop, honoured between lines.
    pub stop: &'a watch::Receiver<bool>,
}

impl On<'_> {
    fn is_stopped(&self) -> bool {
        *self.stop.borrow()
    }
}

/// One try of the transcript `held`, which has `size` bytes now; none when the
/// file is gone and only the batch kept is left to send. What it wrote is in
/// `report`, a failed try's included. A transcript captured whole costs no
/// read and no call.
///
/// # Errors
///
/// A write or the read failed, or a line is longer than the bound: the try has
/// failed.
pub async fn follow(
    on: &On<'_>,
    held: &mut Held,
    size: Option<u64>,
    report: &mut Report,
) -> Result<()> {
    if let Some(kept) = held.kept.take() {
        send(on, held, kept, report).await?;
    }
    let Some(size) = size.filter(|_| !held.stale && !on.is_stopped()) else {
        return Ok(());
    };
    if let Some(was) = held.moved_from.clone() {
        let row = held.whose(on.agent).moved(&was);
        let ready = held.ready(on, What::Moved(was), held.progress());
        happened(on, held, ready, row, report).await?;
    }
    if held.settled_bytes == Some(size) || on.is_stopped() {
        return Ok(());
    }
    held.settled_bytes = None;
    if size < held.offset {
        let row = held.whose(on.agent).replaced(held.offset, size);
        let ready = held.ready(on, What::Replaced { size }, (0, 0));
        happened(on, held, ready, row, report).await?;
    }
    if on.is_stopped() {
        return Ok(());
    }
    if size > held.offset {
        return read_on(on, held, report).await;
    }
    held.settled_bytes = Some(size);
    Ok(())
}

impl Held {
    fn whose<'a>(&'a self, agent: &'a RecordId) -> Whose<'a> {
        Whose {
            place: &self.place,
            session: &self.session,
            agent,
        }
    }
}

/// Writes what happened to a transcript, `row`, with the position it leads to.
async fn happened(
    on: &On<'_>,
    held: &mut Held,
    mut ready: Ready,
    row: Row,
    report: &mut Report,
) -> Result<()> {
    ready.batch.push(row); // an empty batch takes any row
    send(on, held, ready, report).await
}

/// Records a try that failed because of the file or the line, with the
/// position as it stands. Its own failure loses no line, so it is not sent
/// again. Not made while a batch is kept or the position is not known.
///
/// # Errors
///
/// The write failed.
pub async fn record_failure(
    on: &On<'_>,
    held: &Held,
    error: &Error,
    report: &mut Report,
) -> Result<()> {
    if held.kept.is_some() || held.stale {
        return Ok(());
    }
    let mut batch = on
        .kernel
        .batch(&held.session, on.cursor_type, held.position());
    batch.push(held.whose(on.agent).capture_error(error));
    on.kernel.write(&batch).await?;
    report.events += 1;
    Ok(())
}

/// One write. What is held moves when it is there; not known to be, it is kept
/// to be sent again; refused for good, it is let go, and when it held more
/// than one line those go one by one from the next try on.
async fn send(on: &On<'_>, held: &mut Held, mut ready: Ready, report: &mut Report) -> Result<()> {
    let to = Saved::at(&held.place.path, ready.offset, ready.lines);
    ready.batch.reached(to.reached());
    match on.kernel.write(&ready.batch).await {
        Ok(written) => {
            if written.landed == Landed::Before {
                log_there_already(&held.place, &to, written.rows);
            }
            held.landed(ready, crate::len64(written.rows), report);
            Ok(())
        }
        Err(e) => {
            let e = Error::from(e);
            if !e.is_refusal() {
                held.kept = Some(ready);
            } else if ready.lines.saturating_sub(held.lines) > 1 {
                held.one_by_one_to = Some(ready.offset);
            }
            Err(e)
        }
    }
}

/// How the lines of a read ended when none failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lines {
    /// Every one is written.
    All,
    /// A stop came before the last: those not yet sent are let go.
    Stopped,
}

/// One read from the offset held, and its lines written.
async fn read_on(on: &On<'_>, held: &mut Held, report: &mut Report) -> Result<()> {
    let limits = transcript::Limits {
        chunk_bytes: on.params.pass_bytes,
        line_bytes_max: on.params.line_bytes_max,
    };
    let from = held.offset;
    let read = {
        let path = &held.place.path;
        let reading = async {
            let read = transcript::read(path, from, limits).await;
            read.map_err(|source| Error::Io {
                path: path.clone(),
                source,
            })
        };
        within(on.params.call_limit(), "reading a transcript", reading).await?
    };
    report.read += 1;
    report.bytes += read.read_bytes();
    if write_lines(on, held, &read, report).await? == Lines::Stopped {
        return Ok(());
    }
    if let Some(long) = read.too_long {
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

/// The lines of `read` in file order, as many to a batch as the kernel's
/// limits allow. Between two lines a stop is looked for and the runtime let go
/// on.
async fn write_lines(
    on: &On<'_>,
    held: &mut Held,
    read: &Read,
    report: &mut Report,
) -> Result<Lines> {
    let mut filling = held.lines_from_here(on);
    for line in read.lines() {
        if on.is_stopped() {
            return Ok(Lines::Stopped);
        }
        if let Some(row) = row_of(on, held, line) {
            if let Pushed::Full(row) = filling.batch.push(row) {
                send(on, held, filling, report).await?;
                filling = held.lines_from_here(on);
                filling.batch.push(*row); // an empty batch takes any row
            }
            filling.lines += 1;
        } else {
            filling.blank += 1;
        }
        filling.offset = line.end();
        if held.one_by_one_to.is_some_and(|to| line.offset < to) {
            send(on, held, filling, report).await?;
            filling = held.lines_from_here(on);
        }
        tokio::task::yield_now().await;
    }
    if on.is_stopped() {
        return Ok(Lines::Stopped);
    }
    if filling.offset > held.offset {
        send(on, held, filling, report).await?;
    }
    Ok(Lines::All)
}

/// What `line` is written as; none for a blank one.
fn row_of(on: &On<'_>, held: &Held, line: Line<'_>) -> Option<Row> {
    let whose = held.whose(on.agent);
    match line::read(line.bytes, &on.source.roles) {
        Written::Nothing => None,
        Written::Message(m) => {
            let depth_max = usize::try_from(on.params.parsed_depth_max).unwrap_or(usize::MAX);
            let (row, why_no_copy) = whose.message(m, depth_max);
            if let Some(why) = why_no_copy {
                log_text_alone(&held.place, line.offset, why);
            }
            Some(row)
        }
        Written::Unparsed(u) => Some(whose.unparsed(u, line.offset)),
    }
}

fn log_moved(place: &Place, was: &Saved, offset: u64) {
    tracing::info!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), saved_file = %was.file, saved_offset = was.offset, offset, "the session's position named another file: this one is read from offset on");
}

fn log_replaced(place: &Place, saved_offset: u64, size: u64) {
    tracing::info!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), saved_offset, size, "the transcript is shorter than captured: read from the start");
}

fn log_there_already(place: &Place, to: &Saved, rows: usize) {
    tracing::info!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), offset = to.offset, rows, "a batch that got no answer had been written: it is there once");
}

fn log_text_alone(place: &Place, offset: u64, why: superx_jeffe::NoCopy) {
    tracing::info!(target: ADAPTER_NAME, conversation = %place.conversation, file = %place.path.display(), offset, %why, "line kept as its text alone");
}
