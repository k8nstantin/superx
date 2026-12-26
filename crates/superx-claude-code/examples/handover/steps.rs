//! The two hand-overs: from the old capture to the adapter, and back.

#[path = "files.rs"]
pub mod files;
#[path = "old.rs"]
mod old;

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::Utc;
use superx_claude_code::carry::Carry;
use superx_claude_code::instance::carry_path;
use superx_claude_code::rows::Reach;
use superx_claude_code::{daemon, jsonfile, params, within};
use superx_jeffe::value::RecordId;
use superx_kernel::{Kernel, KernelError};
use tokio::io::{AsyncBufReadExt as _, BufReader};

use files::lines_to;
use old::{roots, Folder, Known};

/// What the old capture's log says when it no longer captures, and when it does.
const OFF: [&str; 2] = ["capture paused by operator", "capture loop shutting down"];
const ON: [&str; 2] = ["capture resumed by operator", "capture loop starting"];

/// Why the hand-over was not made.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A part of the adapter failed: a file, its lock, a time limit.
    #[error("{0}")]
    Adapter(#[from] superx_claude_code::Error),
    /// A call of the old kernel failed.
    #[error("the database: {0}")]
    Kernel(#[from] KernelError),
    /// The old capture runs, or may run.
    #[error("the capture inside superx is not known to be off: its log {0}. Switch it off with `superx modules disable capture` and wait for \"{paused}\"", paused = OFF[0])]
    CaptureIsOn(&'static str),
    /// A position not of the shape its writer gives it.
    #[error("the position {0:?} is not of the shape its writer gives it")]
    Shape(RecordId),
    /// What is needed is not in the database, or not usable.
    #[error("{0}")]
    Missing(&'static str),
}

/// What a step gives, or why not.
pub type Result<T> = std::result::Result<T, Error>;

/// The time limit of each call and each read here: the adapter's own fallback.
fn limit() -> Duration {
    params::fallback(None).params.call_limit()
}

/// What `step` comes to, inside [`limit`].
pub async fn in_time<T>(what: &'static str, step: impl Future<Output = T>) -> Result<T> {
    let done = async { Ok::<_, superx_claude_code::Error>(step.await) };
    Ok(within(limit(), what, done).await?)
}

/// `call` of the old kernel, which has no limits of its own, inside [`limit`].
pub async fn asked<T>(call: impl Future<Output = superx_kernel::Result<T>>) -> Result<T> {
    Ok(in_time("a call of the old kernel", call).await??)
}

/// What the newest line of the old capture's log says that says either: on,
/// off, or nothing.
async fn capture_is_on(home: &Path) -> Result<Option<bool>> {
    in_time("reading the log of the old capture", last_said_in(home)).await?
}

async fn last_said_in(home: &Path) -> Result<Option<bool>> {
    let logs = home.join("logs");
    let mut files = Vec::new();
    let mut listed = match tokio::fs::read_dir(&logs).await {
        Ok(listed) => listed,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(file_error(&logs, e)),
    };
    while let Some(entry) = listed
        .next_entry()
        .await
        .map_err(|e| file_error(&logs, e))?
    {
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("superx.log")
        {
            files.push(entry.path());
        }
    }
    // One file a day, the day in its name.
    files.sort();
    for path in files.iter().rev() {
        let on = last_said(path).await.map_err(|e| file_error(path, e))?;
        if on.is_some() {
            return Ok(on);
        }
    }
    Ok(None)
}

async fn last_said(path: &Path) -> std::io::Result<Option<bool>> {
    let mut lines = BufReader::new(tokio::fs::File::open(path).await?).split(b'\n');
    let mut on = None;
    while let Some(bytes) = lines.next_segment().await? {
        let line = String::from_utf8_lossy(&bytes);
        if ON.iter().any(|said| line.contains(said)) {
            on = Some(true);
        } else if OFF.iter().any(|said| line.contains(said)) {
            on = Some(false);
        }
    }
    Ok(on)
}

fn file_error(path: &Path, source: std::io::Error) -> Error {
    let path = path.to_path_buf();
    Error::Adapter(superx_claude_code::Error::Io { path, source })
}

/// What `take` handed over.
#[derive(Debug, PartialEq, Eq)]
pub struct Taken {
    /// The transcripts handed over.
    pub transcripts: usize,
    /// Of the transcripts, those not on the disk any more: their lines are not
    /// known, and are 0.
    pub gone: usize,
    /// The bytes captured of all of them.
    pub bytes: u64,
    /// The lines in those bytes, less the blank.
    pub lines: u64,
    /// The side files handed over.
    pub side_files: usize,
}

impl std::fmt::Display for Taken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (transcripts, gone) = (self.transcripts, self.gone);
        writeln!(
            f,
            "transcripts  {transcripts}, {gone} of them gone from the disk"
        )?;
        writeln!(f, "captured to  {} bytes, {} lines", self.bytes, self.lines)?;
        writeln!(f, "side files   {}", self.side_files)?;
        writeln!(
            f,
            "Handed over: start superx-claude-code; the old capture stays off."
        )
    }
}

/// Old to new. It writes `carry.json` and nothing in the database.
///
/// # Errors
///
/// The old capture is not known to be off, the adapter is not stopped, a call
/// or a read failed.
pub async fn take(old: &Kernel, home: &Path) -> Result<Taken> {
    match capture_is_on(home).await? {
        Some(false) => {}
        Some(true) => return Err(Error::CaptureIsOn("says it runs")),
        None => return Err(Error::CaptureIsOn("says nothing of it")),
    }
    let _held = daemon::lock(home)?;
    let known = Known::read(old).await?;
    let mut carry = Carry {
        taken_at: Utc::now(),
        transcripts: BTreeMap::new(),
        files: BTreeMap::new(),
    };
    let mut taken = Taken {
        transcripts: known.offsets.0.len(),
        gone: 0,
        bytes: 0,
        lines: 0,
        side_files: known.versions.0.len(),
    };
    for (path, (_, offset)) in known.offsets.0 {
        let counted = lines_to(Path::new(&path), offset).await?;
        let lines = counted.as_ref().map_or(0, |c| c.lines);
        taken.gone += usize::from(counted.is_none());
        taken.bytes = taken.bytes.saturating_add(offset);
        taken.lines = taken.lines.saturating_add(lines);
        carry.transcripts.insert(path, Reach { offset, lines });
    }
    for (path, (_, version)) in known.versions.0 {
        carry.files.insert(path, version);
    }
    jsonfile::write(&carry_path(home), &carry, limit()).await?;
    Ok(taken)
}

/// What `give` handed back.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Given {
    /// The transcripts handed back.
    pub transcripts: usize,
    /// The side files handed back.
    pub side_files: usize,
    /// The project folders they are of.
    pub folders: usize,
    /// Of the folders, those the old capture did not know.
    pub new_folders: usize,
    /// Files under none of the projects folders and of no folder the old
    /// capture knows: it looks at none of them.
    pub of_no_folder: usize,
}

impl std::fmt::Display for Given {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "transcripts  {}", self.transcripts)?;
        writeln!(f, "side files   {}", self.side_files)?;
        let (folders, new) = (self.folders, self.new_folders);
        writeln!(f, "folders      {folders}, {new} of them new")?;
        writeln!(f, "of no folder {}", self.of_no_folder)?;
        writeln!(f, "Handed back: `superx modules enable capture` goes on; superx-claude-code stays stopped.")
    }
}

/// New to old: one position of each old type for each project folder.
///
/// # Errors
///
/// The old capture runs, the adapter is not stopped, or a call failed: made
/// again, it writes the same positions again.
pub async fn give(old: &Kernel, home: &Path) -> Result<Given> {
    if capture_is_on(home).await? == Some(true) {
        return Err(Error::CaptureIsOn("says it runs"));
    }
    let _held = daemon::lock(home)?;
    let known = Known::read(old).await?;
    let roots = roots(old).await?;
    let mut given = Given::default();
    let mut folders: BTreeMap<PathBuf, Folder> = BTreeMap::new();
    for (path, (_, offset)) in &known.offsets.0 {
        if let Some(folder) = known.folder_of(path, &roots) {
            folders.entry(folder).or_default().add_offset(path, *offset);
            given.transcripts += 1;
        } else {
            given.of_no_folder += 1;
        }
    }
    for (path, (_, version)) in &known.versions.0 {
        if let Some(folder) = known.folder_of(path, &roots) {
            folders
                .entry(folder)
                .or_default()
                .add_version(path, version);
            given.side_files += 1;
        } else {
            given.of_no_folder += 1;
        }
    }
    old::seed_types(old).await?;
    given.folders = folders.len();
    for (path, folder) in folders {
        let (source, is_new) = known.source_of(old, &path, &roots).await?;
        given.new_folders += usize::from(is_new);
        folder.write(old, &source).await?;
    }
    Ok(given)
}
