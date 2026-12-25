//! What the adapter holds of one owner of files, a session or the agent: how
//! far each of its transcripts is captured, which version of each side file,
//! and a batch not known to be written.
//!
//! The rows of a batch and the position after them are one write of the
//! kernel, and what is held moves only when the kernel says that write is
//! there. So nothing is skipped and nothing is written twice, however a try
//! ends. A write not known to be done is kept as it is, and while it is kept
//! nothing else is written for its owner: a later position would name less
//! than the kept one. One refused for good is let go, and what was in it goes
//! one by one from then on, so that all but the refused is captured.

use std::collections::{BTreeMap, BTreeSet};

use superx_jeffe::value::RecordId;
use superx_jeffe::{Batch, Kernel, Landed, Line as Row, Reached};
use tokio::sync::watch;

use crate::names::Ids;
use crate::params::Params;
use crate::report::Report;
use crate::rows::{reached_to, reached_versions, Reach, Reaches, Versions, Whose};
use crate::tree::{Kind, Place};
use crate::{len64, Error, Result, ADAPTER_NAME};

/// What a try works with.
#[derive(Clone, Copy)]
pub struct On<'a> {
    /// The database.
    pub kernel: &'a Kernel,
    /// What its rows are written with.
    pub ids: &'a Ids,
    /// The parameters of this pass.
    pub params: &'a Params,
    /// The stop, honoured between two lines and between two files.
    pub stop: &'a watch::Receiver<bool>,
}

impl On<'_> {
    /// Whether a stop came.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        *self.stop.borrow()
    }

    /// An empty batch of `held`'s, with a position of the type its files of
    /// `kind` have.
    #[must_use]
    pub fn batch(&self, held: &Held, kind: Kind, at: Reached) -> Batch {
        let cursor_type = match kind {
            Kind::Transcript => &self.ids.offset_type,
            Kind::Side => &self.ids.version_type,
        };
        self.kernel.batch(&held.entity, cursor_type, at)
    }
}

/// Lines of one transcript, in a batch.
#[derive(Debug, Clone)]
pub struct Lines {
    /// The transcript.
    pub place: Place,
    /// How far it is captured once they are written.
    pub to: Reach,
    /// The blank lines passed over: no row.
    pub blank: u64,
}

/// Side files, in a batch.
#[derive(Debug, Clone)]
pub struct SideFiles {
    /// Those in it.
    pub places: Vec<Place>,
    /// Every version captured once they are written.
    pub versions: Versions,
}

/// What a batch is of.
#[derive(Debug, Clone)]
pub enum What {
    /// Lines of a transcript.
    Lines(Lines),
    /// A transcript was found with `size` bytes, fewer than captured.
    Replaced {
        /// The transcript.
        place: Place,
        /// Its size.
        size: u64,
    },
    /// Side files.
    SideFiles(SideFiles),
}

/// A batch, and what it is of.
pub struct Ready {
    /// The rows.
    pub batch: Batch,
    /// What they are of.
    pub what: What,
}

/// What is held of one transcript beside how far it is captured.
#[derive(Debug, Default)]
struct Following {
    /// Lines that start before this offset go one to a batch: a batch that
    /// reached it was refused.
    one_by_one_to: Option<u64>,
    /// The file's size when the last read reached its end.
    settled_bytes: Option<u64>,
}

/// What is held of one owner for as long as the adapter lives.
pub struct Held {
    entity: RecordId,
    reaches: Reaches,
    versions: Versions,
    /// A batch sent and not known to be written.
    kept: Option<Ready>,
    following: BTreeMap<String, Following>,
    /// The side files that go one to a batch: a batch of them was refused.
    one_by_one: BTreeSet<String>,
}

impl Held {
    /// An owner seen for the first time, gone on with where its positions say.
    #[must_use]
    pub fn new(entity: RecordId, reaches: Reaches, versions: Versions) -> Self {
        Self {
            entity,
            reaches,
            versions,
            kept: None,
            following: BTreeMap::new(),
            one_by_one: BTreeSet::new(),
        }
    }

    /// How far each transcript is captured; one not there gave nothing yet.
    #[must_use]
    pub fn reaches(&self) -> &Reaches {
        &self.reaches
    }

    /// Which version of each side file is captured.
    #[must_use]
    pub fn versions(&self) -> &Versions {
        &self.versions
    }

    /// Whether it holds a batch not known to be written: that is sent even
    /// when its files are gone, and before anything else of its owner.
    #[must_use]
    pub fn is_owed_a_batch(&self) -> bool {
        self.kept.is_some()
    }

    /// The files the batch kept is of; none when none is kept.
    #[must_use]
    pub fn owed(&self) -> Vec<Place> {
        match self.kept.as_ref().map(|kept| &kept.what) {
            Some(What::Lines(lines)) => vec![lines.place.clone()],
            Some(What::Replaced { place, .. }) => vec![place.clone()],
            Some(What::SideFiles(files)) => files.places.clone(),
            None => Vec::new(),
        }
    }

    /// How far the transcript with the path `key` is captured.
    #[must_use]
    pub fn reach(&self, key: &str) -> Reach {
        // A transcript no position names is read from its start.
        self.reaches.get(key).copied().unwrap_or(Reach::START)
    }

    /// Whether the transcript was read to its end when it had `size` bytes.
    #[must_use]
    pub fn is_settled(&self, key: &str, size: u64) -> bool {
        let following = self.following.get(key);
        following.is_some_and(|f| f.settled_bytes == Some(size))
    }

    /// The transcript was read to its end, at `size` bytes; none while it is
    /// not known to be.
    pub fn settle(&mut self, key: &str, size: Option<u64>) {
        self.following(key).settled_bytes = size;
    }

    /// Whether the line of a transcript that starts at `offset` goes alone.
    #[must_use]
    pub fn line_goes_alone(&self, key: &str, offset: u64) -> bool {
        let to = self.following.get(key).and_then(|f| f.one_by_one_to);
        to.is_some_and(|to| offset < to)
    }

    /// Whether a side file goes alone.
    #[must_use]
    pub fn file_goes_alone(&self, key: &str) -> bool {
        self.one_by_one.contains(key)
    }

    /// Whose rows those of the file at `place` are.
    #[must_use]
    pub fn whose<'a>(&'a self, place: &'a Place, agent: &'a RecordId) -> Whose<'a> {
        Whose {
            place,
            entity: &self.entity,
            agent,
        }
    }

    fn following(&mut self, key: &str) -> &mut Following {
        self.following.entry(key.to_string()).or_default()
    }

    /// The position as it stands, of the type the file at `place` has: for a
    /// row that moves nothing.
    fn position(&self, place: &Place) -> Reached {
        match place.kind {
            Kind::Transcript => reached_to(self.reach(&place.key()).offset, &self.reaches),
            Kind::Side => reached_versions(&self.versions),
        }
    }

    /// The position once `what` is written.
    fn position_after(&self, what: &What) -> Reached {
        let (place, to) = match what {
            What::Lines(lines) => (&lines.place, lines.to),
            What::Replaced { place, .. } => (place, Reach::START),
            What::SideFiles(files) => return reached_versions(&files.versions),
        };
        let mut reaches = self.reaches.clone();
        reaches.insert(place.key(), to);
        reached_to(to.offset, &reaches)
    }

    /// `what` is in the database, as `rows` rows: what is held moves.
    fn landed(&mut self, what: What, rows: u64, report: &mut Report) {
        report.batches += 1;
        match what {
            What::Lines(Lines { place, to, blank }) => {
                report.lines += rows;
                report.blank += blank;
                let key = place.key();
                let following = self.following(&key);
                following.one_by_one_to = following.one_by_one_to.filter(|end| to.offset < *end);
                self.reaches.insert(key, to);
            }
            What::Replaced { place, size } => {
                report.events += rows;
                let key = place.key();
                log_replaced(&place, self.reach(&key), size);
                self.following.remove(&key);
                self.reaches.insert(key, Reach::START);
            }
            What::SideFiles(SideFiles { places, versions }) => {
                report.side_files += rows;
                for place in &places {
                    self.one_by_one.remove(&place.key());
                }
                self.versions = versions;
            }
        }
    }

    /// `what` was refused for good and nothing of it is written: when it held
    /// more than one line or file, those go one by one from now on.
    fn refused(&mut self, what: &What) {
        match what {
            What::Lines(lines) => {
                let key = lines.place.key();
                if lines.to.lines.saturating_sub(self.reach(&key).lines) > 1 {
                    self.following(&key).one_by_one_to = Some(lines.to.offset);
                }
            }
            What::SideFiles(files) if files.places.len() > 1 => {
                self.one_by_one.extend(files.places.iter().map(Place::key));
            }
            What::Replaced { .. } | What::SideFiles(_) => {}
        }
    }
}

/// One write. What is held moves when it is there; not known to be, it is kept
/// to be sent again; refused for good, it is let go.
///
/// # Errors
///
/// The write failed.
pub async fn send(
    on: &On<'_>,
    held: &mut Held,
    mut ready: Ready,
    report: &mut Report,
) -> Result<()> {
    ready.batch.reached(held.position_after(&ready.what));
    match on.kernel.write(&ready.batch).await {
        Ok(written) => {
            if written.landed == Landed::Before {
                log_there_already(&ready.what, written.rows);
            }
            held.landed(ready.what, len64(written.rows), report);
            Ok(())
        }
        Err(e) => {
            let e = Error::from(e);
            if e.is_refusal() {
                held.refused(&ready.what);
            } else {
                held.kept = Some(ready);
            }
            Err(e)
        }
    }
}

/// Sends the batch kept from before, when there is one.
///
/// # Errors
///
/// The write failed.
pub async fn send_kept(on: &On<'_>, held: &mut Held, report: &mut Report) -> Result<()> {
    match held.kept.take() {
        Some(kept) => send(on, held, kept, report).await,
        None => Ok(()),
    }
}

/// Records a try that failed because of the file or the line, with the
/// position as it stands. Its own failure loses no line, so it is not sent
/// again. Not made while a batch is kept.
///
/// # Errors
///
/// The write failed.
pub async fn record_failure(
    on: &On<'_>,
    held: &Held,
    (place, error): (&Place, &Error),
    report: &mut Report,
) -> Result<()> {
    if held.is_owed_a_batch() {
        return Ok(());
    }
    let mut batch = on.batch(held, place.kind, held.position(place));
    let row: Row = held.whose(place, &on.ids.agent).capture_error(error);
    batch.push(row); // an empty batch takes any row
    on.kernel.write(&batch).await?;
    report.events += 1;
    Ok(())
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_replaced(place: &Place, was: Reach, size: u64) {
    tracing::info!(target: ADAPTER_NAME, session = place.owner.session(), file = %place.path.display(), offset = was.offset, size, "the transcript is shorter than captured: read from the start");
}

fn log_there_already(what: &What, rows: usize) {
    let (place, offset) = match what {
        What::Lines(lines) => (Some(&lines.place), Some(lines.to.offset)),
        What::Replaced { place, .. } => (Some(place), Some(0)),
        What::SideFiles(files) => (files.places.first(), None),
    };
    let session = place.and_then(|p| p.owner.session());
    let file = place.map(|p| tracing::field::display(p.path.display()));
    tracing::info!(target: ADAPTER_NAME, session, file, offset, rows, "a batch that got no answer had been written: it is there once");
}
