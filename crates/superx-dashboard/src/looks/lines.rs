//! Which product each folder is, and the main line of each repository, by git.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use crate::commands::{in_time, Commands, NotSaid};
use crate::facts::Text;
use crate::git::{main_line, MainLine, Repository};
use crate::held::Held;
use crate::known::Known;
use crate::looks::Look;
use crate::params::Params;
use crate::product::Products;
use crate::time::{window, Zone};
use crate::MODULE_NAME;

/// What git was asked.
pub struct MainLines {
    held: Arc<Held>,
    commands: Arc<dyn Commands>,
    zone: Zone,
    products: Products,
    /// When folders are looked up again, after git gave no answer.
    looking_up: Known<()>,
    lines: BTreeMap<PathBuf, Known<MainLine>>,
}

impl MainLines {
    /// Nothing asked yet. `home` is the operator's home folder.
    #[must_use]
    pub fn new(
        held: Arc<Held>,
        commands: Arc<dyn Commands>,
        zone: Zone,
        home: Option<PathBuf>,
    ) -> Self {
        Self {
            held,
            commands,
            zone,
            products: Products::new(home),
            looking_up: Known::default(),
            lines: BTreeMap::new(),
        }
    }

    /// Every folder a reply was written in.
    fn folders(&self) -> BTreeSet<Text> {
        let facts = self.held.facts();
        let replies = facts
            .sessions()
            .flat_map(|(_, session)| session.replies.values());
        let folders = replies.flat_map(|reply| &reply.piece.folders);
        folders.cloned().collect()
    }

    /// Looks up the folders that are new. Without an answer the rest waits.
    async fn look_up(&mut self, folders: &BTreeSet<Text>, now: DateTime<Utc>, params: &Params) {
        let new = self.products.unknown(folders);
        if new.is_empty() || !self.looking_up.is_due(now) {
            return;
        }
        for folder in &new {
            let asked = self.products.look_up(&*self.commands, folder);
            let Err(why) = in_time(params.command, asked).await else {
                continue;
            };
            let wait = self
                .looking_up
                .take(Err(why.to_string()), now, params.paces.git);
            log_folder(folder, &why, wait);
            break;
        }
        let products = self.products.clone();
        self.held.learn(|outside| outside.products = products);
    }

    /// The repositories of the products that have a line.
    fn repositories(&self, folders: &BTreeSet<Text>, params: &Params) -> Vec<(Text, Repository)> {
        let of = |folder: &Text| self.products.of(folder, params);
        let worked: BTreeSet<Text> = folders
            .iter()
            .filter_map(of)
            .map(|(name, _)| name)
            .collect();
        let all = self.products.repositories(params);
        let with_lines = all.filter(|(name, _)| worked.contains(name));
        with_lines
            .map(|(name, repository)| (name, repository.clone()))
            .collect()
    }

    async fn line(&mut self, product: &Text, common: &Path, now: DateTime<Utc>, params: &Params) {
        let known = self.lines.entry(common.to_path_buf()).or_default();
        if !known.is_due(now) {
            return;
        }
        let wanted = params.mainline_refs.get(&**product).map(String::as_str);
        let from = window(self.zone, now, params.days);
        let asked = main_line(&*self.commands, common, wanted, from, known.last());
        let said = in_time(params.command, asked).await;
        let before = known.last().map(|line| line.tip.clone());
        if let Ok(line) = &said {
            let landings = line.commits.len();
            if before.is_some_and(|before| before != line.tip) {
                log_moved(product, landings);
            } else {
                log_looked(product, landings);
            }
        }
        let why = said.as_ref().err().cloned();
        let wait = known.take(said.map_err(|why| why.to_string()), now, params.paces.git);
        if let Some(why) = why {
            log_no_line(product, &why, wait);
        }
        let known = known.clone();
        self.held.learn(|outside| {
            outside.lines.insert(common.to_path_buf(), known);
        });
    }
}

#[async_trait]
impl Look for MainLines {
    async fn turn(&mut self, now: DateTime<Utc>) -> Duration {
        let resolved = self.held.params();
        let params = &resolved.params;
        let folders = self.folders();
        self.look_up(&folders, now, params).await;
        for (product, repository) in self.repositories(&folders, params) {
            self.line(&product, &repository.common, now, params).await;
        }
        params.paces.passes.every
    }
}

// Each log line is a function of its own: tracing's macros, with the
// workspace's `log` feature, weigh heavily in clippy's cognitive complexity.

fn log_folder(folder: &str, why: &NotSaid, wait: Option<Duration>) {
    tracing::warn!(target: MODULE_NAME, folder, error = %why, retry_in_secs = wait.map(|wait| wait.as_secs()), "which repository a folder is in is not known; it is asked for again");
}

fn log_moved(product: &str, landings: usize) {
    tracing::info!(target: MODULE_NAME, product, landings, "a main line moved");
}

fn log_looked(product: &str, landings: usize) {
    tracing::debug!(target: MODULE_NAME, product, landings, "a main line was looked at");
}

fn log_no_line(product: &str, why: &NotSaid, wait: Option<Duration>) {
    tracing::warn!(target: MODULE_NAME, product, error = %why, retry_in_secs = wait.map(|wait| wait.as_secs()), "a main line is not known; it is asked for again");
}
