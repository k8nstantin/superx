//! What still stands of what landed, by git: asked again when a main line
//! moved, and of nothing else.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use tokio::time::Instant;

use crate::commands::{Commands, NotSaid};
use crate::facts::Text;
use crate::git::{Commit, MainLine};
use crate::ground::own_names;
use crate::held::Held;
use crate::known::Known;
use crate::looks::Look;
use crate::params::Params;
use crate::standing::{standing, Asking, Basis, Standing};
use crate::MODULE_NAME;

/// What git was asked.
pub struct Standings {
    held: Arc<Held>,
    commands: Arc<dyn Commands>,
    known: BTreeMap<PathBuf, Known<Standing>>,
}

/// A repository whose main line is known.
struct Its {
    product: Text,
    common: PathBuf,
    line: MainLine,
    own_names: Vec<String>,
}

impl Standings {
    /// Nothing asked yet.
    #[must_use]
    pub fn new(held: Arc<Held>, commands: Arc<dyn Commands>) -> Self {
        Self {
            held,
            commands,
            known: BTreeMap::new(),
        }
    }

    /// The repositories whose main line changed since their answer.
    fn moved(&self, now: DateTime<Utc>, params: &Params) -> Vec<(Its, Basis)> {
        let outside = self.held.outside();
        let of = |(product, repository): (Text, &crate::git::Repository)| {
            let line = outside.lines.get(&repository.common)?.last()?;
            let own_names = own_names(params, repository);
            let basis = Basis {
                tip: line.tip.clone(),
                from: line.from,
                own_names: own_names.clone(),
                comparing: params.comparing,
                not_code: params.not_code.texts(),
            };
            let known = self.known.get(&repository.common);
            let is_new = known.is_none_or(|known| {
                known.is_due(now) && known.last().is_none_or(|last| last.basis != basis)
            });
            let its = || Its {
                product,
                common: repository.common.clone(),
                line: line.clone(),
                own_names,
            };
            is_new.then(|| (its(), basis))
        };
        let all = outside.products.repositories(params);
        all.filter_map(of).collect()
    }

    async fn ask(&mut self, (its, basis): (Its, Basis), now: DateTime<Utc>, params: &Params) {
        let began = Instant::now();
        let most = params.limits.apart_lines;
        let is_wanted = |commit: &&Commit| {
            its.own_names.contains(&commit.author)
                && commit.added.saturating_add(commit.removed) <= most
        };
        let wanted: Vec<&Commit> = its.line.commits.iter().filter(is_wanted).collect();
        let asking = Asking {
            commands: &self.commands,
            common: &its.common,
            not_code: &params.not_code,
            limit: params.command,
        };
        let said = standing(&asking, &its.line, &wanted, basis).await;
        match &said {
            Ok(standing) if standing.landings.is_empty() => log_nothing_landed(&its.product),
            Ok(standing) => log_read(&its.product, standing, began.elapsed()),
            Err(_) => {}
        }
        let why = said.as_ref().err().cloned();
        let known = self.known.entry(its.common.clone()).or_default();
        let wait = known.take(said.map_err(|why| why.to_string()), now, params.paces.git);
        if let Some(why) = why {
            log_not_said(&its.product, &why, wait);
        }
        self.tell(&its.common);
    }

    fn tell(&self, common: &Path) {
        let Some(known) = self.known.get(common).cloned() else {
            return;
        };
        self.held.learn(|outside| {
            outside.standings.insert(common.to_path_buf(), known);
        });
    }
}

#[async_trait]
impl Look for Standings {
    async fn turn(&mut self, now: DateTime<Utc>) -> Duration {
        let resolved = self.held.params();
        let params = &resolved.params;
        for moved in self.moved(now, params) {
            self.ask(moved, now, params).await;
        }
        params.paces.passes.every
    }
}

fn log_read(product: &str, standing: &Standing, took: Duration) {
    let elapsed_ms = u64::try_from(took.as_millis()).unwrap_or(u64::MAX);
    tracing::info!(target: MODULE_NAME, product, landings = standing.landings.len(), files = standing.files, left_out = standing.left_out, elapsed_ms, "what still stands of a main line was read");
}

fn log_nothing_landed(product: &str) {
    tracing::debug!(target: MODULE_NAME, product, "nothing landed on a main line, and no file was read");
}

fn log_not_said(product: &str, why: &NotSaid, wait: Option<Duration>) {
    tracing::warn!(target: MODULE_NAME, product, error = %why, retry_in_secs = wait.map(|wait| wait.as_secs()), "what still stands of a main line is not known; it is asked for again");
}
