//! A seam in front of the real one: it counts the calls, fails one, never
//! answers one, or does one and loses its answer.

use std::collections::{HashMap, VecDeque};
use std::future::{pending, Future};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use superx_jeffe::value::{Error, RecordId, Uuid};
use superx_jeffe::{
    Answer, Call, Failure, ModuleRecord, NameRow, Position, Rows, StateRow, Substrate, TypeRow,
};

/// Never answers. Time stands still from here, so the limit on the call is
/// reached at once; the test lets time go on after it. Not before the call:
/// standing time would run out on a real server's answer.
async fn never<T>() -> Answer<T> {
    tokio::time::pause();
    pending().await
}

/// What the gate does with a call instead of letting it through.
#[derive(Debug, Clone, Copy)]
pub enum Act {
    /// It is not made and never answered.
    Hold,
    /// It is made, and its answer never comes.
    LoseAnswer,
    /// It is not made; it fails.
    Fail,
    /// It is not made; another write came first.
    Conflict,
}

#[derive(Default)]
struct State {
    acts: HashMap<Call, VecDeque<Act>>,
    counts: HashMap<Call, usize>,
    stands_still: bool,
}

#[derive(Clone)]
pub struct Gate {
    inner: Arc<dyn Substrate>,
    state: Arc<Mutex<State>>,
}

impl Gate {
    pub fn before(inner: impl Substrate + 'static) -> Self {
        Self {
            inner: Arc::new(inner),
            state: Arc::default(),
        }
    }

    /// What to do with the next calls of this name, one after the other.
    pub fn next(&self, call: Call, acts: impl IntoIterator<Item = Act>) {
        self.state
            .lock()
            .unwrap()
            .acts
            .entry(call)
            .or_default()
            .extend(acts);
    }

    /// The calls to come are let through again.
    pub fn forget(&self) {
        self.state.lock().unwrap().acts.clear();
    }

    /// From here time goes on only while a call is with the real seam: a wait
    /// between two calls is over at once, and is still counted by the clock.
    pub fn time_stands_still(&self) {
        tokio::time::pause();
        self.state.lock().unwrap().stands_still = true;
    }

    /// The end of [`Gate::time_stands_still`].
    pub fn time_goes_on(&self) {
        self.state.lock().unwrap().stands_still = false;
        tokio::time::resume();
    }

    /// The calls made since this was last asked, those of the gate included.
    pub fn counted(&self) -> Vec<(String, usize)> {
        let mut counts: Vec<_> = self
            .state
            .lock()
            .unwrap()
            .counts
            .drain()
            .map(|(call, count)| (call.to_string(), count))
            .collect();
        counts.sort();
        counts
    }

    async fn pass<T>(&self, call: Call, real: impl Future<Output = Answer<T>> + Send) -> Answer<T> {
        let (act, stands_still) = {
            let mut state = self.state.lock().unwrap();
            *state.counts.entry(call).or_default() += 1;
            let act = state.acts.get_mut(&call).and_then(VecDeque::pop_front);
            (act, state.stands_still)
        };
        match act {
            None if stands_still => {
                tokio::time::resume();
                let answer = real.await;
                tokio::time::pause();
                answer
            }
            None => real.await,
            Some(Act::Hold) => never().await,
            Some(Act::LoseAnswer) => {
                assert!(real.await.is_ok(), "the call whose answer is lost was done");
                never().await
            }
            Some(Act::Fail) => Err(Failure::Refused(Box::new(Error::internal(
                "the gate refuses it".into(),
            )))),
            Some(Act::Conflict) => Err(Failure::Conflict),
        }
    }
}

#[async_trait]
impl Substrate for Gate {
    async fn connect(&self) -> Answer<Arc<dyn Substrate>> {
        let inner = self.pass(Call::Connect, self.inner.connect()).await?;
        Ok(Arc::new(Self {
            inner,
            state: Arc::clone(&self.state),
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
        self.pass(Call::Write, self.inner.write(rows)).await
    }
    async fn ledger(&self, row: ModuleRecord) -> Answer<()> {
        self.pass(Call::Ledger, self.inner.ledger(row)).await
    }
}
