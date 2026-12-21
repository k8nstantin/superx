//! Finding transcripts and cutting complete lines (spec steps 4 and 8). No
//! kernel and no clock: the file system only, opened for reading only.
//!
//! A transcript is found by `attr_antigravity_transcript`, a path under the
//! Antigravity root with exactly one `*`, which stands for one folder name,
//! the conversation id. Its lines are taken only when they end in a newline:
//! bytes after the last newline wait for a later read and are never taken in
//! part. A line longer than the bound is never cut and never taken.

use std::io::{ErrorKind, SeekFrom};
use std::path::{Component, Path, PathBuf};

use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};

use crate::{len64, ADAPTER_NAME};

/// The folder name that stands for a conversation id in the pattern.
pub const STAR: &str = "*";

/// Where a conversation's transcript is, under the root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    text: String,
    before: PathBuf,
    after: PathBuf,
}

impl Pattern {
    /// The pattern `text`: a relative path of plain folder names with
    /// exactly one `*`, which is a whole folder name with something after
    /// it. `None` for any other text.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut before = PathBuf::new();
        let mut after = PathBuf::new();
        let mut stars = 0;
        for part in Path::new(text).components() {
            let Component::Normal(name) = part else {
                return None;
            };
            let name = name.to_str()?;
            if name == STAR {
                stars += 1;
            } else if name.contains(STAR) {
                return None;
            } else if stars == 0 {
                before.push(name);
            } else {
                after.push(name);
            }
        }
        (stars == 1 && !after.as_os_str().is_empty()).then(|| Self {
            text: text.to_string(),
            before,
            after,
        })
    }

    /// The pattern `<before>/*/<after>`, `*/<after>` when `before` is empty.
    #[must_use]
    pub fn around(before: &str, after: &str) -> Self {
        let text = if before.is_empty() {
            format!("{STAR}/{after}")
        } else {
            format!("{before}/{STAR}/{after}")
        };
        Self {
            text,
            before: PathBuf::from(before),
            after: PathBuf::from(after),
        }
    }

    /// The pattern as it was given.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The transcript of `conversation` under `root`.
    #[must_use]
    pub fn path(&self, root: &Path, conversation: &str) -> PathBuf {
        root.join(&self.before).join(conversation).join(&self.after)
    }
}

/// One conversation's transcript, as it was looked at.
#[derive(Debug)]
pub struct Transcript {
    /// The folder name where the pattern's `*` stands.
    pub conversation: String,
    /// The transcript's path.
    pub path: PathBuf,
    /// Its size, or why it could not be looked at: a transcript that failed,
    /// never one left out in silence.
    pub look: std::io::Result<u64>,
}

/// Every transcript under `root`, in the order of their conversation ids: a
/// folder where the `*` stands whose path, with the folder's name in its
/// place, is a file, or cannot be looked at. A path that does not exist, or
/// is not a file, is none. A root, or a folder before the `*`, that does not
/// exist holds none.
///
/// # Errors
///
/// The folder before the `*` exists and cannot be listed.
pub async fn find(root: &Path, pattern: &Pattern) -> std::io::Result<Vec<Transcript>> {
    let folder = root.join(&pattern.before);
    let mut entries = match tokio::fs::read_dir(&folder).await {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    let mut without = 0_u64;
    // bounded-by: the entries of one folder, each read once.
    while let Some(entry) = entries.next_entry().await? {
        let conversation = entry.file_name().to_string_lossy().into_owned();
        let path = pattern.path(root, &conversation);
        let look = match tokio::fs::metadata(&path).await {
            Ok(m) if m.is_file() => Ok(m.len()),
            Ok(_) => {
                without += 1;
                continue;
            }
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                without += 1;
                continue;
            }
            Err(e) => Err(e),
        };
        out.push(Transcript {
            conversation,
            path,
            look,
        });
    }
    out.sort_by(|a, b| a.conversation.cmp(&b.conversation));
    if without > 0 {
        log_without(&folder, without);
    }
    Ok(out)
}

/// Folders that hold no transcript are none (step 4), counted and said.
fn log_without(folder: &Path, folders: u64) {
    tracing::debug!(target: ADAPTER_NAME, folder = %folder.display(), folders, "folders that hold no transcript");
}

/// One complete line, where it lies in the buffer read: never a copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line<'a> {
    /// The byte offset in the file the line starts at.
    pub offset: u64,
    /// The line's bytes, without its newline, borrowed from the read.
    pub bytes: &'a [u8],
}

impl Line<'_> {
    /// The offset just after this line's newline.
    #[must_use]
    pub fn end(&self) -> u64 {
        self.offset
            .saturating_add(len64(self.bytes.len()))
            .saturating_add(1)
    }
}

/// The complete lines of `buf`, which starts at byte `start` of its file,
/// and the offset just after the last of them (`start` when there is none).
#[must_use]
pub fn cut(buf: &[u8], start: u64) -> (Vec<Line<'_>>, u64) {
    let Some(last) = buf.iter().rposition(|&b| b == b'\n') else {
        return (Vec::new(), start);
    };
    let mut lines = Vec::new();
    let mut at = start;
    for piece in buf.get(..last).unwrap_or(&[]).split(|&b| b == b'\n') {
        let line = Line {
            offset: at,
            bytes: piece,
        };
        at = line.end();
        lines.push(line);
    }
    (lines, at)
}

/// A line longer than the bound: where it starts and how much of it was
/// seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLong {
    /// The byte offset the line starts at.
    pub offset: u64,
    /// The bytes of it seen.
    pub seen_bytes: u64,
}

/// What one read of a transcript took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// The bytes read, held once.
    buf: Vec<u8>,
    /// The offset in the file `buf` starts at.
    from: u64,
    /// How much of `buf` is the complete lines taken.
    taken_bytes: usize,
    /// The offset just after the last line taken.
    pub end: u64,
    /// Whether the read stopped at its size and not at the file's end, so
    /// bytes may be left that a read at once would take.
    pub more: bool,
    /// The line after the last one taken, when it is longer than the bound.
    pub too_long: Option<TooLong>,
}

impl Read {
    /// The complete lines taken, none longer than the bound, in file order:
    /// each borrows its bytes from the one buffer read.
    #[must_use]
    pub fn lines(&self) -> Vec<Line<'_>> {
        cut(self.buf.get(..self.taken_bytes).unwrap_or(&[]), self.from).0
    }
}

/// The two bounds of a read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The most read at once: `attr_antigravity_pass_bytes`.
    pub chunk_bytes: u64,
    /// The longest line taken: `attr_antigravity_line_bytes_max`.
    pub line_bytes_max: u64,
}

/// The complete lines of the file at `path` from `from`, read
/// `chunk_bytes` at a time. A read that holds no newline reads on,
/// `chunk_bytes` more each time, until one, the file's end, or more than
/// `line_bytes_max` of that one line. What is read is held once: a line
/// borrows from it. So a read never holds more than `chunk_bytes`, or for a
/// longer line that line up to `line_bytes_max` and one read more; and a
/// long line is never cut.
///
/// # Errors
///
/// The file cannot be opened for reading, sought or read.
pub async fn read(path: &Path, from: u64, limits: Limits) -> std::io::Result<Read> {
    let Limits {
        chunk_bytes: chunk,
        line_bytes_max: line_max,
    } = limits;
    let mut file = tokio::fs::File::open(path).await?;
    file.seek(SeekFrom::Start(from)).await?;
    let mut buf = Vec::new();
    // bounded-by: the file's end, a newline, or line_max + chunk bytes held.
    let (more, unended) = loop {
        let had = buf.len();
        let taken = len64((&mut file).take(chunk).read_to_end(&mut buf).await?);
        let newline = buf.get(had..).is_some_and(|new| new.contains(&b'\n'));
        if newline {
            break (taken == chunk, false);
        }
        if taken < chunk {
            break (false, false);
        }
        if len64(buf.len()) > line_max {
            break (false, true);
        }
    };
    let (lines, mut end) = cut(&buf, from);
    let mut too_long = unended.then(|| TooLong {
        offset: from,
        seen_bytes: len64(buf.len()),
    });
    if let Some(first) = lines.iter().find(|l| len64(l.bytes.len()) > line_max) {
        too_long = Some(TooLong {
            offset: first.offset,
            seen_bytes: len64(first.bytes.len()),
        });
        end = first.offset;
    }
    let taken_bytes = usize::try_from(end.saturating_sub(from)).unwrap_or(0);
    Ok(Read {
        buf,
        from,
        taken_bytes,
        end,
        more: more && too_long.is_none(),
        too_long,
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    fn lim(chunk_bytes: u64, line_bytes_max: u64) -> Limits {
        Limits {
            chunk_bytes,
            line_bytes_max,
        }
    }

    /// A scratch folder, removed when dropped, a failed test included.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "superx-adapter-antigravity-unit-{}",
                superx_kernel::types::Uuid::new_v7()
            ));
            std::fs::create_dir_all(&dir).expect("scratch");
            Self(dir)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let removed = std::fs::remove_dir_all(&self.0);
            assert!(
                removed.is_ok() || std::thread::panicking(),
                "scratch {} not removed: {removed:?}",
                self.0.display()
            );
        }
    }

    /// A folder made unreadable, made readable again when dropped.
    struct Shut(PathBuf);

    impl Shut {
        fn new(dir: &Path) -> Self {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o000)).expect("shut");
            Self(dir.to_path_buf())
        }
    }

    impl Drop for Shut {
        fn drop(&mut self) {
            let reopened =
                std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            assert!(
                reopened.is_ok() || std::thread::panicking(),
                "{} not reopened: {reopened:?}",
                self.0.display()
            );
        }
    }

    fn fallback() -> Pattern {
        Pattern::parse("brain/*/.system_generated/logs/transcript_full.jsonl")
            .expect("the fallback is a pattern")
    }

    fn put(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
        std::fs::write(path, bytes).expect("write");
    }

    const UNBOUNDED: u64 = u64::MAX;

    #[test]
    fn a_pattern_has_exactly_one_star_which_is_a_whole_folder_with_something_after_it() {
        for refused in [
            "",
            "brain/x.jsonl",
            "brain/*/*/t.jsonl",
            "brain/a*/t.jsonl",
            "brain/*",
            "/abs/*/t.jsonl",
            "../*/t.jsonl",
            "brain/../*/t",
        ] {
            assert!(Pattern::parse(refused).is_none(), "{refused:?}");
        }
        let p = Pattern::parse("*/t.jsonl").expect("a star first");
        assert_eq!(
            p.path(Path::new("/r"), "c1"),
            PathBuf::from("/r/c1/t.jsonl")
        );
        assert_eq!(
            fallback().path(Path::new("/r"), "c1"),
            PathBuf::from("/r/brain/c1/.system_generated/logs/transcript_full.jsonl")
        );
    }

    #[tokio::test]
    async fn transcripts_are_found_by_the_pattern_in_the_order_of_their_conversation_ids() {
        let root = Scratch::new();
        let p = fallback();
        put(&p.path(&root.0, "b-conv"), b"{}\n");
        put(&p.path(&root.0, "a-conv"), b"{}\n\n");
        std::fs::create_dir_all(root.0.join("brain/no-transcript/.system_generated/logs"))
            .expect("a folder without the file");
        std::fs::create_dir_all(p.path(&root.0, "a-folder-in-its-place"))
            .expect("a folder where the file is");
        put(&root.0.join("brain/loose-file"), b"x");
        let found = find(&root.0, &p).await.expect("find");
        let ids: Vec<&str> = found.iter().map(|t| t.conversation.as_str()).collect();
        assert_eq!(ids, ["a-conv", "b-conv"]);
        assert_eq!(found[0].path, p.path(&root.0, "a-conv"));
        assert_eq!(
            found[0].look.as_ref().ok(),
            Some(&4),
            "its size, looked at once"
        );
    }

    #[tokio::test]
    async fn a_transcript_that_cannot_be_looked_at_is_found_as_failed_not_left_out() {
        let root = Scratch::new();
        let p = fallback();
        put(&p.path(&root.0, "shut"), b"{}\n");
        put(&p.path(&root.0, "open"), b"{}\n");
        let _shut = Shut::new(&root.0.join("brain/shut/.system_generated"));
        let found = find(&root.0, &p).await.expect("find");
        let ids: Vec<&str> = found.iter().map(|t| t.conversation.as_str()).collect();
        assert_eq!(ids, ["open", "shut"]);
        assert!(found[0].look.is_ok());
        assert_eq!(
            found[1].look.as_ref().map_err(std::io::Error::kind).err(),
            Some(ErrorKind::PermissionDenied)
        );
    }

    #[tokio::test]
    async fn a_missing_root_and_an_empty_folder_find_none() {
        let root = Scratch::new();
        assert!(find(&root.0.join("absent"), &fallback())
            .await
            .expect("no root")
            .is_empty());
        std::fs::create_dir_all(root.0.join("brain")).expect("empty brain");
        assert!(find(&root.0, &fallback()).await.expect("empty").is_empty());
    }

    #[test]
    fn complete_lines_only_and_a_last_line_without_its_newline_is_left() {
        let (lines, end) = cut(b"a\n\nbc\nhalf", 10);
        let got: Vec<(u64, &[u8])> = lines.iter().map(|l| (l.offset, l.bytes)).collect();
        assert_eq!(got, [(10, &b"a"[..]), (12, &b""[..]), (13, &b"bc"[..])]);
        assert_eq!(end, 16, "just after the last newline; the half line waits");
        assert_eq!(lines[2].end(), 16);
        assert_eq!(cut(b"no newline", 5), (Vec::new(), 5));
    }

    /// Every line of `path` read from `0` in reads of `chunk` bytes, as
    /// passes would take them, and the offset reached.
    async fn read_all(path: &Path, chunk: u64) -> (Vec<(u64, Vec<u8>)>, u64) {
        let (mut lines, mut at) = (Vec::new(), 0);
        // bounded-by: each read moves the offset or the loop returns.
        loop {
            let r = read(path, at, lim(chunk, UNBOUNDED)).await.expect("read");
            let progressed = r.end > at;
            lines.extend(r.lines().iter().map(|l| (l.offset, l.bytes.to_vec())));
            at = r.end;
            if !progressed {
                return (lines, at);
            }
        }
    }

    #[tokio::test]
    async fn reads_of_a_few_bytes_take_the_same_lines_as_one_read_and_a_long_line_whole() {
        let root = Scratch::new();
        let path = root.0.join("t.jsonl");
        let long = format!("{{\"content\":\"{}\"}}", "x".repeat(100));
        put(
            &path,
            format!("{{\"a\":1}}\n\n{long}\n{{\"b\":2}}\ntail without newline").as_bytes(),
        );
        let (whole, end) = read_all(&path, 1 << 20).await;
        assert_eq!(whole.len(), 4);
        assert_eq!(whole[2].1, long.as_bytes(), "the long line whole");
        for chunk in [1, 3, 7] {
            assert_eq!(
                read_all(&path, chunk).await,
                (whole.clone(), end),
                "reads of {chunk} bytes"
            );
        }
        let first = read(&path, 0, lim(3, UNBOUNDED)).await.expect("read");
        let first_lines: Vec<&[u8]> = first.lines().iter().map(|l| l.bytes).collect();
        assert_eq!(
            first_lines,
            [&b"{\"a\":1}"[..], &b""[..]],
            "a read with no newline reads on until one, and takes every complete line it holds"
        );
        assert!(first.more, "it stopped at its size, not at the file's end");
        let last = read(&path, end, lim(3, UNBOUNDED)).await.expect("read");
        assert_eq!(
            (last.lines().len(), last.end, last.more, last.too_long),
            (0, end, false, None),
            "the tail without its newline waits"
        );
    }

    /// Prove 3: what the reader gives for a line borrows from the one
    /// buffer read; no line is a copy beside it.
    #[tokio::test]
    async fn every_line_of_a_read_lies_inside_the_one_buffer_read() {
        let root = Scratch::new();
        let path = root.0.join("t.jsonl");
        put(&path, b"first\nsecond\nthird\nhalf");
        let r = read(&path, 0, lim(1 << 20, UNBOUNDED)).await.expect("read");
        let held = r.buf.as_ptr_range();
        let lines = r.lines();
        assert_eq!(lines.len(), 3);
        for l in &lines {
            let line = l.bytes.as_ptr_range();
            assert!(
                held.start <= line.start && line.end <= held.end,
                "the line at {} is a copy",
                l.offset
            );
        }
    }

    #[tokio::test]
    async fn a_line_longer_than_the_bound_is_neither_taken_nor_cut_and_those_before_it_are() {
        let root = Scratch::new();
        let path = root.0.join("t.jsonl");
        let long = "y".repeat(50);
        put(&path, format!("ab\n{long}\ncd\n").as_bytes());
        let whole = read(&path, 0, lim(1 << 20, 10)).await.expect("read in one");
        assert_eq!(
            whole
                .lines()
                .iter()
                .map(|l| l.bytes.to_vec())
                .collect::<Vec<_>>(),
            [b"ab".to_vec()]
        );
        assert_eq!((whole.end, whole.more), (3, false));
        assert_eq!(
            whole.too_long,
            Some(TooLong {
                offset: 3,
                seen_bytes: 50
            })
        );
        let unended = read(&path, 3, lim(4, 10))
            .await
            .expect("read on, a few bytes at a time");
        assert!(unended.lines().is_empty());
        assert_eq!(unended.end, 3, "nothing past the line is taken");
        let seen = unended.too_long.expect("too long").seen_bytes;
        assert!(
            seen > 10 && seen <= 10 + 4,
            "it stops once the line passes the bound: {seen} bytes held"
        );
        let raised = read(&path, 3, lim(4, 50)).await.expect("the bound raised");
        assert_eq!(
            raised.lines().first().map(|l| l.bytes.to_vec()),
            Some(long.into_bytes()),
            "whole once the bound is raised"
        );
    }
}
