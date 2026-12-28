//! What a command ships, and whether it did: commits, pushes and pull
//! requests, by the command and by what git and gh printed.

use crate::facts::Text;

use super::stages::Stage;
use super::Shell;

/// What git says when a commit was not made because nothing had changed.
const NOTHING_TO_COMMIT: [&str; 3] = [
    "nothing to commit",
    "no changes added to commit",
    "nothing added to commit",
];
/// What git says of a push that moved nothing.
const NOT_PUSHED: [&str; 4] = [
    "[rejected]",
    "[remote rejected]",
    "failed to push",
    "Everything up-to-date",
];
/// What gh says when it opened no pull request.
const NOT_OPENED: [&str; 2] = ["already exists", "create failed"];
/// What gh says of a merge.
const MERGED: [&str; 2] = ["Merged pull request", "and merged pull request"];
/// What gh says of one that was not made.
const NOT_MERGED: [&str; 5] = [
    "is not mergeable",
    "GraphQL:",
    "was already merged",
    "could not merge",
    "X Pull request",
];

/// Something a command means to ship. `git merge` is local, and `gh pr view`
/// only looks: neither ships.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ship {
    /// A commit.
    Commit,
    /// A push.
    Push,
    /// A pull request opened.
    Opened,
    /// A pull request merged, by its number when the line says it.
    Merged(Option<u64>),
}

/// What `stages` mean to ship, in their order.
#[must_use]
pub fn ships(stages: &[Stage]) -> Vec<Ship> {
    let of = |stage: &Stage| match stage.label.as_str() {
        "git commit" => Some(Ship::Commit),
        "git push" => Some(Ship::Push),
        "gh pr" => {
            let mut words = stage
                .text
                .split_whitespace()
                .skip_while(|word| *word != "pr");
            match words.nth(1)? {
                "create" => Some(Ship::Opened),
                "merge" => Some(Ship::Merged(words.find_map(|word| word.parse().ok()))),
                _ => None,
            }
        }
        _ => None,
    };
    stages.iter().filter_map(of).collect()
}

/// How often `stages` ask git for the long form of the status.
#[must_use]
pub fn long_statuses(stages: &[Stage]) -> usize {
    let is_short = |word: &str| {
        let letters = word.strip_prefix('-').filter(|rest| !rest.starts_with('-'));
        word == "--short"
            || word.starts_with("--porcelain")
            || letters.is_some_and(|letters| letters.contains('s'))
    };
    let is_long = |stage: &&Stage| {
        stage.label == "git status" && !stage.text.split_whitespace().any(is_short)
    };
    stages.iter().filter(is_long).count()
}

/// Whether an answer says that something happened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Told {
    /// It says neither.
    #[default]
    Nothing,
    /// It happened.
    Happened,
    /// It was turned down.
    TurnedDown,
}

impl Told {
    /// What `text` tells: turned down by any of `no`, else done by any of `yes`.
    fn of(text: &str, yes: &[&str], no: &[&str]) -> Self {
        let holds = |signs: &[&str]| signs.iter().any(|sign| text.contains(sign));
        if holds(no) {
            Self::TurnedDown
        } else if holds(yes) {
            Self::Happened
        } else {
            Self::Nothing
        }
    }

    /// Whether it happened. Where the answer says neither, it did unless the
    /// call failed: `git push -q` says nothing when all went well.
    fn happened(self, failed: bool) -> bool {
        match self {
            Self::Happened => true,
            Self::TurnedDown => false,
            Self::Nothing => !failed,
        }
    }
}

/// What an answer says of commits, pushes and pull requests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Printed {
    /// The short hash of the last commit git says it made.
    pub commit: Option<Text>,
    /// How often it says that there was nothing to commit.
    pub nothing_to_commit: usize,
    /// Of a push.
    pub push: Told,
    /// The number of the pull request it gives the address of.
    pub pull: Option<u64>,
    /// Whether it says that no pull request was opened.
    pub not_opened: bool,
    /// Of a merge.
    pub merge: Told,
}

impl Printed {
    /// What `text` says of them; none when it says nothing of any.
    #[must_use]
    pub fn of(text: &str) -> Option<Box<Self>> {
        let nothing = NOTHING_TO_COMMIT.iter();
        // git names where a push went and what it moved there.
        let has_gone = text.lines().any(|line| line.starts_with("To "));
        let moved: &[&str] = if has_gone { &[" -> "] } else { &[] };
        let printed = Self {
            commit: text.lines().rev().find_map(commit).map(Text::from),
            nothing_to_commit: nothing.map(|sign| text.matches(sign).count()).sum(),
            push: Told::of(text, moved, &NOT_PUSHED),
            pull: text.split("/pull/").skip(1).find_map(number),
            not_opened: NOT_OPENED.iter().any(|sign| text.contains(sign)),
            merge: Told::of(text, &MERGED, &NOT_MERGED),
        };
        (printed != Self::default()).then(|| Box::new(printed))
    }
}

/// The number `text` begins with.
fn number(text: &str) -> Option<u64> {
    let digits = text.find(|c: char| !c.is_ascii_digit());
    let digits = digits.map_or(text, |end| text.split_at(end).0);
    digits.parse().ok()
}

/// The short hash in the line git prints for a commit it made:
/// `[main abc1234] subject`. The line of a hook, `[WARNING] …`, has none.
fn commit(line: &str) -> Option<&str> {
    let (head, _) = line.strip_prefix('[')?.split_once(']')?;
    let hash = head.split_whitespace().last()?;
    let is_hash = hash.len() >= 7 && hash.chars().all(|c| c.is_ascii_hexdigit());
    is_hash.then_some(hash)
}

/// Each thing a command shipped, in its order, with its words; `printed` is
/// what its answer says and `failed` whether the call did.
#[must_use]
pub fn each(shell: &Shell, printed: Option<&Printed>, failed: bool) -> Vec<(Ship, String)> {
    let nothing = Printed::default();
    let said = printed.unwrap_or(&nothing);
    let of = |ship: &Ship| match ship {
        Ship::Commit => match &said.commit {
            Some(hash) => Some(format!("commit {hash}")),
            // A clean status says "nothing to commit" too: only what is said
            // more often than the statuses asked is the commit's own.
            None => {
                (!failed && said.nothing_to_commit <= shell.statuses).then(|| "commit".to_string())
            }
        },
        Ship::Push => said.push.happened(failed).then(|| "pushed".to_string()),
        Ship::Opened => {
            let pull = said.pull.filter(|_| !said.not_opened)?;
            Some(format!("PR #{pull} opened"))
        }
        Ship::Merged(pull) => said.merge.happened(failed).then(|| match pull {
            Some(pull) => format!("PR #{pull} merged"),
            None => "PR merged".to_string(),
        }),
    };
    let shipped = shell.ships.iter();
    shipped
        .filter_map(|ship| Some((*ship, of(ship)?)))
        .collect()
}
