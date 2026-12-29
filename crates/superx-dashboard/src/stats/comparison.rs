//! The section Model comparison, of all that is held: what each model wrote,
//! what of it landed and is still there, and what it took.

use std::collections::{BTreeMap, BTreeSet};

use chrono::TimeDelta;
use serde::Serialize;
use ts_rs::TS;

use crate::change::Change;
use crate::ground::Ground;
use crate::labels::{self, Label};
use crate::say::whole;
use crate::size::Scale;
use crate::work::{Mind, Work, Worked};

use super::credit::{credits, Credits, Fate, Id};
use super::fleet::broken_in_on;
use super::Num;

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Comparison {
    /// Each model, the most tokens written first.
    pub models: Vec<Compared>,
    /// The lines of each model in each repository it landed in.
    pub products: Vec<InProduct>,
    /// Each switch from one model to another inside a session, the most
    /// frequent first.
    pub switches: Vec<Switch>,
    /// The files whose lines are not known, and are counted nowhere.
    pub left_out: Num,
    /// The products that are not judged yet, and are counted nowhere.
    pub not_judged: Vec<String>,
    /// How long after a switch its lines are counted: `first hour`.
    pub after_switch: String,
}

/// One model.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Compared {
    /// Its name.
    pub name: String,
    /// Its colour.
    pub colour: String,
    /// Whether there is enough of it to compare it by.
    pub is_enough: bool,
    /// What a token of it is in the one size; none when that is not known.
    pub one: Option<f64>,
    /// The tokens it wrote.
    pub written: Num,
    /// Of those, the ones of work that landed.
    pub landed_tokens: Num,
    /// Of those, the ones of work that is still written to.
    pub in_work: Num,
    /// Of those, the ones of work that never landed.
    pub never_landed: Num,
    /// Of those, the ones in work that is still there.
    pub kept_tokens: Num,
    /// Its lines that landed.
    pub landed: Num,
    /// Of those, the ones still there.
    pub kept: Num,
    /// The operator's turns it answered first.
    pub turns: Num,
    /// Of those, the ones in work that is still there.
    pub kept_turns: f64,
    /// How often the operator broke in on it; none when the lines of its agent
    /// never say so.
    pub stepped_in: Option<Num>,
    /// The tokens it carried into a reply in the middle.
    pub context: Num,
    /// The most it carried into one.
    pub context_most: Num,
    /// How long it worked: `33 h`.
    pub worked: String,
}

/// The lines of a model in one product.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct InProduct {
    /// The product.
    pub product: String,
    /// The name of the model.
    pub model: String,
    /// The lines that landed.
    pub landed: Num,
    /// Of those, the ones still there.
    pub kept: Num,
}

/// A switch from one model to another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Switch {
    /// The model before.
    pub from: String,
    /// The model after.
    pub to: String,
    /// How often.
    pub times: Num,
    /// Lines put in right after.
    pub added: Num,
    /// Lines taken out right after.
    pub removed: Num,
}

/// What a model did, beside what became of it.
#[derive(Default)]
struct Did {
    contexts: Vec<u64>,
    working: TimeDelta,
    stepped_in: Option<u64>,
}

/// The section, of everything `work` holds.
#[must_use]
pub fn comparison(work: &Work<'_>, grounds: &[Ground<'_>]) -> Comparison {
    let credits = credits(work, grounds);
    let mut did: BTreeMap<&Id, Did> = BTreeMap::new();
    let counts = |worked: &Worked<'_>| credits.counts(&worked.place);
    let broken_in = broken_in_on(work, work.from);
    // An agent whose lines never say that it was broken in on does not say it.
    let says_it: BTreeSet<&str> = broken_in
        .iter()
        .map(|(worked, _)| &*worked.session.agent)
        .collect();
    for worked in work.replies.iter().filter(|worked| counts(worked)) {
        let of = did.entry(&worked.mind.model).or_default();
        let tokens = &worked.reply.piece.tokens;
        of.contexts.push(tokens.read());
        of.working += worked.working_time();
        if says_it.contains(&*worked.session.agent) {
            of.stepped_in.get_or_insert(0);
        }
    }
    for (worked, n) in broken_in.iter().filter(|(worked, _)| counts(worked)) {
        let of = did.entry(&worked.mind.model).or_default();
        *of.stepped_in.get_or_insert(0) += n;
    }
    let mut models: Vec<Compared> = credits
        .models
        .iter()
        .map(|(model, fate)| {
            compared(
                work,
                (model, fate),
                std::mem::take(did.entry(model).or_default()),
            )
        })
        .collect();
    models.sort_by_key(|model| std::cmp::Reverse(model.written));
    let after = work.params.comparing.after_switch_secs;
    let after = i64::try_from(after).ok().and_then(TimeDelta::try_seconds);
    let after = after.unwrap_or(TimeDelta::MAX / 4);
    Comparison {
        models,
        products: products(work, &credits),
        switches: switches(work, after),
        left_out: Num(crate::len64(credits.left_out)),
        not_judged: credits.not_judged.iter().map(ToString::to_string).collect(),
        after_switch: if after == TimeDelta::hours(1) {
            "first hour".to_string()
        } else {
            format!("{} after", crate::say::time(after))
        },
    }
}

fn label(work: &Work<'_>, model: &Id) -> Label {
    let mind = Mind {
        model: model.clone(),
        effort: None,
    };
    labels::mind(work, &mind)
}

fn compared(work: &Work<'_>, (model, fate): (&Id, &Fate), mut did: Did) -> Compared {
    let label = label(work, model);
    did.contexts.sort_unstable();
    let middle = did.contexts.get(did.contexts.len() / 2);
    let least = work.params.comparing;
    let kept = whole(fate.lines.kept);
    let gone_into = fate.landed_tokens.saturating_add(fate.in_work);
    Compared {
        name: label.model,
        colour: label.colour,
        is_enough: fate.landed_turns >= least.least_turns && kept >= least.least_lines,
        one: match work.sizes.scale(model) {
            Scale::By(by) => Some(by),
            Scale::Without(_) => None,
        },
        written: Num(fate.written),
        landed_tokens: Num(fate.landed_tokens),
        in_work: Num(fate.in_work),
        never_landed: Num(fate.written.saturating_sub(gone_into)),
        kept_tokens: Num(whole(fate.kept_tokens)),
        landed: Num(whole(fate.lines.landed)),
        kept: Num(kept),
        turns: Num(fate.turns),
        kept_turns: fate.kept_turns,
        stepped_in: did.stepped_in.map(Num),
        context: Num(middle.copied().unwrap_or(0)),
        context_most: Num(did.contexts.last().copied().unwrap_or(0)),
        worked: crate::say::time(did.working),
    }
}

fn products(work: &Work<'_>, credits: &Credits<'_>) -> Vec<InProduct> {
    let each = credits.products.iter();
    let each = each.map(|((product, model), lines)| InProduct {
        product: product.to_string(),
        model: label(work, model).model,
        landed: Num(whole(lines.landed)),
        kept: Num(whole(lines.kept)),
    });
    each.collect()
}

/// Every switch inside a session, and what was put in and taken out in the
/// time `after` it.
fn switches(work: &Work<'_>, after: TimeDelta) -> Vec<Switch> {
    let mut counted: BTreeMap<(&Id, &Id), (u64, u64, u64)> = BTreeMap::new();
    for seen in &work.sessions {
        let all = work.replies_of(seen);
        let own = all
            .iter()
            .filter(|worked| worked.reply.piece.helper.is_none());
        let mut before: Option<&Worked<'_>> = None;
        for worked in own {
            let (to, at) = (&worked.mind.model, worked.at());
            let from = before
                .replace(worked)
                .map_or(to, |before| &before.mind.model);
            if from == to {
                continue;
            }
            let (times, added, removed) = counted.entry((from, to)).or_default();
            *times += 1;
            let calls = all.iter().flat_map(|worked| &worked.calls);
            let soon =
                calls.filter(|called| at <= called.asked.at && called.asked.at - at <= after);
            for change in soon.filter_map(|called| Change::of(work, called)) {
                *added += change.added;
                *removed += change.replaced;
            }
        }
    }
    let named = counted
        .into_iter()
        .map(|((from, to), (times, added, removed))| Switch {
            from: label(work, from).model,
            to: label(work, to).model,
            times: Num(times),
            added: Num(added),
            removed: Num(removed),
        });
    let mut switches: Vec<Switch> = named.collect();
    switches.sort_by_key(|switch| std::cmp::Reverse(switch.times));
    switches
}
