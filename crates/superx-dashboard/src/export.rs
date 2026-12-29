//! The export of a session: every row of it that is held, as a file that
//! streams. A batch of texts is asked for, written out, and only then the next
//! one, so that however long the session is, one batch is held.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use futures_util::stream::{unfold, Stream};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use superx_jeffe::value::Uuid;
use superx_jeffe::LineText;

mod antigravity;
mod file;
mod forms;
mod kept;
mod marks;
mod pieces;
mod record;
mod words;

use crate::desk::Desk;
use crate::facts::SessionName;
use crate::find::Words;
use crate::held::Held;
use crate::places::{ahead, Most, Place, Wish};
use crate::say::Clock;
use crate::talk::begins;
use crate::who::Whos;
use crate::work::Work;
use crate::{Result, MODULE_NAME};

use file::{broken, About, File};

/// Which rows the file holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Include {
    /// Those of the conversation.
    Conversation,
    /// Every one.
    Everything,
}

/// How much of a call's input and of what it gave is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tools {
    /// All.
    Full,
    /// The first lines, and how many more there are.
    First,
    /// How many lines there are.
    Out,
}

/// What the file looks like. Each is named by the ending of its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Form {
    /// Plain text.
    #[serde(rename = "txt")]
    Text,
    /// Markdown.
    #[serde(rename = "md")]
    Markdown,
    /// Every line as it was captured.
    #[serde(rename = "jsonl")]
    Captured,
}

impl Form {
    /// The type of its content.
    #[must_use]
    pub fn media(self) -> &'static str {
        match self {
            Self::Markdown => "text/markdown; charset=utf-8",
            Self::Text => "text/plain; charset=utf-8",
            Self::Captured => "application/x-ndjson; charset=utf-8",
        }
    }
}

/// The choices of an export, as an address names them.
#[derive(Debug, Clone, Deserialize)]
pub struct Named {
    /// `conversation` or `everything`.
    pub include: Option<String>,
    /// `full`, `first` or `out`.
    pub tools: Option<String>,
    /// `txt`, `md` or `jsonl`.
    pub form: Option<String>,
    /// Only rows with these words.
    pub only: Option<String>,
}

/// The choices of an export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choices {
    /// Which rows.
    pub include: Include,
    /// How much of the calls.
    pub tools: Tools,
    /// In what form.
    pub form: Form,
    /// Only rows with these words; with none, all.
    pub only: Option<Words>,
    /// They, as they were typed.
    pub only_said: Option<String>,
}

fn named<T: DeserializeOwned>(name: Option<String>) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(name?)).ok()
}

impl Named {
    /// The choices. One that is missing or wrong is refused, never read as
    /// another: that would write a file nobody asked for.
    ///
    /// # Errors
    ///
    /// What the choice that is wrong can be.
    pub fn choices(self) -> std::result::Result<Choices, &'static str> {
        let words = self.only.filter(|words| !words.trim().is_empty());
        Ok(Choices {
            include: named(self.include).ok_or("include is conversation or everything")?,
            tools: named(self.tools).ok_or("tools is full, first or out")?,
            form: named(self.form).ok_or("form is txt, md or jsonl")?,
            only: words.as_deref().and_then(Words::typed),
            only_said: words,
        })
    }
}

/// An export that is about to begin.
pub struct Export {
    desk: Arc<Desk>,
    places: Vec<Place>,
    file: Option<File>,
    form: Form,
    next: usize,
    most: Most,
    /// Between two batches, and for the writing of one.
    pause: Duration,
    limit: Duration,
    log: Log,
}

impl Export {
    /// The export of `session` as it is held now; none when it is not held. No
    /// call. Computation, for a thread that may be kept busy.
    #[must_use]
    pub fn of(
        held: &Held,
        desk: Arc<Desk>,
        clock: Clock,
        (session, choices): (&SessionName, Choices),
    ) -> Option<Self> {
        let resolved = held.params();
        let params = &resolved.params;
        let of = |is_everything| {
            let only = Whos::default();
            let wish = Wish {
                is_everything,
                only,
            };
            held.places().of(session, wish)
        };
        let everything = of(true)?;
        let all = crate::len64(everything.len());
        let places = match choices.include {
            Include::Everything => everything,
            Include::Conversation => of(false)?,
        };
        let times = || places.iter().filter_map(|place| place.at);
        let going = held.going();
        let facts = held.facts();
        let outside = held.outside();
        let work = Work::at((clock.now, clock.zone), &facts, &outside, params);
        let about = About {
            session: session.clone(),
            span: times().min().zip(times().max()),
            begins: begins(&work, session),
            first_read: going.first_read,
            other_kinds: all.saturating_sub(crate::len64(places.len())),
        };
        let form = choices.form;
        let most = Most {
            lines: desk.most_rows(),
            chars: params.batch_chars,
        };
        let by = (params.refusals.clone(), params.talk.tool_lines);
        Some(Self {
            desk,
            places,
            file: Some(File::new(choices, about, clock, by)),
            form,
            next: 0,
            most,
            pause: params.paces.passes.with_more,
            limit: params.command,
            log: Log::begun(session),
        })
    }

    /// The file, a batch at a time: nothing is asked for before what came
    /// before it was taken.
    pub fn stream(self) -> impl Stream<Item = std::result::Result<Bytes, Infallible>> {
        unfold(self, |mut export| async move {
            let written = export.step().await?;
            Some((Ok(Bytes::from(written)), export))
        })
    }

    /// The next piece of the file; none after its last line.
    async fn step(&mut self) -> Option<String> {
        let file = self.file.take()?;
        let stood = self.next;
        let written = match self.batch(file).await {
            Ok((written, file)) => {
                self.file = file;
                written
            }
            Err(e) => {
                let (n, of) = (self.places.len().min(stood), self.places.len());
                let row = self.places.get(stood);
                let row = row.map(|place| format!(", at row {}", place.id));
                let row = row.as_deref().unwrap_or("");
                self.log.ended = Ended::Failed(e.said());
                let said = format!("it stopped after {n} of {of} rows{row}: {e}");
                broken(self.form, &said)
            }
        };
        self.log.bytes = self.log.bytes.saturating_add(crate::len64(written.len()));
        Some(written)
    }

    /// The next batch written into `file`; the file is not given back when it
    /// has its last line.
    async fn batch(&mut self, mut file: File) -> Result<(String, Option<File>)> {
        if self.next > 0 {
            tokio::time::sleep(self.pause).await;
        }
        let batch = ahead(&self.places, self.next, self.most);
        let is_first = self.next == 0;
        let is_last = batch.end >= self.places.len();
        let places = self.places.get(batch.clone()).unwrap_or(&[]).to_vec();
        let texts = self.desk.texts(&places).await?;
        let writing = move || {
            if is_first {
                file.head();
            }
            write(&mut file, &places, &texts);
            if is_last {
                file.foot();
            }
            file
        };
        let mut file = crate::apart(self.limit, "a batch of an export", writing).await?;
        self.next = batch.end;
        self.log.rows = file.rows();
        self.log.chars = file.chars();
        let written = file.take();
        if is_last {
            self.log.ended = Ended::Whole;
            return Ok((written, None));
        }
        Ok((written, Some(file)))
    }
}

fn write(file: &mut File, places: &[Place], texts: &HashMap<Uuid, LineText>) {
    for place in places {
        file.row(place, texts.get(&place.id));
    }
}

/// What the log says when the export is over, however that came.
struct Log {
    session: String,
    began: Instant,
    rows: u64,
    chars: u64,
    bytes: u64,
    ended: Ended,
}

/// How an export ended.
enum Ended {
    /// With its last line.
    Whole,
    /// By a failure, and what it was.
    Failed(String),
    /// Before its last line, by the page or the program: also while it goes on.
    CutOff,
}

impl Log {
    fn begun(session: &SessionName) -> Self {
        Self {
            session: session.to_string(),
            began: Instant::now(),
            rows: 0,
            chars: 0,
            bytes: 0,
            ended: Ended::CutOff,
        }
    }
}

impl Log {
    fn failed(&self, error: &str) {
        tracing::warn!(target: MODULE_NAME, session = %self.session, rows = self.rows, chars = self.chars, bytes = self.bytes, elapsed_ms = self.began.elapsed().as_millis(), error, next = "the page keeps no file; the operator asks again", "an export failed");
    }

    fn ended(&self, ended: &str) {
        tracing::info!(target: MODULE_NAME, session = %self.session, rows = self.rows, chars = self.chars, bytes = self.bytes, elapsed_ms = self.began.elapsed().as_millis(), ended, "an export ended");
    }
}

impl Drop for Log {
    fn drop(&mut self) {
        match &self.ended {
            Ended::Whole => self.ended("whole"),
            Ended::CutOff => self.ended("cut off: the page or the program ended it"),
            Ended::Failed(error) => self.failed(error),
        }
    }
}

#[cfg(test)]
#[path = "tests/export.rs"]
mod tests;
