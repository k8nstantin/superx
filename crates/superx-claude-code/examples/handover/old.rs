//! The old capture's rows, as crates/superx-kernel/src/adapters/claude_code.rs
//! and capture.rs wrote them until 2026-12-24: a project's folder is an entity,
//! and has one position for the transcripts under it and one for its other files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use superx_claude_code::disk::Version;
use superx_claude_code::names::{owner_name, AGENT, OFFSET_TYPE, VERSION_TYPE};
use superx_claude_code::params::{self, ROOT_PARAM};
use superx_claude_code::rows::{reaches_of, versions_of};
use superx_claude_code::tree::{key, Owner};
use superx_claude_code::ADAPTER_NAME;
use superx_jeffe::value::{Array, Number, Object, RecordId, Value};
use superx_jeffe::Position;
use superx_kernel::registry::NodeKind;
use superx_kernel::{Cursor, Kernel, NamedEntity};

use super::{asked, Error, Result};

/// The old capture's position of a project's transcripts.
const OLD_OFFSETS: &str = "claude_code_transcript";
const OLD_OFFSETS_SAID: &str = "Claude Code transcript read position (per-file byte offsets)";
/// The old capture's position of the files beside them.
const OLD_VERSIONS: &str = "claude_code_files";
const OLD_VERSIONS_SAID: &str =
    "Claude Code files beside the transcripts (size and modification time of each, when captured)";
/// The category of both.
const TELEMETRY: &str = "telemetry";
/// The old capture's name of a project's folder, and of a session.
const SOURCE: (&str, &str) = ("node_source", "attr_source_descriptor");
const SESSION: (&str, &str) = ("node_session", "attr_session_descriptor");
const THE_AGENT: (&str, &str) = ("node_agent", "attr_agent_descriptor");
/// What is known of each file, by its full path, with the time it was written:
/// a path in several positions has the newest one's.
pub struct Newest<T>(pub BTreeMap<String, (DateTime<Utc>, T)>);

impl<T> Newest<T> {
    fn add(&mut self, at: DateTime<Utc>, files: impl IntoIterator<Item = (String, T)>) {
        for (path, now) in files {
            let is_older = self.0.get(&path).is_some_and(|(was, _)| *was > at);
            if !is_older {
                self.0.insert(path, (at, now));
            }
        }
    }
}

/// Every position of Claude Code's files there is, the old capture's and the
/// adapter's.
pub struct Known {
    sources: Vec<NamedEntity>,
    agent: RecordId,
    pub offsets: Newest<u64>,
    pub versions: Newest<Version>,
}

impl Known {
    /// Two calls for each project folder, each session and the agent, each by
    /// an index; and one read of the names of folders and of sessions.
    pub async fn read(old: &Kernel) -> Result<Self> {
        let agent = asked(old.find_entity_by_name(THE_AGENT.0, THE_AGENT.1, AGENT.agent)).await?;
        let agent = agent.ok_or(Error::Missing("the database has no agent claude_code"))?;
        let mut sources = asked(old.list_named_entities(SOURCE.0, SOURCE.1)).await?;
        sources.retain(|s| text(&s.payload, "adapter") == Some(ADAPTER_NAME));
        let mut out = Self {
            sources: Vec::new(),
            agent: agent.clone(),
            offsets: Newest(BTreeMap::new()),
            versions: Newest(BTreeMap::new()),
        };
        for source in &sources {
            if let Some(c) = newest(old, &source.entity_id, OLD_OFFSETS).await? {
                out.offsets.add(c.valid_from, old_files(&c, old_offset)?);
            }
            if let Some(c) = newest(old, &source.entity_id, OLD_VERSIONS).await? {
                out.versions.add(c.valid_from, old_files(&c, old_version)?);
            }
        }
        out.sources = sources;
        let ours = owner_name(&Owner::Session(String::new()));
        let mut owners = asked(old.list_named_entities(SESSION.0, SESSION.1)).await?;
        owners.retain(|s| text(&s.payload, "name").is_some_and(|name| name.starts_with(&ours)));
        let owners = owners.into_iter().map(|s| s.entity_id);
        for owner in owners.chain([agent]) {
            if let Some(c) = newest(old, &owner, OFFSET_TYPE.uid).await? {
                let (at, reaches) = (c.valid_from, reaches_of(Some(&position(c)))?);
                let offsets = reaches.into_iter().map(|(path, to)| (path, to.offset));
                out.offsets.add(at, offsets);
            }
            if let Some(c) = newest(old, &owner, VERSION_TYPE.uid).await? {
                let at = c.valid_from;
                out.versions.add(at, versions_of(Some(&position(c)))?);
            }
        }
        Ok(out)
    }
}

async fn newest(old: &Kernel, of: &RecordId, cursor_type: &str) -> Result<Option<Cursor>> {
    asked(old.latest_cursor(of.clone(), cursor_type)).await
}

/// The same row as the new kernel reads it.
fn position(c: Cursor) -> Position {
    Position {
        id: c.id,
        subject: c.subject,
        last_processed: c.last_processed,
        metadata: c.metadata,
        valid_from: c.valid_from,
    }
}

fn text<'a>(payload: &'a Value, field: &str) -> Option<&'a str> {
    let Value::Object(payload) = payload else {
        return None;
    };
    match payload.get(field) {
        Some(Value::String(text)) => Some(text),
        _ => None,
    }
}

/// The files of an old position, each read by `of`.
fn old_files<T>(c: &Cursor, of: fn(&Value) -> Option<T>) -> Result<Vec<(String, T)>> {
    let shape = || Error::Shape(c.id.clone());
    let files = c.metadata.as_ref().and_then(|m| m.get("files"));
    let Some(Value::Object(files)) = files else {
        return Err(shape());
    };
    let one = |(path, file): (&String, &Value)| Some((path.clone(), of(file)?));
    let all: Option<Vec<(String, T)>> = files.iter().map(one).collect();
    all.ok_or_else(shape)
}

fn old_offset(file: &Value) -> Option<u64> {
    let Value::Number(Number::Int(offset)) = file else {
        return None;
    };
    u64::try_from(*offset).ok()
}

fn old_version(file: &Value) -> Option<Version> {
    let Value::Array(stamp) = file else {
        return None;
    };
    let [bytes, Value::Number(Number::Int(modified))] = stamp.as_slice() else {
        return None;
    };
    Some(Version {
        bytes: old_offset(bytes)?,
        modified: *modified,
    })
}

/// One project's folder in the old capture's terms.
#[derive(Default)]
pub struct Folder {
    offsets: Object,
    versions: Object,
}

impl Folder {
    /// The transcript at `path`, captured to `offset`.
    pub fn add_offset(&mut self, path: &str, offset: u64) {
        self.offsets.insert(path.to_string(), number(offset));
    }

    /// The side file at `path`, captured in `version`.
    pub fn add_version(&mut self, path: &str, version: &Version) {
        let modified = Value::Number(version.modified.into());
        let stamp = Array::from(vec![number(version.bytes), modified]);
        self.versions.insert(path.to_string(), Value::Array(stamp));
    }

    /// One position of each type, of the folder that is `source`.
    pub async fn write(self, old: &Kernel, source: &RecordId) -> Result<()> {
        for (cursor_type, files) in [(OLD_OFFSETS, self.offsets), (OLD_VERSIONS, self.versions)] {
            let metadata = Object::from_iter([("files".to_string(), Value::Object(files))]);
            // The events of the pass that wrote it, in the old terms: none.
            let events = Some("0".to_string());
            let writing = old.write_cursor(source.clone(), cursor_type, events, Some(metadata));
            asked(writing).await?;
        }
        Ok(())
    }
}

/// The types of the two positions, made when they are not there.
pub async fn seed_types(old: &Kernel) -> Result<()> {
    asked(old.ensure_cursor_type(OLD_OFFSETS, TELEMETRY, OLD_OFFSETS_SAID)).await?;
    asked(old.ensure_cursor_type(OLD_VERSIONS, TELEMETRY, OLD_VERSIONS_SAID)).await?;
    Ok(())
}

fn number(n: u64) -> Value {
    Value::Number(i64::try_from(n).unwrap_or(i64::MAX).into())
}

/// The projects folders, as the adapter reads its parameter.
pub async fn roots(old: &Kernel) -> Result<Vec<PathBuf>> {
    let adapter = asked(old.find_module_by_name(NodeKind::Adapter, ADAPTER_NAME)).await?;
    let adapter = adapter.ok_or(Error::Missing("the database has no adapter_claude_code"))?;
    let set = asked(old.get_parameter(adapter, ROOT_PARAM)).await?;
    let values = set.map(|value| (ROOT_PARAM.to_string(), value));
    let read = params::from_values(&values.into_iter().collect(), params::home().as_deref());
    let roots = read.params.roots;
    roots.ok_or(Error::Missing(
        "the parameter of the projects folders is not usable",
    ))
}

impl Known {
    /// The project folder of the file at `path`: the one under a root, or one the
    /// old capture knows.
    pub fn folder_of(&self, path: &str, roots: &[PathBuf]) -> Option<PathBuf> {
        let path = Path::new(path);
        let under = |root: &PathBuf| {
            let project = path.strip_prefix(root).ok()?.iter().next()?;
            Some(root.join(project))
        };
        let mut known = self
            .sources
            .iter()
            .filter_map(|s| text(&s.payload, "locator"));
        let known = || known.find(|at| path.starts_with(at)).map(PathBuf::from);
        roots.iter().find_map(under).or_else(known)
    }

    /// The old capture's entity of the project folder `at`, and whether it was made
    /// here, as the old engine makes it.
    pub async fn source_of(
        &self,
        old: &Kernel,
        at: &Path,
        roots: &[PathBuf],
    ) -> Result<(RecordId, bool)> {
        // The first root's folders are known by their name, any other by its path.
        let is_first = at.parent() == roots.first().map(PathBuf::as_path);
        let short = at.file_name().filter(|_| is_first);
        let locator = key(at);
        let own = short.map_or_else(|| locator.clone(), |n| n.to_string_lossy().into_owned());
        let name = format!("{}/{own}", AGENT.agent);
        let is_it = |s: &&NamedEntity| {
            text(&s.payload, "name") == Some(&name) || text(&s.payload, "locator") == Some(&locator)
        };
        if let Some(source) = self.sources.iter().find(is_it) {
            return Ok((source.entity_id.clone(), false));
        }
        let object = |fields: Vec<(&str, &str)>| {
            let field = |(name, text): (&str, &str)| (name.to_string(), Value::String(text.into()));
            Value::Object(Object::from_iter(fields.into_iter().map(field)))
        };
        let descriptor = object(vec![
            ("name", &name),
            ("locator", &locator),
            ("adapter", ADAPTER_NAME),
        ]);
        let made = asked(old.create_entity(SOURCE.0)).await?;
        asked(old.supersede_state(made.clone(), SOURCE.1, descriptor)).await?;
        let payload = object(vec![("source", &name), ("locator", &locator)]);
        let (subject, agent) = (Some(made.clone()), Some(self.agent.clone()));
        asked(old.log_telemetry_for_agent("source_discovered", payload, subject, agent)).await?;
        Ok((made, true))
    }
}
