//! What a program says of itself: that it is registered, and how it runs.

use std::time::Duration;

use surrealdb::types::{Array, Object, RecordId, ToSql, Value};

use crate::error::{Call, Result};
use crate::kernel::Kernel;
use crate::rows::{object, text, NewEvent};
use crate::substrate::ModuleRecord;
use crate::types::{LIFECYCLE_STATE, NODE_ADAPTER, NODE_KERNEL_MODULE};

/// What a program is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleKind {
    /// A module: the interface, recon.
    KernelModule,
    /// An adapter: the capture of one agent.
    Adapter,
}

impl ModuleKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::KernelModule => "kernel_module",
            Self::Adapter => "adapter",
        }
    }

    pub(crate) fn node(self) -> &'static str {
        match self {
            Self::KernelModule => NODE_KERNEL_MODULE,
            Self::Adapter => NODE_ADAPTER,
        }
    }
}

/// A program as it registers.
#[derive(Debug, Clone, Copy)]
pub struct ModuleDescriptor {
    /// Its name, one for each program of its kind.
    pub name: &'static str,
    /// Its version.
    pub version: &'static str,
    /// What it is.
    pub kind: ModuleKind,
    /// The names of the programs it needs.
    pub depends_on: &'static [&'static str],
}

impl ModuleDescriptor {
    pub(crate) fn payload(&self) -> Object {
        let needs: Vec<Value> = self.depends_on.iter().map(|name| text(name)).collect();
        object([
            ("name", text(self.name)),
            ("version", text(self.version)),
            ("kind", text(self.kind.name())),
            ("depends_on", Value::Array(Array::from(needs))),
        ])
    }
}

/// How a program runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lifecycle {
    /// It is starting.
    Starting,
    /// It runs, and how long its start took.
    Active {
        /// The time from its start until it ran.
        startup: Duration,
    },
    /// It stopped with an error.
    Failed {
        /// The error.
        error: String,
        /// What it was doing.
        failed_during: String,
    },
    /// The operator switched it off.
    Disabled,
}

impl Lifecycle {
    fn tag(&self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Active { .. } => "active",
            Self::Failed { .. } => "failed",
            Self::Disabled => "disabled",
        }
    }

    fn event(&self) -> &'static str {
        match self {
            Self::Starting => "module_starting",
            Self::Active { .. } => "module_active",
            Self::Failed { .. } => "module_failed",
            Self::Disabled => "module_disabled",
        }
    }

    /// What it says besides its tag.
    fn details(&self) -> Vec<(&'static str, Value)> {
        match self {
            Self::Starting | Self::Disabled => Vec::new(),
            Self::Active { startup } => {
                let ms = i64::try_from(startup.as_millis()).unwrap_or(i64::MAX);
                vec![("startup_duration_ms", Value::Number(ms.into()))]
            }
            Self::Failed {
                error,
                failed_during,
            } => {
                vec![
                    ("error", text(error)),
                    ("failed_during", text(failed_during)),
                ]
            }
        }
    }
}

/// The payload of a lifecycle row. Every key is there, as the old kernel
/// writes it; one with nothing to say holds NONE.
pub(crate) fn lifecycle_payload(tag: &str, details: Vec<(&'static str, Value)>) -> Object {
    let mut payload = object([
        ("tag", text(tag)),
        ("error", Value::None),
        ("failed_during", Value::None),
        ("reason", Value::None),
        ("startup_duration_ms", Value::None),
    ]);
    for (name, value) in details {
        payload.insert(name, value);
    }
    payload
}

impl Kernel {
    /// Marks how a registered program runs: the state and its event, in one
    /// write, by its id.
    ///
    /// Marked again after no answer, the history may hold it twice; what is
    /// current is right.
    ///
    /// # Errors
    ///
    /// [`crate::KernelError::Call`] when the write fails.
    pub async fn mark(&self, module: &RecordId, name: &str, state: &Lifecycle) -> Result<()> {
        let attribute = self.type_id(LIFECYCLE_STATE).await?;
        let mut said = object([("name", text(name))]);
        for (detail, value) in state.details() {
            said.insert(detail, value);
        }
        let mut draft = self.draft();
        draft.state(
            module,
            &attribute,
            lifecycle_payload(state.tag(), state.details()),
        );
        draft.event(&NewEvent {
            event: state.event().to_string(),
            payload: said,
            subject: Some(module.clone()),
            agent: None,
        });
        self.send(
            draft.into_rows(),
            &format!("{} of {}", state.tag(), module.to_sql()),
        )
        .await
        .map(drop)
    }

    /// Adds the registration to the module ledger. The ledger is a record of
    /// what happened, so its failure is logged and stops nothing.
    pub(crate) async fn record_registration(&self, module: &ModuleDescriptor, entity: &RecordId) {
        if let Err(error) = self.add_to_ledger(module, entity).await {
            tracing::warn!(
                module = module.name,
                %error,
                "the module ledger has no row for this registration; the program goes on, and registers again at its next start"
            );
        }
    }

    async fn add_to_ledger(&self, module: &ModuleDescriptor, entity: &RecordId) -> Result<()> {
        let newest = self.substrate.module_record(module.name.to_string());
        let newest = self.ask(Call::ModuleRecord, module.name, newest).await?;
        let stamp = self.stamp();
        let row = ModuleRecord {
            id: RecordId::new("module", stamp.id),
            uid: module.name.to_string(),
            entity: entity.clone(),
            kind: module.kind.name().to_string(),
            version: module.version.to_string(),
            provisioned: newest.is_some_and(|row| row.provisioned),
            valid_from: stamp.at,
        };
        self.ask(Call::Ledger, module.name, self.substrate.ledger(row))
            .await
    }
}
