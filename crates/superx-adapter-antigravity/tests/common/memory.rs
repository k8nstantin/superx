//! A store of the tests' own (spec step 14): the trait of step 6 in memory,
//! with no engine. A test that lets time pass runs on tokio's paused clock
//! against this one: the in-memory engine runs timers of its own, which a
//! paused clock fires. It keeps what was written, and answers a session by
//! its name, a session's newest cursor, and the parameters and the switch
//! as the test set them.

use std::collections::BTreeMap;
use std::sync::Mutex;

use async_trait::async_trait;
use superx_adapter_antigravity::store::Store;
use superx_adapter_antigravity::AGENT_NAME;
use superx_kernel::types::{Object, RecordId, Uuid, Value};
use superx_kernel::{Cursor, NewMessage, Result};

fn id(table: &str) -> RecordId {
    RecordId::new(table, Uuid::new_v7())
}

#[derive(Default)]
struct Kept {
    parameters: BTreeMap<String, Value>,
    sessions: BTreeMap<String, RecordId>,
    cursors: Vec<Cursor>,
    messages: Vec<(RecordId, String)>,
    events: Vec<(String, Object)>,
    disabled: u64,
}

/// The store in memory.
pub struct Memory {
    entity: RecordId,
    agent: RecordId,
    cursor_type: RecordId,
    kept: Mutex<Kept>,
}

impl Memory {
    pub fn new() -> Self {
        Self {
            entity: id("entity"),
            agent: id("entity"),
            cursor_type: id("cursor_type"),
            kept: Mutex::new(Kept::default()),
        }
    }

    /// A parameter set, as the operator sets one.
    pub fn set(&self, name: &str, value: Value) {
        let mut kept = self.kept.lock().expect("kept");
        kept.parameters.insert(name.to_string(), value);
    }

    /// The raw_text of a conversation's messages, in the order written.
    pub fn texts(&self, conversation: &str) -> Vec<String> {
        let kept = self.kept.lock().expect("kept");
        let Some(session) = kept.sessions.get(&format!("{AGENT_NAME}/{conversation}")) else {
            return Vec::new();
        };
        kept.messages
            .iter()
            .filter(|(s, _)| s == session)
            .map(|(_, text)| text.clone())
            .collect()
    }

    /// The payloads of the events named `event`, in the order written.
    pub fn events(&self, event: &str) -> Vec<Object> {
        let kept = self.kept.lock().expect("kept");
        kept.events
            .iter()
            .filter(|(name, _)| name == event)
            .map(|(_, payload)| payload.clone())
            .collect()
    }

    /// The newest cursor of a conversation's session.
    pub fn newest_cursor(&self, conversation: &str) -> Option<Cursor> {
        let kept = self.kept.lock().expect("kept");
        let session = kept.sessions.get(&format!("{AGENT_NAME}/{conversation}"))?;
        kept.cursors
            .iter()
            .rev()
            .find(|c| &c.subject == session)
            .cloned()
    }

    /// How often the registry was told the adapter stopped.
    pub fn disabled(&self) -> u64 {
        self.kept.lock().expect("kept").disabled
    }
}

#[async_trait]
impl Store for Memory {
    async fn register(&self) -> Result<RecordId> {
        Ok(self.entity.clone())
    }

    async fn mark_starting(&self) -> Result<()> {
        Ok(())
    }

    async fn mark_active(&self, _startup_ms: u64) -> Result<()> {
        Ok(())
    }

    async fn mark_failed(&self, _why: &str) -> Result<()> {
        Ok(())
    }

    async fn mark_disabled(&self) -> Result<()> {
        self.kept.lock().expect("kept").disabled += 1;
        Ok(())
    }

    async fn ensure_agent(&self) -> Result<RecordId> {
        Ok(self.agent.clone())
    }

    async fn ensure_cursor_type(&self) -> Result<()> {
        Ok(())
    }

    async fn parameter(&self, _entity: &RecordId, name: &str) -> Result<Option<Value>> {
        Ok(self
            .kept
            .lock()
            .expect("kept")
            .parameters
            .get(name)
            .cloned())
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
        let mut kept = self.kept.lock().expect("kept");
        let session = kept
            .sessions
            .entry(format!("{AGENT_NAME}/{conversation}"))
            .or_insert_with(|| id("entity"));
        Ok(session.clone())
    }

    async fn latest_cursor(&self, session: &RecordId) -> Result<Option<Cursor>> {
        let kept = self.kept.lock().expect("kept");
        Ok(kept
            .cursors
            .iter()
            .rev()
            .find(|c| &c.subject == session)
            .cloned())
    }

    async fn message(&self, message: NewMessage, raw_text: String) -> Result<()> {
        let mut kept = self.kept.lock().expect("kept");
        kept.messages.push((message.session, raw_text));
        Ok(())
    }

    async fn event(
        &self,
        event: &str,
        payload: Object,
        _subject: &RecordId,
        _agent: &RecordId,
    ) -> Result<()> {
        let mut kept = self.kept.lock().expect("kept");
        kept.events.push((event.to_string(), payload));
        Ok(())
    }

    async fn cursor(
        &self,
        session: &RecordId,
        last_processed: String,
        metadata: Object,
    ) -> Result<()> {
        let mut kept = self.kept.lock().expect("kept");
        kept.cursors.push(Cursor {
            id: id("cursor"),
            subject: session.clone(),
            cursor_type: self.cursor_type.clone(),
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
        Ok(self.kept.lock().expect("kept").sessions.get(name).cloned())
    }
}
