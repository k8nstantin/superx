//! One try of one transcript, and one of an owner's side files that changed:
//! what is read of them, put into batches, and written. How a batch is written
//! and what is held then is [`crate::owner`]'s.

use std::collections::BTreeSet;

use superx_jeffe::{Batch, Line as Row, Pushed, Reached};

use crate::disk::Version;
use crate::line::{self, Written};
use crate::owner::{send, Held, Lines, On, Ready, SideFiles, What};
use crate::read::{self, Line, Read};
use crate::report::Report;
use crate::rows::Versions;
use crate::side;
use crate::tree::{Kind, Place};
use crate::{within, Error, Result, ADAPTER_NAME};

/// One try of the transcript at `place`, which has `size` bytes now. What it
/// wrote is in `report`, a failed try's included. A transcript captured whole
/// costs no read and no call.
///
/// # Errors
///
/// A write or the read failed, or a line is longer than the bound: the try has
/// failed.
pub async fn follow(
    on: &On<'_>,
    held: &mut Held,
    (place, size): (&Place, u64),
    report: &mut Report,
) -> Result<()> {
    let key = place.key();
    if held.is_settled(&key, size) {
        return Ok(());
    }
    held.settle(&key, None);
    if size < held.reach(&key).offset {
        let row = held.whose(place, &on.ids.agent);
        let row = row.replaced(held.reach(&key), size);
        let mut batch = on.batch(held, Kind::Transcript, Reached::default());
        batch.push(row); // an empty batch takes any row
        let place = place.clone();
        let what = What::Replaced { place, size };
        send(on, held, Ready { batch, what }, report).await?;
    }
    if on.is_stopped() {
        return Ok(());
    }
    if size > held.reach(&key).offset {
        return read_on(on, held, place, report).await;
    }
    held.settle(&key, Some(size));
    Ok(())
}

/// How the lines of a read ended when none failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    /// Every one is written.
    All,
    /// A stop came before the last: those not yet sent are let go.
    Stopped,
}

/// One read from the offset held, and its lines written.
async fn read_on(on: &On<'_>, held: &mut Held, place: &Place, report: &mut Report) -> Result<()> {
    let limits = read::Limits {
        chunk_bytes: on.params.pass_bytes,
        line_bytes_max: on.params.line_bytes_max,
    };
    let key = place.key();
    let from = held.reach(&key).offset;
    let reading = async {
        let read = read::read(&place.path, from, limits).await;
        read.map_err(|source| Error::Io {
            path: place.path.clone(),
            source,
        })
    };
    let read = within(on.params.call_limit(), "reading a transcript", reading).await?;
    report.read += 1;
    report.bytes += read.read_bytes();
    if write_lines(on, held, (place, &read), report).await? == Ended::Stopped {
        return Ok(());
    }
    if let Some(long) = read.too_long {
        return Err(Error::LineTooLong {
            offset: long.offset,
            seen_bytes: long.seen_bytes,
            max_bytes: limits.line_bytes_max,
            file_bytes: long.file_bytes,
        });
    }
    if read.more {
        report.more |= held.reach(&key).offset > from;
    } else {
        held.settle(&key, Some(read.reached()));
    }
    Ok(())
}

/// A batch of lines being filled.
struct Filling {
    batch: Batch,
    lines: Lines,
}

impl Filling {
    /// Empty, from the offset held.
    fn new(on: &On<'_>, held: &Held, place: &Place) -> Self {
        Self {
            batch: on.batch(held, Kind::Transcript, Reached::default()),
            lines: Lines {
                place: place.clone(),
                to: held.reach(&place.key()),
                blank: 0,
            },
        }
    }

    /// Sends it, unless a stop came: then it is let go.
    async fn send(self, on: &On<'_>, held: &mut Held, report: &mut Report) -> Result<()> {
        if on.is_stopped() {
            return Ok(());
        }
        let ready = Ready {
            batch: self.batch,
            what: What::Lines(self.lines),
        };
        send(on, held, ready, report).await
    }
}

/// The lines of `read` in file order, as many to a batch as the kernel's
/// limits allow. Between two lines a stop is looked for and the runtime let go
/// on.
async fn write_lines(
    on: &On<'_>,
    held: &mut Held,
    (place, read): (&Place, &Read),
    report: &mut Report,
) -> Result<Ended> {
    let key = place.key();
    let mut filling = Filling::new(on, held, place);
    for line in read.lines() {
        if on.is_stopped() {
            return Ok(Ended::Stopped);
        }
        if let Some(row) = row_of(on, held, place, line) {
            if let Pushed::Full(row) = filling.batch.push(row) {
                filling.send(on, held, report).await?;
                filling = Filling::new(on, held, place);
                filling.batch.push(*row); // an empty batch takes any row
            }
            filling.lines.to.lines += 1;
        } else {
            filling.lines.blank += 1;
        }
        filling.lines.to.offset = line.end();
        if held.line_goes_alone(&key, line.offset) {
            filling.send(on, held, report).await?;
            filling = Filling::new(on, held, place);
        }
        tokio::task::yield_now().await;
    }
    if on.is_stopped() {
        return Ok(Ended::Stopped);
    }
    if filling.lines.to.offset > held.reach(&key).offset {
        filling.send(on, held, report).await?;
    }
    Ok(Ended::All)
}

/// What `line` is written as; none for a blank one.
fn row_of(on: &On<'_>, held: &Held, place: &Place, line: Line<'_>) -> Option<Row> {
    let whose = held.whose(place, &on.ids.agent);
    let depth_max = usize::try_from(on.params.parsed_depth_max).unwrap_or(usize::MAX);
    let (row, why_no_copy) = match line::read(line.bytes) {
        Written::Nothing => return None,
        Written::Message(m) => whose.message(m, depth_max),
        Written::Event(e) => whose.event(e, line.offset, depth_max),
        Written::Unparsed(u) => (whose.unparsed(u, line.offset), None),
    };
    if let Some(why) = why_no_copy {
        log_text_alone(place, line.offset, why);
    }
    Some(row)
}

/// Side files whose try failed, and why: the one that could not be read, or
/// all of a batch that was refused.
pub struct Failed {
    /// The files.
    pub places: Vec<Place>,
    /// Why.
    pub error: Error,
}

/// The side files of an owner that a pass has to do with.
pub struct Changed<'a> {
    /// Those whose version is not the one captured, with that version.
    pub files: Vec<(&'a Place, Version)>,
    /// The paths of those captured that are not there any more.
    pub gone: BTreeSet<String>,
}

/// A batch of side files being filled.
struct FillingFiles {
    batch: Batch,
    files: SideFiles,
}

impl FillingFiles {
    /// Empty, over the versions held less those `gone`.
    fn new(on: &On<'_>, held: &Held, gone: &BTreeSet<String>) -> Self {
        let mut versions: Versions = held.versions().clone();
        versions.retain(|path, _| !gone.contains(path));
        Self {
            batch: on.batch(held, Kind::Side, Reached::default()),
            files: SideFiles {
                places: Vec::new(),
                versions,
            },
        }
    }

    fn took(&mut self, place: &Place, version: Version) {
        self.files.versions.insert(place.key(), version);
        self.files.places.push(place.clone());
    }

    /// Sends it, unless it is empty or a stop came: then it is let go. Refused
    /// for good, its files have failed and those after it go on.
    async fn send(
        self,
        on: &On<'_>,
        held: &mut Held,
        failed: &mut Vec<Failed>,
        report: &mut Report,
    ) -> Result<()> {
        if self.batch.is_empty() || on.is_stopped() {
            return Ok(());
        }
        let places = self.files.places.clone();
        let ready = Ready {
            batch: self.batch,
            what: What::SideFiles(self.files),
        };
        match send(on, held, ready, report).await {
            Err(error) if error.is_refusal() => failed.push(Failed { places, error }),
            sent => return sent,
        }
        Ok(())
    }
}

/// One try of each side file of an owner that changed, read whole one after
/// the other. Those that failed are in `failed`, and hold up no other.
///
/// # Errors
///
/// A write is not known to be done: it is kept, and the owner waits.
pub async fn follow_side_files(
    on: &On<'_>,
    held: &mut Held,
    changed: &Changed<'_>,
    failed: &mut Vec<Failed>,
    report: &mut Report,
) -> Result<()> {
    let limits = side::Limits {
        file_bytes_max: on.params.file_bytes_max,
        time: on.params.call_limit(),
    };
    let mut filling = FillingFiles::new(on, held, &changed.gone);
    for &(place, version) in &changed.files {
        if on.is_stopped() {
            return Ok(());
        }
        let file = match side::read(place, version, limits).await {
            Ok(Some(file)) => file,
            Ok(None) => continue, // gone or grown since it was looked at: the next pass sees which
            Err(error) => {
                let places = vec![place.clone()];
                failed.push(Failed { places, error });
                continue;
            }
        };
        report.bytes += file.content.size();
        let row = held.whose(place, &on.ids.agent).side_file(file);
        let goes_alone = held.file_goes_alone(&place.key());
        if goes_alone {
            filling.send(on, held, failed, report).await?;
            filling = FillingFiles::new(on, held, &changed.gone);
        }
        if let Pushed::Full(row) = filling.batch.push(row) {
            filling.send(on, held, failed, report).await?;
            filling = FillingFiles::new(on, held, &changed.gone);
            filling.batch.push(*row); // an empty batch takes any row
        }
        filling.took(place, version);
        if goes_alone {
            filling.send(on, held, failed, report).await?;
            filling = FillingFiles::new(on, held, &changed.gone);
        }
        tokio::task::yield_now().await;
    }
    filling.send(on, held, failed, report).await
}

fn log_text_alone(place: &Place, offset: u64, why: superx_jeffe::NoCopy) {
    tracing::info!(target: ADAPTER_NAME, session = place.owner.session(), file = %place.path.display(), offset, %why, "line kept as its text alone");
}
