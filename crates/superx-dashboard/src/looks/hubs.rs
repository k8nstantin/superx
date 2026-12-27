//! The pull requests and issues of each product on GitHub.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::commands::{Commands, NotSaid};
use crate::held::Held;
use crate::hub::{self, Hub};
use crate::known::Known;
use crate::looks::Look;
use crate::product::on_github;
use crate::MODULE_NAME;

/// What GitHub was asked.
pub struct Hubs {
    held: Arc<Held>,
    commands: Arc<dyn Commands>,
    hubs: BTreeMap<String, Known<Hub>>,
}

impl Hubs {
    /// Nothing asked yet.
    #[must_use]
    pub fn new(held: Arc<Held>, commands: Arc<dyn Commands>) -> Self {
        Self {
            held,
            commands,
            hubs: BTreeMap::new(),
        }
    }

    /// Every repository on GitHub whose main line is looked at, `owner/name`.
    fn names(&self) -> BTreeSet<String> {
        let resolved = self.held.params();
        let outside = self.held.outside();
        let all = outside.products.repositories(&resolved.params);
        let worked = all.filter(|(_, repository)| outside.lines.contains_key(&repository.common));
        let origins = worked.filter_map(|(_, repository)| repository.origin.as_deref());
        origins.filter_map(on_github).collect()
    }
}

#[async_trait]
impl Look for Hubs {
    async fn turn(&mut self, now: DateTime<Utc>) -> Duration {
        let resolved = self.held.params();
        let params = &resolved.params;
        for name in self.names() {
            let known = self.hubs.entry(name.clone()).or_default();
            if !known.is_due(now) {
                continue;
            }
            let said = hub::read(&*self.commands, &name, params.command).await;
            if let Ok(hub) = &said {
                log_hub(&name, hub);
            }
            let why = said.as_ref().err().cloned();
            let wait = known.take(
                said.map_err(|why| why.to_string()),
                now,
                params.paces.github,
            );
            if let Some(why) = why {
                log_no_hub(&name, &why, wait);
            }
            let known = known.clone();
            self.held.learn(|outside| {
                outside.hubs.insert(name, known);
            });
        }
        params.paces.passes.every
    }
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_hub(repository: &str, hub: &Hub) {
    tracing::debug!(target: MODULE_NAME, repository, pull_requests = hub.pulls.len(), issues = hub.issues.len(), is_part = hub.is_part, "GitHub was asked");
}

fn log_no_hub(repository: &str, why: &NotSaid, wait: Option<Duration>) {
    tracing::warn!(target: MODULE_NAME, repository, error = %why, retry_in_secs = wait.map(|wait| wait.as_secs()), "pull requests and issues are not known; they are asked for again");
}
