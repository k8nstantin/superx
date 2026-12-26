//! How each adapter stands, by its own `status`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, TimeDelta, Utc};

use crate::adapters::{Stands, Watch};
use crate::commands::{in_time, Commands, NotSaid};
use crate::held::Held;
use crate::known::Known;
use crate::looks::Look;
use crate::params::Adapter;
use crate::MODULE_NAME;

/// Where the programs and their instance are.
#[derive(Debug, Clone)]
pub struct Places {
    /// The home of the SuperX instance.
    pub instance: PathBuf,
    /// The operator's home folder, which `~/` stands for.
    pub home: Option<PathBuf>,
}

/// What the adapters were asked.
pub struct Adapters {
    held: Arc<Held>,
    commands: Arc<dyn Commands>,
    places: Places,
    known: BTreeMap<String, (Watch, Known<Stands>)>,
}

impl Adapters {
    /// None asked yet.
    #[must_use]
    pub fn new(held: Arc<Held>, commands: Arc<dyn Commands>, places: Places) -> Self {
        Self {
            held,
            commands,
            places,
            known: BTreeMap::new(),
        }
    }

    fn program(&self, adapter: &Adapter) -> PathBuf {
        let program = Path::new(&adapter.program);
        // `~` is the home folder, as a shell writes it.
        let in_home = program.strip_prefix("~");
        match (in_home, &self.places.home) {
            (Ok(rest), Some(home)) => home.join(rest),
            (Ok(_), None) | (Err(_), _) => program.to_path_buf(),
        }
    }

    async fn ask(&mut self, adapter: &Adapter, now: DateTime<Utc>) {
        let program = self.program(adapter);
        let resolved = self.held.params();
        let params = &resolved.params;
        let (watch, known) = self.known.entry(adapter.agent.clone()).or_default();
        if !known.is_due(now) {
            return;
        }
        let asked = self.commands.adapter(&program, &self.places.instance);
        let patience = i64::try_from(params.limits.behind_secs).map(TimeDelta::try_seconds);
        let patience = patience.ok().flatten().unwrap_or(TimeDelta::MAX);
        let said = in_time(params.command, asked).await;
        let stands = said.and_then(|said| watch.judge(&said, now, patience));
        let why = stands.as_ref().err().cloned();
        let pace = params.paces.adapters;
        let wait = known.take(stands.map_err(|why| why.to_string()), now, pace);
        if let Some(why) = why {
            log_silent(&adapter.name, &why, wait);
        }
        let known = known.clone();
        self.held.learn(|outside| {
            outside.adapters.insert(adapter.agent.clone(), known);
        });
    }
}

#[async_trait]
impl Look for Adapters {
    async fn turn(&mut self, now: DateTime<Utc>) -> Duration {
        let resolved = self.held.params();
        for adapter in &resolved.params.adapters {
            self.ask(adapter, now).await;
        }
        resolved.params.paces.passes.every
    }
}

fn log_silent(adapter: &str, why: &NotSaid, wait: Option<Duration>) {
    tracing::warn!(target: MODULE_NAME, adapter, error = %why, retry_in_secs = wait.map(|wait| wait.as_secs()), "an adapter does not say how it stands; it is asked again");
}
