//! A store of the tests' own, in memory, with no engine behind it: for the
//! tests that let time pass on tokio's paused clock, which an engine's own
//! timers do not stand. It keeps what is written, and answers a session by
//! its name, a session's newest cursor, and the parameters and the switch as
//! the test set them.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use async_trait::async_trait;
use superx_adapter_antigravity::follow::{saved, Saved};
use superx_adapter_antigravity::session_name;
use superx_adapter_antigravity::store::Store;
use superx_kernel::types::{Object, RecordId, Uuid, Value};
use superx_kernel::{Cursor, NewMessage, Result};

/// What was written, and what the test set.
#[derive(Default)]
struct Kept {
    parameters: BTreeMap<String, Value>,
    sessions: BTreeMap<String, RecordId>,
    /// In the order written: the session's, and what it holds.
    cursors: Vec<Cursor>,
    messages: Vec<(RecordId, String)>,
    events: Vec<(String, Object)>,
    states: Vec<&'static str>,
}

/// The store in memory.
pub struct Mem {
    entity: RecordId,
    agent: RecordId,
    kept: Mutex<Kept>,
}

fn new_id() -> RecordId {
    RecordId::new("entity", Uuid::new_v7())
}

impl Mem {
    pub fn new() -> Self {
        Self {
            entity: new_id(),
            agent: new_id(),
            kept: Mutex::new(Kept::default()),
        }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().expect("kept")
    }

    /// A parameter set, as the operator sets one.
    pub fn set(&self, name: &str, value: Value) {
        self.kept().parameters.insert(name.to_string(), value);
    }

    fn session(&self, conversation: &str) -> RecordId {
        let name = session_name(conversation);
        let session = self.kept().sessions.get(&name).cloned();
        session.expect("the session exists")
    }

    /// The text of each of `conversation`'s messages, in the order written.
    pub fn texts(&self, conversation: &str) -> Vec<String> {
        let session = self.session(conversation);
        let kept = self.kept();
        let of_it = kept.messages.iter().filter(|(s, _)| *s == session);
        of_it.map(|(_, text)| text.clone()).collect()
    }

    /// What `conversation`'s newest cursor says.
    pub fn cursor(&self, conversation: &str) -> Saved {
        let session = self.session(conversation);
        let kept = self.kept();
        let newest = kept.cursors.iter().rev().find(|c| c.subject == session);
        saved(newest.expect("a cursor")).expect("a cursor the adapter wrote")
    }

    /// The payloads of the events named `event`, in the order written.
    pub fn events(&self, event: &str) -> Vec<Object> {
        let kept = self.kept();
        let named = kept.events.iter().filter(|(name, _)| name == event);
        named.map(|(_, payload)| payload.clone()).collect()
    }

    /// The lifecycle's states, in the order written.
    pub fn states(&self) -> Vec<&'static str> {
        self.kept().states.clone()
    }
}

#[async_trait]
impl Store for Mem {
    async fn register(&self) -> Result<RecordId> {
        Ok(self.entity.clone())
    }

    async fn mark_starting(&self) -> Result<()> {
        self.kept().states.push("starting");
        Ok(())
    }

    async fn mark_active(&self, _startup_ms: u64) -> Result<()> {
        self.kept().states.push("active");
        Ok(())
    }

    async fn mark_failed(&self, _why: &str) -> Result<()> {
        self.kept().states.push("failed");
        Ok(())
    }

    async fn mark_disabled(&self) -> Result<()> {
        self.kept().states.push("disabled");
        Ok(())
    }

    async fn ensure_agent(&self) -> Result<RecordId> {
        Ok(self.agent.clone())
    }

    async fn ensure_cursor_type(&self) -> Result<()> {
        Ok(())
    }

    async fn parameter(&self, _entity: &RecordId, name: &str) -> Result<Option<Value>> {
        Ok(self.kept().parameters.get(name).cloned())
    }

    async fn switch(&self, _entity: &RecordId) -> Result<Option<Value>> {
        Ok(None)
    }

    async fn ensure_session(
        &self,
        _agent: &RecordId,
        conversation: &str,
        _locator: &str,
    ) -> Result<RecordId> {
        let mut kept = self.kept();
        let session = kept.sessions.entry(session_name(conversation));
        Ok(session.or_insert_with(new_id).clone())
    }

    async fn latest_cursor(&self, session: &RecordId) -> Result<Option<Cursor>> {
        let kept = self.kept();
        let newest = kept.cursors.iter().rev().find(|c| c.subject == *session);
        Ok(newest.cloned())
    }

    async fn message(&self, message: NewMessage, raw_text: String) -> Result<()> {
        self.kept().messages.push((message.session, raw_text));
        Ok(())
    }

    async fn event(
        &self,
        event: &str,
        payload: Object,
        _subject: &RecordId,
        _agent: &RecordId,
    ) -> Result<()> {
        self.kept().events.push((event.to_string(), payload));
        Ok(())
    }

    async fn cursor(
        &self,
        session: &RecordId,
        last_processed: String,
        metadata: Object,
    ) -> Result<()> {
        self.kept().cursors.push(Cursor {
            id: new_id(),
            subject: session.clone(),
            cursor_type: new_id(),
            last_processed: Some(last_processed),
            metadata: Some(metadata),
            valid_from: chrono::DateTime::UNIX_EPOCH,
        });
        Ok(())
    }

    async fn find_module(&self) -> Result<Option<RecordId>> {
        Ok(Some(self.entity.clone()))
    }

    async fn find_session(&self, name: &str) -> Result<Option<RecordId>> {
        Ok(self.kept().sessions.get(name).cloned())
    }
}
