//! Names: which entity holds each.
//!
//! No index serves a name, so the names are read once, at the start, and held
//! by one owner. Making an agent or a session needs the owner's exclusive
//! borrow, so two tasks of one process cannot make one name at once; that no
//! second copy of a program runs is its lock file's to see to.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use surrealdb::types::{Object, RecordId, Uuid, Value};

use crate::error::{Call, Failure, Result};
use crate::kernel::Kernel;
use crate::registry::{lifecycle_payload, ModuleDescriptor};
use crate::rows::{object, text, Draft, NewEvent};
use crate::substrate::NameRow;
use crate::types::{
    AGENT_DESCRIPTOR, LIFECYCLE_STATE, MODULE_DESCRIPTOR, MODULE_STATUS, NODE_AGENT, NODE_SESSION,
    SESSION_DESCRIPTOR,
};

/// The two names of an adapter's agent.
#[derive(Debug, Clone, Copy)]
pub struct AgentNames {
    /// The agent's own name.
    pub agent: &'static str,
    /// The name of the adapter that captures it.
    pub adapter: &'static str,
}

/// A session, as its adapter knows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionName {
    /// The agent's own key for it.
    pub key: String,
    /// Where its transcript is.
    pub locator: String,
}

/// What a name is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Module,
    Agent,
    Session,
}

/// The names of one module, of one agent and of that agent's sessions, each
/// with its entity.
#[derive(Debug)]
pub struct Directory {
    module: ModuleDescriptor,
    agent: AgentNames,
    held: HashMap<(Kind, String), RecordId>,
    /// Entities sent and not known to be written: sent again, as they are,
    /// before any other is made.
    unsure: Vec<NewEntity>,
}

/// An entity to be made: its id, kept from the first try on, and what is
/// written with it.
#[derive(Debug, Clone)]
struct NewEntity {
    kind: Kind,
    name: String,
    key: Uuid,
    node: &'static str,
    states: Vec<(&'static str, Object)>,
    /// The event that says it was found, but for its subject.
    event: Option<(&'static str, Object, EventAgent)>,
}

/// The agent an event concerns.
#[derive(Debug, Clone)]
enum EventAgent {
    /// The new entity is the agent.
    Itself,
    /// An agent that is there.
    Other(RecordId),
}

impl NewEntity {
    /// The rows it takes: its own, what is said of it, and its event.
    fn rows(&self) -> usize {
        self.states.len() + 1 + usize::from(self.event.is_some())
    }
}

impl Directory {
    /// Reads the names: the whole state ledger, in pages, once for a program.
    /// The types must be there ([`Kernel::seed_types`]). About 150 bytes are
    /// held for each session of the agent; the names of other agents are let
    /// go.
    ///
    /// # Errors
    ///
    /// [`crate::KernelError::Call`] when a page cannot be read;
    /// [`crate::KernelError::UnknownType`] when the types were not seeded.
    pub async fn load(
        kernel: &Kernel,
        module: ModuleDescriptor,
        agent: AgentNames,
    ) -> Result<Self> {
        let mut newest = Newest {
            kinds: HashMap::from([
                (kernel.type_id(MODULE_DESCRIPTOR).await?, Kind::Module),
                (kernel.type_id(AGENT_DESCRIPTOR).await?, Kind::Agent),
                (kernel.type_id(SESSION_DESCRIPTOR).await?, Kind::Session),
            ]),
            of: HashMap::new(),
        };
        kernel
            .walk(
                Call::Names,
                |from, limit| kernel.substrate.names(from, limit),
                |row: &NameRow| &row.id,
                |row| newest.see(row),
            )
            .await?;
        let (held, shared) = newest.holders(&module, &agent);
        if shared > 0 {
            tracing::warn!(
                names = shared,
                "names held by more than one entity; the one named last is used for each"
            );
        }
        Ok(Self {
            module,
            agent,
            held,
            unsure: Vec::new(),
        })
    }

    /// The program's entity, made when it is new (switched on, lifecycle
    /// `enabled`), with the descriptor written every time, in one write. Then
    /// a row of the module ledger, whose failure is logged and stops nothing.
    /// Three calls.
    ///
    /// # Errors
    ///
    /// [`crate::KernelError::Call`] when the entity or its descriptor is not
    /// written. Asked again, what may have been written is sent again first.
    pub async fn register(&mut self, kernel: &Kernel) -> Result<RecordId> {
        self.settle(kernel).await?;
        let module = self.module;
        let name = (Kind::Module, module.name.to_string());
        let id = if let Some(id) = self.held.get(&name).cloned() {
            let attribute = kernel.type_id(MODULE_DESCRIPTOR).await?;
            let mut draft = kernel.draft();
            draft.state(&id, &attribute, module.payload());
            kernel.send(draft.into_rows(), module.name).await?;
            id
        } else {
            self.unsure = vec![new_module(kernel, &module)];
            self.settle(kernel).await?;
            self.entity(&name)?
        };
        kernel.record_registration(&module, &id).await;
        Ok(id)
    }

    /// The agent's entity, made when it is new with its descriptor and its
    /// event. No call when it is held.
    ///
    /// # Errors
    ///
    /// [`crate::KernelError::Call`] when it is not written. Asked again, what
    /// may have been written is sent again first.
    pub async fn agent(&mut self, kernel: &Kernel) -> Result<RecordId> {
        self.settle(kernel).await?;
        let name = (Kind::Agent, self.agent.agent.to_string());
        if !self.held.contains_key(&name) {
            self.unsure = vec![new_agent(kernel, &self.agent)];
            self.settle(kernel).await?;
        }
        self.entity(&name)
    }

    /// The entities of the sessions, in the order asked. Those not held are
    /// made, each with its descriptor and its event, in one write for as many
    /// as a batch has rows for. No call when all are held.
    ///
    /// # Errors
    ///
    /// [`crate::KernelError::Call`] when one is not written. Asked again, for
    /// any name, what may have been written is sent again first.
    pub async fn sessions(
        &mut self,
        kernel: &Kernel,
        sessions: &[SessionName],
    ) -> Result<Vec<RecordId>> {
        let agent = self.agent(kernel).await?;
        let names: Vec<(Kind, String)> = sessions
            .iter()
            .map(|session| (Kind::Session, self.session_name(&session.key)))
            .collect();
        let mut seen = HashSet::new();
        let new: Vec<NewEntity> = sessions
            .iter()
            .zip(&names)
            .filter(|(_, name)| !self.held.contains_key(*name) && seen.insert(*name))
            .map(|(session, (_, name))| new_session(kernel, session, name, &agent))
            .collect();
        let rows_each = new.first().map_or(1, NewEntity::rows);
        for part in new.chunks((kernel.limits.batch_rows / rows_each).max(1)) {
            self.unsure = part.to_vec();
            self.settle(kernel).await?;
        }
        names.iter().map(|name| self.entity(name)).collect()
    }

    /// A session's full name: the agent's, then its own key.
    fn session_name(&self, key: &str) -> String {
        format!("{}/{key}", self.agent.agent)
    }

    fn entity(&self, name: &(Kind, String)) -> Result<RecordId> {
        self.held
            .get(name)
            .cloned()
            .ok_or_else(|| crate::KernelError::WrongShape {
                on: name.1.clone(),
                expected: "a name with its entity",
            })
    }

    /// Sends what is not known to be written until it is known, one try each
    /// time it is asked. What can never be written is let go with its error;
    /// everything else stays to be sent again as it is.
    async fn settle(&mut self, kernel: &Kernel) -> Result<()> {
        if self.unsure.is_empty() {
            return Ok(());
        }
        let written = write_entities(kernel, &self.unsure).await;
        match &written {
            Ok(()) => {
                for new in self.unsure.drain(..) {
                    self.held
                        .insert((new.kind, new.name), RecordId::new("entity", new.key));
                }
            }
            Err(error) if error.failure().is_none_or(Failure::is_final) => self.unsure.clear(),
            Err(_) => {}
        }
        written
    }
}

/// Writes the entities, each with all that belongs to it, whole or not at all.
async fn write_entities(kernel: &Kernel, new: &[NewEntity]) -> Result<()> {
    let mut draft = kernel.draft();
    let mut keys = Vec::with_capacity(new.len());
    for entity in new {
        keys.push(draw(kernel, &mut draft, entity).await?);
    }
    let on = match new {
        [one] => one.name.clone(),
        more => format!("{} new names", more.len()),
    };
    kernel
        .send_keyed(draft.into_rows(), &keys, &on)
        .await
        .map(drop)
}

/// The rows of one new entity.
async fn draw(kernel: &Kernel, draft: &mut Draft<'_>, new: &NewEntity) -> Result<RecordId> {
    let id = draft.entity(new.key, &kernel.type_id(new.node).await?);
    for (attribute, payload) in &new.states {
        draft.state(&id, &kernel.type_id(attribute).await?, payload.clone());
    }
    if let Some((event, payload, agent)) = &new.event {
        let agent = match agent {
            EventAgent::Itself => id.clone(),
            EventAgent::Other(agent) => agent.clone(),
        };
        draft.event(&NewEvent {
            event: (*event).to_string(),
            payload: payload.clone(),
            subject: Some(id.clone()),
            agent: Some(agent),
        });
    }
    Ok(id)
}

fn new_module(kernel: &Kernel, module: &ModuleDescriptor) -> NewEntity {
    NewEntity {
        kind: Kind::Module,
        name: module.name.to_string(),
        key: kernel.new_key(),
        node: module.kind.node(),
        states: vec![
            (MODULE_STATUS, object([("value", text("enabled"))])),
            (LIFECYCLE_STATE, lifecycle_payload("enabled", Vec::new())),
            (MODULE_DESCRIPTOR, module.payload()),
        ],
        event: None,
    }
}

fn new_agent(kernel: &Kernel, names: &AgentNames) -> NewEntity {
    NewEntity {
        kind: Kind::Agent,
        name: names.agent.to_string(),
        key: kernel.new_key(),
        node: NODE_AGENT,
        states: vec![(
            AGENT_DESCRIPTOR,
            object([
                ("name", text(names.agent)),
                ("adapter", text(names.adapter)),
            ]),
        )],
        event: Some((
            "agent_discovered",
            object([("agent", text(names.agent))]),
            EventAgent::Itself,
        )),
    }
}

fn new_session(kernel: &Kernel, session: &SessionName, name: &str, agent: &RecordId) -> NewEntity {
    let descriptor = object([
        ("name", text(name)),
        ("session", text(&session.key)),
        ("locator", text(&session.locator)),
    ]);
    let said = object([("session", text(&session.key)), ("name", text(name))]);
    NewEntity {
        kind: Kind::Session,
        name: name.to_string(),
        key: kernel.new_key(),
        node: NODE_SESSION,
        states: vec![(SESSION_DESCRIPTOR, descriptor)],
        event: Some(("session_discovered", said, EventAgent::Other(agent.clone()))),
    }
}

/// The newest descriptor of every entity, while the ledger is read.
struct Newest {
    /// The attributes that hold a name.
    kinds: HashMap<RecordId, Kind>,
    of: HashMap<(Kind, RecordId), Descriptor>,
}

struct Descriptor {
    /// When it was written; the id decides between two of one time.
    at: (DateTime<Utc>, RecordId),
    name: Option<String>,
    module_kind: Option<String>,
}

fn text_in(value: Value) -> Option<String> {
    if let Value::String(text) = value {
        Some(text)
    } else {
        None
    }
}

impl Newest {
    fn see(&mut self, row: NameRow) {
        let Some(kind) = self.kinds.get(&row.attribute) else {
            return;
        };
        let at = (row.valid_from, row.id);
        let entity = (*kind, row.target);
        if self.of.get(&entity).is_none_or(|held| held.at < at) {
            let descriptor = Descriptor {
                at,
                name: text_in(row.name),
                module_kind: text_in(row.kind),
            };
            self.of.insert(entity, descriptor);
        }
    }

    /// The names of `module`, of `agent` and of its sessions, each with the
    /// entity that holds it now, and how many of them more than one holds. Of
    /// those the one named last has it.
    fn holders(
        self,
        module: &ModuleDescriptor,
        agent: &AgentNames,
    ) -> (HashMap<(Kind, String), RecordId>, usize) {
        let sessions = format!("{}/", agent.agent);
        let is_wanted = |kind: Kind, name: &str, module_kind: Option<&str>| match kind {
            Kind::Module => name == module.name && module_kind == Some(module.kind.name()),
            Kind::Agent => name == agent.agent,
            Kind::Session => name.starts_with(&sessions),
        };
        let mut found: Vec<_> = self
            .of
            .into_iter()
            .filter_map(|((kind, entity), said)| {
                let name = said.name?;
                is_wanted(kind, &name, said.module_kind.as_deref()).then_some((
                    said.at,
                    (kind, name),
                    entity,
                ))
            })
            .collect();
        found.sort_by(|one, other| one.0.cmp(&other.0));
        let mut held = HashMap::with_capacity(found.len());
        let mut shared = HashSet::new();
        for (_, name, entity) in found {
            if held.insert(name.clone(), entity).is_some() {
                shared.insert(name);
            }
        }
        (held, shared.len())
    }
}
