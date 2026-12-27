//! What stands in front of every call of the tests' own database: it names
//! each in the order made, and fails or holds the ones a test says.

use std::collections::{HashMap, VecDeque};
use std::future::pending;
use std::sync::{Arc, Mutex, MutexGuard};

use superx_jeffe::value::Error;
use superx_jeffe::{Answer, Call, Failure};

/// What becomes of a call.
#[derive(Clone, Copy)]
pub enum Act {
    /// It is made.
    Pass,
    /// It is refused for good.
    Refuse,
    /// It is never answered.
    Hold,
}

#[derive(Default)]
struct State {
    next: HashMap<Call, VecDeque<Act>>,
    made: Vec<Call>,
}

#[derive(Clone, Default)]
pub struct Gate(Arc<Mutex<State>>);

pub fn refused() -> Failure {
    Failure::Refused(Box::new(Error::internal("the gate refuses it".into())))
}

impl Gate {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    /// What becomes of the next calls of this name.
    pub fn next(&self, call: Call, acts: impl IntoIterator<Item = Act>) {
        self.state().next.entry(call).or_default().extend(acts);
    }

    /// The calls made since this was last asked, in order.
    pub fn made(&self) -> Vec<Call> {
        std::mem::take(&mut self.state().made)
    }

    pub async fn pass(&self, call: Call) -> Answer<()> {
        let act = {
            let mut state = self.state();
            state.made.push(call);
            let next = state.next.get_mut(&call).and_then(VecDeque::pop_front);
            next.unwrap_or(Act::Pass)
        };
        match act {
            Act::Pass => Ok(()),
            Act::Refuse => Err(refused()),
            Act::Hold => pending().await,
        }
    }
}
