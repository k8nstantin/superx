//! `status`: whether the adapter runs, said first; then what the running
//! adapter wrote down ([`crate::state`]): its parameters and, for each
//! transcript found under the root now, how far it is captured. It asks no
//! database and writes nothing.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Local, Utc};

use crate::instance::state_path;
use crate::params;
use crate::state::{Captured, Shown, State, Trouble};
use crate::transcript::{places_within, size_within, Place};
use crate::{Error, Result, EXE_NAME};

/// One transcript, and how far it is captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The conversation id.
    pub conversation: String,
    /// The transcript's path.
    pub file: PathBuf,
    /// Its size now; none when it cannot be looked at.
    pub size: Option<u64>,
    /// The offset captured up to: 0 before it was seen, none when its position
    /// cannot be read.
    pub offset: Option<u64>,
    /// The lines captured, on the same terms.
    pub lines: Option<u64>,
    /// Why it cannot be looked at, or why its last try failed.
    pub failed: Option<Trouble>,
}

impl Row {
    /// The transcript at `place` of `size` bytes, `captured` as the adapter
    /// wrote it down; one it did not write down is captured up to 0.
    fn of(place: Place, size: Result<u64>, captured: Option<Captured>) -> Self {
        let never_seen = || (Some(0), Some(0), None);
        let (offset, lines, failed) =
            captured.map_or_else(never_seen, |c| (c.offset, c.lines, c.failed));
        let (size, unseen) = match size {
            Ok(size) => (Some(size), None),
            Err(e) => (None, Some(e.said())),
        };
        let unseen = unseen.map(|error| Trouble {
            error,
            retry_at: None,
        });
        Self {
            conversation: place.conversation,
            file: place.path,
            size,
            offset,
            lines,
            failed: unseen.or(failed),
        }
    }

    /// The bytes not yet captured; none when either side is not known.
    #[must_use]
    pub fn unread(&self) -> Option<u64> {
        Some(self.size?.saturating_sub(self.offset?))
    }
}

/// What the adapter wrote down, held against the transcripts there are now.
#[derive(Debug, Clone, PartialEq)]
pub struct Gathered {
    /// When what the adapter wrote down last changed.
    pub changed_at: DateTime<Utc>,
    /// Every parameter as it stands.
    pub parameters: Vec<Shown>,
    /// The last pass's failure, when it failed whole.
    pub pass_failed: Option<Trouble>,
    /// Every transcript found: none is looked for while a refused value
    /// stops capture.
    pub transcripts: Vec<Row>,
}

/// What the adapter of the instance at `home` wrote down, and every transcript
/// found with its size now, each look at a file under `limit`.
///
/// # Errors
///
/// The adapter wrote nothing down, that cannot be read, or the transcripts
/// cannot be listed. One that cannot be looked at carries its own error.
pub async fn gather(home: &Path, limit: Duration) -> Result<Gathered> {
    let path = state_path(home);
    let Some(state) = State::read(&path, limit).await? else {
        return Err(Error::Command(format!(
            "the adapter has not run on this instance: there is no {}",
            path.display()
        )));
    };
    let shown = |name: &str| {
        let found = state.parameters.iter().find(|s| s.name == name);
        found.map(|s| s.value.clone()).unwrap_or_default() // safe-because: a parameter not named is null, which is no place to look in
    };
    let (root, pattern) = (shown(params::ROOT_PARAM), shown(params::TRANSCRIPT_PARAM));
    let places = match params::looked_for(&root, &pattern, params::home().as_deref()) {
        Some((root, pattern)) => places_within(&root, &pattern, limit).await?,
        None => Vec::new(),
    };
    let mut captured: HashMap<String, Captured> = state
        .transcripts
        .into_iter()
        .map(|c| (c.file.clone(), c))
        .collect();
    let mut transcripts = Vec::with_capacity(places.len());
    for place in places {
        let size = match size_within(&place.path, limit).await {
            Ok(None) => continue, // no transcript there: none to show
            Ok(Some(size)) => Ok(size),
            Err(e) => Err(e),
        };
        let was = captured.remove(&*place.path.to_string_lossy());
        transcripts.push(Row::of(place, size, was));
    }
    Ok(Gathered {
        changed_at: state.changed_at,
        parameters: state.parameters,
        pass_failed: state.pass_failed,
        transcripts,
    })
}

/// `status` of the instance at `home` written to `out`: as text, or with
/// `json` as one JSON object and nothing else. `pid` is the running adapter's.
/// `Ok(false)` when there is nothing to show but whether it runs.
///
/// # Errors
///
/// `out` could not be written.
pub async fn run(
    home: &Path,
    pid: Option<u32>,
    json: bool,
    out: &mut dyn Write,
) -> std::io::Result<bool> {
    if !json {
        write!(out, "{}", running_line(pid))?;
        out.flush()?;
    }
    // Before what the adapter wrote down is read its parameters are not known:
    // the time limit is the fallback's.
    let gathered = gather(home, params::fallback(None).params.call_limit()).await;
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

/// `status --json` when there is nothing to show but whether it runs.
#[must_use]
pub fn error_json(pid: Option<u32>, e: &Error) -> serde_json::Value {
    serde_json::json!({ "running": pid.is_some(), "pid": pid, "error": e.said() })
}

/// `status --json`.
#[must_use]
pub fn as_json(pid: Option<u32>, g: &Gathered) -> serde_json::Value {
    let parameters: Vec<_> = g.parameters.iter().map(|s| serde_json::json!({ "name": s.name, "value": s.value, "set": s.set, "refused": s.refused })).collect();
    let transcripts: Vec<_> = g.transcripts.iter().map(row_json).collect();
    serde_json::json!({
        "running": pid.is_some(),
        "pid": pid,
        "changed_at": g.changed_at,
        "parameters": parameters,
        "pass_error": g.pass_failed.as_ref().map(|t| &t.error),
        "transcripts": transcripts,
    })
}

fn row_json(row: &Row) -> serde_json::Value {
    serde_json::json!({
        "conversation": row.conversation,
        "file": row.file.to_string_lossy(),
        "size": row.size,
        "offset": row.offset,
        "lines": row.lines,
        "unread": row.unread(),
        "error": row.failed.as_ref().map(|t| &t.error),
    })
}

/// `status` as text, after the line that says whether it runs.
#[must_use]
pub fn as_text(g: &Gathered) -> String {
    let mut out = format!("as of        {}\n", local(g.changed_at));
    if let Some(trouble) = &g.pass_failed {
        out.push_str(&format!("last pass    failed: {}\n", told(trouble)));
    }
    out.push_str("parameters\n");
    for s in &g.parameters {
        out.push_str(&setting_line(s));
    }
    let stopping: Vec<_> = g
        .parameters
        .iter()
        .filter(|s| s.stops)
        .map(|s| s.name.as_str())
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

/// A time as the operator's clock shows it.
fn local(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local)
        .format("%Y-%m-%d %H:%M:%S %:z")
        .to_string()
}

fn told(trouble: &Trouble) -> String {
    match trouble.retry_at {
        Some(at) => format!("{}; tried again at {}", trouble.error, local(at)),
        None => trouble.error.clone(),
    }
}

fn setting_line(s: &Shown) -> String {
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
    let numbers = match (row.size, row.offset, row.lines, row.unread()) {
        (Some(size), Some(offset), Some(lines), Some(unread)) => Some(format!("{size} bytes, captured to {offset}, {lines} lines captured, {unread} bytes not yet captured")),
        (_, _, _, _) => None,
    };
    let parts = [numbers, row.failed.as_ref().map(told)];
    let how: Vec<String> = parts.into_iter().flatten().collect();
    format!(
        "  {}  {}: {}\n",
        row.conversation,
        row.file.display(),
        how.join("; ")
    )
}

#[cfg(test)]
mod tests {
    use superx_jeffe::value::Value;
    use superx_jeffe::KernelError;

    use super::*;

    fn at() -> DateTime<Utc> {
        DateTime::from_timestamp(1_798_000_000, 0).expect("a time")
    }

    fn row(conversation: &str) -> Row {
        Row {
            conversation: conversation.to_string(),
            file: PathBuf::from(format!("/r/brain/{conversation}/t.jsonl")),
            size: Some(100),
            offset: Some(40),
            lines: Some(3),
            failed: None,
        }
    }

    fn trouble(error: &str) -> Trouble {
        Trouble {
            error: error.to_string(),
            retry_at: Some(at()),
        }
    }

    fn shown(set: &HashMap<String, Value>) -> Vec<Shown> {
        let r = params::from_values(set, Some(Path::new("/h")));
        r.settings.iter().map(Shown::from).collect()
    }

    fn gathered() -> Gathered {
        let mut parameters = shown(&HashMap::new());
        parameters[3].set = true;
        parameters[4].set = true;
        parameters[4].refused = true;
        let shut = Row {
            size: None,
            failed: Some(Trouble {
                error: "file: /r/brain/c2/t.jsonl: permission denied".to_string(),
                retry_at: None,
            }),
            ..row("c2")
        };
        Gathered {
            changed_at: at(),
            parameters,
            pass_failed: None,
            transcripts: vec![row("c1"), shut],
        }
    }

    /// What status gathers while the transcript's pattern is refused.
    fn stopped() -> Gathered {
        let wrong = Value::String("no star".to_string());
        Gathered {
            parameters: shown(&[(params::TRANSCRIPT_PARAM.to_string(), wrong)].into()),
            transcripts: Vec::new(),
            ..gathered()
        }
    }

    #[test]
    fn the_json_is_one_object_with_every_field_the_proof_tool_reads() {
        let j = as_json(Some(42), &gathered());
        let keys: Vec<&str> = j
            .as_object()
            .expect("an object")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            [
                "changed_at",
                "parameters",
                "pass_error",
                "pid",
                "running",
                "transcripts"
            ]
        );
        assert_eq!(
            (&j["running"], &j["pid"], &j["pass_error"]),
            (
                &serde_json::json!(true),
                &serde_json::json!(42),
                &serde_json::Value::Null
            )
        );
        assert_eq!(j["parameters"].as_array().map(Vec::len), Some(10));
        assert_eq!(
            j["parameters"][4],
            serde_json::json!({ "name": "attr_claude_code_pass_bytes", "value": 8_388_608, "set": true, "refused": true })
        );
        assert_eq!(
            j["transcripts"][0],
            serde_json::json!({ "conversation": "c1", "file": "/r/brain/c1/t.jsonl", "size": 100, "offset": 40, "lines": 3, "unread": 60, "error": null })
        );
        assert_eq!(
            j["transcripts"][1],
            serde_json::json!({ "conversation": "c2", "file": "/r/brain/c2/t.jsonl", "size": null, "offset": 40, "lines": 3, "unread": null, "error": "file: /r/brain/c2/t.jsonl: permission denied" })
        );
        let failed = Gathered {
            pass_failed: Some(trouble("database: gone")),
            ..gathered()
        };
        assert_eq!(as_json(None, &failed)["pass_error"], "database: gone");
    }

    #[test]
    fn while_a_refused_value_stops_capture_no_transcript_is_shown_and_the_parameter_is_named() {
        let j = as_json(None, &stopped());
        assert_eq!(j["transcripts"], serde_json::json!([]));
        assert_eq!(
            j["parameters"][1],
            serde_json::json!({ "name": "attr_claude_code_transcript", "value": null, "set": true, "refused": true })
        );
        let text = as_text(&stopped());
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1 + 1 + 10 + 1, "no transcript line");
        assert!(
            lines[3].contains("refused, capture is stopped: wants a relative path"),
            "{}",
            lines[3]
        );
        assert_eq!(
            lines[12],
            "capture      stopped until a right value is set, or none: attr_claude_code_transcript"
        );
    }

    #[test]
    fn an_error_says_what_failed_by_one_word_for_its_kind() {
        let kernel = || KernelError::UnknownType {
            uid: "x".to_string(),
        };
        let path = PathBuf::from("/r/p.json");
        let not_json = serde_json::from_str::<u8>("{").expect_err("not a number");
        let long = Error::LineTooLong {
            offset: 7,
            seen_bytes: 9,
            max_bytes: 8,
            file_bytes: 17,
        };
        let slow = Error::TimedOut {
            what: "reading a transcript",
            limit_ms: 120_000,
        };
        let source = not_json;
        let kinds = [
            (Error::Kernel(kernel()), "database: there is no type x"),
            (Error::NotJson { path, source }, "file: /r/p.json: "),
            (long, "line: the line at byte 7"),
            (
                slow,
                "timed out: reading a transcript took longer than 120000 ms",
            ),
            (Error::BadSwitch, "switch: "),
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
        assert_eq!(lines.len(), 1 + 1 + 10 + 1 + 2);
        assert_eq!(lines[0], format!("as of        {}", local(at())));
        assert!(lines[2].contains("attr_claude_code_root") && lines[2].ends_with("(fallback)"));
        assert!(lines[5].ends_with("(set)"));
        assert!(lines[6].contains("refused, the fallback runs: wants a whole number, 1 or more"));
        assert_eq!(lines[12], "transcripts  2");
        assert_eq!(lines[13], "  c1  /r/brain/c1/t.jsonl: 100 bytes, captured to 40, 3 lines captured, 60 bytes not yet captured");
        assert_eq!(
            lines[14],
            "  c2  /r/brain/c2/t.jsonl: file: /r/brain/c2/t.jsonl: permission denied"
        );
        let mut failing = gathered();
        failing.pass_failed = Some(trouble("database: gone"));
        failing.transcripts[0].failed = Some(trouble("database: slow"));
        let text = as_text(&failing);
        let again = format!("tried again at {}", local(at()));
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[1],
            format!("last pass    failed: database: gone; {again}")
        );
        assert!(
            lines[14].ends_with(&format!(
                "60 bytes not yet captured; database: slow; {again}"
            )),
            "{}",
            lines[14]
        );
    }
}
