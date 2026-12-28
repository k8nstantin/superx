//! One pass over the database: the parameters, then every captured line there
//! is and was not read, made into facts.
//!
//! What a pass read stays read when it ends early. A pass that is dropped, at
//! a stop, loses nothing: nothing it did is written anywhere.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeDelta, Utc};
use superx_jeffe::value::{RecordId, Uuid};
use superx_jeffe::{Kernel, LineHead, LineText, Lines, Reader};

use crate::batches::{batches, is_of_talk, is_wanted, kind, Wanted};
use crate::cursor::Cursor;
use crate::first::{self, Amount, First};
use crate::held::{Held, Owned};
use crate::left::{Left, Why};
use crate::names::{Names, Whose};
use crate::time::{window, Zone};
use crate::waits::{wait_after, Ended};
use crate::{params, start, Error, Result, MODULE_NAME};

/// How often a batch goes unanswered before its lines are asked for one by one.
const TRIES: u32 = 3; // skill-allow: §9-const — which failure is a line's own and not the connection's, by the spec
/// Between two lettings-go of old facts.
const FORGETS_EVERY: TimeDelta = TimeDelta::hours(1);

/// What one table's reading has to go by.
struct Place {
    message: Cursor,
    event: Cursor,
}

impl Place {
    fn at(from: DateTime<Utc>) -> Self {
        Self {
            message: Cursor::at(from),
            event: Cursor::at(from),
        }
    }

    fn of(&mut self, lines: Lines) -> &mut Cursor {
        match lines {
            Lines::Message => &mut self.message,
            Lines::Event => &mut self.event,
        }
    }
}

/// The reading of the database, pass after pass.
pub struct Reading {
    kernel: Kernel,
    reader: Reader,
    entity: RecordId,
    zone: Zone,
    held: Arc<Held>,
    names: Names,
    place: Place,
    left: Left,
    /// How far back it reads, and from when.
    days: u32,
    from: DateTime<Utc>,
    first: Option<First>,
    forgot: DateTime<Utc>,
    /// The connection got no answer and is not used again.
    is_broken: bool,
    /// The batch that got no answer, by its first row, and how often.
    stuck: Option<(Uuid, u32)>,
    warned: BTreeMap<String, NaiveDate>,
}

impl Reading {
    /// A reading that has read nothing. Every session's name is read: the
    /// state ledger, once.
    ///
    /// # Errors
    ///
    /// The names could not be read.
    pub async fn begin(
        kernel: Kernel,
        reader: Reader,
        entity: RecordId,
        held: Arc<Held>,
        (zone, now): (Zone, DateTime<Utc>),
    ) -> Result<Self> {
        let mut names = Names::default();
        names.take(
            reader
                .sessions(Reader::first_id_at(DateTime::UNIX_EPOCH))
                .await?,
        );
        let days = held.params().params.days;
        let from = window(zone, now, days);
        Ok(Self {
            kernel,
            reader,
            entity,
            zone,
            held,
            names,
            place: Place::at(from),
            left: Left::default(),
            days,
            from,
            first: Some(First::new()),
            forgot: now,
            is_broken: false,
            stuck: None,
            warned: BTreeMap::new(),
        })
    }

    /// One pass, begun at `now`: the parameters, one call; then each table from
    /// its place on, one call for a page and one for each batch of texts. With
    /// nothing new, three calls. How much it read.
    ///
    /// # Errors
    ///
    /// A call that failed ends the pass. What it had read stays, and the next
    /// goes on from there, over a new connection when this one gave no answer.
    pub async fn pass(&mut self, now: DateTime<Utc>) -> Result<Amount> {
        let passed = self.steps(now).await;
        self.held.note(|going| match &passed {
            Ok(_) => {
                going.last_pass = Some(now);
                going.first_read = None;
                going.failing = None;
            }
            Err(e) => {
                let since = going.failing.as_ref().map_or(now, |(since, _)| *since);
                going.failing = Some((since, e.said()));
            }
        });
        let left = self.left.len();
        self.held.note(|going| going.left = left);
        self.is_broken |= passed.as_ref().is_err_and(Error::is_unanswered);
        passed
    }

    async fn steps(&mut self, now: DateTime<Utc>) -> Result<Amount> {
        let mut turn = Turn {
            now,
            asked_names: false,
            amount: Amount::default(),
        };
        if self.is_broken {
            self.renew().await?;
        }
        self.settings(now).await?;
        for lines in [Lines::Message, Lines::Event] {
            self.table(lines, &mut turn).await?;
        }
        self.left_over(&mut turn).await?;
        if let Some(first) = self.first.take() {
            first.log_end(self.days);
        }
        if now - self.forgot >= FORGETS_EVERY {
            self.forgot = now;
            self.from = window(self.zone, now, self.days);
            self.aside({
                let from = self.from;
                move |held| held.forget(from)
            })
            .await?;
        }
        Ok(turn.amount)
    }

    /// A new connection in place of one that gave no answer: at the beginning
    /// of a pass, and nowhere else.
    async fn renew(&mut self) -> Result<()> {
        self.kernel = self.kernel.fork().await?;
        self.reader = self.reader.again().await?;
        self.is_broken = false;
        Ok(())
    }

    /// The parameters, in force from here on. Another number of days begins the
    /// reading again.
    async fn settings(&mut self, now: DateTime<Utc>) -> Result<()> {
        let names = params::names().map_err(Error::Fallbacks)?;
        let values = self.kernel.values(&self.entity, &names);
        let values = self.held.turn.of(values).await??;
        for name in self.held.set(&values)? {
            start::log_refused(&name);
        }
        let days = self.held.params().params.days;
        if days != self.days {
            self.days = days;
            self.from = window(self.zone, now, days);
            self.place = Place::at(self.from);
            self.left = Left::default();
            self.first = Some(First::new());
            self.held.clear();
        }
        Ok(())
    }

    /// Every row of a table that is there and was not read, a page at a time.
    async fn table(&mut self, lines: Lines, turn: &mut Turn) -> Result<()> {
        let mut after = self.place.of(lines).from();
        // bounded-by: the rows of the table, each page from the last id on.
        loop {
            let page = self.held.turn.of(self.reader.heads(lines, after)).await??;
            let Some(last) = page.last().map(|head| head.id) else {
                return Ok(());
            };
            let is_full = self.reader.is_full(page.len());
            self.page(lines, &page, turn).await?;
            self.place.of(lines).reached(last, turn.now);
            self.how_far(lines, page.last().map(|head| head.at), turn.now);
            if !is_full {
                return Ok(());
            }
            after = last;
        }
    }

    async fn page(&mut self, lines: Lines, page: &[LineHead], turn: &mut Turn) -> Result<()> {
        let cursor = self.place.of(lines);
        let new: Vec<&LineHead> = page.iter().filter(|head| !cursor.holds(head.id)).collect();
        let mut wanted = Vec::new();
        for head in &new {
            let (id, chars) = (head.id, head.chars);
            match is_wanted(lines, head) {
                false => cursor.took(id),
                true => wanted.push(Wanted { id, chars }),
            }
        }
        // The lines of the conversation are counted by their own time, when
        // they are read; every other row here, by the time it was written.
        let is_other =
            |head: &&&LineHead| !(is_wanted(lines, head) && is_of_talk(head.kind.as_deref()));
        let others = new.iter().filter(is_other);
        self.held
            .count_rows(others.map(|head| (head.at, kind(head))));
        let rows = crate::len64(new.len());
        self.count(turn, |amount| amount.rows += rows);
        let most_chars = self.held.params().params.batch_chars;
        for batch in batches(&wanted, most_chars, self.reader.most_texts()) {
            self.batch(lines, batch, turn).await?;
            self.pause().await;
        }
        Ok(())
    }

    /// Counts what was read: for the pass, and for the first read.
    fn count(&mut self, turn: &mut Turn, read: impl Fn(&mut Amount)) {
        read(&mut turn.amount);
        if let Some(first) = &mut self.first {
            read(&mut first.amount);
        }
    }

    /// One question for texts, once it is its turn.
    async fn texts(&self, lines: Lines, ids: &[Uuid]) -> Result<Vec<LineText>> {
        let given = self.held.turn.of(self.reader.texts(lines, ids)).await?;
        given.map_err(Error::from)
    }

    /// The pause between two batches, for the others that use the database.
    async fn pause(&self) {
        let pace = self.held.params().params.paces.passes;
        tokio::time::sleep(wait_after(Ended::WithMore, None, pace)).await;
    }

    /// The texts of a batch, made into facts. One that is refused, or that got
    /// no answer often enough, is taken apart: its lines are asked for one by
    /// one.
    async fn batch(&mut self, lines: Lines, batch: &[Wanted], turn: &mut Turn) -> Result<()> {
        let first = batch.first().map(|wanted| wanted.id);
        let unanswered = self.stuck.filter(|(id, _)| Some(*id) == first);
        let times = unanswered.map_or(0, |(_, times)| times);
        if times >= TRIES {
            return self.one_by_one(lines, batch, turn).await;
        }
        let ids: Vec<Uuid> = batch.iter().map(|wanted| wanted.id).collect();
        match self.texts(lines, &ids).await {
            Ok(texts) => {
                self.stuck = None;
                self.take(lines, batch, texts, turn).await
            }
            Err(e) if e.is_refusal() => self.one_by_one(lines, batch, turn).await,
            Err(e) => {
                if e.is_unanswered() {
                    self.stuck = first.map(|id| (id, times + 1));
                }
                Err(e)
            }
        }
    }

    /// Each line on its own. One that fails is left out, to be asked for again
    /// later. After no answer the pass ends, and the next one reads the others
    /// over a new connection.
    async fn one_by_one(&mut self, lines: Lines, batch: &[Wanted], turn: &mut Turn) -> Result<()> {
        for wanted in batch {
            let one = std::slice::from_ref(wanted);
            let failed = match self.texts(lines, &[wanted.id]).await {
                Ok(texts) => {
                    self.take(lines, one, texts, turn).await?;
                    continue;
                }
                Err(e) => e,
            };
            if failed.is_refusal() || failed.is_unanswered() {
                self.leave(lines, *wanted, turn.now, &failed);
            }
            if !failed.is_refusal() {
                return Err(failed);
            }
        }
        self.stuck = None;
        Ok(())
    }

    fn leave(&mut self, lines: Lines, wanted: Wanted, now: DateTime<Utc>, e: &Error) {
        self.place.of(lines).took(wanted.id);
        let pace = self.held.params().params.paces.passes;
        let wait = self.left.leave(lines, wanted, Why::Failed, now, pace);
        log_left(wanted.id, e, wait);
    }

    /// Makes facts of `texts`, the answer for `batch`. Lines whose session is
    /// not known are kept back.
    async fn take(
        &mut self,
        lines: Lines,
        batch: &[Wanted],
        texts: Vec<LineText>,
        turn: &mut Turn,
    ) -> Result<()> {
        let is_known = |names: &Names| {
            texts
                .iter()
                .all(|line| names.whose(line) != Whose::NotKnown)
        };
        if !turn.asked_names && !is_known(&self.names) {
            turn.asked_names = true;
            let after = self
                .names
                .last()
                .unwrap_or(Reader::first_id_at(DateTime::UNIX_EPOCH));
            let given = self.held.turn.of(self.reader.sessions(after)).await??;
            self.names.take(given);
        }
        let (mut owned, mut unnamed) = (Vec::new(), 0);
        let mut missing: BTreeMap<Uuid, Wanted> = batch.iter().map(|w| (w.id, *w)).collect();
        for line in texts {
            match self.names.whose(&line) {
                Whose::Session(session) => {
                    missing.remove(&line.id);
                    owned.push(Owned { session, line });
                }
                Whose::Unnamed => {
                    missing.remove(&line.id);
                    unnamed += 1;
                }
                Whose::NotKnown => {}
            }
        }
        self.count(turn, |amount| amount.add(batch));
        let unreadable = self
            .aside(move |held| held.put(lines, &owned, unnamed))
            .await?;
        for kind in unreadable {
            self.warn_once_a_day(kind, turn.now);
        }
        for wanted in batch {
            self.place.of(lines).took(wanted.id);
            if missing.contains_key(&wanted.id) {
                self.keep_back(lines, *wanted, turn.now);
            } else {
                self.left.found(wanted.id);
            }
        }
        Ok(())
    }

    fn keep_back(&mut self, lines: Lines, wanted: Wanted, now: DateTime<Utc>) {
        let pace = self.held.params().params.paces.passes;
        let wait = self.left.leave(lines, wanted, Why::NoSession, now, pace);
        log_kept_back(wanted.id, wait);
    }

    /// The lines left out that are due: those without a session together, one
    /// that failed alone.
    async fn left_over(&mut self, turn: &mut Turn) -> Result<()> {
        for (lines, why, due) in self.left.due(turn.now) {
            let most_rows = match why {
                Why::NoSession => self.reader.most_texts(),
                Why::Failed => 1,
            };
            self.due(lines, &due, most_rows, turn).await?;
        }
        Ok(())
    }

    /// Those of one table that are due, until one gets no answer: the rest at
    /// the next pass, over a new connection.
    async fn due(
        &mut self,
        lines: Lines,
        due: &[Wanted],
        most_rows: usize,
        turn: &mut Turn,
    ) -> Result<()> {
        let most_chars = self.held.params().params.batch_chars;
        for batch in batches(due, most_chars, most_rows) {
            if self.is_broken {
                break;
            }
            self.again(lines, batch, turn).await?;
            self.pause().await;
        }
        Ok(())
    }

    async fn again(&mut self, lines: Lines, batch: &[Wanted], turn: &mut Turn) -> Result<()> {
        let ids: Vec<Uuid> = batch.iter().map(|wanted| wanted.id).collect();
        match self.texts(lines, &ids).await {
            Ok(texts) => self.take(lines, batch, texts, turn).await,
            Err(e) => {
                for wanted in batch {
                    self.leave(lines, *wanted, turn.now, &e);
                }
                self.is_broken |= e.is_unanswered();
                Ok(())
            }
        }
    }

    /// `work` on what is held, on a thread that may be kept busy.
    async fn aside<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Held) -> T + Send + 'static,
    ) -> Result<T> {
        let held = Arc::clone(&self.held);
        let done = tokio::task::spawn_blocking(move || work(&held)).await;
        done.map_err(|source| Error::Broken {
            what: "making facts of lines",
            source,
        })
    }

    fn warn_once_a_day(&mut self, kind: String, now: DateTime<Utc>) {
        let today = self.zone.day(now);
        if self.warned.get(&kind) != Some(&today) {
            log_unreadable(&kind);
            self.warned.insert(kind, today);
        }
    }

    /// Notes how far the first read is, while it goes on.
    fn how_far(&mut self, lines: Lines, at: Option<DateTime<Utc>>, now: DateTime<Utc>) {
        let (Some(first), Some(at)) = (&mut self.first, at) else {
            return;
        };
        let far = first::how_far(lines, at, (self.from, now));
        self.held.note(|going| going.first_read = Some(far));
        first.log_tenth(far, self.days);
    }
}

/// What one pass keeps for itself.
struct Turn {
    now: DateTime<Utc>,
    /// The names given since were asked for.
    asked_names: bool,
    amount: Amount,
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_left(row: Uuid, e: &Error, wait: Duration) {
    tracing::warn!(target: MODULE_NAME, row = %*row, error = %e, retry_in_secs = wait.as_secs(), "a line is left out; it is asked for again");
}

fn log_kept_back(row: Uuid, wait: Duration) {
    tracing::warn!(target: MODULE_NAME, row = %*row, retry_in_secs = wait.as_secs(), "a line's session has no name yet; the line is asked for again");
}

fn log_unreadable(kind: &str) {
    tracing::warn!(target: MODULE_NAME, kind, "lines of this kind are not of the form it has: they give no facts and are counted, not asked for again");
}
