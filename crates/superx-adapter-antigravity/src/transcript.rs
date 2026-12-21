//! Finding transcripts and cutting complete lines. No kernel and no clock:
//! the file system only, opened for reading only.
//!
//! A transcript is found by `attr_antigravity_transcript`, a path under the
//! Antigravity root with exactly one `*`, which stands for one folder name,
//! the conversation id. Its lines are taken only when they end in a newline:
//! bytes after the last newline wait for a later read and are never taken in
//! part.

use std::io::SeekFrom;
use std::path::{Component, Path, PathBuf};

use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};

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
            let Component::Normal(name) = part else { return None };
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
        (stars == 1 && !after.as_os_str().is_empty()).then(|| Self { text: text.to_string(), before, after })
    }

    /// The pattern `<before>/*/<after>`, `*/<after>` when `before` is empty.
    #[must_use]
    pub fn around(before: &str, after: &str) -> Self {
        let text = if before.is_empty() { format!("{STAR}/{after}") } else { format!("{before}/{STAR}/{after}") };
        Self { text, before: PathBuf::from(before), after: PathBuf::from(after) }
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

/// One conversation's transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcript {
    /// The folder name where the pattern's `*` stands.
    pub conversation: String,
    pub path: PathBuf,
}

/// Every transcript under `root`, in the order of their conversation ids: a
/// folder where the `*` stands whose path, with the folder's name in its
/// place, is a file. A root, or a folder before the `*`, that does not exist
/// holds none.
///
/// # Errors
///
/// The folder before the `*` exists and cannot be listed.
pub async fn find(root: &Path, pattern: &Pattern) -> std::io::Result<Vec<Transcript>> {
    let folder = root.join(&pattern.before);
    let mut entries = match tokio::fs::read_dir(&folder).await {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        let conversation = entry.file_name().to_string_lossy().into_owned();
        let path = pattern.path(root, &conversation);
        if tokio::fs::metadata(&path).await.is_ok_and(|m| m.is_file()) {
            out.push(Transcript { conversation, path });
        }
    }
    out.sort_by(|a, b| a.conversation.cmp(&b.conversation));
    Ok(out)
}

/// One complete line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The byte offset in the file the line starts at.
    pub offset: u64,
    /// The line's bytes, without its newline.
    pub bytes: Vec<u8>,
}

impl Line {
    /// The offset just after this line's newline.
    #[must_use]
    pub fn end(&self) -> u64 {
        self.offset + self.bytes.len() as u64 + 1
    }
}

/// The complete lines of `buf`, which starts at byte `start` of its file,
/// and the offset just after the last of them (`start` when there is none).
#[must_use]
pub fn cut(buf: &[u8], start: u64) -> (Vec<Line>, u64) {
    let Some(last) = buf.iter().rposition(|&b| b == b'\n') else {
        return (Vec::new(), start);
    };
    let mut lines = Vec::new();
    let mut at = 0;
    for piece in buf[..last].split(|&b| b == b'\n') {
        lines.push(Line { offset: start + at as u64, bytes: piece.to_vec() });
        at += piece.len() + 1;
    }
    (lines, start + last as u64 + 1)
}

/// What one read of a transcript took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    pub lines: Vec<Line>,
    /// The offset just after the last line taken.
    pub end: u64,
    /// Whether the read stopped at its size and not at the file's end, so
    /// bytes may be left that a read at once would take.
    pub more: bool,
}

/// The complete lines of the file at `path` from `from`, read at most
/// `chunk` bytes at a time. A read that holds no newline reads on, `chunk`
/// bytes more each time, until one or the file's end, so a line longer than
/// `chunk` is never cut and never blocks the file.
///
/// # Errors
///
/// The file cannot be opened for reading, sought or read.
pub async fn read(path: &Path, from: u64, chunk: u64) -> std::io::Result<Read> {
    let mut file = tokio::fs::File::open(path).await?;
    file.seek(SeekFrom::Start(from)).await?;
    let mut buf = Vec::new();
    let more = loop {
        let had = buf.len();
        let taken = (&mut file).take(chunk).read_to_end(&mut buf).await? as u64;
        if taken < chunk {
            break false;
        }
        if buf[had..].contains(&b'\n') {
            break true;
        }
    };
    let (lines, end) = cut(&buf, from);
    Ok(Read { lines, end, more })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("superx-adapter-antigravity-unit-{}", superx_kernel::types::Uuid::new_v7()));
        std::fs::create_dir_all(&dir).expect("scratch");
        dir
    }

    fn fallback() -> Pattern {
        Pattern::parse("brain/*/.system_generated/logs/transcript_full.jsonl").expect("the fallback is a pattern")
    }

    fn put(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
        std::fs::write(path, bytes).expect("write");
    }

    #[test]
    fn a_pattern_has_exactly_one_star_which_is_a_whole_folder_with_something_after_it() {
        for refused in ["", "brain/x.jsonl", "brain/*/*/t.jsonl", "brain/a*/t.jsonl", "brain/*", "/abs/*/t.jsonl", "../*/t.jsonl", "brain/../*/t"] {
            assert!(Pattern::parse(refused).is_none(), "{refused:?}");
        }
        let p = Pattern::parse("*/t.jsonl").expect("a star first");
        assert_eq!(p.path(Path::new("/r"), "c1"), PathBuf::from("/r/c1/t.jsonl"));
        assert_eq!(fallback().path(Path::new("/r"), "c1"), PathBuf::from("/r/brain/c1/.system_generated/logs/transcript_full.jsonl"));
    }

    #[tokio::test]
    async fn transcripts_are_found_by_the_pattern_in_the_order_of_their_conversation_ids() {
        let root = scratch();
        let p = fallback();
        put(&p.path(&root, "b-conv"), b"{}\n");
        put(&p.path(&root, "a-conv"), b"{}\n");
        std::fs::create_dir_all(root.join("brain/no-transcript/.system_generated/logs")).expect("a folder without the file");
        std::fs::create_dir_all(p.path(&root, "a-folder-in-its-place")).expect("a folder where the file is");
        put(&root.join("brain/loose-file"), b"x");
        let found = find(&root, &p).await.expect("find");
        let ids: Vec<&str> = found.iter().map(|t| t.conversation.as_str()).collect();
        assert_eq!(ids, ["a-conv", "b-conv"]);
        assert_eq!(found[0].path, p.path(&root, "a-conv"));
        std::fs::remove_dir_all(&root).expect("clean up");
    }

    #[tokio::test]
    async fn a_missing_root_and_an_empty_folder_find_none() {
        let root = scratch();
        assert!(find(&root.join("absent"), &fallback()).await.expect("no root").is_empty());
        std::fs::create_dir_all(root.join("brain")).expect("empty brain");
        assert!(find(&root, &fallback()).await.expect("empty").is_empty());
        std::fs::remove_dir_all(&root).expect("clean up");
    }

    #[test]
    fn complete_lines_only_and_a_last_line_without_its_newline_is_left() {
        let (lines, end) = cut(b"a\n\nbc\nhalf", 10);
        let got: Vec<(u64, &[u8])> = lines.iter().map(|l| (l.offset, l.bytes.as_slice())).collect();
        assert_eq!(got, [(10, &b"a"[..]), (12, &b""[..]), (13, &b"bc"[..])]);
        assert_eq!(end, 16, "just after the last newline; the half line waits");
        assert_eq!(lines[2].end(), 16);
        assert_eq!(cut(b"no newline", 5), (Vec::new(), 5));
    }

    /// Every line of `path` read from `0` in reads of `chunk` bytes, as
    /// passes would take them, and the offset reached.
    async fn read_all(path: &Path, chunk: u64) -> (Vec<Line>, u64) {
        let (mut lines, mut at) = (Vec::new(), 0);
        loop {
            let r = read(path, at, chunk).await.expect("read");
            let progressed = r.end > at;
            lines.extend(r.lines);
            at = r.end;
            if !progressed {
                return (lines, at);
            }
        }
    }

    #[tokio::test]
    async fn reads_of_a_few_bytes_take_the_same_lines_as_one_read_and_a_long_line_whole() {
        let root = scratch();
        let path = root.join("t.jsonl");
        let long = format!("{{\"content\":\"{}\"}}", "x".repeat(100));
        put(&path, format!("{{\"a\":1}}\n\n{long}\n{{\"b\":2}}\ntail without newline").as_bytes());
        let (whole, end) = read_all(&path, 1 << 20).await;
        assert_eq!(whole.len(), 4);
        assert_eq!(whole[2].bytes, long.as_bytes(), "the long line whole");
        for chunk in [1, 3, 7] {
            assert_eq!(read_all(&path, chunk).await, (whole.clone(), end), "reads of {chunk} bytes");
        }
        let first = read(&path, 0, 3).await.expect("read");
        let first_lines: Vec<&[u8]> = first.lines.iter().map(|l| l.bytes.as_slice()).collect();
        assert_eq!(first_lines, [&b"{\"a\":1}"[..], &b""[..]], "a read with no newline reads on until one, and takes every complete line it holds");
        assert!(first.more, "it stopped at its size, not at the file's end");
        let last = read(&path, end, 3).await.expect("read");
        assert_eq!((last.lines.len(), last.end, last.more), (0, end, false), "the tail without its newline waits");
        std::fs::remove_dir_all(&root).expect("clean up");
    }
}
