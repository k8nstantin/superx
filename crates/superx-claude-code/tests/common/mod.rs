//! What the tests share: fixture transcripts of made-up content in a scratch
//! folder, never a real root; [`gate`], in front of any database; [`mem`], a
//! database of the tests' own; and [`rig`], the adapter on either.
#![cfg(test)]

pub mod gate;
pub mod looks;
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

    /// The one project's folder most tests need.
    pub fn project(&self) -> PathBuf {
        self.0.join("p")
    }

    /// Where Claude Code puts `session`'s own transcript.
    pub fn transcript(&self, session: &str) -> PathBuf {
        self.project().join(format!("{session}.jsonl"))
    }

    /// Where it puts the transcript of `session`'s subagent `name`.
    pub fn subagent(&self, session: &str, name: &str) -> PathBuf {
        let folder = self.project().join(session).join("subagents");
        folder.join(format!("{name}.jsonl"))
    }

    /// Where it puts a side file of `session`.
    pub fn side(&self, session: &str, name: &str) -> PathBuf {
        self.project().join(session).join("tool-results").join(name)
    }

    /// Where it puts a side file of no session.
    pub fn memory(&self, name: &str) -> PathBuf {
        self.project().join("memory").join(name)
    }

    /// Write `session`'s own transcript whole.
    pub fn write(&self, session: &str, bytes: &[u8]) -> PathBuf {
        let path = self.transcript(session);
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

/// Made-up sessions with the names Claude Code gives them: a side file is a
/// session's by such a name alone.
pub const S1: &str = "0a1b2c3d-0000-4000-8000-000000000001";
pub const S2: &str = "0a1b2c3d-0000-4000-8000-000000000002";
pub const S3: &str = "0a1b2c3d-0000-4000-8000-000000000003";

/// One made-up line of a conversation, with its newline, whose words are
/// `role`'s: the operator's (`user`), the model's (`assistant`), a tool's
/// (`tool`) or Claude Code's own (`system`).
pub fn step(index: i64, role: &str, content: &str) -> String {
    let (kind, content) = match role {
        "assistant" => (
            "assistant",
            serde_json::json!([{ "type": "text", "text": content }]),
        ),
        "tool" => (
            "user",
            serde_json::json!([{ "type": "tool_result", "content": content }]),
        ),
        "user" | "system" => ("user", serde_json::json!(content)),
        other => panic!("no role {other}"),
    };
    let mut line = serde_json::json!({ "n": index, "type": kind, "timestamp": "2026-12-21T10:00:00Z", "message": { "content": content } });
    if role == "user" {
        line["origin"] = serde_json::json!({ "kind": "human" });
    }
    format!("{line}\n")
}

/// `n` made-up lines of a tool's from `first`, joined.
pub fn steps(first: i64, n: i64) -> String {
    (first..first + n)
        .map(|i| step(i, "tool", &format!("made-up step {i}")))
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

/// Every one of `cases`, each a task of its own, as many at a time as the
/// machine has cores.
pub async fn all_of<F>(cases: impl IntoIterator<Item = F>)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let most = std::thread::available_parallelism().expect("cores").get();
    let mut running = tokio::task::JoinSet::new();
    for case in cases {
        if running.len() == most {
            let done = running.join_next().await.expect("one runs");
            done.expect("the case holds");
        }
        running.spawn(case);
    }
    while let Some(done) = running.join_next().await {
        done.expect("the case holds");
    }
}
