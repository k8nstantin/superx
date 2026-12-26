//! What is written, in the shape every adapter writes
//! (`specs/adapters/contract.xml`): a line as a message or an event, a side
//! file as an event, what happened to a transcript as an event, and the
//! positions after them. No call and no clock.

use std::collections::BTreeMap;

use chrono::DateTime;
use serde::{Deserialize, Serialize};
use superx_jeffe::value::{Number, Object, RecordId, Value};
use superx_jeffe::{parsed_copy, Line, NewEvent, NewMessage, NoCopy, Position, Reached};

use crate::disk::Version;
use crate::line::{Event, Message, Unparsed};
use crate::names::owner_name;
use crate::params::whole;
use crate::side::{Content, SideFile};
use crate::tree::Place;
use crate::{Error, Result};

/// The event of a line that is not a message, of a side file, or of a
/// transcript replaced.
pub const TRANSCRIPT_EVENT: &str = "transcript_event";
/// The kind of a line that is not a JSON object.
pub const UNPARSED: &str = "unparsed";
/// The kind of a transcript found shorter than captured.
pub const REPLACED: &str = "transcript_replaced";
/// The kind of a side file, and the type of what is kept of it.
pub const SIDE_FILE: &str = "file";
/// The event of a try that failed because of the file or the line.
pub const CAPTURE_ERROR: &str = "capture_error";

/// The path of a file, in the events.
const FILE: &str = "file";
/// The files of an owner by their paths, in a position.
const FILES: &str = "files";
/// A byte offset, in a position and in the events.
const OFFSET: &str = "offset";
/// The rows a transcript has given since its offset was last 0, in a position.
const LINES: &str = "lines";
/// A line's text, in the events.
const RAW_TEXT: &str = "raw_text";
/// The parsed copy of a line, or what is kept of a side file, in the events.
const LINE: &str = "line";
/// A side file's size, in a position and in its event.
const BYTES: &str = "bytes";
/// A side file's time, in a position and in its event.
const MODIFIED: &str = "modified";

/// How far a transcript is captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reach {
    /// The byte offset captured up to.
    pub offset: u64,
    /// The rows given since the offset was last 0.
    pub lines: u64,
}

impl Reach {
    /// Of a transcript nothing is captured of.
    pub const START: Self = Self {
        offset: 0,
        lines: 0,
    };
}

/// How far each transcript of an owner is captured, by its path.
pub type Reaches = BTreeMap<String, Reach>;
/// Which version of each side file of an owner is captured, by its path.
pub type Versions = BTreeMap<String, Version>;

/// What a position of offsets says; one never written says nothing.
///
/// # Errors
///
/// [`Error::BadPosition`] when it is not one the adapter writes: never taken
/// for zero.
pub fn reaches_of(position: Option<&Position>) -> Result<Reaches> {
    files_of(position, |file| {
        let field = |name| file.get(name).and_then(whole);
        Some(Reach {
            offset: field(OFFSET)?,
            lines: field(LINES)?,
        })
    })
}

/// What a position of versions says; one never written says nothing.
///
/// # Errors
///
/// As [`reaches_of`].
pub fn versions_of(position: Option<&Position>) -> Result<Versions> {
    files_of(position, |file| {
        let Some(Value::Number(Number::Int(modified))) = file.get(MODIFIED) else {
            return None;
        };
        Some(Version {
            bytes: file.get(BYTES).and_then(whole)?,
            modified: *modified,
        })
    })
}

/// Each file `position` names, as `read` reads it.
fn files_of<T>(
    position: Option<&Position>,
    read: impl Fn(&Object) -> Option<T>,
) -> Result<BTreeMap<String, T>> {
    let Some(position) = position else {
        return Ok(BTreeMap::new());
    };
    let bad = || Error::BadPosition {
        id: Box::new(position.id.clone()),
    };
    let Some(Value::Object(files)) = position.metadata.as_ref().and_then(|m| m.get(FILES)) else {
        return Err(bad());
    };
    let one = |(path, file): (&String, &Value)| {
        let Value::Object(file) = file else {
            return Err(bad());
        };
        let read = read(file).ok_or_else(bad)?;
        Ok((path.clone(), read))
    };
    files.iter().map(one).collect()
}

/// The position that says `reaches`, written with what the file captured up to
/// `offset` gave.
#[must_use]
pub fn reached_to(offset: u64, reaches: &Reaches) -> Reached {
    let of = |to: &Reach| object([(OFFSET, number(to.offset)), (LINES, number(to.lines))]);
    position(offset.to_string(), reaches, of)
}

/// The position that says `versions`.
#[must_use]
pub fn reached_versions(versions: &Versions) -> Reached {
    let of = |v: &Version| object([(BYTES, number(v.bytes)), (MODIFIED, integer(v.modified))]);
    position(versions.len().to_string(), versions, of)
}

fn position<T>(
    last_processed: String,
    files: &BTreeMap<String, T>,
    of: impl Fn(&T) -> Object,
) -> Reached {
    let mut by_path = Object::new();
    for (path, file) in files {
        by_path.insert(path.clone(), Value::Object(of(file)));
    }
    Reached {
        last_processed: Some(last_processed),
        metadata: Some(object([(FILES, Value::Object(by_path))])),
    }
}

/// Whose rows they are, and of which file.
#[derive(Debug, Clone, Copy)]
pub struct Whose<'a> {
    /// The file.
    pub place: &'a Place,
    /// Its owner's entity.
    pub entity: &'a RecordId,
    /// The agent's.
    pub agent: &'a RecordId,
}

impl Whose<'_> {
    /// A line of the conversation. Its parsed copy is kept when it nests no
    /// deeper than `depth_max` and the engine takes it; else why it is not is
    /// given back, and its text stands alone.
    #[must_use]
    pub fn message(&self, m: Message, depth_max: usize) -> (Line, Option<NoCopy>) {
        let text_bytes = m.text.len().saturating_add(m.content.len());
        let (raw, why_none) = apart(parsed_copy(&m.object, depth_max, text_bytes));
        let message = NewMessage {
            session: self.entity.clone(),
            agent: self.agent.clone(),
            role: m.role.to_string(),
            content: m.content,
            raw,
            raw_text: Some(m.text),
            seq: None,
            emitted_at: m.emitted_at,
        };
        (Line::Message(message), why_none)
    }

    /// A line that is a JSON object and no message, which starts at `offset`,
    /// its parsed copy on the same terms.
    #[must_use]
    pub fn event(&self, e: Event, offset: u64, depth_max: usize) -> (Line, Option<NoCopy>) {
        let (copy, why_none) = apart(parsed_copy(&e.object, depth_max, e.text.len()));
        let mut fields = object([(OFFSET, number(offset)), (RAW_TEXT, Value::String(e.text))]);
        if let Some(copy) = copy {
            fields.insert(LINE, Value::Object(copy));
        }
        (self.transcript_event(&e.kind, fields), why_none)
    }

    /// A line that is not a JSON object, whole, which starts at `offset`.
    #[must_use]
    pub fn unparsed(&self, u: Unparsed, offset: u64) -> Line {
        let mut fields = object([(OFFSET, number(offset)), (RAW_TEXT, Value::String(u.text))]);
        if u.lossy {
            fields.insert("lossy", true);
        }
        self.transcript_event(UNPARSED, fields)
    }

    /// A side file, whole.
    #[must_use]
    pub fn side_file(&self, file: SideFile) -> Line {
        let content = match file.content {
            Content::Text(text) => Value::String(text),
            Content::Bytes(bytes) => Value::Bytes(bytes.into()),
        };
        let modified = DateTime::from_timestamp_nanos(file.version.modified);
        let kept = object([
            ("type", Value::String(SIDE_FILE.to_string())),
            ("path", Value::String(file.path)),
            (BYTES, number(file.version.bytes)),
            (MODIFIED, Value::Datetime(modified.into())),
            ("content", content),
        ]);
        self.transcript_event(SIDE_FILE, object([(LINE, Value::Object(kept))]))
    }

    /// A transcript of `size` bytes, fewer than it `was` captured to.
    #[must_use]
    pub fn replaced(&self, was: Reach, size: u64) -> Line {
        let fields = object([("saved_offset", number(was.offset)), ("size", number(size))]);
        self.transcript_event(REPLACED, fields)
    }

    /// A try that failed with `error`, which holds no line's text.
    #[must_use]
    pub fn capture_error(&self, error: &Error) -> Line {
        let payload = object([
            ("source", Value::String(owner_name(&self.place.owner))),
            (FILE, Value::String(self.place.key())),
            ("error", Value::String(error.to_string())),
        ]);
        self.any_event(CAPTURE_ERROR, payload)
    }

    fn transcript_event(&self, kind: &str, fields: Object) -> Line {
        let mut payload = object([
            ("kind", Value::String(kind.to_string())),
            (FILE, Value::String(self.place.key())),
        ]);
        if let Some(session) = self.place.owner.session() {
            payload.insert("session", Value::String(session.to_string()));
        }
        payload.extend(fields);
        self.any_event(TRANSCRIPT_EVENT, payload)
    }

    fn any_event(&self, event: &str, payload: Object) -> Line {
        Line::Event(NewEvent {
            event: event.to_string(),
            payload,
            subject: Some(self.entity.clone()),
            agent: Some(self.agent.clone()),
        })
    }
}

/// The copy, or why there is none.
fn apart(copy: std::result::Result<Object, NoCopy>) -> (Option<Object>, Option<NoCopy>) {
    match copy {
        Ok(copy) => (Some(copy), None),
        Err(why) => (None, Some(why)),
    }
}

/// An object of `fields`.
fn object<const N: usize>(fields: [(&str, Value); N]) -> Object {
    let mut out = Object::new();
    for (name, value) in fields {
        out.insert(name, value);
    }
    out
}

/// A count as the database holds one. A file's size is an i64 to every system
/// this runs on, so none is ever cut to the bound.
fn number(n: u64) -> Value {
    integer(i64::try_from(n).unwrap_or(i64::MAX))
}

fn integer(n: i64) -> Value {
    Value::Number(n.into())
}
