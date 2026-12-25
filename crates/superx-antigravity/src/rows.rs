//! What is written, in the shape every adapter writes
//! (`specs/adapters/contract.xml`): a line as a message or an event, what
//! happened to a transcript as an event, and the position after them. No call
//! and no clock.

use std::path::Path;

use superx_jeffe::value::{Object, RecordId, Value};
use superx_jeffe::{parsed_copy, Line, NewEvent, NewMessage, NoCopy, Position, Reached};

use crate::line::{Message, Unparsed};
use crate::names::session_name;
use crate::params::whole;
use crate::transcript::Place;
use crate::{Error, Result};

/// The event of a line that is not a message, or of a transcript replaced or
/// moved.
pub const TRANSCRIPT_EVENT: &str = "transcript_event";
/// The kind of a line that is not a JSON object.
pub const UNPARSED: &str = "unparsed";
/// The kind of a transcript found shorter than captured.
pub const REPLACED: &str = "transcript_replaced";
/// The kind of a transcript whose session's position names another file.
pub const MOVED: &str = "transcript_moved";
/// The event of a try that failed because of the file or the line.
pub const CAPTURE_ERROR: &str = "capture_error";

/// The path of a transcript, in a position and in the events.
const FILE: &str = "file";
/// A byte offset, in a position and in the events.
const OFFSET: &str = "offset";
/// The rows a file has given since its offset was last 0, in a position.
const LINES: &str = "lines";

/// How far a transcript is captured.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Reach {
    /// The byte offset captured up to.
    pub offset: u64,
    /// The rows given since the offset was last 0.
    pub lines: u64,
}

/// What a position this adapter wrote says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// The transcript it was written for.
    pub file: String,
    /// How far that was captured.
    pub to: Reach,
}

impl Saved {
    /// The transcript at `path`, captured `to` there.
    #[must_use]
    pub fn at(path: &Path, to: Reach) -> Self {
        Self {
            file: path.to_string_lossy().into_owned(),
            to,
        }
    }

    /// What `position` says.
    ///
    /// # Errors
    ///
    /// [`Error::BadPosition`] when it holds no file with a whole offset and
    /// lines: a position the adapter never writes, never taken for zero.
    pub fn of(position: &Position) -> Result<Self> {
        let field = |name: &str| position.metadata.as_ref().and_then(|m| m.get(name));
        let (Some(Value::String(file)), Some(offset), Some(lines)) = (
            field(FILE),
            field(OFFSET).and_then(whole),
            field(LINES).and_then(whole),
        ) else {
            return Err(Error::BadPosition {
                id: Box::new(position.id.clone()),
            });
        };
        Ok(Self {
            file: file.clone(),
            to: Reach { offset, lines },
        })
    }

    /// Whether it is a place in the transcript at `path`.
    #[must_use]
    pub fn names(&self, path: &Path) -> bool {
        self.file == path.to_string_lossy()
    }

    /// The position a batch ends with.
    #[must_use]
    pub fn reached(&self) -> Reached {
        Reached {
            last_processed: Some(self.to.offset.to_string()),
            metadata: Some(object([
                (FILE, Value::String(self.file.clone())),
                (OFFSET, number(self.to.offset)),
                (LINES, number(self.to.lines)),
            ])),
        }
    }
}

/// Whose rows they are.
#[derive(Debug, Clone, Copy)]
pub struct Whose<'a> {
    /// The transcript.
    pub place: &'a Place,
    /// Its session's entity.
    pub session: &'a RecordId,
    /// The agent's entity.
    pub agent: &'a RecordId,
}

impl Whose<'_> {
    /// A line that is a JSON object. Its parsed copy is kept when it nests no
    /// deeper than `depth_max` and the engine takes it; else why it is not is
    /// given back, and its text stands alone.
    #[must_use]
    pub fn message(&self, m: Message, depth_max: usize) -> (Line, Option<NoCopy>) {
        let text_bytes = m.text.len().saturating_add(m.content.len());
        let (raw, why_none) = match parsed_copy(&m.object, depth_max, text_bytes) {
            Ok(copy) => (Some(copy), None),
            Err(why) => (None, Some(why)),
        };
        let message = NewMessage {
            session: self.session.clone(),
            agent: self.agent.clone(),
            role: m.role,
            content: m.content,
            raw,
            raw_text: Some(m.text),
            seq: m.seq,
            emitted_at: m.emitted_at,
        };
        (Line::Message(message), why_none)
    }

    /// A line that is not a JSON object, whole, which starts at `offset`.
    #[must_use]
    pub fn unparsed(&self, u: Unparsed, offset: u64) -> Line {
        let mut fields = object([
            (OFFSET, number(offset)),
            ("raw_text", Value::String(u.text)),
        ]);
        if u.lossy {
            fields.insert("lossy", true);
        }
        self.transcript_event(UNPARSED, fields)
    }

    /// A transcript of `size` bytes, fewer than it `was` captured to.
    #[must_use]
    pub fn replaced(&self, was: Reach, size: u64) -> Line {
        let fields = object([("saved_offset", number(was.offset)), ("size", number(size))]);
        self.transcript_event(REPLACED, fields)
    }

    /// A transcript whose session's position `was` in another file.
    #[must_use]
    pub fn moved(&self, was: &Saved) -> Line {
        let fields = object([
            ("saved_file", Value::String(was.file.clone())),
            ("saved_offset", number(was.to.offset)),
        ]);
        self.transcript_event(MOVED, fields)
    }

    /// A try that failed with `error`, which holds no line's text.
    #[must_use]
    pub fn capture_error(&self, error: &Error) -> Line {
        let payload = object([
            (
                "source",
                Value::String(session_name(&self.place.conversation)),
            ),
            (FILE, self.file()),
            ("error", Value::String(error.to_string())),
        ]);
        self.event(CAPTURE_ERROR, payload)
    }

    fn file(&self) -> Value {
        Value::String(self.place.path.to_string_lossy().into_owned())
    }

    fn transcript_event(&self, kind: &str, fields: Object) -> Line {
        let mut payload = object([
            ("kind", Value::String(kind.to_string())),
            ("session", Value::String(self.place.conversation.clone())),
            (FILE, self.file()),
        ]);
        payload.extend(fields);
        self.event(TRANSCRIPT_EVENT, payload)
    }

    fn event(&self, event: &str, payload: Object) -> Line {
        Line::Event(NewEvent {
            event: event.to_string(),
            payload,
            subject: Some(self.session.clone()),
            agent: Some(self.agent.clone()),
        })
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
    Value::Number(i64::try_from(n).unwrap_or(i64::MAX).into())
}
