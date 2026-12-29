//! What is known of each product from outside the captured lines: what landed
//! on its main line, and its pull requests and issues.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use crate::facts::Text;
use crate::git::{MainLine, Repository};
use crate::hub::Hub;
use crate::known::Known;
use crate::landings::{self, Landing};
use crate::params::Params;
use crate::product::{on_github, task_of, Kept};
use crate::standing::Standing;
use crate::work::Work;

/// A product and what is known of it.
#[derive(Debug, Clone)]
pub struct Ground<'a> {
    /// Its name.
    pub product: Text,
    /// What landed, the oldest first; none when that is not known.
    pub landings: Option<Vec<Landing>>,
    /// The name of its main line.
    pub main_line: Option<String>,
    /// When its main line was last fetched to this Mac.
    pub fetched: Option<DateTime<Utc>>,
    /// Whether a repository of it is on this Mac.
    pub has_repository: bool,
    /// What still stands of what landed; none when that is not known.
    pub standing: Option<&'a Standing>,
    /// Its pull requests and issues; none when they are not known.
    pub hub: Option<&'a Hub>,
    /// What is not known of it, or no longer new, and why.
    pub not_known: Vec<String>,
}

impl Ground<'_> {
    /// The operator's own landings.
    pub fn own_landings(&self) -> impl Iterator<Item = &Landing> {
        self.landings
            .iter()
            .flatten()
            .filter(|landing| landing.is_own)
    }
}

/// Every product with a line in the window, in the order of their names.
#[must_use]
pub fn grounds<'a>(work: &Work<'a>) -> Vec<Ground<'a>> {
    let worked = work
        .replies
        .iter()
        .filter_map(|worked| worked.place.product.clone());
    let products: BTreeSet<Text> = worked.collect();
    products
        .into_iter()
        .map(|product| ground(product, work))
        .collect()
}

fn ground<'a>(product: Text, work: &Work<'a>) -> Ground<'a> {
    let named = work.outside.products.repositories(work.params);
    let own = named.filter(|(name, _)| *name == product);
    let repositories: Vec<&'a Repository> = own.map(|(_, repository)| repository).collect();
    let mut not_known = Vec::new();
    let hub = hub(&repositories, work, &mut not_known);
    let line = main_line(&repositories, work, &mut not_known);
    let landings = line.map(|(repository, line)| {
        let own_names = own_names(work.params, repository);
        let own_names: Vec<&str> = own_names.iter().map(String::as_str).collect();
        let tasks = tasks_of(&product, line, hub, work);
        let known = landings::Known {
            own_names: &own_names,
            hub,
            patterns: &work.params.task_patterns,
            is_task: &|task| tasks.contains(task),
        };
        landings::landings(line, &known)
    });
    if repositories.is_empty() {
        not_known.push(why_none(&product, work));
    }
    Ground {
        landings,
        main_line: line.map(|(_, line)| line.name.clone()),
        has_repository: !repositories.is_empty(),
        standing: line.and_then(|(repository, _)| {
            let known = work.outside.standings.get(&repository.common);
            known.and_then(Known::last)
        }),
        fetched: line.and_then(|(_, line)| line.fetched),
        hub,
        not_known,
        product,
    }
}

/// The names the operator's landings in a repository carry.
#[must_use]
pub fn own_names(params: &Params, repository: &Repository) -> Vec<String> {
    let user = repository.user.iter();
    params.authors.iter().chain(user).cloned().collect()
}

/// Why nothing is known of a product without a repository.
fn why_none(product: &Text, work: &Work<'_>) -> String {
    let folders = work
        .replies
        .iter()
        .flat_map(|worked| &worked.reply.piece.folders);
    let kept = folders
        .filter_map(|folder| work.outside.products.of(folder, work.params))
        .find_map(|(named, kept)| (named == *product).then_some(kept));
    match kept {
        Some(Kept::Gone) => "Its folder is gone: what landed is not known.".to_string(),
        Some(Kept::NotUnderGit | Kept::Here) | None => {
            "It is not under git: what landed is not known.".to_string()
        }
    }
}

/// The main line of a product: of several clones, the one that knows the newest
/// landing, and of two that know the same, the one that knows more.
fn main_line<'a>(
    repositories: &[&'a Repository],
    work: &Work<'a>,
    not_known: &mut Vec<String>,
) -> Option<(&'a Repository, &'a MainLine)> {
    let known = repositories.iter().filter_map(|repository| {
        let known = work.outside.lines.get(&repository.common)?;
        Some((*repository, known))
    });
    let known: Vec<(&Repository, &Known<MainLine>)> = known.collect();
    let newest = known
        .iter()
        .filter_map(|(repository, known)| Some((*repository, known.last()?)))
        .max_by_key(|(_, line)| {
            let newest = line.commits.first().map(|commit| commit.at);
            (newest, line.commits.len())
        });
    // A clone that knows nothing hides nothing while another one knows.
    let of = |repository: &Repository| newest.is_none_or(|(chosen, _)| chosen == repository);
    let mut asked = known.iter().filter(|(repository, _)| of(repository));
    let failing = asked.find_map(|(_, known)| known.failing.as_ref());
    if let Some((since, why)) = failing {
        not_known.push(stale("Its main line", *since, why, work));
    } else if newest.is_none() && !repositories.is_empty() {
        not_known.push("Its main line is not read yet.".to_string());
    }
    newest
}

fn hub<'a>(
    repositories: &[&Repository],
    work: &Work<'a>,
    not_known: &mut Vec<String>,
) -> Option<&'a Hub> {
    let mut origins = repositories
        .iter()
        .filter_map(|repository| repository.origin.as_deref());
    let Some(name) = origins.find_map(on_github) else {
        not_known.push("Not connected: its pull requests are not known.".to_string());
        return None;
    };
    let known = work.outside.hubs.get(&name);
    match known.and_then(|known| known.failing.as_ref()) {
        Some((since, why)) => not_known.push(stale("GitHub", *since, why, work)),
        None if known.is_none() => {
            not_known.push("Its pull requests are not read yet.".to_string());
        }
        None => {}
    }
    known.and_then(Known::last)
}

/// What is not known since when, and why.
pub(crate) fn stale(what: &str, since: DateTime<Utc>, why: &str, work: &Work<'_>) -> String {
    let since = crate::say::when(since, work.now, work.zone);
    format!("{what} is not known since {since}: {why}.")
}

/// Every task of a product: of its replies, its pull requests and its issues.
fn tasks_of(
    product: &Text,
    line: &MainLine,
    hub: Option<&Hub>,
    work: &Work<'_>,
) -> BTreeSet<String> {
    let of_product =
        |worked: &&crate::work::Worked<'_>| worked.place.product.as_ref() == Some(product);
    let worked = work.replies.iter().filter(of_product);
    let mut tasks: BTreeSet<String> = worked
        .filter_map(|worked| worked.place.task.as_deref().map(str::to_string))
        .collect();
    let patterns = &work.params.task_patterns;
    for pull in hub.iter().flat_map(|hub| &hub.pulls) {
        let task = task_of(&pull.branch, Some(&line.name), patterns);
        tasks.extend(task.as_deref().map(str::to_string));
    }
    let issues = hub.iter().flat_map(|hub| &hub.issues);
    tasks.extend(issues.map(|issue| issue.number.to_string()));
    tasks
}
