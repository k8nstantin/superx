//! What the files on the disk say: how many lines there are up to an offset,
//! and whether that bears out what the adapter says it captured.

use std::path::Path;

use superx_claude_code::carry::Carry;
use superx_claude_code::instance::carry_path;
use superx_claude_code::read::{read, Limits};
use superx_claude_code::status::{gather, Row};
use superx_claude_code::tree::key;
use superx_claude_code::{jsonfile, line, params, within};

use super::{file_error, limit, Result};

/// What there is of a transcript up to an offset.
pub struct Counted {
    /// The lines that are not blank, as the adapter counts them.
    pub lines: u64,
    /// Whether a line ends at the offset.
    is_line_end: bool,
}

/// Counts the file at `path` up to `offset`; none when it is not there.
pub async fn lines_to(path: &Path, offset: u64) -> Result<Option<Counted>> {
    let limits = Limits {
        chunk_bytes: params::fallback(None).params.pass_bytes,
        line_bytes_max: u64::MAX,
    };
    let (mut at, mut lines) = (0, 0_u64);
    // It ends at the offset, or at a read that finds no line more.
    while at < offset {
        let reading = async { Ok::<_, superx_claude_code::Error>(read(path, at, limits).await) };
        let piece = match within(limit(), "reading a transcript", reading).await? {
            Ok(piece) => piece,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(file_error(path, e)),
        };
        let was = at;
        for line in piece.lines().take_while(|line| line.end() <= offset) {
            lines += u64::from(line::is_counted(line.bytes));
            at = line.end();
        }
        if at == was {
            break;
        }
    }
    let is_line_end = at == offset;
    Ok(Some(Counted { lines, is_line_end }))
}

/// What `check` found.
#[derive(Debug, Default)]
pub struct Checked {
    /// The transcripts on the disk.
    pub transcripts: usize,
    /// The lines the adapter says it captured of them.
    pub lines: u64,
    /// The bytes written since: not captured, and not claimed to be.
    pub unread_bytes: u64,
    /// Each transcript that does not bear out what is said of it, and why.
    pub wrong: Vec<String>,
}

impl std::fmt::Display for Checked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "transcripts  {}", self.transcripts)?;
        writeln!(f, "lines        {} captured", self.lines)?;
        writeln!(f, "not captured {} bytes, written since", self.unread_bytes)?;
        writeln!(f, "wrong        {}", self.wrong.len())?;
        for one in &self.wrong {
            writeln!(f, "  {one}")?;
        }
        writeln!(f, "Look that the capture inside superx is off while superx-claude-code runs: each would write every line.")
    }
}

/// Holds what the adapter wrote down for `status` against the files on the
/// disk, and against what was handed over to it.
///
/// # Errors
///
/// The adapter wrote nothing down, or a file cannot be read.
pub async fn check(home: &Path) -> Result<Checked> {
    let taken = carry_path(home).with_extension("json.taken");
    let taken = jsonfile::read::<Carry>(&taken, limit()).await?;
    let handed = |row: &Row| {
        let to = taken.as_ref()?.transcripts.get(&key(&row.file))?;
        Some(to.offset)
    };
    let mut out = Checked::default();
    for row in gather(home, limit()).await?.transcripts {
        out.transcripts += 1;
        out.lines = out.lines.saturating_add(row.lines.unwrap_or(0));
        out.unread_bytes = out.unread_bytes.saturating_add(row.unread().unwrap_or(0));
        if let Some(why) = wrong(&row, handed(&row)).await? {
            out.wrong.push(format!("{}: {why}", row.file.display()));
        }
    }
    Ok(out)
}

/// Why `row` is not borne out by its file; none when it is.
async fn wrong(row: &Row, handed: Option<u64>) -> Result<Option<String>> {
    if let Some(failed) = &row.failed {
        return Ok(Some(failed.error.clone()));
    }
    let (Some(offset), Some(lines)) = (row.offset, row.lines) else {
        return Ok(Some("how far it is captured is not known".to_string()));
    };
    let Some(counted) = lines_to(&row.file, offset).await? else {
        return Ok(None); // gone since it was listed
    };
    let there = counted.lines;
    Ok(if !counted.is_line_end {
        Some(format!("captured to {offset}, where no line ends"))
    } else if there != lines {
        Some(format!(
            "{lines} lines captured to {offset}, where the file has {there}"
        ))
    } else if handed.is_some_and(|handed| offset < handed) {
        Some(format!(
            "captured to {offset}, behind where it was handed over"
        ))
    } else {
        None
    })
}
