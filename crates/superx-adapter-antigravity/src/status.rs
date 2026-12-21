//! `status`: whether the adapter runs, said first and even when the
//! database does not answer; then its parameters; then, for each transcript
//! found, how far it is captured. It creates nothing in the database and
//! nothing under the Antigravity root: it reads the pid file, the
//! transcripts' sizes, the parameters and each session's newest cursor.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use superx_kernel::{Kernel, KernelError};

use crate::capture::position;
use crate::instance::Instance;
use crate::params::{self, Setting};
use crate::{daemon, transcript, Error, Result, AGENT_NAME, CURSOR_TYPE, EXE_NAME};

/// The entity type of a session, as the kernel's capture names it.
const SESSION_TYPE: &str = "node_session";
/// The attribute a session's name is in, as the kernel's capture names it.
const SESSION_DESCRIPTOR: &str = "attr_session_descriptor";

/// How far one transcript is captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub conversation: String,
    pub file: PathBuf,
    pub size: u64,
    /// The offset captured up to: 0 before its first cursor.
    pub offset: u64,
    /// The lines captured: 0 before its first cursor.
    pub lines: u64,
}

impl Row {
    /// The bytes not yet captured.
    #[must_use]
    pub fn unread(&self) -> u64 {
        self.size.saturating_sub(self.offset)
    }
}

/// What the database and the file system say.
#[derive(Debug, Clone, PartialEq)]
pub struct Captured {
    pub parameters: Vec<Setting>,
    pub transcripts: Vec<Row>,
}

/// The parameters and every transcript found, with how far each is
/// captured. Reads only.
///
/// # Errors
///
/// The database could not answer, the transcripts could not be listed or
/// sized, or a cursor reads back in a shape the adapter never writes.
pub async fn gather(kernel: &Kernel) -> Result<Captured> {
    let resolved = params::resolve(kernel).await?;
    let p = &resolved.params;
    let io = |path: &PathBuf| {
        let path = path.clone();
        move |source| Error::Io { path, source }
    };
    let found = transcript::find(&p.root, &p.transcript).await.map_err(io(&p.root))?;
    let mut transcripts = Vec::with_capacity(found.len());
    for t in found {
        let size = tokio::fs::metadata(&t.path).await.map_err(io(&t.path))?.len();
        let name = format!("{AGENT_NAME}/{}", t.conversation);
        let session = match kernel.find_entity_by_name(SESSION_TYPE, SESSION_DESCRIPTOR, &name).await {
            Ok(session) => session,
            Err(KernelError::NotFound(_)) => None,
            Err(e) => return Err(e.into()),
        };
        let cursor = match session {
            Some(session) => match kernel.latest_cursor(session, CURSOR_TYPE).await {
                Ok(cursor) => cursor,
                Err(KernelError::NotFound(_)) => None,
                Err(e) => return Err(e.into()),
            },
            None => None,
        };
        let (offset, lines) = match cursor {
            Some(c) => position(&c)?,
            None => (0, 0),
        };
        transcripts.push(Row { conversation: t.conversation, file: t.path, size, offset, lines });
    }
    Ok(Captured { parameters: resolved.settings, transcripts })
}

/// `status` written to `out`: as text, or with `json` as one JSON object and
/// nothing else. `Ok(false)` when the database did not answer.
///
/// # Errors
///
/// `out` could not be written.
pub async fn run(instance: &Instance, json: bool, out: &mut dyn Write) -> std::io::Result<bool> {
    let pid = daemon::live_pid(instance);
    if !json {
        match pid {
            Some(pid) => writeln!(out, "running      pid {pid}")?,
            None => writeln!(out, "running      no: start it with `{EXE_NAME} start`")?,
        }
        out.flush()?;
    }
    // Before the database answers, its parameters cannot be read: the time
    // limit is the fallback's.
    let limit = Duration::from_secs(params::fallback(None).params.call_secs);
    let gathered = async {
        let kernel = instance.connect(limit).await?;
        match tokio::time::timeout(limit, gather(&kernel)).await {
            Ok(gathered) => gathered,
            Err(_) => Err(Error::TimedOut { what: "reading what is captured", secs: limit.as_secs() }),
        }
    }
    .await;
    match (gathered, json) {
        (Ok(c), true) => {
            writeln!(out, "{}", as_json(pid, &c))?;
            Ok(true)
        }
        (Ok(c), false) => {
            write!(out, "{}", as_text(&c))?;
            Ok(true)
        }
        (Err(e), true) => {
            writeln!(out, "{}", serde_json::json!({ "running": pid.is_some(), "pid": pid, "error": e.to_string() }))?;
            Ok(false)
        }
        (Err(e), false) => {
            writeln!(out, "database     {e}")?;
            Ok(false)
        }
    }
}

/// `status --json`.
#[must_use]
pub fn as_json(pid: Option<u32>, c: &Captured) -> serde_json::Value {
    let parameters: Vec<_> = c
        .parameters
        .iter()
        .map(|s| serde_json::json!({ "name": s.name, "value": s.value, "set": s.set, "refused": s.refused }))
        .collect();
    let transcripts: Vec<_> = c
        .transcripts
        .iter()
        .map(|t| {
            serde_json::json!({
                "conversation": t.conversation,
                "file": t.file.to_string_lossy(),
                "size": t.size,
                "offset": t.offset,
                "lines": t.lines,
                "unread": t.unread(),
            })
        })
        .collect();
    serde_json::json!({ "running": pid.is_some(), "pid": pid, "parameters": parameters, "transcripts": transcripts })
}

/// `status` as text, after the line that says whether it runs.
#[must_use]
pub fn as_text(c: &Captured) -> String {
    let mut out = String::from("parameters\n");
    for s in &c.parameters {
        let how = if s.refused {
            format!("refused, the fallback runs: wants {}", s.wanted)
        } else if s.set {
            "set".to_string()
        } else {
            "fallback".to_string()
        };
        out.push_str(&format!("  {:<30} {}  ({how})\n", s.name, s.value));
    }
    out.push_str(&format!("transcripts  {}\n", c.transcripts.len()));
    for t in &c.transcripts {
        out.push_str(&format!(
            "  {}  {} bytes, captured to {}, {} lines captured, {} bytes not yet captured\n",
            t.conversation,
            t.size,
            t.offset,
            t.lines,
            t.unread()
        ));
    }
    out
}
