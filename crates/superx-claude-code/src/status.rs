//! `status`: whether the adapter runs, said first; then what the running
//! adapter wrote down ([`crate::state`]): its parameters and, held against the
//! transcripts there are now, how far each is captured; totals first, then
//! what waits. It asks no database and writes nothing.

use std::collections::{BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use tokio::sync::watch;

use crate::disk::{Disk, Files};
use crate::instance::state_path;
use crate::params;
use crate::state::{Captured, Folder, Shown, SideFile, SideFiles, State, Trouble};
use crate::tree::{self, Kind, Seen, Walk, Walked};
use crate::{jsonfile, Error, Result, EXE_NAME};

/// One transcript, and how far it is captured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Its session's id.
    pub session: Option<String>,
    /// The transcript's path.
    pub file: PathBuf,
    /// Its size now; none when it cannot be looked at.
    pub size: Option<u64>,
    /// The offset captured up to: 0 before it was seen, none when its position
    /// is not known.
    pub offset: Option<u64>,
    /// The lines captured, on the same terms.
    pub lines: Option<u64>,
    /// Why it cannot be looked at, or why its last try failed.
    pub failed: Option<Trouble>,
}

impl Row {
    /// The transcript `seen`, `captured` as the adapter wrote it down; one it
    /// did not write down is captured up to 0. `unseen` is why it could not be
    /// looked at.
    fn of(seen: &Seen, captured: Option<Captured>, unseen: Option<Trouble>) -> Self {
        let never_seen = || (Some(0), Some(0), None);
        let (offset, lines, failed) =
            captured.map_or_else(never_seen, |c| (c.offset, c.lines, c.failed));
        Self {
            session: seen.place.owner.session().map(str::to_string),
            file: seen.place.path.clone(),
            size: seen.version.map(|version| version.bytes),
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

    /// Whether all there is of it is known to be captured.
    #[must_use]
    pub fn is_captured(&self) -> bool {
        self.unread() == Some(0) && self.failed.is_none()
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
    /// The side files as the adapter wrote them down.
    pub side_files: SideFiles,
    /// The folders that could not be listed, by the adapter or now.
    pub folders: Vec<Folder>,
}

/// What the adapter of the instance at `home` wrote down, and every transcript
/// found with its size now, each listing and look under `limit`.
///
/// # Errors
///
/// The adapter wrote nothing down, or that cannot be read. A folder that
/// cannot be listed and a transcript that cannot be looked at carry their own.
pub async fn gather(home: &Path, limit: Duration) -> Result<Gathered> {
    let path = state_path(home);
    let Some(state) = jsonfile::read::<State>(&path, limit).await? else {
        return Err(Error::Command(format!(
            "the adapter has not run on this instance: there is no {}",
            path.display()
        )));
    };
    let mut walked = look_now(&state.parameters, limit).await;
    let mut unseen: HashMap<PathBuf, Trouble> = std::mem::take(&mut walked.failed_files)
        .into_iter()
        .map(|(place, e)| (place.path, never_again(&e)))
        .collect();
    let mut captured: HashMap<String, Captured> = state
        .transcripts
        .into_iter()
        .map(|c| (c.file.clone(), c))
        .collect();
    let transcripts = walked
        .files()
        .filter(|seen| seen.place.kind == Kind::Transcript)
        .map(|seen| {
            let was = captured.remove(&seen.place.key());
            Row::of(seen, was, unseen.remove(&seen.place.path))
        })
        .collect();
    let mut folders = state.folders;
    for (path, e) in walked.failed_folders {
        let folder = tree::key(&path);
        if !folders.iter().any(|known| known.folder == folder) {
            let failed = never_again(&e);
            folders.push(Folder { folder, failed });
        }
    }
    Ok(Gathered {
        changed_at: state.changed_at,
        parameters: state.parameters,
        pass_failed: state.pass_failed,
        transcripts,
        side_files: state.side_files,
        folders,
    })
}

/// A failure of this command's own look, which nothing tries again.
fn never_again(e: &Error) -> Trouble {
    Trouble {
        error: e.said(),
        retry_at: None,
    }
}

/// What is under the roots now, found as the adapter finds it, by the
/// `parameters` it wrote down.
async fn look_now(parameters: &[Shown], limit: Duration) -> Walked {
    let shown = |name: &str| {
        let found = parameters.iter().find(|s| s.name == name);
        found.map(|s| s.value.clone()).unwrap_or_default() // safe-because: a parameter not named is null, which is no place to look in
    };
    let home = params::home();
    let roots = params::looked_for(&shown(params::ROOT_PARAM), home.as_deref());
    let fallback = params::fallback(None).params.folder_depth_max;
    let depth = shown(params::FOLDER_DEPTH_PARAM).as_u64();
    let (_asked, stop) = watch::channel(false);
    let disk: Arc<dyn Files> = Arc::new(Disk);
    let how = Walk {
        roots: roots.as_deref().unwrap_or(&[]),
        folder_depth_max: depth.unwrap_or(fallback),
        limit,
        left_alone: &BTreeSet::new(),
        stop: &stop,
    };
    tree::walk(&disk, how).await
}

/// How `status` is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// As text: the totals, and what waits.
    Waiting,
    /// As text, with every transcript.
    Every,
    /// As one JSON object and nothing else, with every transcript.
    Json,
}

/// `status` of the instance at `home` written to `out` in `form`. `pid` is the
/// running adapter's. `Ok(false)` when there is nothing to show but whether it
/// runs.
///
/// # Errors
///
/// `out` could not be written.
pub async fn run(
    home: &Path,
    pid: Option<u32>,
    form: Form,
    out: &mut dyn Write,
) -> std::io::Result<bool> {
    if form != Form::Json {
        write!(out, "{}", running_line(pid))?;
        out.flush()?;
    }
    // Before what the adapter wrote down is read its parameters are not known:
    // the time limit is the fallback's.
    let gathered = gather(home, params::fallback(None).params.call_limit()).await;
    let text = match (&gathered, form) {
        (Ok(g), Form::Json) => format!("{}\n", as_json(pid, g)),
        (Ok(g), Form::Waiting | Form::Every) => as_text(g, form),
        (Err(e), Form::Json) => format!("{}\n", error_json(pid, e)),
        (Err(e), Form::Waiting | Form::Every) => format!("error        {}\n", e.said()),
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

/// `status --json`. A transcript has the fields it has in the Antigravity
/// adapter's, its session's id under the name `conversation`.
#[must_use]
pub fn as_json(pid: Option<u32>, g: &Gathered) -> serde_json::Value {
    let parameters: Vec<_> = g.parameters.iter().map(|s| serde_json::json!({ "name": s.name, "value": s.value, "set": s.set, "refused": s.refused })).collect();
    let transcripts: Vec<_> = g.transcripts.iter().map(row_json).collect();
    let error = |failed: &Trouble| failed.error.clone();
    let waiting: Vec<_> = g.side_files.waiting.iter().map(|f| serde_json::json!({ "session": f.session, "file": f.file, "error": f.failed.as_ref().map(error) })).collect();
    let folders: Vec<_> = g
        .folders
        .iter()
        .map(|f| serde_json::json!({ "folder": f.folder, "error": f.failed.error }))
        .collect();
    serde_json::json!({
        "running": pid.is_some(),
        "pid": pid,
        "changed_at": g.changed_at,
        "parameters": parameters,
        "pass_error": g.pass_failed.as_ref().map(error),
        "transcripts": transcripts,
        "side_files": { "captured": g.side_files.captured, "waiting": waiting },
        "folders": folders,
    })
}

fn row_json(row: &Row) -> serde_json::Value {
    serde_json::json!({
        "conversation": row.session,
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
pub fn as_text(g: &Gathered, form: Form) -> String {
    let mut out = format!("as of        {}\n", local(g.changed_at));
    if let Some(trouble) = &g.pass_failed {
        out.push_str(&format!("last pass    failed: {}\n", told(trouble)));
    }
    out.push_str("parameters\n");
    for s in &g.parameters {
        out.push_str(&setting_line(s));
    }
    let stopping: Vec<_> = g.parameters.iter().filter(|s| s.stops).collect();
    if !stopping.is_empty() {
        let names: Vec<&str> = stopping.iter().map(|s| s.name.as_str()).collect();
        out.push_str(&format!(
            "capture      stopped until a right value is set, or none: {}\n",
            names.join(", ")
        ));
        return out;
    }
    out.push_str(&totals(g));
    for row in &g.transcripts {
        if form == Form::Every || !row.is_captured() {
            out.push_str(&row_line(row));
        }
    }
    for file in &g.side_files.waiting {
        out.push_str(&side_file_line(file));
    }
    for folder in &g.folders {
        out.push_str(&format!(
            "  folder {}: {}\n",
            folder.folder,
            told(&folder.failed)
        ));
    }
    out
}

/// The numbers of the whole, a line each. What is not known of a transcript is
/// not in them: its own line, below, says so.
fn totals(g: &Gathered) -> String {
    let sum = |of: fn(&Row) -> Option<u64>| {
        let known = g.transcripts.iter().filter_map(of);
        known.fold(0_u64, u64::saturating_add)
    };
    let sessions: BTreeSet<_> = g.transcripts.iter().map(|row| &row.session).collect();
    format!(
        "sessions     {}\ntranscripts  {}, {} bytes, {} captured, {} not yet captured\nlines        {} captured\nside files   {} captured, {} waiting\n",
        sessions.len(),
        g.transcripts.len(),
        sum(|row| row.size),
        sum(|row| Some(row.size?.min(row.offset?))),
        sum(Row::unread),
        sum(|row| row.lines),
        g.side_files.captured,
        g.side_files.waiting.len(),
    )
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

/// Whose a file is, as text shows it.
fn whose(session: Option<&String>) -> &str {
    session.map_or("no session", String::as_str)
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
        whose(row.session.as_ref()),
        row.file.display(),
        how.join("; ")
    )
}

fn side_file_line(file: &SideFile) -> String {
    let why = file.failed.as_ref().map(told);
    format!(
        "  {}  {}: {}\n",
        whose(file.session.as_ref()),
        file.file,
        why.unwrap_or_else(|| "not yet captured".to_string())
    )
}

#[cfg(test)]
mod tests {
    use superx_jeffe::value::Value;
    use superx_jeffe::KernelError;

    use super::*;
    use crate::disk::Version;

    fn at() -> DateTime<Utc> {
        DateTime::from_timestamp(1_798_000_000, 0).expect("a time")
    }

    fn row(session: &str) -> Row {
        Row {
            session: Some(session.to_string()),
            file: PathBuf::from(format!("/r/p/{session}.jsonl")),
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

    /// Three transcripts, one of them captured whole and one that cannot be
    /// looked at; two side files that wait, and a folder that is shut.
    fn gathered() -> Gathered {
        let mut parameters = shown(&HashMap::new());
        parameters[3].set = true;
        parameters[4].set = true;
        parameters[4].refused = true;
        let shut = Row {
            size: None,
            failed: Some(Trouble {
                error: "file: /r/p/c2.jsonl: permission denied".to_string(),
                retry_at: None,
            }),
            ..row("c2")
        };
        let whole = Row {
            offset: Some(100),
            ..row("c3")
        };
        let waiting = |session: Option<&str>, file: &str, failed| SideFile {
            session: session.map(str::to_string),
            file: file.to_string(),
            failed,
        };
        Gathered {
            changed_at: at(),
            parameters,
            pass_failed: None,
            transcripts: vec![row("c1"), shut, whole],
            side_files: SideFiles {
                captured: 9,
                waiting: vec![
                    waiting(Some("c1"), "/r/p/c1/a.txt", Some(trouble("file: no"))),
                    waiting(None, "/r/p/memory/b.md", None),
                ],
            },
            folders: vec![Folder {
                folder: "/r/q".to_string(),
                failed: trouble("file: /r/q: shut"),
            }],
        }
    }

    /// What status gathers while the root is refused.
    fn stopped() -> Gathered {
        let wrong = Value::String(String::new());
        Gathered {
            parameters: shown(&[(params::ROOT_PARAM.to_string(), wrong)].into()),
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
                "folders",
                "parameters",
                "pass_error",
                "pid",
                "running",
                "side_files",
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
        assert_eq!(j["parameters"].as_array().map(Vec::len), Some(11));
        assert_eq!(
            j["parameters"][4],
            serde_json::json!({ "name": "attr_claude_code_call_secs", "value": 120, "set": true, "refused": true })
        );
        assert_eq!(
            j["transcripts"][0],
            serde_json::json!({ "conversation": "c1", "file": "/r/p/c1.jsonl", "size": 100, "offset": 40, "lines": 3, "unread": 60, "error": null })
        );
        assert_eq!(
            j["transcripts"][1],
            serde_json::json!({ "conversation": "c2", "file": "/r/p/c2.jsonl", "size": null, "offset": 40, "lines": 3, "unread": null, "error": "file: /r/p/c2.jsonl: permission denied" })
        );
        assert_eq!(
            j["side_files"],
            serde_json::json!({ "captured": 9, "waiting": [
                { "session": "c1", "file": "/r/p/c1/a.txt", "error": "file: no" },
                { "session": null, "file": "/r/p/memory/b.md", "error": null }
            ] })
        );
        assert_eq!(
            j["folders"],
            serde_json::json!([{ "folder": "/r/q", "error": "file: /r/q: shut" }])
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
            j["parameters"][0],
            serde_json::json!({ "name": "attr_claude_code_projects_root", "value": null, "set": true, "refused": true })
        );
        let text = as_text(&stopped(), Form::Every);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1 + 1 + 11 + 1, "no transcript line");
        assert!(
            lines[2].contains("refused, capture is stopped: wants a text that is not empty"),
            "{}",
            lines[2]
        );
        assert_eq!(
            lines[13],
            "capture      stopped until a right value is set, or none: attr_claude_code_projects_root"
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
            (
                Error::FileTooLarge {
                    version: Version {
                        bytes: 9,
                        modified: 1,
                    },
                    max_bytes: 8,
                },
                "file: the file has 9 bytes, more than 8",
            ),
            (
                Error::FolderTooDeep {
                    path: PathBuf::from("/r/p/a"),
                    max: 16,
                },
                "folder: /r/p/a: deeper than 16 folders",
            ),
            (Error::BadSwitch, "switch: "),
            (Error::Command("no".to_string()), "command: no"),
        ];
        for (e, starts) in kinds {
            assert!(e.said().starts_with(starts), "{}", e.said());
        }
    }

    #[test]
    fn the_text_says_running_first_then_the_parameters_the_totals_and_what_waits() {
        assert_eq!(running_line(Some(7)), "running      pid 7\n");
        assert!(running_line(None).starts_with("running      no"));
        let text = as_text(&gathered(), Form::Waiting);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], format!("as of        {}", local(at())));
        assert!(lines[2].contains("attr_claude_code_projects_root"));
        assert!(lines[2].ends_with("(fallback)"));
        assert!(lines[5].ends_with("(set)"));
        assert!(lines[6].contains("refused, the fallback runs: wants a whole number, 1 or more"));
        let again = format!("tried again at {}", local(at()));
        assert_eq!(
            lines[13..],
            [
                "sessions     3",
                "transcripts  3, 200 bytes, 140 captured, 60 not yet captured",
                "lines        9 captured",
                "side files   9 captured, 2 waiting",
                "  c1  /r/p/c1.jsonl: 100 bytes, captured to 40, 3 lines captured, 60 bytes not yet captured",
                "  c2  /r/p/c2.jsonl: file: /r/p/c2.jsonl: permission denied",
                &format!("  c1  /r/p/c1/a.txt: file: no; {again}"),
                "  no session  /r/p/memory/b.md: not yet captured",
                &format!("  folder /r/q: file: /r/q: shut; {again}"),
            ]
        );
        let every = as_text(&gathered(), Form::Every);
        let more: Vec<&str> = every.lines().filter(|line| !lines.contains(line)).collect();
        assert_eq!(more, ["  c3  /r/p/c3.jsonl: 100 bytes, captured to 100, 3 lines captured, 0 bytes not yet captured"]);
        let mut failing = gathered();
        failing.pass_failed = Some(trouble("database: gone"));
        let text = as_text(&failing, Form::Waiting);
        assert_eq!(
            text.lines().nth(1),
            Some(&*format!("last pass    failed: database: gone; {again}"))
        );
    }
}
