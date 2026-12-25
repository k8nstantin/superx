//! Finding transcripts and cutting complete lines. No
//! kernel and no clock: the file system only, opened for reading only.
//!
//! A transcript is found by `attr_antigravity_transcript`, a path under the
//! Antigravity root with exactly one `*`, which stands for one folder name,
//! the conversation id. Its lines are taken only when they end in a newline:
//! bytes after the last newline wait for a later read and are never taken in
//! part. A line longer than the bound is never cut and never taken. What is
//! read is held once: a line is given as its place in the one buffer.

use std::ffi::OsStr;
use std::io::{ErrorKind, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};

use crate::{len64, within, Error, Result};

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

    /// The transcript under `root` of the conversation whose folder is
    /// named `folder`.
    #[must_use]
    pub fn path(&self, root: &Path, folder: &OsStr) -> PathBuf {
        root.join(&self.before).join(folder).join(&self.after)
    }
}

/// Where one conversation's transcript would be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The folder name where the pattern's `*` stands.
    pub conversation: String,
    /// The transcript's path.
    pub path: PathBuf,
}

/// Every name that stands where the pattern's `*` does under `root`, with
/// the path its transcript would have, in the order of the conversation
/// ids. Whether a transcript is there is what [`size`] says. A root, or a
/// folder before the `*`, that does not exist holds none.
///
/// # Errors
///
/// The folder before the `*` exists and cannot be listed.
pub async fn places(root: &Path, pattern: &Pattern) -> std::io::Result<Vec<Place>> {
    let mut entries = match tokio::fs::read_dir(root.join(&pattern.before)).await {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    // bounded-by: the entries of one folder, each read once.
    while let Some(entry) = entries.next_entry().await? {
        let folder = entry.file_name();
        out.push(Place {
            path: pattern.path(root, &folder),
            conversation: folder.to_string_lossy().into_owned(),
        });
    }
    out.sort_by(|a, b| a.conversation.cmp(&b.conversation));
    Ok(out)
}

/// The size of the transcript at `path`: none when nothing is there or it
/// is not a file.
///
/// # Errors
///
/// It cannot be looked at for any other reason: a transcript that failed,
/// never one left out in silence.
pub async fn size(path: &Path) -> std::io::Result<Option<u64>> {
    match tokio::fs::metadata(path).await {
        Ok(m) => Ok(m.is_file().then_some(m.len())),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(None),
        Err(e) => Err(e),
    }
}

/// [`places`], inside `limit`.
///
/// # Errors
///
/// The folder they are in cannot be listed, or not inside `limit`.
pub async fn places_within(root: &Path, pattern: &Pattern, limit: Duration) -> Result<Vec<Place>> {
    let listing = async {
        places(root, pattern).await.map_err(|source| Error::Io {
            path: root.to_path_buf(),
            source,
        })
    };
    within(limit, "listing the transcripts", listing).await
}

/// [`size`], inside `limit`.
///
/// # Errors
///
/// It cannot be looked at, or not inside `limit`.
pub async fn size_within(path: &Path, limit: Duration) -> Result<Option<u64>> {
    let looking = async {
        size(path).await.map_err(|source| Error::Io {
            path: path.to_path_buf(),
            source,
        })
    };
    within(limit, "looking at a transcript", looking).await
}

/// One complete line: where it lies in the buffer read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line<'a> {
    /// The byte offset in the file the line starts at.
    pub offset: u64,
    /// The line's bytes, without its newline, borrowed from the buffer.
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

/// A line longer than the bound: where it starts and how much of it was
/// seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TooLong {
    /// The byte offset the line starts at.
    pub offset: u64,
    /// The bytes of it seen.
    pub seen_bytes: u64,
    /// The file's size when the read began.
    pub file_bytes: u64,
}

/// What one read of a transcript holds: one buffer, and how much of it is
/// complete lines no longer than the bound.
#[derive(Debug, PartialEq, Eq)]
pub struct Read {
    buf: Vec<u8>,
    start: u64,
    taken_bytes: usize,
    /// Whether the read stopped at its size and not at the file's end, so
    /// bytes may be left that a read at once would take.
    pub more: bool,
    /// The line after the last one taken, when it is longer than the bound.
    pub too_long: Option<TooLong>,
}

impl Read {
    /// The complete lines taken, in file order, each borrowed from the
    /// buffer.
    pub fn lines(&self) -> impl Iterator<Item = Line<'_>> {
        let taken = self.buf.get(..self.taken_bytes).unwrap_or(&[]);
        let mut at = self.start;
        pieces(taken).map(move |piece| {
            let line = Line {
                offset: at,
                bytes: piece.strip_suffix(b"\n").unwrap_or(piece),
            };
            at = line.end();
            line
        })
    }

    /// The bytes read from the file, the ones not taken included.
    #[must_use]
    pub fn read_bytes(&self) -> u64 {
        len64(self.buf.len())
    }

    /// The offset the read reached: the file's size when it reached the end.
    #[must_use]
    pub fn reached(&self) -> u64 {
        self.start.saturating_add(self.read_bytes())
    }
}

/// `buf` cut after each newline.
fn pieces(buf: &[u8]) -> impl Iterator<Item = &[u8]> {
    buf.split_inclusive(|&b| b == b'\n')
}

/// How many bytes of `buf` are complete lines none longer than `line_max`,
/// from its start; and the bytes seen of the line after them when that one
/// is complete and longer.
fn cut(buf: &[u8], line_max: u64) -> (usize, Option<u64>) {
    let mut taken = 0_usize;
    for piece in pieces(buf).filter(|p| p.ends_with(b"\n")) {
        let line_bytes = len64(piece.len()).saturating_sub(1);
        if line_bytes > line_max {
            return (taken, Some(line_bytes));
        }
        taken = taken.saturating_add(piece.len());
    }
    (taken, None)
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
/// `line_bytes_max` of that one line: so the one buffer never holds more
/// than one line of `line_bytes_max` and `chunk_bytes` more, and a long
/// line is never cut.
///
/// # Errors
///
/// The file cannot be opened for reading, sought or read.
pub async fn read(path: &Path, from: u64, limits: Limits) -> std::io::Result<Read> {
    let mut file = tokio::fs::File::open(path).await?;
    let size = file.metadata().await?.len();
    file.seek(SeekFrom::Start(from)).await?;
    let mut buf = Vec::new();
    // bounded-by: a newline, more than line_bytes_max held, or the file's end.
    let (more, unended) = loop {
        let had = buf.len();
        let left = size.saturating_sub(from.saturating_add(len64(had)));
        // Room for this read and no more: a vector left to grow by itself
        // doubles, and would hold twice the bound.
        buf.reserve_exact(usize::try_from(left.min(limits.chunk_bytes)).unwrap_or(0));
        let mut chunk = (&mut file).take(limits.chunk_bytes);
        // bounded-by: chunk_bytes, by the take above.
        let got = len64(chunk.read_to_end(&mut buf).await?);
        if buf.get(had..).is_some_and(|new| new.contains(&b'\n')) {
            break (left > limits.chunk_bytes, false);
        }
        if len64(buf.len()) > limits.line_bytes_max {
            break (false, true);
        }
        if got < limits.chunk_bytes {
            break (false, false);
        }
    };
    let (taken_bytes, long) = cut(&buf, limits.line_bytes_max);
    let too_long = long
        .or_else(|| unended.then(|| len64(buf.len())))
        .map(|seen_bytes| TooLong {
            offset: from.saturating_add(len64(taken_bytes)),
            seen_bytes,
            file_bytes: size,
        });
    Ok(Read {
        buf,
        start: from,
        taken_bytes,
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
                "superx-antigravity-unit-{}",
                superx_jeffe::value::Uuid::new_v7()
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
            "./../*/t.jsonl",
            "brain/../*/t",
        ] {
            assert!(Pattern::parse(refused).is_none(), "{refused:?}");
        }
        let p = Pattern::parse("*/t.jsonl").expect("a star first");
        assert_eq!(
            p.path(Path::new("/r"), OsStr::new("c1")),
            PathBuf::from("/r/c1/t.jsonl")
        );
        assert_eq!(
            fallback().path(Path::new("/r"), OsStr::new("c1")),
            PathBuf::from("/r/brain/c1/.system_generated/logs/transcript_full.jsonl")
        );
    }

    /// Every transcript under `root` as a pass finds them: its conversation,
    /// and its size or why it could not be looked at.
    async fn found(root: &Path, p: &Pattern) -> Vec<(String, std::result::Result<u64, ErrorKind>)> {
        let mut out = Vec::new();
        for place in places(root, p).await.expect("listed") {
            match size(&place.path).await {
                Ok(Some(bytes)) => out.push((place.conversation, Ok(bytes))),
                Ok(None) => {}
                Err(e) => out.push((place.conversation, Err(e.kind()))),
            }
        }
        out
    }

    #[tokio::test]
    async fn transcripts_are_found_by_the_pattern_in_the_order_of_their_conversation_ids() {
        let root = Scratch::new();
        let p = fallback();
        put(&p.path(&root.0, OsStr::new("b-conv")), b"{}\n");
        put(&p.path(&root.0, OsStr::new("a-conv")), b"{}\n\n");
        std::fs::create_dir_all(root.0.join("brain/no-transcript/.system_generated/logs"))
            .expect("a folder without the file");
        std::fs::create_dir_all(p.path(&root.0, OsStr::new("a-folder-in-its-place")))
            .expect("a folder where the file is");
        put(&root.0.join("brain/loose-file"), b"x");
        assert_eq!(
            found(&root.0, &p).await,
            [("a-conv".to_string(), Ok(4)), ("b-conv".to_string(), Ok(3))]
        );
    }

    #[tokio::test]
    async fn a_transcript_that_cannot_be_looked_at_is_found_as_failed_not_left_out() {
        let root = Scratch::new();
        let p = fallback();
        put(&p.path(&root.0, OsStr::new("shut")), b"{}\n");
        put(&p.path(&root.0, OsStr::new("open")), b"{}\n");
        let _shut = Shut::new(&root.0.join("brain/shut/.system_generated"));
        assert_eq!(
            found(&root.0, &p).await,
            [
                ("open".to_string(), Ok(3)),
                ("shut".to_string(), Err(ErrorKind::PermissionDenied))
            ]
        );
    }

    #[tokio::test]
    async fn a_missing_root_and_an_empty_folder_find_none() {
        let root = Scratch::new();
        assert!(found(&root.0.join("absent"), &fallback()).await.is_empty());
        std::fs::create_dir_all(root.0.join("brain")).expect("empty brain");
        assert!(found(&root.0, &fallback()).await.is_empty());
    }

    /// Lines as owned values, to compare reads with each other.
    fn owned(read: &Read) -> Vec<(u64, Vec<u8>)> {
        read.lines().map(|l| (l.offset, l.bytes.to_vec())).collect()
    }

    #[tokio::test]
    async fn a_line_borrows_from_the_one_buffer_read() {
        let root = Scratch::new();
        let path = root.0.join("t.jsonl");
        put(&path, b"a\n\nbc\nhalf");
        let r = read(&path, 0, lim(1 << 20, UNBOUNDED)).await.expect("read");
        assert_eq!(
            owned(&r),
            [(0, b"a".to_vec()), (2, Vec::new()), (3, b"bc".to_vec())]
        );
        let held = r.buf.as_ptr_range();
        assert!(r.lines().all(|l| held.contains(&l.bytes.as_ptr())));
        assert_eq!(r.lines().last().map(|l| l.end()), Some(6));
        assert_eq!((r.read_bytes(), r.reached()), (10, 10), "the half line too");
    }

    #[tokio::test]
    async fn a_read_makes_room_for_itself_and_no_more() {
        let root = Scratch::new();
        let path = root.0.join("t.jsonl");
        let line = format!("{}\n", "x".repeat(99_999));
        put(&path, line.repeat(3).as_bytes());
        for (chunk, held) in [(1 << 20, 300_000), (40_000, 120_000), (200_000, 200_000)] {
            let r = read(&path, 0, lim(chunk, UNBOUNDED)).await.expect("read");
            assert_eq!(r.buf.len(), held, "reads of {chunk}");
            assert!(
                r.buf.capacity() <= held + 64,
                "{} for {held} bytes in reads of {chunk}",
                r.buf.capacity()
            );
        }
    }

    #[test]
    fn complete_lines_only_and_a_last_line_without_its_newline_is_left() {
        assert_eq!(cut(b"a\n\nbc\nhalf", UNBOUNDED), (6, None));
        assert_eq!(cut(b"no newline", UNBOUNDED), (0, None));
        assert_eq!(cut(b"", UNBOUNDED), (0, None));
        assert_eq!(
            cut(b"ab\ncde\nf\n", 2),
            (3, Some(3)),
            "stopped at the long line"
        );
        assert_eq!(
            cut(b"ab\ncde\n", 3),
            (7, None),
            "exactly the bound is taken"
        );
    }

    /// Every line of `path` read from `0` in reads of `chunk` bytes, as
    /// passes would take them, and the offset reached.
    async fn read_all(path: &Path, chunk: u64) -> (Vec<(u64, Vec<u8>)>, u64) {
        let (mut lines, mut at) = (Vec::new(), 0);
        // bounded-by: each read moves the offset or the loop returns.
        loop {
            let r = read(path, at, lim(chunk, UNBOUNDED)).await.expect("read");
            let Some(end) = r.lines().last().map(|l| l.end()) else {
                return (lines, at);
            };
            lines.extend(owned(&r));
            at = end;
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
        assert_eq!(
            owned(&first),
            [(0, b"{\"a\":1}".to_vec()), (8, Vec::new())],
            "a read with no newline reads on until one, and takes every complete line it holds"
        );
        assert!(first.more, "it stopped at its size, not at the file's end");
        let last = read(&path, end, lim(3, UNBOUNDED)).await.expect("read");
        assert_eq!(
            (last.lines().count(), last.more, last.too_long),
            (0, false, None),
            "the tail without its newline waits"
        );
    }

    #[tokio::test]
    async fn a_line_longer_than_the_bound_is_neither_taken_nor_cut_and_those_before_it_are() {
        let root = Scratch::new();
        let path = root.0.join("t.jsonl");
        let long = "y".repeat(50);
        put(&path, format!("ab\n{long}\ncd\n").as_bytes());
        let whole = read(&path, 0, lim(1 << 20, 10)).await.expect("read in one");
        assert_eq!(owned(&whole), [(0, b"ab".to_vec())]);
        assert!(!whole.more);
        assert_eq!(
            whole.too_long,
            Some(TooLong {
                offset: 3,
                seen_bytes: 50,
                file_bytes: 57
            })
        );
        let unended = read(&path, 3, lim(4, 10))
            .await
            .expect("read on, a few bytes at a time");
        assert_eq!(unended.lines().count(), 0);
        let seen = unended.too_long.expect("too long");
        assert_eq!(seen.offset, 3, "nothing past the line is taken");
        assert!(
            seen.seen_bytes > 10 && seen.seen_bytes <= 10 + 4,
            "it stops once the line passes the bound: {} bytes held",
            seen.seen_bytes
        );
        let raised = read(&path, 3, lim(4, 50)).await.expect("the bound raised");
        assert_eq!(
            raised.lines().next().map(|l| l.bytes.to_vec()),
            Some(long.into_bytes()),
            "whole once the bound is raised"
        );
    }
}
