//! What left this machine: the tokens sent, and what the files and answers
//! put into the contexts held.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;
use ts_rs::TS;

use crate::marks::Mark;
use crate::say::Amount;
use crate::sums::Both;
use crate::tools::Does;

use super::steps::{End, Span, Step};
use super::{top, Num};

/// What was sent.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Exposure {
    /// Tokens sent new.
    pub fresh: Amount,
    /// Tokens put into the store at the provider.
    pub stored: Amount,
    /// Tokens served back from it.
    pub cached: Amount,
    /// Bytes of text the calls put into the contexts.
    pub bytes: Num,
    /// Files read.
    pub files: Num,
    /// Of how many products.
    pub products: Num,
    /// Pictures and documents.
    pub attached: Num,
    /// Answers with a credential in them.
    pub secrets: Num,
    /// Files read of another product than the one worked on, or of none.
    pub outside: Num,
    /// Those files, for the pointer.
    pub outside_files: Vec<String>,
}

/// What `span` sent.
#[must_use]
pub fn exposure(span: &Span<'_, '_>) -> Exposure {
    let work = span.work;
    let (mut fresh, mut stored, mut cached) = (Both::default(), Both::default(), Both::default());
    for (_, worked) in &span.replies {
        let tokens = &worked.reply.piece.tokens;
        fresh.add(tokens.new, worked.scale);
        stored.add(tokens.stored(), worked.scale);
        cached.add(tokens.cached, worked.scale);
    }
    let mut files = BTreeSet::new();
    let mut products = BTreeSet::new();
    let mut outside: BTreeMap<&str, u64> = BTreeMap::new();
    for step in &span.steps {
        for file in reads(span, step) {
            let product = work.outside.products.holding(Path::new(file), work.params);
            let here = &step.worked.place.product;
            let is_known = product.is_some() || !work.params.scratch.has(file);
            if is_known && here.is_some() && product != *here {
                *outside.entry(file).or_default() += 1;
            }
            products.extend(product);
            files.insert(file);
        }
    }
    let heard = || {
        span.steps
            .iter()
            .filter_map(|step| Some(&step.called.done?.heard))
    };
    let is_attached = |mark: &Mark| *mark == Mark::Attached;
    let sessions = work.sessions.iter();
    Exposure {
        fresh: work.amount(fresh),
        stored: work.amount(stored),
        cached: work.amount(cached),
        bytes: Num(heard().map(|heard| heard.bytes).sum()),
        files: Num(crate::len64(files.len())),
        products: Num(crate::len64(products.len())),
        attached: Num(sessions
            .map(|seen| seen.facts.marks.count(span.from, is_attached))
            .sum()),
        secrets: Num(crate::len64(
            heard().filter(|heard| heard.has_secret).count(),
        )),
        outside: Num(outside.values().sum()),
        outside_files: named(outside, work.params.lists.long),
    }
}

/// The files a call read: the one its tool reads, or those its command looks
/// at. What a search goes through is not named by the lines.
fn reads<'a>(span: &Span<'_, 'a>, step: &Step<'_, 'a>) -> Vec<&'a str> {
    let asked = step.called.asked;
    if step.end == End::Refused {
        return Vec::new();
    }
    match span.work.params.tools.does(&asked.tool) {
        Does::Read => asked.file.as_deref().into_iter().collect(),
        Does::Shell => {
            let shell = asked.did.shell.iter();
            let files = shell.flat_map(|shell| &shell.looks_at);
            let most = span.work.params.spans.files_of_a_call;
            files.take(most).map(|file| &**file).collect()
        }
        Does::Write | Does::Other => Vec::new(),
    }
}

/// The `most` files read most often, and how many more there are.
fn named(files: BTreeMap<&str, u64>, most: usize) -> Vec<String> {
    let more = files.len().saturating_sub(most);
    let mut named: Vec<String> = top(files, most)
        .into_iter()
        .map(|file| file.whole)
        .collect();
    if more > 0 {
        named.push(format!("and {more} more"));
    }
    named
}
