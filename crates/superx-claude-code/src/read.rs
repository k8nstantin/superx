//! Complete lines out of a file, in pieces. No kernel and no clock: the file
//! alone, opened for reading only.
//!
//! Lines are taken only when they end in a newline: bytes after the last
//! newline wait for a later read and are never taken in part. A line longer
//! than the bound is never cut and never taken. What is read is held once: a
//! line is given as its place in the one buffer.

use std::io::SeekFrom;
use std::path::Path;

use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};

use crate::len64;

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
    /// The most read at once: `attr_claude_code_pass_bytes`.
    pub chunk_bytes: u64,
    /// The longest line taken: `attr_claude_code_line_bytes_max`.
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
    use std::path::PathBuf;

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
                "superx-claude-code-unit-{}",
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

    fn put(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
        std::fs::write(path, bytes).expect("write");
    }

    const UNBOUNDED: u64 = u64::MAX;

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
