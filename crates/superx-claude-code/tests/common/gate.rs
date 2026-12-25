//! A seam in front of the database, the engine's or the tests' own: it names
//! every call in the order made, and fails, holds or loses the ones a test
//! says.

use std::collections::{HashMap, VecDeque};
use std::future::{pending, Future};
use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use superx_jeffe::value::{Error, Object, RecordId, Uuid, Value};
use superx_jeffe::{
    Answer, Call, Failure, ModuleRecord, NameRow, Position, Rows, StateRow, Substrate, Table,
    TypeRow,
};
use tokio::sync::{watch, Notify};

/// What the gate does with a call.
#[derive(Clone)]
pub enum Act {
    /// It lets it through.
    Pass,
    /// It is not made; the database refuses it for good.
    Refuse,
    /// It is not made; another write came first.
    Conflict,
    /// It is not made, and never answered.
    Hold,
    /// It is made, and its answer never comes.
    HoldAnswer,
    /// It is not made, and the connection goes.
    Lose,
    /// It is made, and the connection goes before its answer.
    LoseAnswer,
    /// This is done, then the call is made.
    First(Arc<dyn Fn() + Send + Sync>),
    /// The stop is sent, then the call is made.
    Stop(watch::Sender<bool>),
    /// The stop is sent, and this call is never answered.
    StopAndHold(watch::Sender<bool>),
    /// The stop is sent, then neither this call nor any after it is answered.
    StopAndHoldAll(watch::Sender<bool>),
}

#[derive(Default)]
struct State {
    acts: HashMap<Call, VecDeque<Act>>,
    always: HashMap<Call, Act>,
    /// At this call from here on, of any name, counted from 1.
    of_any: Option<(usize, Act)>,
    /// A write with a message or a side file that holds one of these is refused.
    refused_texts: Vec<String>,
    made: Vec<Call>,
    holds_all: bool,
}

#[derive(Clone)]
pub struct Gate {
    inner: Arc<dyn Substrate>,
    state: Arc<Mutex<State>>,
    /// Told when a call is held.
    held: Arc<Notify>,
}

fn refused() -> Failure {
    Failure::Refused(Box::new(Error::internal("the gate refuses it".into())))
}

fn lost() -> Failure {
    Failure::Lost(Box::new(Error::connection("the gate cuts it".into(), None)))
}

impl Gate {
    pub fn before(inner: Arc<dyn Substrate>) -> Self {
        Self {
            inner,
            state: Arc::default(),
            held: Arc::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("the gate's state")
    }

    /// What to do with the next calls of this name, one after the other.
    pub fn next(&self, call: Call, acts: impl IntoIterator<Item = Act>) {
        self.state().acts.entry(call).or_default().extend(acts);
    }

    /// `act` at the `nth` call of this name from here on, counted from 1.
    pub fn at(&self, call: Call, nth: usize, act: Act) {
        self.next(call, vec![Act::Pass; nth - 1]);
        self.next(call, [act]);
    }

    /// `act` at every call of this name, until [`Gate::forget`].
    pub fn always(&self, call: Call, act: Act) {
        self.state().always.insert(call, act);
    }

    /// `act` at the `nth` call from here on, whatever its name, counted from 1.
    pub fn at_any(&self, nth: usize, act: Act) {
        self.state().of_any = Some((nth, act));
    }

    /// Until a call is held.
    pub async fn holds(&self) {
        self.held.notified().await;
    }

    /// Refuses every write with a message or a side file that holds `text`, until
    /// [`Gate::forget`].
    pub fn refuse_text(&self, text: &str) {
        self.state().refused_texts.push(text.to_string());
    }

    /// Lets every call to come through again.
    pub fn forget(&self) {
        let mut state = self.state();
        state.acts.clear();
        state.always.clear();
        state.of_any = None;
        state.refused_texts.clear();
        state.holds_all = false;
    }

    /// The calls made since this was last asked, in order.
    pub fn made(&self) -> Vec<Call> {
        std::mem::take(&mut self.state().made)
    }

    /// Whether a call of this name was made since that was last asked.
    pub fn has_made(&self, call: Call) -> bool {
        self.state().made.contains(&call)
    }

    fn act(&self, call: Call) -> Act {
        let mut state = self.state();
        state.made.push(call);
        if state.holds_all {
            return Act::Hold;
        }
        if let Some((nth, act)) = state.of_any.take() {
            if nth == 1 {
                return act;
            }
            state.of_any = Some((nth - 1, act));
        }
        let next = state.acts.get_mut(&call).and_then(VecDeque::pop_front);
        next.or_else(|| state.always.get(&call).cloned())
            .unwrap_or(Act::Pass)
    }

    async fn pass<T>(&self, call: Call, real: impl Future<Output = Answer<T>> + Send) -> Answer<T> {
        match self.act(call) {
            Act::Pass => real.await,
            Act::Refuse => Err(refused()),
            Act::Conflict => Err(Failure::Conflict),
            Act::Hold => {
                self.held.notify_one();
                pending().await
            }
            Act::HoldAnswer => {
                assert!(real.await.is_ok(), "the call whose answer is held was done");
                self.held.notify_one();
                pending().await
            }
            Act::Lose => Err(lost()),
            Act::LoseAnswer => {
                assert!(real.await.is_ok(), "the call whose answer is lost was done");
                Err(lost())
            }
            Act::First(first) => {
                first();
                real.await
            }
            Act::Stop(stop) => {
                stop.send_replace(true);
                let answer = real.await;
                tokio::task::yield_now().await; // no database answers at once
                answer
            }
            Act::StopAndHold(stop) => {
                stop.send_replace(true);
                pending().await
            }
            Act::StopAndHoldAll(stop) => {
                self.state().holds_all = true;
                stop.send_replace(true);
                pending().await
            }
        }
    }

    fn refuses(&self, rows: &Rows) -> bool {
        let state = self.state();
        let is_refused = |text: Option<&Value>| {
            let Some(Value::String(text)) = text else {
                return false;
            };
            state.refused_texts.iter().any(|t| text.contains(t))
        };
        let of_a_side_file = |fields: &Object| match fields.get("payload") {
            Some(Value::Object(payload)) => match payload.get("line") {
                Some(Value::Object(line)) => is_refused(line.get("content")),
                _ => false,
            },
            _ => false,
        };
        let mut messages = rows.of(Table::Message).iter();
        let mut events = rows.of(Table::TelemetryStream).iter();
        messages.any(|row| is_refused(row.fields.get("raw_text")))
            || events.any(|row| of_a_side_file(&row.fields))
    }
}

#[async_trait]
impl Substrate for Gate {
    async fn connect(&self) -> Answer<Arc<dyn Substrate>> {
        let inner = self.pass(Call::Connect, self.inner.connect()).await?;
        Ok(Arc::new(Self {
            inner,
            state: Arc::clone(&self.state),
            held: Arc::clone(&self.held),
        }))
    }
    async fn types(&self, from: Uuid, limit: u32) -> Answer<Vec<TypeRow>> {
        self.pass(Call::Types, self.inner.types(from, limit)).await
    }
    async fn types_named(&self, uids: Vec<String>) -> Answer<Vec<TypeRow>> {
        self.pass(Call::TypesNamed, self.inner.types_named(uids))
            .await
    }
    async fn cursor_type(&self, uid: String) -> Answer<Option<RecordId>> {
        self.pass(Call::CursorType, self.inner.cursor_type(uid))
            .await
    }
    async fn names(&self, from: Uuid, limit: u32) -> Answer<Vec<NameRow>> {
        self.pass(Call::Names, self.inner.names(from, limit)).await
    }
    async fn values(
        &self,
        target: RecordId,
        attributes: Vec<RecordId>,
    ) -> Answer<Vec<Option<StateRow>>> {
        self.pass(Call::Values, self.inner.values(target, attributes))
            .await
    }
    async fn positions(
        &self,
        cursor_type: RecordId,
        sessions: Vec<RecordId>,
    ) -> Answer<Vec<Option<Position>>> {
        self.pass(Call::Positions, self.inner.positions(cursor_type, sessions))
            .await
    }
    async fn module_record(&self, uid: String) -> Answer<Option<ModuleRecord>> {
        self.pass(Call::ModuleRecord, self.inner.module_record(uid))
            .await
    }
    async fn write(&self, rows: Rows) -> Answer<()> {
        let is_refused = self.refuses(&rows);
        let writing = async {
            if is_refused {
                return Err(refused());
            }
            self.inner.write(rows).await
        };
        self.pass(Call::Write, writing).await
    }
    async fn ledger(&self, row: ModuleRecord) -> Answer<()> {
        self.pass(Call::Ledger, self.inner.ledger(row)).await
    }
}
