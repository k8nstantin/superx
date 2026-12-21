//! `status` (spec step 12): whether the adapter runs, said first and even
//! when the database does not answer; then its parameters; then, for each
//! transcript found, how far it is captured. It creates nothing in the
//! database and nothing under the Antigravity root: it reads the
//! parameters, and for each transcript its session by name and that
//! session's newest cursor, each call under the fallback's time limit.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use crate::follow::saved;
use crate::instance::Instance;
use crate::params::{self, Setting};
use crate::store::Store;
use crate::transcript::{self, Transcript};
use crate::{within, Error, Result, AGENT_NAME, EXE_NAME};

/// How far one transcript is captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The conversation id.
    pub conversation: String,
    /// The transcript's path.
    pub file: PathBuf,
    /// Its numbers, or why it has none: one transcript never fails status
    /// whole.
    pub captured: std::result::Result<Numbers, String>,
}

/// One transcript's numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Numbers {
    /// Its size.
    pub size: u64,
    /// The offset captured up to: 0 before a cursor names this file.
    pub offset: u64,
    /// The lines captured: 0 before a cursor names this file.
    pub lines: u64,
}

impl Numbers {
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
    /// Every transcript found; none while a refused value stops capture.
    pub transcripts: Vec<Row>,
}

/// The parameters and every transcript found, with how far each is
/// captured, every call under `limit`. Reads only; before the adapter's
/// first run there is no registry entity and every parameter is its
/// fallback. While a refused value stops capture no transcript is looked
/// for: where they are is not known.
///
/// # Errors
///
/// A call to the database failed or ran past `limit`, or the transcripts
/// could not be listed. A transcript that cannot be looked at, or whose
/// cursor reads back in a shape the adapter never writes, is no error
/// here: it is a row with its error.
pub async fn gather(store: &dyn Store, limit: Duration) -> Result<Captured> {
    let entity = within(limit, "finding the adapter", store.find_module()).await?;
    let resolved = match entity {
        Some(entity) => params::resolve(store, &entity, limit).await?,
        None => params::fallback(params::home().as_deref()),
    };
    let mut transcripts = Vec::new();
    if resolved.stopped_by().next().is_none() {
        let p = &resolved.params;
        let listing = async {
            transcript::find(&p.root, &p.transcript)
                .await
                .map_err(|source| Error::Io {
                    path: p.root.clone(),
                    source,
                })
        };
        for t in within(limit, "listing the transcripts", listing).await? {
            let captured = numbers(store, &t, limit).await?;
            transcripts.push(Row {
                conversation: t.conversation,
                file: t.path,
                captured,
            });
        }
    }
    Ok(Captured {
        parameters: resolved.settings,
        transcripts,
    })
}

/// One transcript's numbers, or its own error as text. The outer error is
/// the database's: that one fails status whole.
async fn numbers(
    store: &dyn Store,
    t: &Transcript,
    limit: Duration,
) -> Result<std::result::Result<Numbers, String>> {
    let size = match &t.look {
        Ok(size) => *size,
        Err(e) => return Ok(Err(format!("file: {}: {e}", t.path.display()))),
    };
    let name = format!("{AGENT_NAME}/{}", t.conversation);
    let session = within(limit, "finding a session", store.find_session(&name)).await?;
    let cursor = match &session {
        Some(session) => within(limit, "reading a cursor", store.latest_cursor(session)).await?,
        None => None,
    };
    let was = match cursor.as_ref().map(saved).transpose() {
        Ok(was) => was.filter(|was| was.file == t.path.to_string_lossy()),
        Err(e) => return Ok(Err(format!("{}: {e}", e.what_failed()))),
    };
    let (offset, lines) = was.map_or((0, 0), |was| (was.offset, was.lines));
    Ok(Ok(Numbers {
        size,
        offset,
        lines,
    }))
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
        (Err(e), false) => error_text(e),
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

/// `status` as text when it could not be gathered: what failed, from the
/// error's own kind, then the error.
#[must_use]
pub fn error_text(e: &Error) -> String {
    format!("{:<12} {e}\n", e.what_failed())
}

/// `status --json` when it could not be gathered.
#[must_use]
pub fn error_json(pid: Option<u32>, e: &Error) -> serde_json::Value {
    let error = format!("{}: {e}", e.what_failed());
    serde_json::json!({ "running": pid.is_some(), "pid": pid, "error": error })
}

/// `status --json`.
#[must_use]
pub fn as_json(pid: Option<u32>, c: &Captured) -> serde_json::Value {
    let parameters: Vec<_> = c.parameters.iter().map(|s| serde_json::json!({ "name": s.name, "value": s.value, "set": s.set, "refused": s.refused })).collect();
    let transcripts: Vec<_> = c.transcripts.iter().map(row_json).collect();
    serde_json::json!({ "running": pid.is_some(), "pid": pid, "parameters": parameters, "transcripts": transcripts })
}

/// One transcript of `status --json`: its numbers and a null error, or its
/// error and null numbers.
fn row_json(t: &Row) -> serde_json::Value {
    let n = t.captured.as_ref().ok();
    serde_json::json!({
        "conversation": t.conversation,
        "file": t.file.to_string_lossy(),
        "size": n.map(|n| n.size),
        "offset": n.map(|n| n.offset),
        "lines": n.map(|n| n.lines),
        "unread": n.map(Numbers::unread),
        "error": t.captured.as_ref().err(),
    })
}

/// `status` as text, after the line that says whether it runs.
#[must_use]
pub fn as_text(c: &Captured) -> String {
    let mut out = String::from("parameters\n");
    let mut stopped_by = Vec::new();
    for s in &c.parameters {
        let how = if s.refused && s.stops_capture {
            stopped_by.push(s.name);
            format!("refused, capture is stopped: wants {}", s.wanted)
        } else if s.refused {
            format!("refused, the fallback runs: wants {}", s.wanted)
        } else if s.set {
            "set".to_string()
        } else {
            "fallback".to_string()
        };
        out.push_str(&format!("  {:<34} {}  ({how})\n", s.name, s.value));
    }
    if !stopped_by.is_empty() {
        out.push_str(&format!(
            "capture      stopped until set right: {}\n",
            stopped_by.join(", ")
        ));
        return out;
    }
    out.push_str(&format!("transcripts  {}\n", c.transcripts.len()));
    for t in &c.transcripts {
        out.push_str(&row_text(t));
    }
    out
}

fn row_text(t: &Row) -> String {
    let file = t.file.display();
    match &t.captured {
        Ok(n) => format!(
            "  {}  {file}: {} bytes, captured to {}, {} lines captured, {} bytes not yet captured\n",
            t.conversation,
            n.size,
            n.offset,
            n.lines,
            n.unread()
        ),
        Err(e) => format!("  {}  {file}: {e}\n", t.conversation),
    }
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
            captured: Ok(Numbers {
                size: 100,
                offset: 40,
                lines: 3,
            }),
        };
        let unseen = Row {
            conversation: "c2".into(),
            file: PathBuf::from("/r/brain/c2/t.jsonl"),
            captured: Err("file: /r/brain/c2/t.jsonl: permission denied".into()),
        };
        Captured {
            parameters,
            transcripts: vec![row, unseen],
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
            serde_json::json!({ "conversation": "c1", "file": "/r/brain/c1/t.jsonl", "size": 100, "offset": 40, "lines": 3, "unread": 60, "error": null })
        );
        assert_eq!(
            j["transcripts"][1],
            serde_json::json!({ "conversation": "c2", "file": "/r/brain/c2/t.jsonl", "size": null, "offset": null, "lines": null, "unread": null, "error": "file: /r/brain/c2/t.jsonl: permission denied" }),
            "a transcript with an error carries it, and null numbers"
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
            serde_json::json!({ "running": false, "pid": null, "error": "timed out: reaching the substrate took longer than 120000 ms" })
        );
        assert!(error_text(&e).starts_with("timed out "));
    }

    #[test]
    fn an_error_is_printed_with_what_failed_and_a_file_is_not_called_the_database() {
        let file = Error::Io {
            path: PathBuf::from("/h/.superx/service-password"),
            source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        };
        let text = error_text(&file);
        assert!(text.starts_with("file "), "{text}");
        assert!(text.contains("/h/.superx/service-password"), "{text}");
        assert!(!text.contains("database"), "{text}");
        let j = error_json(Some(3), &file);
        assert!(j["error"]
            .as_str()
            .is_some_and(|e| e.starts_with("file: /h/")));
    }

    #[test]
    fn a_refused_value_that_stops_capture_shows_the_parameters_and_says_why() {
        let mut c = captured();
        c.parameters[0].set = true;
        c.parameters[0].refused = true;
        c.transcripts.clear();
        let text = as_text(&c);
        assert!(text.contains("refused, capture is stopped: wants a non-empty string"));
        assert!(text.ends_with("capture      stopped until set right: attr_antigravity_root\n"));
        assert!(!text.contains("transcripts"));
    }

    #[test]
    fn the_text_says_running_first_then_each_parameter_and_transcript() {
        assert_eq!(running_line(Some(7)), "running      pid 7\n");
        assert!(running_line(None).starts_with("running      no"));
        let text = as_text(&captured());
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1 + 10 + 1 + 2);
        assert!(lines[13]
            .ends_with("/r/brain/c2/t.jsonl: file: /r/brain/c2/t.jsonl: permission denied"));
        assert!(lines[1].contains("attr_antigravity_root") && lines[1].ends_with("(fallback)"));
        assert!(lines[4].ends_with("(set)"));
        assert!(lines[5].contains("refused, the fallback runs: wants a whole number, 1 or more"));
        assert_eq!(lines[11], "transcripts  2");
        assert_eq!(lines[12], "  c1  /r/brain/c1/t.jsonl: 100 bytes, captured to 40, 3 lines captured, 60 bytes not yet captured");
    }
}
