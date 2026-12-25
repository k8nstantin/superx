//! Types: held once read, made when missing.

use std::collections::{HashMap, HashSet};
use std::sync::{PoisonError, RwLock};

use surrealdb::types::RecordId;

use crate::error::{Call, KernelError, Result};
use crate::kernel::Kernel;

/// What a type is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// Entities.
    Node,
    /// Links between entities.
    Edge,
    /// What is said of an entity.
    Attribute,
}

impl Category {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Node => "node",
            Self::Edge => "edge",
            Self::Attribute => "attribute",
        }
    }
}

/// The memory tier the schema asks of a type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryTier {
    /// What the system stands on.
    Core,
    /// What it works with.
    Working,
    /// What it keeps.
    Archival,
    /// What it can call back.
    Recall,
}

impl MemoryTier {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Working => "working",
            Self::Archival => "archival",
            Self::Recall => "recall",
        }
    }
}

/// A type a program relies on.
#[derive(Debug, Clone, Copy)]
pub struct TypeSpec {
    /// Its name.
    pub uid: &'static str,
    /// What it is of.
    pub category: Category,
    /// Its memory tier.
    pub memory_tier: MemoryTier,
}

const fn node(uid: &'static str) -> TypeSpec {
    TypeSpec {
        uid,
        category: Category::Node,
        memory_tier: MemoryTier::Core,
    }
}

const fn attribute(uid: &'static str) -> TypeSpec {
    TypeSpec {
        uid,
        category: Category::Attribute,
        memory_tier: MemoryTier::Working,
    }
}

pub(crate) const NODE_AGENT: &str = "node_agent";
pub(crate) const NODE_SESSION: &str = "node_session";
pub(crate) const NODE_KERNEL_MODULE: &str = "node_kernel_module";
pub(crate) const NODE_ADAPTER: &str = "node_adapter";
pub(crate) const MODULE_DESCRIPTOR: &str = "attr_module_descriptor";
pub(crate) const MODULE_STATUS: &str = "attr_module_status";
pub(crate) const LIFECYCLE_STATE: &str = "attr_lifecycle_state";
pub(crate) const AGENT_DESCRIPTOR: &str = "attr_agent_descriptor";
pub(crate) const SESSION_DESCRIPTOR: &str = "attr_session_descriptor";

/// The types every program needs.
pub const KERNEL_TYPES: [TypeSpec; 11] = [
    node(NODE_AGENT),
    node("node_source"),
    node(NODE_SESSION),
    node(NODE_KERNEL_MODULE),
    node(NODE_ADAPTER),
    attribute(MODULE_DESCRIPTOR),
    attribute(MODULE_STATUS),
    attribute(LIFECYCLE_STATE),
    attribute(AGENT_DESCRIPTOR),
    attribute("attr_source_descriptor"),
    attribute(SESSION_DESCRIPTOR),
];

/// What an error and a log line say a write of types was on.
const THE_TYPES: &str = "the types";

/// What a cursor type is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorCategory {
    /// How far a run has come.
    Workload,
    /// How far a source was read.
    Telemetry,
}

impl CursorCategory {
    fn name(self) -> &'static str {
        match self {
            Self::Workload => "workload",
            Self::Telemetry => "telemetry",
        }
    }
}

/// A cursor type a program relies on.
#[derive(Debug, Clone, Copy)]
pub struct CursorTypeSpec {
    /// Its name.
    pub uid: &'static str,
    /// What it is for.
    pub category: CursorCategory,
    /// What it says of itself.
    pub description: &'static str,
}

/// The ids of the types read so far, by name. A type never changes, so what is
/// held stays right.
#[derive(Debug, Default)]
pub(crate) struct HeldTypes(RwLock<HashMap<String, RecordId>>);

impl HeldTypes {
    pub(crate) fn get(&self, uid: &str) -> Option<RecordId> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(uid)
            .cloned()
    }

    pub(crate) fn hold(&self, uid: String, id: RecordId) {
        self.0
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(uid, id);
    }
}

impl Kernel {
    /// Makes the kernel's types and the program's `own` where they are missing.
    ///
    /// No call when all are held; else one read and one write. When another
    /// process makes some of them at the same moment the write is refused
    /// whole, and what is still missing is read and written again: at once when
    /// fewer are missing than before; after a wait when as many are and the
    /// write lost to another. The waits grow, and all together stay inside the
    /// limit `seed_secs`.
    ///
    /// # Errors
    ///
    /// [`KernelError::Call`]: the last write's, when it left as many missing
    /// as there were and was refused for its own sake or no wait was left; or
    /// a read's.
    pub async fn seed_types(&self, own: &[TypeSpec]) -> Result<()> {
        let all: Vec<TypeSpec> = KERNEL_TYPES.iter().chain(own).copied().collect();
        let mut waits = self.waits();
        let mut missing = self.missing(&all).await?;
        while !missing.is_empty() {
            let Err(refusal) = self.make_types(&missing).await else {
                return Ok(());
            };
            let mut left = self.missing(&missing).await?;
            if left.len() >= missing.len() {
                self.wait_out(&mut waits, THE_TYPES, refusal).await?;
                left = self.missing(&left).await?;
            }
            missing = left;
        }
        Ok(())
    }

    /// The id of a cursor type, made when it is missing: one read, and a write
    /// and perhaps a read more the first time. A write that lost to another is
    /// sent again as in [`Kernel::seed_types`]. Its caller holds the id.
    ///
    /// # Errors
    ///
    /// [`KernelError::Call`] when it can neither be found nor made.
    pub async fn cursor_type(&self, spec: &CursorTypeSpec) -> Result<RecordId> {
        let mut waits = self.waits();
        let mut made = self.find_or_make_cursor_type(spec).await;
        while let Err(refusal) = made {
            self.wait_out(&mut waits, spec.uid, refusal).await?;
            made = self.find_or_make_cursor_type(spec).await;
        }
        made
    }

    async fn find_or_make_cursor_type(&self, spec: &CursorTypeSpec) -> Result<RecordId> {
        if let Some(id) = self.find_cursor_type(spec.uid).await? {
            return Ok(id);
        }
        let mut draft = self.draft();
        let id = draft.cursor_type(spec.uid, spec.category.name(), spec.description);
        match self.send(draft.into_rows(), spec.uid).await {
            Ok(_) => Ok(id),
            // Another process may have made it in between.
            Err(refusal) => self.find_cursor_type(spec.uid).await?.ok_or(refusal),
        }
    }

    async fn find_cursor_type(&self, uid: &str) -> Result<Option<RecordId>> {
        self.ask(
            Call::CursorType,
            uid,
            self.substrate.cursor_type(uid.to_string()),
        )
        .await
    }

    /// Reads every type there is and holds it.
    pub(crate) async fn load_types(&self) -> Result<()> {
        self.walk(
            Call::Types,
            |from, limit| self.substrate.types(from, limit),
            |row| &row.id,
            |row| self.types().hold(row.uid, row.id),
        )
        .await
    }

    /// The id of a type: held, or read by its name the first time.
    pub(crate) async fn type_id(&self, uid: &str) -> Result<RecordId> {
        self.look_up(&[uid]).await?;
        self.types()
            .get(uid)
            .ok_or_else(|| KernelError::UnknownType {
                uid: uid.to_string(),
            })
    }

    /// Reads those of the types that are not held yet; no call when all are.
    pub(crate) async fn look_up(&self, uids: &[&str]) -> Result<()> {
        let wanted: Vec<String> = uids
            .iter()
            .filter(|uid| self.types().get(uid).is_none())
            .map(ToString::to_string)
            .collect();
        for part in wanted.chunks(self.limits.read_items) {
            let on = part.join(", ");
            let rows = self
                .ask(
                    Call::TypesNamed,
                    &on,
                    self.substrate.types_named(part.to_vec()),
                )
                .await?;
            for row in rows {
                self.types().hold(row.uid, row.id);
            }
        }
        Ok(())
    }

    /// Those of the types that are not there, each once.
    async fn missing(&self, specs: &[TypeSpec]) -> Result<Vec<TypeSpec>> {
        let uids: Vec<&str> = specs.iter().map(|spec| spec.uid).collect();
        self.look_up(&uids).await?;
        let mut seen = HashSet::new();
        Ok(specs
            .iter()
            .filter(|spec| self.types().get(spec.uid).is_none() && seen.insert(spec.uid))
            .copied()
            .collect())
    }

    /// Writes the types in one write and holds them.
    async fn make_types(&self, specs: &[TypeSpec]) -> Result<()> {
        let mut draft = self.draft();
        let made: Vec<(String, RecordId)> = specs
            .iter()
            .map(|spec| {
                (
                    spec.uid.to_string(),
                    draft.type_definition(spec.uid, spec.category, spec.memory_tier),
                )
            })
            .collect();
        self.send(draft.into_rows(), THE_TYPES).await?;
        for (uid, id) in made {
            self.types().hold(uid, id);
        }
        Ok(())
    }
}
