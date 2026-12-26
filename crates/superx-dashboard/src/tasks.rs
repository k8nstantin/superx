//! The tasks of each product: who is on it, where it stands and whether it was
//! checked.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

use crate::facts::{Act, SessionName, Tests, Text};
use crate::ground::Ground;
use crate::hub::{Became, Pull};
use crate::landings::Landing;
use crate::params::Params;
use crate::product::task_of;
use crate::stage::{Stage, Standing};
use crate::states::State;
use crate::work::{Called, Work, Worked};

/// One task of one product.
#[derive(Debug, Clone)]
pub struct Task<'w, 'a> {
    /// The product.
    pub product: Text,
    /// Its issue's number or key, or its branch.
    pub key: Text,
    /// What it is about, where that is known.
    pub title: Option<String>,
    /// Its replies, by session, and in it in the order they began.
    pub replies: Vec<&'w Worked<'a>>,
    /// The operator's landings of it, the oldest first.
    pub landings: Vec<&'w Landing>,
    /// Its pull requests.
    pub pulls: Vec<&'w Pull>,
    /// What its stage is told by.
    pub standing: Standing,
}

/// Whether a task's work was checked, and how that came out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checked {
    /// The checks of its newest pull request.
    Checks(crate::hub::Checks),
    /// The tests its sessions ran last, and when.
    Tests(Tests, DateTime<Utc>),
    /// There was none.
    Not,
}

impl Task<'_, '_> {
    /// `kite 7`.
    #[must_use]
    pub fn label(&self) -> String {
        format!("{} {}", self.product, self.key)
    }

    /// Where it stands.
    #[must_use]
    pub fn stage(&self) -> Stage {
        self.standing.stage()
    }

    /// The lines of its landings that are still there.
    #[must_use]
    pub fn stayed(&self) -> i64 {
        self.landings.iter().map(|landing| landing.stayed()).sum()
    }

    /// Whether it was checked.
    #[must_use]
    pub fn checked(&self, params: &Params) -> Checked {
        let newest = self.pulls.iter().max_by_key(|pull| pull.number);
        if let Some(pull) = newest.filter(|pull| pull.checks.all() > 0) {
            return Checked::Checks(pull.checks);
        }
        let calls = self.replies.iter().flat_map(|worked| &worked.calls);
        let run = calls.filter_map(|called| Some((called.done?.at, tests(called, params)?)));
        run.max_by_key(|(at, _)| *at)
            .map_or(Checked::Not, |(at, tests)| Checked::Tests(tests, at))
    }

    /// When something last happened to it.
    #[must_use]
    pub fn latest(&self) -> Option<DateTime<Utc>> {
        let landed = self.landings.last().map(|landing| landing.at);
        self.standing.worked.map(|(_, last)| last).max(landed)
    }
}

/// The tests a call ran and their result, when it says one: a run of no test
/// has none.
#[must_use]
pub fn tests(called: &Called<'_>, params: &Params) -> Option<Tests> {
    let command = called.asked.command.as_deref()?;
    if !params.test_commands.find(command) {
        return None;
    }
    let done = called.done?;
    let pytest = done.pytest.filter(|_| command.contains("pytest"));
    let ran = done.cargo.or(pytest);
    ran.filter(|tests| tests.passed.saturating_add(tests.failed) > 0)
}

/// What an agent did, by the files its calls edited and the commands they ran.
#[must_use]
pub fn what_it_does(replies: &[&Worked<'_>], params: &Params) -> String {
    let (mut code, mut documents, mut tests) = (0_u64, 0_u64, false);
    for called in replies.iter().flat_map(|worked| &worked.calls) {
        let command = called.asked.command.as_deref();
        tests |= command.is_some_and(|command| params.test_commands.find(command));
        let edited = called
            .asked
            .file
            .as_deref()
            .filter(|_| called.asked.act == Act::Edit);
        let Some(file) = edited else { continue };
        let ending = file.rsplit_once('.').map(|(_, ending)| ending);
        if ending.is_some_and(|ending| params.document_files.iter().any(|d| d == ending)) {
            documents += 1;
        } else {
            code += 1;
        }
    }
    let is_a_fifth = |part: u64| part > 0 && part * 5 >= code + documents;
    let does = [
        (is_a_fifth(code), "writes code"),
        (is_a_fifth(documents), "writes documents"),
        (tests, "runs tests"),
    ];
    let does: Vec<&str> = does
        .iter()
        .filter(|(does, _)| *does)
        .map(|(_, what)| *what)
        .collect();
    match does.as_slice() {
        [] => "Reads and runs commands".to_string(),
        [first, rest @ ..] => {
            let mut said =
                first
                    .replacen('w', "W", 1)
                    .replacen('r', "R", usize::from(*first == "runs tests"));
            for (place, what) in rest.iter().enumerate() {
                said.push_str(if place + 1 == rest.len() {
                    " and "
                } else {
                    ", "
                });
                said.push_str(what);
            }
            said
        }
    }
}

/// Every task with a reply, a landing of the operator's or an open pull
/// request, by product and key.
#[must_use]
pub fn tasks<'w, 'a>(work: &'w Work<'a>, grounds: &'w [Ground<'a>]) -> Vec<Task<'w, 'a>> {
    let mut found: BTreeMap<(Text, Text), Task<'w, 'a>> = BTreeMap::new();
    for worked in &work.replies {
        if let (Some(product), Some(task)) = (&worked.place.product, &worked.place.task) {
            entry(&mut found, product, task).replies.push(worked);
        }
    }
    for ground in grounds {
        for landing in ground.own_landings() {
            if let Some(task) = &landing.task {
                entry(&mut found, &ground.product, task)
                    .landings
                    .push(landing);
            }
        }
        for pull in ground.hub.iter().flat_map(|hub| &hub.pulls) {
            let Some(key) = task_of(&pull.branch, None, &work.params.task_patterns) else {
                continue;
            };
            let is_known = found.contains_key(&(ground.product.clone(), key.clone()));
            if is_known || matches!(pull.is, Became::Open { .. }) {
                entry(&mut found, &ground.product, &key).pulls.push(pull);
            }
        }
    }
    let now_on = now_on(work);
    let mut tasks: Vec<Task<'w, 'a>> = found.into_values().collect();
    for task in &mut tasks {
        let ground = grounds.iter().find(|ground| ground.product == task.product);
        task.title = title(task, ground);
        task.standing = standing(task, &now_on);
    }
    tasks
}

fn entry<'m, 'w, 'a>(
    found: &'m mut BTreeMap<(Text, Text), Task<'w, 'a>>,
    product: &Text,
    key: &Text,
) -> &'m mut Task<'w, 'a> {
    let made = || Task {
        product: product.clone(),
        key: key.clone(),
        title: None,
        replies: Vec::new(),
        landings: Vec::new(),
        pulls: Vec::new(),
        standing: Standing::default(),
    };
    found
        .entry((product.clone(), key.clone()))
        .or_insert_with(made)
}

/// What each session is on now, by its last reply, and its state.
type NowOn<'w> = BTreeMap<&'w SessionName, (&'w crate::work::Place, State)>;

fn now_on<'w>(work: &'w Work<'_>) -> NowOn<'w> {
    let on = work.sessions.iter().filter_map(|seen| {
        let last = work.replies_of(seen).last()?;
        Some((seen.name, (&last.place, seen.state)))
    });
    on.collect()
}

fn standing(task: &Task<'_, '_>, now_on: &NowOn<'_>) -> Standing {
    let began = task.replies.iter().map(|worked| worked.at());
    let ended = task.replies.iter().map(|worked| worked.reply.last);
    let is_on = |worked: &&Worked<'_>| {
        let (place, state) = now_on.get(worked.session)?;
        (**place == worked.place).then_some(*state)
    };
    let brought = task.landings.iter().filter(|landing| !landing.takes_out);
    let mut newest = task.pulls.clone();
    newest.sort_by_key(|pull| std::cmp::Reverse(pull.number));
    Standing {
        landed: brought
            .map(|landing| (landing.at, landing.taken_out))
            .collect(),
        worked: began.min().zip(ended.max()),
        state: task.replies.iter().filter_map(is_on).min(),
        open: newest.iter().find_map(|pull| match pull.is {
            Became::Open {
                is_draft: false, ..
            } => Some(pull.opened),
            Became::Open { .. } | Became::Merged { .. } | Became::Closed { .. } => None,
        }),
        closed: newest.first().and_then(|pull| match pull.is {
            Became::Closed { at } => Some(at.unwrap_or(pull.opened)),
            Became::Open { .. } | Became::Merged { .. } => None,
        }),
    }
}

/// Its issue's title, else its pull request's, else the words of its newest
/// branch.
fn title(task: &Task<'_, '_>, ground: Option<&Ground<'_>>) -> Option<String> {
    let issues = ground.and_then(|ground| ground.hub).map(|hub| &hub.issues);
    let mut issues = issues.into_iter().flatten();
    let issue = issues.find(|issue| issue.number.to_string() == *task.key);
    let pull = task.pulls.iter().max_by_key(|pull| pull.number);
    let title = issue
        .map(|issue| &issue.title)
        .or(pull.map(|pull| &pull.title));
    if let Some(title) = title {
        return Some(title.clone());
    }
    let newest = task.replies.iter().max_by_key(|worked| worked.at())?;
    words(newest.reply.piece.branch.as_deref()?, &task.key)
}

/// The words of a branch without the task's key; none when nothing is left.
fn words(branch: &str, key: &str) -> Option<String> {
    let (_, after) = branch.split_once(key)?;
    let words = after.replace(['-', '_', '/'], " ");
    Some(words.trim().to_string()).filter(|words| !words.is_empty())
}

#[cfg(test)]
#[path = "tests/tasks.rs"]
mod tests_of;
