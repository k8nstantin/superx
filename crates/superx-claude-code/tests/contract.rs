//! What is written, field for field, as `specs/adapters/contract.xml` has it.
#![cfg(test)]

#[allow(dead_code)] // skill-allow: allow — each test file uses its own part of what is shared there
mod common;

use std::path::{Path, PathBuf};

use common::rig::{id_of, pass_at, version_of, Rig};
use common::*;
use superx_claude_code::rows::{CAPTURE_ERROR, TRANSCRIPT_EVENT};
use superx_jeffe::value::{Object, RecordId, ToSql, Value};
use superx_jeffe::Table;

/// Every field of `row` but its id and its own time, each written as the
/// database writes it, with the fields of an event's payload and a position's
/// metadata beside them under their full names.
fn fields(row: &Object, session: &RecordId, agent: &RecordId) -> Vec<(String, String)> {
    let mut all = Vec::new();
    for (name, value) in row
        .iter()
        .filter(|(n, _)| !["id", "valid_from"].contains(&n.as_str()))
    {
        if let (Value::Object(inner), true) = (value, name != "raw") {
            let of_it = |(n, v): (&String, &Value)| (format!("{name}.{n}"), v.to_sql());
            all.extend(inner.iter().map(of_it));
        } else if *value == Value::RecordId(session.clone()) {
            all.push((name.clone(), "SESSION".to_string()));
        } else if *value == Value::RecordId(agent.clone()) {
            all.push((name.clone(), "AGENT".to_string()));
        } else {
            all.push((name.clone(), value.to_sql()));
        }
    }
    assert!(row.get("valid_from").is_some(), "a time of its own");
    all.sort();
    all
}

fn quoted(path: &Path) -> String {
    string(&path.to_string_lossy()).to_sql()
}

fn expected(fields: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut all: Vec<_> = fields
        .iter()
        .map(|(n, v)| ((*n).to_string(), (*v).to_string()))
        .collect();
    all.sort();
    all
}

/// The lines of the session's own transcript: one of each role, one that is no
/// message, one without a type, one that is no object, and a blank one.
const LINES: [&str; 8] = [
    r#"{"type":"assistant","timestamp":"2026-12-21T10:00:00Z","message":{"content":[{"type":"text","text":"one"},{"type":"thinking","thinking":"no"},{"type":"text","text":"two"}]}}"#,
    r#"{"type":"user","origin":{"kind":"human"},"message":{"content":"asked"}}"#,
    r#"{"type":"user","message":{"content":[{"type":"tool_result","content":[{"type":"text","text":"in a list"}]}]}}"#,
    r#"{"type":"user","timestamp":"yesterday","message":{"content":"put there"},"other":null}"#,
    r#"{"type":"summary","leaf":7}"#,
    r#"{"other":null}"#,
    "[1, 2]",
    " \t",
];

/// A session's own transcript of a line of every kind, and one of a line that
/// is not UTF-8 of its subagent's; side files of text, of bytes and of nothing,
/// one of them of no session. All captured; then the session's own replaced by
/// a shorter one that cannot be read.
struct Every {
    rig: Rig,
    own: PathBuf,
    side: [PathBuf; 3],
    /// Where each line of its own transcript starts, and where it ended.
    starts: Vec<String>,
    session: RecordId,
    agent: RecordId,
}

impl Every {
    async fn captured() -> Self {
        let rig = Rig::on_the_engine().await;
        let root = &rig.root;
        let own = root.write(S1, format!("{}\n", LINES.join("\n")).as_bytes());
        put(&root.subagent(S1, "agent-1"), b"\xffwords\n");
        let side = [
            root.side(S1, "a.txt"),
            root.side(S1, "b"),
            root.memory("c.md"),
        ];
        for (path, bytes) in side.iter().zip([&b"text\r\n"[..], b"\xff\x00", b""]) {
            put(path, bytes);
        }
        let mut starts = vec!["0".to_string()];
        for (at, _) in LINES.iter().enumerate() {
            let before: usize = LINES[..=at].iter().map(|line| line.len() + 1).sum();
            starts.push(before.to_string());
        }
        let mut capture = rig.begin().await;
        let first = pass_at(&mut capture, 0).await;
        assert_eq!((first.lines, first.blank, first.side_files), (8, 1, 3));
        assert_eq!((first.failed, first.batches), (0, 4));
        put(&own, b"{}\n");
        {
            let _shut = Mode::set(&own, 0o000);
            assert_eq!(pass_at(&mut capture, 5).await.failed, 1);
        }
        let session = rig.session(S1).await;
        let agent = id_of(&rig.rows(Table::Message).await[0], "agent");
        assert_ne!(agent, session);
        Self {
            rig,
            own,
            side,
            starts,
            session,
            agent,
        }
    }

    /// The fields of each row of `table`; of the events, the files'.
    async fn rows(&self, table: Table) -> Vec<Vec<(String, String)>> {
        let mut rows = self.rig.rows(table).await;
        rows.retain(|row| {
            let event = text_of(row, "lifecycle_event");
            event.is_none_or(|e| [TRANSCRIPT_EVENT, CAPTURE_ERROR].contains(&e.as_str()))
        });
        let of = |row: &Object| fields(row, &self.session, &self.agent);
        rows.iter().map(of).collect()
    }
}

/// Each message holds every field the contract names for it, with its value,
/// and no other.
#[tokio::test]
async fn each_message_has_every_field_of_the_contract_and_no_other() {
    let every = Every::captured().await;
    let message = |line: &str, role: &str, content: &str, raw: &str, more: &[(&str, &str)]| {
        let text = string(line).to_sql();
        let of_all = [
            ("session", "SESSION"),
            ("agent", "AGENT"),
            ("role", role),
            ("content", content),
            ("raw", raw),
            ("raw_text", &text),
        ];
        expected(&[&of_all, more].concat())
    };
    let wanted = [
        message(
            LINES[0],
            "'assistant'",
            r"'one\ntwo'",
            "{ message: { content: [{ text: 'one', type: 'text' }, { thinking: 'no', type: 'thinking' }, { text: 'two', type: 'text' }] }, timestamp: '2026-12-21T10:00:00Z', type: 'assistant' }",
            &[("emitted_at", "d'2026-12-21T10:00:00Z'")],
        ),
        message(
            LINES[1],
            "'user'",
            "'asked'",
            "{ message: { content: 'asked' }, origin: { kind: 'human' }, type: 'user' }",
            &[],
        ),
        message(
            LINES[2],
            "'tool'",
            "''",
            "{ message: { content: [{ content: [{ text: 'in a list', type: 'text' }], type: 'tool_result' }] }, type: 'user' }",
            &[],
        ),
        message(
            LINES[3],
            "'system'",
            "'put there'",
            "{ message: { content: 'put there' }, other: NULL, timestamp: 'yesterday', type: 'user' }",
            &[],
        ),
    ];
    assert_eq!(every.rows(Table::Message).await, wanted);
}

/// Of an event: its name, its subject, and what its payload holds.
fn event(event: &str, subject: &str, payload: &[(&str, &str)]) -> Vec<(String, String)> {
    let of_all = [
        ("lifecycle_event", event),
        ("subject", subject),
        ("agent", "AGENT"),
    ];
    expected(&[&of_all, payload].concat())
}

impl Every {
    /// The event of the line `at` of the session's own transcript.
    fn line(&self, kind: &str, at: usize, copy: Option<&str>) -> Vec<(String, String)> {
        let (kind, text) = (string(kind).to_sql(), string(LINES[at]).to_sql());
        let (id, own) = (string(S1).to_sql(), quoted(&self.own));
        let mut payload = vec![
            ("payload.kind", kind.as_str()),
            ("payload.session", &id),
            ("payload.file", &own),
            ("payload.offset", &self.starts[at]),
            ("payload.raw_text", &text),
        ];
        payload.extend(copy.map(|copy| ("payload.line", copy)));
        event("'transcript_event'", "SESSION", &payload)
    }

    /// The event of the side file `at`, `path` from its project.
    fn side_file(
        &self,
        at: usize,
        session: Option<&str>,
        (path, content): (&str, &str),
    ) -> Vec<(String, String)> {
        let version = version_of(&self.side[at]);
        let modified = chrono::DateTime::from_timestamp_nanos(version.modified);
        let modified = Value::Datetime(modified.into()).to_sql();
        let kept = format!(
            "{{ bytes: {}, content: {content}, modified: {modified}, path: '{path}', type: 'file' }}",
            version.bytes
        );
        let file = quoted(&self.side[at]);
        let mut payload = vec![
            ("payload.kind", "'file'"),
            ("payload.file", file.as_str()),
            ("payload.line", &kept),
        ];
        let id = session.map(|id| string(id).to_sql());
        payload.extend(id.as_deref().map(|id| ("payload.session", id)));
        let subject = session.map_or("AGENT", |_| "SESSION");
        event("'transcript_event'", subject, &payload)
    }
}

/// The same of each event of a line that is an object and no message, of one
/// that is no object, and of a side file.
#[tokio::test]
async fn each_event_of_what_is_in_a_file_has_every_field_and_no_other() {
    let every = Every::captured().await;
    let id = string(S1).to_sql();
    let subagent = quoted(&every.rig.root.subagent(S1, "agent-1"));
    let unparsed = [
        ("payload.kind", "'unparsed'"),
        ("payload.session", &id),
        ("payload.file", &subagent),
        ("payload.offset", "0"),
        ("payload.raw_text", "'\u{fffd}words'"),
        ("payload.lossy", "true"),
    ];
    let (a, b) = (
        format!("{S1}/tool-results/a.txt"),
        format!("{S1}/tool-results/b"),
    );
    let wanted = [
        every.line("summary", 4, Some("{ leaf: 7, type: 'summary' }")),
        every.line("", 5, Some("{ other: NULL }")),
        every.line("unparsed", 6, None),
        event("'transcript_event'", "SESSION", &unparsed),
        every.side_file(0, Some(S1), (&a, r"'text\r\n'")),
        every.side_file(1, Some(S1), (&b, "b\"FF00\"")),
        every.side_file(2, None, ("memory/c.md", "''")),
    ];
    assert_eq!(every.rows(Table::TelemetryStream).await[..7], wanted);
}

/// The same of the event of a transcript found shorter, and of a try that
/// failed.
#[tokio::test]
async fn each_event_of_what_happened_to_a_file_has_every_field_and_no_other() {
    let every = Every::captured().await;
    let (id, own) = (string(S1).to_sql(), quoted(&every.own));
    let replaced = [
        ("payload.kind", "'transcript_replaced'"),
        ("payload.session", &id),
        ("payload.file", &own),
        ("payload.saved_offset", &every.starts[LINES.len()]),
        ("payload.size", "3"),
    ];
    let error = format!("{}: Permission denied (os error 13)", every.own.display());
    let (source, error) = (format!("claude_code/{S1}"), string(&error).to_sql());
    let source = string(&source).to_sql();
    let failed = [
        ("payload.source", source.as_str()),
        ("payload.file", &own),
        ("payload.error", &error),
    ];
    let wanted = [
        event("'transcript_event'", "SESSION", &replaced),
        event("'capture_error'", "SESSION", &failed),
    ];
    assert_eq!(every.rows(Table::TelemetryStream).await[7..], wanted);
}

/// The same of each position: one type for how far the transcripts are, all of
/// a session's in each; another for the versions of the side files.
#[tokio::test]
async fn each_position_has_every_field_of_the_contract_and_no_other() {
    let every = Every::captured().await;
    let rows = every.rig.rows(Table::Cursor).await;
    let (offsets, versions) = (
        id_of(&rows[0], "cursor_type").to_sql(),
        id_of(&rows[2], "cursor_type").to_sql(),
    );
    assert_ne!(offsets, versions);
    let position = |subject: &str, cursor_type: &str, last_processed: &str, files: &[String]| {
        let (last, files) = (string(last_processed).to_sql(), files.join(", "));
        expected(&[
            ("subject", subject),
            ("cursor_type", cursor_type),
            ("last_processed", &last),
            ("metadata.files", &format!("{{ {files} }}")),
        ])
    };
    // A name the database writes in quotes, as a path is.
    let named = |path: &Path| format!("\"{}\"", path.display());
    let at = |path: &Path, offset: &str, lines: u64| {
        format!("{}: {{ lines: {lines}, offset: {offset} }}", named(path))
    };
    let version = |path: &Path| {
        let v = version_of(path);
        let (bytes, modified) = (v.bytes, v.modified);
        format!(
            "{}: {{ bytes: {bytes}, modified: {modified} }}",
            named(path)
        )
    };
    let (own, subagent) = (&every.own, every.rig.root.subagent(S1, "agent-1"));
    let end = &every.starts[LINES.len()];
    let subagents = at(&subagent, "7", 1);
    let both = |offset, lines| [at(own, offset, lines), subagents.clone()];
    let [a, b, c] = &every.side;
    let wanted = [
        position("SESSION", &offsets, end, &[at(own, end, 7)]),
        // The subagent's folder comes after the transcript beside it.
        position("SESSION", &offsets, "7", &both(end, 7)),
        position("SESSION", &versions, "2", &[version(a), version(b)]),
        position("AGENT", &versions, "1", &[version(c)]),
        position("SESSION", &offsets, "0", &both("0", 0)),
        position("SESSION", &offsets, "0", &both("0", 0)),
    ];
    assert_eq!(every.rows(Table::Cursor).await, wanted);
}
