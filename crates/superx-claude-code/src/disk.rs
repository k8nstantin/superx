//! The file system as the adapter asks it: what a folder holds, a file's size
//! and time, and a file read whole. Nothing of it is changed. A listing and a
//! look block, and are asked on a thread that may, each under a time limit.

use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt as _;

use crate::{within, Error, Result};

/// A file's size and time: another one is another version of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    /// Its size.
    pub bytes: u64,
    /// When it was last modified, in nanoseconds since 1970.
    pub modified: i64,
}

/// What a folder holds under one name; what is neither a folder nor a regular
/// file is not listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A folder.
    Folder(OsString),
    /// A regular file.
    File(OsString),
}

/// The file system as the walk asks it: a test puts its own in front of the
/// real one. Each call blocks, and is made on a thread that may.
pub trait Files: Send + Sync {
    /// What `folder` holds.
    ///
    /// # Errors
    ///
    /// It cannot be listed to its end.
    fn list(&self, folder: &Path) -> std::io::Result<Vec<Entry>>;

    /// The version of the regular file at `path`: none when nothing is there,
    /// or something else.
    ///
    /// # Errors
    ///
    /// It cannot be looked at for any other reason.
    fn look(&self, path: &Path) -> std::io::Result<Option<Version>>;
}

/// The real one.
#[derive(Debug, Clone, Copy, Default)]
pub struct Disk;

impl Files for Disk {
    fn list(&self, folder: &Path) -> std::io::Result<Vec<Entry>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            let of = entry.file_type()?;
            if of.is_dir() {
                out.push(Entry::Folder(entry.file_name()));
            } else if of.is_file() {
                out.push(Entry::File(entry.file_name()));
            }
        }
        Ok(out)
    }

    fn look(&self, path: &Path) -> std::io::Result<Option<Version>> {
        let meta = match std::fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                return Ok(None)
            }
            Err(e) => return Err(e),
        };
        let modified = DateTime::<Utc>::from(meta.modified()?);
        Ok(meta.is_file().then(|| Version {
            bytes: meta.len(),
            // A time no i64 holds is centuries away: the last one stands for it.
            modified: modified.timestamp_nanos_opt().unwrap_or(i64::MAX),
        }))
    }
}

/// `job`, which blocks and is about `path`, on a thread that may, inside
/// `limit`.
async fn blocking<T: Send + 'static>(
    limit: Duration,
    what: &'static str,
    path: &Path,
    job: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T> {
    let done = async {
        let joined = tokio::task::spawn_blocking(job).await;
        let done = joined.unwrap_or_else(|died| Err(std::io::Error::other(died)));
        done.map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })
    };
    within(limit, what, done).await
}

/// The version of the file at `path`, as [`Files::look`], inside `limit`.
///
/// # Errors
///
/// It cannot be looked at, or not inside `limit`.
pub async fn look(files: &Arc<dyn Files>, path: &Path, limit: Duration) -> Result<Option<Version>> {
    let (looking, at) = (Arc::clone(files), path.to_path_buf());
    blocking(limit, "looking at a file", path, move || looking.look(&at)).await
}

/// What the file at `path` holds; of one larger than `max_bytes`, one byte
/// more than that. None when it is gone. Its caller gives it a time limit.
///
/// # Errors
///
/// It cannot be read.
pub async fn whole(path: &Path, max_bytes: u64) -> Result<Option<Vec<u8>>> {
    let reading = async {
        let file = tokio::fs::File::open(path).await?;
        let mut bytes = Vec::new();
        let mut reader = file.take(max_bytes.saturating_add(1));
        reader.read_to_end(&mut bytes).await?; // bounded-by: the take above
        Ok::<_, std::io::Error>(bytes)
    };
    match reading.await {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(source) => Err(Error::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// What the folder at `path` holds, inside `limit`: nothing when it is gone.
///
/// # Errors
///
/// It cannot be listed to its end, or not inside `limit`.
pub async fn list(files: &Arc<dyn Files>, path: &Path, limit: Duration) -> Result<Vec<Entry>> {
    let (listing, at) = (Arc::clone(files), path.to_path_buf());
    let list = move || match listing.list(&at) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        listed => listed,
    };
    blocking(limit, "listing a folder", path, list).await
}
