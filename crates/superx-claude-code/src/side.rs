//! One side file, read whole: what Claude Code keeps beside the transcripts, a
//! saved tool result, a subagent's description, a workflow, a project's memory.
//! No kernel and no clock: the file alone, opened for reading only.

use std::time::Duration;

use crate::disk::{whole, Version};
use crate::tree::Place;
use crate::{len64, within, Error, Result};

/// What a file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// Text.
    Text(String),
    /// What is not UTF-8.
    Bytes(Vec<u8>),
}

impl Content {
    /// How many bytes it is.
    #[must_use]
    pub fn size(&self) -> u64 {
        match self {
            Self::Text(text) => len64(text.len()),
            Self::Bytes(bytes) => len64(bytes.len()),
        }
    }
}

/// A file read whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SideFile {
    /// Its path from its project's folder.
    pub path: String,
    /// Its size and time before it was read: when it changed since, the next
    /// pass sees another version.
    pub version: Version,
    /// What it held.
    pub content: Content,
}

/// The two bounds of reading one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The largest taken: `attr_claude_code_file_bytes_max`.
    pub file_bytes_max: u64,
    /// The time it may take: `attr_claude_code_call_secs`.
    pub time: Duration,
}

/// The file at `place`, `version` being its size and time when it was looked
/// at. None when it is gone since, or grew past the bound since: that is
/// another version, which the next pass sees.
///
/// # Errors
///
/// It is larger than allowed, or cannot be read, or not in time.
pub async fn read(place: &Place, version: Version, limits: Limits) -> Result<Option<SideFile>> {
    let max_bytes = limits.file_bytes_max;
    if version.bytes > max_bytes {
        return Err(Error::FileTooLarge { version, max_bytes });
    }
    let reading = whole(&place.path, max_bytes);
    let bytes = within(limits.time, "reading a side file", reading).await?;
    let fits = bytes.filter(|bytes| len64(bytes.len()) <= max_bytes);
    let from_project = place.path.strip_prefix(&place.project);
    let path = from_project.unwrap_or(&place.path).to_string_lossy();
    Ok(fits.map(|bytes| SideFile {
        path: path.into_owned(),
        version,
        content: match String::from_utf8(bytes) {
            Ok(text) => Content::Text(text),
            Err(e) => Content::Bytes(e.into_bytes()),
        },
    }))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::disk::{Disk, Files as _};

    /// A scratch folder, removed when dropped, a failed test included.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "superx-claude-code-side-{}",
                superx_jeffe::value::Uuid::new_v7()
            ));
            std::fs::create_dir_all(dir.join("p/memory")).expect("scratch");
            Self(dir)
        }

        /// The file as the walk sees it, with `bytes` in it.
        fn put(&self, bytes: &[u8]) -> (Place, Version) {
            let project = self.0.join("p");
            let path = project.join("memory/a.md");
            std::fs::write(&path, bytes).expect("write");
            let version = Disk.look(&path).expect("looked at").expect("there");
            (Place::of(&project, &path).expect("a place"), version)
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

    fn up_to(file_bytes_max: u64) -> Limits {
        Limits {
            file_bytes_max,
            time: crate::params::fallback(None).params.call_limit(),
        }
    }

    #[tokio::test]
    async fn a_file_is_read_whole_with_its_path_from_the_project_and_the_version_it_had() {
        let scratch = Scratch::new();
        for (bytes, content) in [
            (&b"text\r\n"[..], Content::Text("text\r\n".to_string())),
            (b"", Content::Text(String::new())),
            (b"a\xff\x00", Content::Bytes(b"a\xff\x00".to_vec())),
        ] {
            let (place, version) = scratch.put(bytes);
            let limits = up_to(version.bytes.max(1));
            let read = read(&place, version, limits).await.expect("read");
            let whole = SideFile {
                path: "memory/a.md".to_string(),
                version,
                content,
            };
            assert_eq!(read, Some(whole), "at its size allowed");
        }
    }

    #[tokio::test]
    async fn one_byte_over_is_an_error_and_one_gone_or_grown_since_is_none() {
        let scratch = Scratch::new();
        let (place, version) = scratch.put(b"12345");
        let over = read(&place, version, up_to(4)).await;
        assert!(
            matches!(over, Err(Error::FileTooLarge { version: v, max_bytes: 4 }) if v == version),
            "{over:?}"
        );
        std::fs::write(&place.path, b"123456").expect("grown");
        assert_eq!(read(&place, version, up_to(5)).await.expect("read"), None);
        std::fs::remove_file(&place.path).expect("gone");
        assert_eq!(read(&place, version, up_to(5)).await.expect("read"), None);
    }
}
