//! `status` (spec step 12): whether the adapter runs, said first and even
//! when the database does not answer; then its parameters; then, for each
//! transcript found, how far it is captured, or why that cannot be said. It
//! creates nothing in the database and nothing under the Antigravity root:
//! it reads the parameters, and for each transcript its session by name and
//! that session's newest cursor, each call under the fallback's time limit.

use std::io::Write;
use std::path::PathBuf;
use std::time::Duration;

use crate::capture::{places, size};
use crate::follow::saved;
use crate::instance::Instance;
use crate::params::{self, Setting};
use crate::store::Store;
use crate::transcript::Place;
use crate::{session_name, within, Error, Result, EXE_NAME};

/// How far one transcript is captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    /// The transcript's size.
    pub size: u64,
    /// The offset captured up to: 0 before a cursor names this file.
    pub offset: u64,
    /// The lines captured: 0 before a cursor names this file.
    pub lines: u64,
}

impl Progress {
    /// The bytes not yet captured.
    #[must_use]
    pub fn unread(&self) -> u64 {
        self.size.saturating_sub(self.offset)
    }
}

/// One transcript, and how far it is captured or why that cannot be said.
#[derive(Debug)]
pub struct Row {
    /// The conversation id.
    pub conversation: String,
    /// The transcript's path.
    pub file: PathBuf,
    /// Its numbers, or its own error.
    pub progress: Result<Progress>,
}

/// What the database and the file system say.
#[derive(Debug)]
pub struct Gathered {
    /// Every parameter as it stands.
    pub parameters: Vec<Setting>,
    /// Every transcript found: none is looked for while a refused value
    /// stops capture.
    pub transcripts: Vec<Row>,
}

/// The parameters and every transcript found, with how far each is
/// captured, every call under `limit`. Reads only: one lookup by name for
/// the adapter and one for each transcript. Before the adapter's first run
/// there is no registry entity and every parameter is its fallback. A
/// transcript that cannot be looked at, or whose cursor is in a shape the
/// adapter never writes, carries its own error.
///
/// # Errors
///
/// A call to the database failed or ran past `limit`, or the transcripts
/// could not be listed.
pub async fn gather(store: &dyn Store, limit: Duration) -> Result<Gathered> {
    let entity = within(limit, "finding the adapter", store.find_module()).await?;
    let resolved = match entity {
        Some(entity) => params::resolve(store, &entity, limit).await?,
        None => params::fallback(params::home().as_deref()),
    };
    let mut transcripts = Vec::new();
    if let Some(source) = &resolved.params.source {
        for place in places(source, limit).await? {
            let progress = match size(&place.path, limit).await {
                Ok(None) => continue, // no transcript there: none to show
                Ok(Some(size)) => captured(store, &place, size, limit).await?,
                Err(e) => Err(e),
            };
            transcripts.push(Row {
                conversation: place.conversation,
                file: place.path,
                progress,
            });
        }
    }
    Ok(Gathered {
        parameters: resolved.settings,
        transcripts,
    })
}

/// How far the transcript at `place` is captured, by its session's newest
/// cursor: the outer error is the database's, the inner one its own.
async fn captured(
    store: &dyn Store,
    place: &Place,
    size: u64,
    limit: Duration,
) -> Result<Result<Progress>> {
    let name = session_name(&place.conversation);
    let session = within(limit, "finding a session", store.find_session(&name)).await?;
    let cursor = match &session {
        Some(session) => within(limit, "reading a cursor", store.latest_cursor(session)).await?,
        None => None,
    };
    let was = match cursor.as_ref().map(saved).transpose() {
        Ok(was) => was.filter(|was| was.file == place.path.to_string_lossy()),
        Err(e) => return Ok(Err(e)),
    };
    let (offset, lines) = was.map_or((0, 0), |was| (was.offset, was.lines));
    Ok(Ok(Progress {
        size,
        offset,
        lines,
    }))
}

/// `status` written to `out`: as text, or with `json` as one JSON object and
/// nothing else. `pid` is the running adapter's, read before the instance
/// was. `Ok(false)` when the instance could not be read or the database did
/// not answer.
///
/// # Errors
///
/// `out` could not be written.
pub async fn run(
    instance: Result<Instance>,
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
        let kernel = instance?.connect(limit).await?;
        gather(&kernel, limit).await
    }
    .await;
    let text = match (&gathered, json) {
        (Ok(g), true) => format!("{}\n", as_json(pid, g)),
        (Ok(g), false) => as_text(g),
        (Err(e), true) => format!("{}\n", error_json(pid, e)),
        (Err(e), false) => format!("error        {}\n", e.said()),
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

/// `status --json` when the instance could not be read or the database did
/// not answer.
#[must_use]
pub fn error_json(pid: Option<u32>, e: &Error) -> serde_json::Value {
    serde_json::json!({ "running": pid.is_some(), "pid": pid, "error": e.said() })
}

/// `status --json`.
#[must_use]
pub fn as_json(pid: Option<u32>, g: &Gathered) -> serde_json::Value {
    let parameters: Vec<_> = g.parameters.iter().map(|s| serde_json::json!({ "name": s.name, "value": s.value, "set": s.set, "refused": s.refused })).collect();
    let transcripts: Vec<_> = g.transcripts.iter().map(row_json).collect();
    serde_json::json!({ "running": pid.is_some(), "pid": pid, "parameters": parameters, "transcripts": transcripts })
}

fn row_json(row: &Row) -> serde_json::Value {
    // safe-because: the error is said beside the numbers, under `error`.
    let p = row.progress.as_ref().ok();
    serde_json::json!({
        "conversation": row.conversation,
        "file": row.file.to_string_lossy(),
        "size": p.map(|p| p.size),
        "offset": p.map(|p| p.offset),
        "lines": p.map(|p| p.lines),
        "unread": p.map(Progress::unread),
        "error": row.progress.as_ref().err().map(Error::said),
    })
}

/// `status` as text, after the line that says whether it runs.
#[must_use]
pub fn as_text(g: &Gathered) -> String {
    let mut out = String::from("parameters\n");
    for s in &g.parameters {
        out.push_str(&setting_line(s));
    }
    let stopping: Vec<_> = g
        .parameters
        .iter()
        .filter(|s| s.stops)
        .map(|s| s.name)
        .collect();
    if !stopping.is_empty() {
        out.push_str(&format!(
            "capture      stopped until a right value is set, or none: {}\n",
            stopping.join(", ")
        ));
        return out;
    }
    out.push_str(&format!("transcripts  {}\n", g.transcripts.len()));
    for row in &g.transcripts {
        out.push_str(&row_line(row));
    }
    out
}

fn setting_line(s: &Setting) -> String {
    let how = if s.stops {
        format!("refused, capture is stopped: wants {}", s.wanted)
    } else if s.refused {
        format!("refused, the fallback runs: wants {}", s.wanted)
    } else if s.set {
        "set".to_string()
    } else {
        "fallback".to_string()
    };
    format!("  {:<34} {}  ({how})\n", s.name, s.value)
}

fn row_line(row: &Row) -> String {
    let how = match &row.progress {
        Ok(p) => format!(
            "{} bytes, captured to {}, {} lines captured, {} bytes not yet captured",
            p.size,
            p.offset,
            p.lines,
            p.unread()
        ),
        Err(e) => e.said(),
    };
    format!("  {}  {}: {how}\n", row.conversation, row.file.display())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use superx_kernel::types::Value;

    use super::*;

    fn row(conversation: &str, progress: Result<Progress>) -> Row {
        Row {
            conversation: conversation.to_string(),
            file: PathBuf::from(format!("/r/brain/{conversation}/t.jsonl")),
            progress,
        }
    }

    fn gathered() -> Gathered {
        let mut parameters = params::fallback(Some(Path::new("/h"))).settings;
        parameters[3].set = true;
        parameters[4].set = true;
        parameters[4].refused = true;
        let captured = Progress {
            size: 100,
            offset: 40,
            lines: 3,
        };
        let shut = Error::Io {
            path: PathBuf::from("/r/brain/c2/t.jsonl"),
            source: std::io::ErrorKind::PermissionDenied.into(),
        };
        Gathered {
            parameters,
            transcripts: vec![row("c1", Ok(captured)), row("c2", Err(shut))],
        }
    }

    /// What status gathers while the transcript's pattern is refused.
    fn stopped() -> Gathered {
        let wrong = Value::String("no star".to_string());
        let set = [(params::TRANSCRIPT_PARAM, wrong)].into();
        Gathered {
            parameters: params::from_values(&set, None).settings,
            transcripts: Vec::new(),
        }
    }

    #[test]
    fn the_json_is_one_object_with_running_pid_parameters_and_transcripts() {
        let j = as_json(Some(42), &gathered());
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
            serde_json::json!({ "conversation": "c2", "file": "/r/brain/c2/t.jsonl", "size": null, "offset": null, "lines": null, "unread": null, "error": "file: /r/brain/c2/t.jsonl: permission denied" })
        );
    }

    #[test]
    fn while_a_refused_value_stops_capture_no_transcript_is_shown_and_the_parameter_is_named() {
        let j = as_json(None, &stopped());
        assert_eq!(j["transcripts"], serde_json::json!([]));
        assert_eq!(
            j["parameters"][1],
            serde_json::json!({ "name": "attr_antigravity_transcript", "value": null, "set": true, "refused": true })
        );
        let text = as_text(&stopped());
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1 + 10 + 1, "no transcript line");
        assert!(
            lines[2].contains("refused, capture is stopped: wants a relative path"),
            "{}",
            lines[2]
        );
        assert_eq!(
            lines[11],
            "capture      stopped until a right value is set, or none: attr_antigravity_transcript"
        );
    }

    #[test]
    fn a_database_that_does_not_answer_is_running_pid_and_error_only() {
        let e = Error::TimedOut {
            what: "reaching the substrate",
            limit_ms: 120_000,
        };
        let j = error_json(None, &e);
        assert_eq!(
            j,
            serde_json::json!({ "running": false, "pid": null, "error": "timed out: reaching the substrate took longer than 120000 ms" })
        );
    }

    #[test]
    fn an_error_says_what_failed_by_one_word_for_its_kind() {
        let corrupt = || superx_kernel::KernelError::Corrupt("x".to_string());
        let path = PathBuf::from("/r/p.json");
        let not_json = serde_json::from_str::<u8>("{").expect_err("not a number");
        let kinds = [
            (Error::Kernel(corrupt()), "database: "),
            (
                Error::Unreachable {
                    endpoint: "ws".to_string(),
                    source: Box::new(corrupt()),
                },
                "database: cannot reach the substrate at ws",
            ),
            (
                Error::ParamsFile {
                    path,
                    source: not_json,
                },
                "file: /r/p.json: ",
            ),
            (
                Error::LineTooLong {
                    offset: 7,
                    seen_bytes: 9,
                    max_bytes: 8,
                },
                "line: the line at byte 7",
            ),
            (Error::Command("no".to_string()), "command: no"),
        ];
        for (e, starts) in kinds {
            assert!(e.said().starts_with(starts), "{}", e.said());
        }
    }

    #[test]
    fn the_text_says_running_first_then_each_parameter_and_transcript() {
        assert_eq!(running_line(Some(7)), "running      pid 7\n");
        assert!(running_line(None).starts_with("running      no"));
        let text = as_text(&gathered());
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1 + 10 + 1 + 2);
        assert!(lines[1].contains("attr_antigravity_root") && lines[1].ends_with("(fallback)"));
        assert!(lines[4].ends_with("(set)"));
        assert!(lines[5].contains("refused, the fallback runs: wants a whole number, 1 or more"));
        assert_eq!(lines[11], "transcripts  2");
        assert_eq!(lines[12], "  c1  /r/brain/c1/t.jsonl: 100 bytes, captured to 40, 3 lines captured, 60 bytes not yet captured");
        assert_eq!(
            lines[13],
            "  c2  /r/brain/c2/t.jsonl: file: /r/brain/c2/t.jsonl: permission denied"
        );
    }

    /// Status of an instance that cannot be read, asked as JSON.
    #[tokio::test]
    async fn an_instance_that_cannot_be_read_still_says_whether_the_adapter_runs() {
        let unreadable = Err(Error::Command("unreadable".to_string()));
        let mut out = Vec::new();
        let ok = run(unreadable, Some(3), true, &mut out).await;
        assert!(!ok.expect("written"), "it exits 1");
        let said: serde_json::Value = serde_json::from_slice(&out).expect("one JSON object");
        assert_eq!(
            said,
            serde_json::json!({ "running": true, "pid": 3, "error": "command: unreadable" })
        );
    }
}
