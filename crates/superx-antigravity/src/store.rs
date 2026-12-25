//! Every call the adapter makes to the database, and no other (spec step
//! 6): one method for each, which [`Kernel`] implements by the kernel's
//! public verb named in its doc. The pass, the loop and status reach the
//! database through [`Store`] and through nothing else, so a test wraps it
//! to count, fail or hold any call.
//!
//! What each call costs, as step 6 states it:
//! - once, when `run` starts: [`Store::register`], the `mark_*` calls,
//!   [`Store::ensure_agent`], [`Store::ensure_cursor_type`] (the kernel's
//!   own lookups by name, once);
//! - every pass: [`Store::parameter`] for each parameter and
//!   [`Store::switch`], each at most two reads by an index;
//! - the first sight of a transcript: [`Store::ensure_session`] (one lookup
//!   by name) and [`Store::latest_cursor`] (one read by an index);
//! - new lines: [`Store::message`] or [`Store::event`] for each, then
//!   [`Store::cursor`], one CREATE each;
//! - status, never in the loop: [`Store::find_module`] and
//!   [`Store::find_session`], each a lookup by name.

use async_trait::async_trait;
use superx_kernel::capture::{AgentAdapter, DiscoveredSource, SourceRef};
use superx_kernel::types::{Object, RecordId, Value};
use superx_kernel::{Cursor, Kernel, KernelError, NewMessage, NodeKind, Result};

use crate::{registry, ADAPTER_NAME, AGENT_NAME, CURSOR_CATEGORY, CURSOR_DESCRIPTION, CURSOR_TYPE};

/// The attribute the operator's on/off switch is written in.
pub const SWITCH: &str = "attr_module_status";
/// The entity type of a session, as the kernel's capture names it.
const SESSION_TYPE: &str = "node_session";
/// The attribute a session's name is in, as the kernel's capture names it.
const SESSION_DESCRIPTOR: &str = "attr_session_descriptor";

/// Every call to the database.
#[async_trait]
pub trait Store: Send + Sync {
    /// `register_module`: the adapter's registry entity, made or found.
    async fn register(&self) -> Result<RecordId>;
    /// `mark_starting`.
    async fn mark_starting(&self) -> Result<()>;
    /// `mark_active`, with the startup time.
    async fn mark_active(&self, startup_ms: u64) -> Result<()>;
    /// `mark_failed`, with why.
    async fn mark_failed(&self, why: &str) -> Result<()>;
    /// `mark_disabled`.
    async fn mark_disabled(&self) -> Result<()>;
    /// `ensure_agent`: the agent entity, made or found.
    async fn ensure_agent(&self) -> Result<RecordId>;
    /// `ensure_cursor_type`.
    async fn ensure_cursor_type(&self) -> Result<()>;
    /// `get_parameter` on the registry entity.
    async fn parameter(&self, entity: &RecordId, name: &str) -> Result<Option<Value>>;
    /// `current_state(entity, "attr_module_status")`: the on/off switch.
    async fn switch(&self, entity: &RecordId) -> Result<Option<Value>>;
    /// `ensure_session`: the session of one conversation, made or found.
    async fn ensure_session(
        &self,
        agent: &RecordId,
        conversation: &str,
        locator: &str,
    ) -> Result<RecordId>;
    /// `latest_cursor` of a session.
    async fn latest_cursor(&self, session: &RecordId) -> Result<Option<Cursor>>;
    /// `log_message_line`: one message, with the line's text whole.
    async fn message(&self, message: NewMessage, raw_text: String) -> Result<()>;
    /// `log_telemetry_for_agent`: one event about a subject.
    async fn event(
        &self,
        event: &str,
        payload: Object,
        subject: &RecordId,
        agent: &RecordId,
    ) -> Result<()>;
    /// `write_cursor`: one cursor of a session's transcript.
    async fn cursor(
        &self,
        session: &RecordId,
        last_processed: String,
        metadata: Object,
    ) -> Result<()>;
    /// `find_module_by_name`, for status only.
    async fn find_module(&self) -> Result<Option<RecordId>>;
    /// `find_entity_by_name` of a session, for status only.
    async fn find_session(&self, name: &str) -> Result<Option<RecordId>>;
}

/// The adapter's two names, as `ensure_agent` takes them. It is never placed
/// in the kernel's `ADAPTERS`; nothing calls its discover or poll.
struct Identity;

#[async_trait]
impl AgentAdapter for Identity {
    fn name(&self) -> &'static str {
        ADAPTER_NAME
    }

    fn agent_name(&self) -> &'static str {
        AGENT_NAME
    }

    async fn discover(&self, _kernel: &Kernel) -> Result<Vec<DiscoveredSource>> {
        Ok(Vec::new())
    }

    async fn poll(&self, _kernel: &Kernel, _source: &SourceRef) -> Result<u64> {
        Ok(0)
    }
}

/// A lookup that finds nothing because the instance defines no such type
/// yet (before its first boot) is an absence, not an error.
fn absent_when_undefined(found: Result<Option<RecordId>>) -> Result<Option<RecordId>> {
    match found {
        Err(KernelError::NotFound(_)) => Ok(None),
        other @ (Ok(_) | Err(_)) => other,
    }
}

#[async_trait]
impl Store for Kernel {
    async fn register(&self) -> Result<RecordId> {
        self.register_module(&registry::descriptor()).await
    }

    async fn mark_starting(&self) -> Result<()> {
        Kernel::mark_starting(self, NodeKind::Adapter, ADAPTER_NAME).await
    }

    async fn mark_active(&self, startup_ms: u64) -> Result<()> {
        Kernel::mark_active(self, NodeKind::Adapter, ADAPTER_NAME, startup_ms).await
    }

    async fn mark_failed(&self, why: &str) -> Result<()> {
        Kernel::mark_failed(self, NodeKind::Adapter, ADAPTER_NAME, why, "startup").await
    }

    async fn mark_disabled(&self) -> Result<()> {
        Kernel::mark_disabled(self, NodeKind::Adapter, ADAPTER_NAME).await
    }

    async fn ensure_agent(&self) -> Result<RecordId> {
        superx_kernel::capture::ensure_agent(self, &Identity).await
    }

    async fn ensure_cursor_type(&self) -> Result<()> {
        Kernel::ensure_cursor_type(self, CURSOR_TYPE, CURSOR_CATEGORY, CURSOR_DESCRIPTION)
            .await
            .map(drop)
    }

    async fn parameter(&self, entity: &RecordId, name: &str) -> Result<Option<Value>> {
        self.get_parameter(entity.clone(), name).await
    }

    async fn switch(&self, entity: &RecordId) -> Result<Option<Value>> {
        self.current_state(entity.clone(), SWITCH).await
    }

    async fn ensure_session(
        &self,
        agent: &RecordId,
        conversation: &str,
        locator: &str,
    ) -> Result<RecordId> {
        superx_kernel::capture::ensure_session(self, agent, AGENT_NAME, conversation, locator).await
    }

    async fn latest_cursor(&self, session: &RecordId) -> Result<Option<Cursor>> {
        Kernel::latest_cursor(self, session.clone(), CURSOR_TYPE).await
    }

    async fn message(&self, message: NewMessage, raw_text: String) -> Result<()> {
        self.log_message_line(message, Some(raw_text))
            .await
            .map(drop)
    }

    async fn event(
        &self,
        event: &str,
        payload: Object,
        subject: &RecordId,
        agent: &RecordId,
    ) -> Result<()> {
        self.log_telemetry_for_agent(
            event,
            Value::Object(payload),
            Some(subject.clone()),
            Some(agent.clone()),
        )
        .await
        .map(drop)
    }

    async fn cursor(
        &self,
        session: &RecordId,
        last_processed: String,
        metadata: Object,
    ) -> Result<()> {
        self.write_cursor(
            session.clone(),
            CURSOR_TYPE,
            Some(last_processed),
            Some(metadata),
        )
        .await
        .map(drop)
    }

    async fn find_module(&self) -> Result<Option<RecordId>> {
        absent_when_undefined(
            // once: status alone asks, a command the operator runs, never the loop.
            self.find_module_by_name(NodeKind::Adapter, ADAPTER_NAME)
                .await,
        )
    }

    async fn find_session(&self, name: &str) -> Result<Option<RecordId>> {
        absent_when_undefined(
            // once: status alone asks, once for each transcript it shows, never the loop.
            self.find_entity_by_name(SESSION_TYPE, SESSION_DESCRIPTOR, name)
                .await,
        )
    }
}
