//! What landed on the main lines in the range, of the operator's own.

use serde::Serialize;
use ts_rs::TS;

use crate::ground::Ground;
use crate::sums::share;

use super::steps::Span;
use super::Num;

/// What landed in one repository.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Landed {
    /// Its product.
    pub name: String,
    /// Its main line.
    pub line: String,
    /// How many landings.
    pub commits: Num,
    /// Lines they brought.
    pub added: Num,
    /// Lines they took out.
    pub removed: Num,
    /// Lines taken out, of all lines changed.
    pub churn: Option<f64>,
}

/// What git puts before the name of a branch.
const BEFORE_A_NAME: [&str; 2] = ["refs/remotes/", "refs/heads/"];

/// Each repository with landings in the range, the most lines first. One that
/// brought more lines than the parameter says is not work of the range, and is
/// drawn apart in the section Worth.
#[must_use]
pub fn landed(span: &Span<'_, '_>, grounds: &[Ground<'_>]) -> Vec<Landed> {
    let most = span.work.params.limits.apart_lines;
    let of = |ground: &Ground<'_>| {
        let new = ground.own_landings().filter(|landing| {
            landing.at >= span.from && landing.added.saturating_add(landing.removed) <= most
        });
        let (commits, added, removed) = new.fold((0, 0, 0), |(n, added, removed), landing| {
            (n + 1, added + landing.added, removed + landing.removed)
        });
        let line = ground.main_line.as_deref().unwrap_or("");
        let short = BEFORE_A_NAME
            .iter()
            .find_map(|begins| line.strip_prefix(begins));
        (commits > 0).then(|| Landed {
            name: ground.product.to_string(),
            line: short.unwrap_or(line).to_string(),
            commits: Num(commits),
            added: Num(added),
            removed: Num(removed),
            churn: share(removed as f64, (added + removed) as f64),
        })
    };
    let mut landed: Vec<Landed> = grounds.iter().filter_map(of).collect();
    landed.sort_by(|a, b| b.added.cmp(&a.added).then_with(|| a.name.cmp(&b.name)));
    landed
}
