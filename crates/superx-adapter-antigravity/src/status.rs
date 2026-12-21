//! `status` (spec step 12): whether the adapter runs, said first and even
//! when the database does not answer; then its parameters; then, for each
//! transcript found, how far it is captured. It creates nothing in the
//! database and nothing under the Antigravity root: it reads the
//! parameters, and for each transcript its session by name and that
//! session's newest cursor, each call under the fallback's time limit.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use crate::capture::saved;
use crate::instance::Instance;
use crate::params::{self, Setting};
use crate::store::Store;
use crate::{transcript, within, Error, Result, AGENT_NAME, EXE_NAME};

/// How far one transcript is captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The conversation id.
    pub conversation: String,
    /// The transcript's path.
    pub file: PathBuf,
    /// Its size.
    pub size: u64,
    /// The offset captured up to: 0 before a cursor names this file.
    pub offset: u64,
    /// The lines captured: 0 before a cursor names this file.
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
    /// Every parameter as it stands.
    pub parameters: Vec<Setting>,
    /// Every transcript found.
    pub transcripts: Vec<Row>,
}

/// The parameters and every transcript found, with how far each is
/// captured, every call under `limit`. Reads only; before the adapter's
/// first run there is no registry entity and every parameter is its
/// fallback.
///
/// # Errors
///
/// A call failed or ran past `limit`, the transcripts could not be listed or
/// one could not be looked at, or a cursor reads back in a shape the adapter
/// never writes.
pub async fn gather(store: &dyn Store, limit: Duration) -> Result<Captured> {
    let entity = within(limit, "finding the adapter", store.find_module()).await?;
    let resolved = match entity {
        Some(entity) => params::resolve(store, &entity, limit).await?,
        None => params::fallback(params::home().as_deref()),
    };
    let p = &resolved.params;
    let listing = async {
        transcript::find(&p.root, &p.transcript)
            .await
            .map_err(|source| Error::Io {
                path: p.root.clone(),
                source,
            })
    };
    let found = within(limit, "listing the transcripts", listing).await?;
    let mut transcripts = Vec::with_capacity(found.len());
    for t in found {
        let size = t.look.map_err(|source| Error::Io {
            path: t.path.clone(),
            source,
        })?;
        let file = t.path.to_string_lossy().into_owned();
        let name = format!("{AGENT_NAME}/{}", t.conversation);
        let session = within(limit, "finding a session", store.find_session(&name)).await?;
        let cursor = match &session {
            Some(session) => {
                within(limit, "reading a cursor", store.latest_cursor(session)).await?
            }
            None => None,
        };
        let was = cursor
            .as_ref()
            .map(saved)
            .transpose()?
            .filter(|was| was.file == file);
        let (offset, lines) = was.map_or((0, 0), |was| (was.offset, was.lines));
        transcripts.push(Row {
            conversation: t.conversation,
            file: t.path,
            size,
            offset,
            lines,
        });
    }
    Ok(Captured {
        parameters: resolved.settings,
        transcripts,
    })
}

/// `status` written to `out`: as text, or with `json` as one JSON object and
/// nothing else. `pid` is the running adapter's, read before the database
/// is asked. `Ok(false)` when the database did not answer.
///
/// # Errors
///
/// `out` could not be written.
pub async fn run(
    instance: &Instance,
    pid: Option<u32>,
    json: bool,
    out: &mut dyn Write,
) -> std::io::Result<bool> {
    if !json {
        write!(out, "{}", running_line(pid))?;
        out.flush()?;
    }
    // Before the database answers, its parameters cannot be read: the time
    // limit is the fallback's.
    let limit = params::fallback(None).params.call_limit();
    let gathered = async {
        let kernel = instance.connect(limit).await?;
        gather(&kernel, limit).await
    }
    .await;
    let text = match (&gathered, json) {
        (Ok(c), true) => format!("{}\n", as_json(pid, c)),
        (Ok(c), false) => as_text(c),
        (Err(e), true) => format!("{}\n", error_json(pid, e)),
        (Err(e), false) => format!("database     {e}\n"),
    };
    write!(out, "{text}")?;
    Ok(gathered.is_ok())
}

/// The first line of `status` as text.
#[must_use]
pub fn running_line(pid: Option<u32>) -> String {
    match pid {
        Some(pid) => format!("running      pid {pid}\n"),
        None => format!("running      no: start it with `{EXE_NAME} start`\n"),
    }
}

/// `status --json` when the database did not answer.
#[must_use]
pub fn error_json(pid: Option<u32>, e: &Error) -> serde_json::Value {
    serde_json::json!({ "running": pid.is_some(), "pid": pid, "error": e.to_string() })
}

/// `status --json`.
#[must_use]
pub fn as_json(pid: Option<u32>, c: &Captured) -> serde_json::Value {
    let parameters: Vec<_> = c.parameters.iter().map(|s| serde_json::json!({ "name": s.name, "value": s.value, "set": s.set, "refused": s.refused })).collect();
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
        out.push_str(&format!("  {:<34} {}  ({how})\n", s.name, s.value));
    }
    out.push_str(&format!("transcripts  {}\n", c.transcripts.len()));
    for t in &c.transcripts {
        out.push_str(&format!(
            "  {}  {}: {} bytes, captured to {}, {} lines captured, {} bytes not yet captured\n",
            t.conversation,
            t.file.display(),
            t.size,
            t.offset,
            t.lines,
            t.unread()
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn captured() -> Captured {
        let mut parameters = params::fallback(Some(std::path::Path::new("/h"))).settings;
        parameters[3].set = true;
        parameters[4].set = true;
        parameters[4].refused = true;
        let row = Row {
            conversation: "c1".into(),
            file: PathBuf::from("/r/brain/c1/t.jsonl"),
            size: 100,
            offset: 40,
            lines: 3,
        };
        Captured {
            parameters,
            transcripts: vec![row],
        }
    }

    #[test]
    fn the_json_is_one_object_with_running_pid_parameters_and_transcripts() {
        let j = as_json(Some(42), &captured());
        let keys: Vec<&str> = j
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["parameters", "pid", "running", "transcripts"]);
        assert_eq!(
            (j["running"].clone(), j["pid"].clone()),
            (serde_json::json!(true), serde_json::json!(42))
        );
        assert_eq!(j["parameters"].as_array().map(Vec::len), Some(10));
        assert_eq!(
            j["parameters"][4],
            serde_json::json!({ "name": "attr_antigravity_pass_bytes", "value": 8_388_608, "set": true, "refused": true })
        );
        assert_eq!(
            j["transcripts"][0],
            serde_json::json!({ "conversation": "c1", "file": "/r/brain/c1/t.jsonl", "size": 100, "offset": 40, "lines": 3, "unread": 60 })
        );
    }

    #[test]
    fn a_database_that_does_not_answer_is_running_pid_and_error_only() {
        let e = Error::TimedOut {
            what: "reaching the substrate",
            millis: 120_000,
        };
        let j = error_json(None, &e);
        assert_eq!(
            j,
            serde_json::json!({ "running": false, "pid": null, "error": "reaching the substrate took longer than 120000 ms" })
        );
    }

    #[test]
    fn the_text_says_running_first_then_each_parameter_and_transcript() {
        assert_eq!(running_line(Some(7)), "running      pid 7\n");
        assert!(running_line(None).starts_with("running      no"));
        let text = as_text(&captured());
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1 + 10 + 1 + 1);
        assert!(lines[1].contains("attr_antigravity_root") && lines[1].ends_with("(fallback)"));
        assert!(lines[4].ends_with("(set)"));
        assert!(lines[5].contains("refused, the fallback runs: wants a whole number, 1 or more"));
        assert_eq!(lines[11], "transcripts  1");
        assert_eq!(lines[12], "  c1  /r/brain/c1/t.jsonl: 100 bytes, captured to 40, 3 lines captured, 60 bytes not yet captured");
    }
}
