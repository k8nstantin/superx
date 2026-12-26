//! A small JSON file of the adapter's own, read and written whole, each under
//! a time limit.

use std::path::Path;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::disk::whole;
use crate::{within, Error, Result};

/// What the file at `path` holds; none when there is none.
///
/// # Errors
///
/// It cannot be read, not inside `limit`, or is not of the shape of `T`.
pub async fn read<T: DeserializeOwned>(path: &Path, limit: Duration) -> Result<Option<T>> {
    // It is as large as the adapter wrote it: some hundred bytes a file it names.
    let reading = whole(path, u64::MAX);
    let bytes = within(limit, "reading a file of the adapter's own", reading).await?;
    let read = bytes.map(|bytes| serde_json::from_slice(&bytes));
    read.transpose().map_err(|source| Error::NotJson {
        path: path.to_path_buf(),
        source,
    })
}

/// Writes `value` at `path`, whole or not at all: to a file beside it, which
/// then takes its name.
///
/// # Errors
///
/// It cannot be written, or not inside `limit`.
pub async fn write<T: Serialize + Sync>(path: &Path, value: &T, limit: Duration) -> Result<()> {
    let failed = |source| Error::Io {
        path: path.to_path_buf(),
        source,
    };
    let bytes = serde_json::to_vec(value).map_err(|source| Error::NotJson {
        path: path.to_path_buf(),
        source,
    })?;
    let beside = path.with_extension("json.new");
    let writing = async {
        tokio::fs::write(&beside, bytes).await.map_err(failed)?;
        tokio::fs::rename(&beside, path).await.map_err(failed)
    };
    within(limit, "writing a file of the adapter's own", writing).await
}
