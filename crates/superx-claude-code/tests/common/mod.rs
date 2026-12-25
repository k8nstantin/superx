//! What the tests share: fixture transcripts of made-up content in a scratch
//! folder, never a real root; [`gate`], in front of any database; [`mem`], a
//! database of the tests' own; and [`rig`], the adapter on either.
#![cfg(test)]

pub mod gate;
pub mod mem;
pub mod rig;

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use superx_jeffe::value::{Number, Object, Value};

/// A scratch folder under the system's temporary folder, removed when
/// dropped, a failed test included. Never a real root.
pub struct Root(pub PathBuf);

impl Root {
    pub fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "superx-claude-code-test-{}",
            superx_jeffe::value::Uuid::new_v7()
        ));
        std::fs::create_dir_all(&root).expect("scratch root");
        Self(root)
    }

    /// Where the fallback pattern puts `conversation`'s transcript.
    pub fn transcript(&self, conversation: &str) -> PathBuf {
        self.0
            .join("brain")
            .join(conversation)
            .join(".system_generated/logs/transcript_full.jsonl")
    }

    /// Write `conversation`'s transcript whole.
    pub fn write(&self, conversation: &str, bytes: &[u8]) -> PathBuf {
        let path = self.transcript(conversation);
        put(&path, bytes);
        path
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let removed = std::fs::remove_dir_all(&self.0);
        assert!(
            removed.is_ok() || std::thread::panicking(),
            "scratch root {} not removed: {removed:?}",
            self.0.display()
        );
    }
}

/// A file or folder whose permissions a test changed, given back its own
/// when dropped.
pub struct Mode {
    path: PathBuf,
    was: u32,
}

impl Mode {
    pub fn set(path: &Path, mode: u32) -> Self {
        let was = std::fs::metadata(path)
            .expect("its mode")
            .permissions()
            .mode();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).expect("mode set");
        Self {
            path: path.to_path_buf(),
            was,
        }
    }
}

impl Drop for Mode {
    fn drop(&mut self) {
        let given = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(self.was));
        assert!(
            given.is_ok() || std::thread::panicking(),
            "{} not given its mode back: {given:?}",
            self.path.display()
        );
    }
}

/// Write the file at `path` whole, its folders made.
pub fn put(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    std::fs::write(path, bytes).expect("write");
}

/// Append `bytes` to the file at `path`.
pub fn append(path: &Path, bytes: &[u8]) {
    use std::io::Write as _;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .expect("open for append");
    f.write_all(bytes).expect("append");
}

/// One made-up step line, with its newline.
pub fn step(index: i64, ty: &str, content: &str) -> String {
    format!(
        "{}\n",
        serde_json::json!({ "step_index": index, "type": ty, "status": "DONE", "created_at": "2026-12-21T10:00:00Z", "content": content })
    )
}

/// `n` made-up GENERIC steps from `first`, joined.
pub fn steps(first: i64, n: i64) -> String {
    (first..first + n)
        .map(|i| step(i, "GENERIC", &format!("made-up step {i}")))
        .collect()
}

/// The text of each line of `s`, as captured.
pub fn lines_of(s: &str) -> Vec<String> {
    s.lines().map(str::to_string).collect()
}

/// A line's text as captured: without its newline.
pub fn bare(line: &str) -> String {
    line.trim_end_matches('\n').to_string()
}

pub fn int(i: i64) -> Value {
    Value::Number(Number::Int(i))
}

pub fn string(s: &str) -> Value {
    Value::String(s.to_string())
}

pub fn text_of(o: &Object, key: &str) -> Option<String> {
    o.get(key).and_then(|v| {
        if let Value::String(s) = v {
            Some(s.clone())
        } else {
            None
        }
    })
}

pub fn count_of(o: &Object, key: &str) -> Option<i64> {
    o.get(key).and_then(|v| {
        if let Value::Number(n) = v {
            n.to_int()
        } else {
            None
        }
    })
}
