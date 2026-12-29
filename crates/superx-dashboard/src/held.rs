//! What the loops of the process share: the facts, the parameters in force and
//! how the reading goes. Each lock is held for one look or one change, never
//! across a wait.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use chrono::{DateTime, Utc};
use superx_jeffe::value::{RecordIdKey, Uuid, Value};
use superx_jeffe::{LineText, Lines};

use crate::batches::is_of_talk;
use crate::desk::Turn;
use crate::facts::{Facts, Line, SessionName};
use crate::outside::Outside;
use crate::params::{self, Resolved};
use crate::places::{Place, Places};
use crate::shown::Stamp;
use crate::signs::Signs;
use crate::who::Who;
use crate::{antigravity, claude, instead, Error, Result};

/// The kind of a line that says none.
const MESSAGE: &str = "message";
/// Stands for the agent of a session whose name says none.
const NO_AGENT: &str = "no agent";

/// How the reading of the database goes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Going {
    /// How far the first read is, of 1; none once it ended.
    pub first_read: Option<f64>,
    /// When the last pass that read to the end began.
    pub last_pass: Option<DateTime<Utc>>,
    /// Since when passes fail, and why the last one did.
    pub failing: Option<(DateTime<Utc>, String)>,
    /// Lines left out for now, to be asked for again.
    pub left: u64,
}

/// A line whose session is known.
pub struct Owned {
    /// The session.
    pub session: SessionName,
    /// The line.
    pub line: LineText,
}

/// `lines`, each with a text: a row that has none, with what it holds instead.
/// Computation, for a thread that may be kept busy.
#[must_use]
pub fn with_texts(lines: Vec<Owned>) -> Vec<Owned> {
    let with_text = |Owned { session, line }| Owned {
        session,
        line: instead::with_text(line),
    };
    lines.into_iter().map(with_text).collect()
}

/// What is shared.
#[derive(Debug)]
pub struct Held {
    /// The turn at the database, for everything that asks it.
    pub turn: Arc<Turn>,
    facts: RwLock<Facts>,
    places: RwLock<Places>,
    params: RwLock<Arc<Resolved>>,
    going: RwLock<Going>,
    outside: RwLock<Outside>,
    /// Counts the changes of what the pages are made from.
    changes: AtomicU64,
}

fn look<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(PoisonError::into_inner)
}

fn change<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write().unwrap_or_else(PoisonError::into_inner)
}

impl Held {
    /// Nothing read yet, every parameter on its fallback.
    ///
    /// # Errors
    ///
    /// [`Error::Fallbacks`]: a fault of the build.
    pub fn new() -> Result<Self> {
        let resolved = params::resolve(&HashMap::new()).map_err(Error::Fallbacks)?;
        Ok(Self {
            turn: Arc::default(),
            facts: RwLock::default(),
            places: RwLock::default(),
            params: RwLock::new(Arc::new(resolved)),
            going: RwLock::new(Going {
                first_read: Some(0.0),
                ..Going::default()
            }),
            outside: RwLock::default(),
            changes: AtomicU64::new(0),
        })
    }

    /// How often what the pages are made from has changed.
    #[must_use]
    pub fn changes(&self) -> u64 {
        self.changes.load(Ordering::SeqCst)
    }

    fn changed(&self) {
        self.changes.fetch_add(1, Ordering::SeqCst);
    }

    /// The facts, as they are for as long as the guard is held.
    pub fn facts(&self) -> RwLockReadGuard<'_, Facts> {
        look(&self.facts)
    }

    /// Where the rows of the sessions are, as [`Self::facts`].
    pub fn places(&self) -> RwLockReadGuard<'_, Places> {
        look(&self.places)
    }

    /// What the sources outside said last, as [`Self::facts`].
    pub fn outside(&self) -> RwLockReadGuard<'_, Outside> {
        look(&self.outside)
    }

    /// Notes what a source outside said.
    pub fn learn(&self, change_it: impl FnOnce(&mut Outside)) {
        change_it(&mut change(&self.outside));
        self.changed();
    }

    /// The parameters in force.
    #[must_use]
    pub fn params(&self) -> Arc<Resolved> {
        Arc::clone(&look(&self.params))
    }

    /// How the reading goes.
    #[must_use]
    pub fn going(&self) -> Going {
        look(&self.going).clone()
    }

    /// Notes how the reading goes.
    pub fn note(&self, change_it: impl FnOnce(&mut Going)) {
        change_it(&mut change(&self.going));
    }

    /// Takes the values set as the parameters in force. The names of those
    /// refused now that were not, or not with this value.
    ///
    /// # Errors
    ///
    /// [`Error::Fallbacks`]: a fault of the build.
    pub fn set(&self, values: &HashMap<String, Value>) -> Result<Vec<String>> {
        let resolved = params::resolve(values).map_err(Error::Fallbacks)?;
        let mut held = change(&self.params);
        let is_new = |(name, given): &(&String, &String)| held.refused.get(*name) != Some(*given);
        let new: BTreeMap<&String, &String> = resolved.refused.iter().filter(is_new).collect();
        let names = new.into_keys().cloned().collect();
        *held = Arc::new(resolved);
        Ok(names)
    }

    /// Makes facts of `lines`, rows of `table`, and notes the place of each:
    /// the kinds of those that could not be read. Computation, for a thread
    /// that may be kept busy.
    /// `unnamed` is how many more there were, of sessions whose names say no
    /// agent.
    pub fn put(&self, table: Lines, lines: &[Owned], unnamed: u64) -> BTreeSet<String> {
        let mut unreadable = BTreeSet::new();
        let resolved = self.params();
        let signs = &resolved.params.signs;
        let read: Vec<_> = lines.iter().map(|owned| read_line(owned, signs)).collect();
        self.changed();
        self.place(table, lines, &read);
        let mut facts = change(&self.facts);
        if unnamed > 0 {
            unreadable.insert(facts.unreadable(NO_AGENT, MESSAGE, unnamed));
        }
        for (owned, line) in lines.iter().zip(read) {
            match line {
                Read::Line(line) => {
                    match &owned.line.kind {
                        None => facts.rows.say(&owned.session.agent, &line),
                        Some(kind) => facts.rows.add_timed(line.at, kind),
                    }
                    facts.put(&owned.session, *line);
                }
                Read::NotOfItsForm => {
                    let kind = owned.line.kind.as_deref().unwrap_or(MESSAGE);
                    unreadable.insert(facts.unreadable(&owned.session.agent, kind, 1));
                }
                Read::NoText => facts.aside.without_text += 1,
                Read::Other(_) => {}
            }
            if let Some(entity) = entity(&owned.line) {
                facts.know(&owned.session, entity);
            }
        }
        unreadable
    }

    /// Notes where each of `lines` is.
    fn place(&self, table: Lines, lines: &[Owned], read: &[Read]) {
        let program = std::iter::once(Who::Program).collect();
        let mut places = change(&self.places);
        for (owned, read) in lines.iter().zip(read) {
            let (at, step, whos) = match read {
                Read::Line(line) => (line.at, line.step, line.whos),
                Read::Other(stamp) => (stamp.timestamp, stamp.step_index, program),
                Read::NotOfItsForm | Read::NoText => (None, None, program),
            };
            let text = owned.line.text.as_deref().unwrap_or("");
            let place = Place {
                id: owned.line.id,
                lines: table,
                at,
                step,
                chars: crate::len64(text.chars().count()),
                whos,
                is_talk: is_of_talk(owned.line.kind.as_deref()),
            };
            places.put(&owned.session, place);
        }
    }

    /// Counts rows that are not read whole, each by its time and its kind.
    pub fn count_rows<'r>(&self, rows: impl Iterator<Item = (DateTime<Utc>, &'r str)>) {
        let mut facts = change(&self.facts);
        for (at, kind) in rows {
            facts.rows.add(at, kind);
        }
    }

    /// Lets go of every fact older than `from`.
    pub fn forget(&self, from: DateTime<Utc>) {
        change(&self.facts).forget(from);
        change(&self.places).forget(from);
        self.changed();
    }

    /// Nothing read any more: the reading begins again.
    pub fn clear(&self) {
        *change(&self.facts) = Facts::default();
        *change(&self.places) = Places::default();
        self.changed();
        self.note(|going| going.first_read = Some(0.0));
    }
}

/// The entity of a message's session; an event's subject may be another thing.
fn entity(line: &LineText) -> Option<Uuid> {
    let entity = line.session.as_ref().filter(|_| is_message(line))?;
    match &entity.key {
        RecordIdKey::Uuid(uuid) => Some(*uuid),
        RecordIdKey::Number(_)
        | RecordIdKey::String(_)
        | RecordIdKey::Array(_)
        | RecordIdKey::Object(_)
        | RecordIdKey::Range(_) => None,
    }
}

/// Whether a row is a message: only an event says a kind.
fn is_message(line: &LineText) -> bool {
    line.kind.is_none()
}

/// What a row holds.
enum Read {
    /// A line that gives facts.
    Line(Box<Line>),
    /// Another line of the session, by its time and number.
    Other(Stamp),
    /// A line that is not of the form it should have.
    NotOfItsForm,
    /// Nothing.
    NoText,
}

/// What a row says, by the reader of its agent.
fn read_line(owned: &Owned, signs: &Signs) -> Read {
    let Some(text) = owned.line.text.as_deref() else {
        return Read::NoText;
    };
    if !is_of_talk(owned.line.kind.as_deref()) {
        return Read::Other(Stamp::of(text));
    }
    let row = owned.line.id;
    let read = match &*owned.session.agent {
        "claude_code" => claude::read(text, row, signs),
        "antigravity" => antigravity::read(&owned.session, text, row, signs),
        _ => Err(crate::NotRead::Form),
    };
    match read {
        Ok(line) if is_message(&owned.line) => Read::Line(Box::new(line.of_a_message())),
        Ok(line) => Read::Line(Box::new(line)),
        Err(_) => Read::NotOfItsForm,
    }
}
