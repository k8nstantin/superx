//! The positions the capture before this adapter handed over, taken once at a
//! start: so that the first line captured is the one after its last.
//!
//! They come in one file, which a program that knows that capture writes
//! (`examples/handover.rs`). Each owner of a path in it gets its positions as
//! the file says, in place of what it had, and only when all are written is
//! the file set aside and a line captured. Ended in between, the next start
//! does it again, with the same result.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use superx_jeffe::value::RecordId;
use superx_jeffe::{Kernel, Reached, SessionName};

use crate::disk::{look, Disk, Files};
use crate::first::entities_of;
use crate::names::Names;
use crate::rows::{reached_to, reached_versions, Reaches, Versions};
use crate::tree::{self, Kind, Owner, Place};
use crate::{jsonfile, within, Error, Result, ADAPTER_NAME};

/// What the file holds: no line's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Carry {
    /// When the positions were read.
    pub taken_at: DateTime<Utc>,
    /// How far each transcript is captured, by its full path.
    pub transcripts: Reaches,
    /// Which version of each side file is captured, by its full path.
    pub files: Versions,
}

/// What is handed over for one owner.
#[derive(Debug, Default)]
struct Handed {
    /// Where its session's own transcript is; none for the agent.
    locator: Option<String>,
    reaches: Reaches,
    versions: Versions,
}

/// Takes the file at `path` over, when it is there: the writes of the
/// sessions that are new, then one write for each owner and each type of
/// position it has. `limit` is of each look at a file.
///
/// # Errors
///
/// The file cannot be read or is not of its shape, a side file cannot be
/// looked at, or a write failed: the file stays, and nothing is to be
/// captured.
pub async fn take(
    kernel: &Kernel,
    names: &mut Names,
    path: &Path,
    limit: Duration,
    clock: &(dyn Fn() -> Duration + Sync),
) -> Result<()> {
    let begun = clock();
    let Some(carry) = jsonfile::read::<Carry>(path, limit).await? else {
        return Ok(());
    };
    let (transcripts, files) = (carry.transcripts.len(), carry.files.len());
    let owners = by_owner(carry, limit).await?;
    let entities = entities(kernel, names, &owners).await?;
    for (entity, handed) in entities.iter().zip(owners.values()) {
        // The session's own transcript is the first in the order of the paths.
        if let Some(first) = handed.reaches.values().next() {
            let at = reached_to(first.offset, &handed.reaches);
            set(kernel, entity, &names.ids.offset_type, at).await?;
        }
        if !handed.versions.is_empty() {
            let at = reached_versions(&handed.versions);
            set(kernel, entity, &names.ids.version_type, at).await?;
        }
    }
    let taken = path.with_extension("json.taken");
    let aside = async {
        let renamed = tokio::fs::rename(path, &taken).await;
        renamed.map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })
    };
    within(limit, "setting the positions handed over aside", aside).await?;
    log_taken(
        (transcripts, files),
        owners.len(),
        clock().saturating_sub(begun),
    );
    Ok(())
}

/// What `carry` says, by the owners of its paths; without the side files that
/// are not on the disk any more.
async fn by_owner(carry: Carry, limit: Duration) -> Result<BTreeMap<Owner, Handed>> {
    let disk: Arc<dyn Files> = Arc::new(Disk);
    let mut out: BTreeMap<Owner, Handed> = BTreeMap::new();
    for (path, to) in carry.transcripts {
        let place = place(Kind::Transcript, &path)?;
        of(&mut out, &place).reaches.insert(path, to);
    }
    for (path, version) in carry.files {
        let place = place(Kind::Side, &path)?;
        if look(&disk, &place.path, limit).await?.is_some() {
            of(&mut out, &place).versions.insert(path, version);
        }
    }
    Ok(out)
}

fn place(kind: Kind, path: &str) -> Result<Place> {
    let place = Place::by_path_alone(kind, Path::new(path));
    place.ok_or_else(|| Error::Command(format!("{path} is no file's path: it was handed over")))
}

fn of<'a>(owners: &'a mut BTreeMap<Owner, Handed>, place: &Place) -> &'a mut Handed {
    let handed = owners.entry(place.owner.clone()).or_default();
    handed.locator = place.locator().map(|path| tree::key(&path));
    handed
}

/// The entity of each owner, in their order: its session's, made when it is
/// new, or the agent's.
async fn entities(
    kernel: &Kernel,
    names: &mut Names,
    owners: &BTreeMap<Owner, Handed>,
) -> Result<Vec<RecordId>> {
    let session = |(owner, handed): (&Owner, &Handed)| {
        let (key, locator) = owner.session().zip(handed.locator.clone())?;
        let key = key.to_string();
        Some(SessionName { key, locator })
    };
    let wanted: Vec<SessionName> = owners.iter().filter_map(session).collect();
    let sessions = names.directory.sessions(kernel, &wanted).await?;
    Ok(entities_of(owners.keys(), sessions, &names.ids.agent))
}

/// One position, without a row.
async fn set(
    kernel: &Kernel,
    entity: &RecordId,
    cursor_type: &RecordId,
    at: Reached,
) -> Result<()> {
    let batch = kernel.batch(entity, cursor_type, at);
    kernel.write(&batch).await?;
    Ok(())
}

fn log_taken((transcripts, side_files): (usize, usize), owners: usize, took: Duration) {
    tracing::info!(target: ADAPTER_NAME, transcripts, side_files, owners, elapsed_ms = took.as_millis(), "the positions handed over are in force");
}
