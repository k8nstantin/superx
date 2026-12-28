//! What became of the texts the calls put into files: put back, put into
//! several files, or taken out again.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, TimeDelta, Utc};

use crate::change::looks_at;
use crate::work::Work;

use super::steps::{End, Step};

/// What is known of the texts of one call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Known {
    /// Whether it put back what an earlier call took out of the same file.
    pub undoes: bool,
    /// How long the text it took out had stood, when a call of the range put
    /// it in.
    pub lived: Option<TimeDelta>,
    /// Whether its files are new: it wrote each of them whole, and nothing of
    /// the range had read, looked at or changed one before.
    pub made: bool,
}

/// Fills in what is known of the texts of `steps`, which are in the order of
/// time.
pub(super) fn know(steps: &mut [Step<'_, '_>]) {
    let mut taken_out: HashSet<(&str, u64)> = HashSet::new();
    let mut put_in: HashMap<u64, DateTime<Utc>> = HashMap::new();
    for step in steps.iter_mut().filter(|step| step.end == End::Answered) {
        let Some(file) = step.called.asked.file.as_deref() else {
            continue;
        };
        let texts = step.called.asked.did.texts;
        let at = step.at();
        step.known.undoes = texts
            .put
            .is_some_and(|put| taken_out.contains(&(file, put)));
        if let Some(out) = texts.out {
            taken_out.insert((file, out));
            step.known.lived = put_in.remove(&out).map(|since| at - since);
        }
        if let Some(put) = texts.put {
            put_in.insert(put, at);
        }
    }
}

/// Fills in which of `steps`, in the order of time, made new files by a
/// command: the lines of an agent say it only of its writing tools.
pub(super) fn made(work: &Work<'_>, steps: &mut [Step<'_, '_>]) {
    let mut met: HashSet<&str> = HashSet::new();
    for step in steps.iter_mut() {
        let asked = step.called.asked;
        let changed = step.change.as_ref();
        let files = changed.map_or(&[][..], |change| &change.files);
        let is_whole = changed.is_some_and(|change| !change.is_rewrite && change.added > 0);
        let is_a_command = asked.did.shell.is_some() && step.end == End::Answered;
        step.known.made = is_a_command && is_whole && files.iter().all(|file| !met.contains(file));
        met.extend(files);
        met.extend(looks_at(work, &step.called));
    }
}

/// The files each text was put into, of those put into more than one.
pub(super) fn copies<'a>(steps: &[Step<'_, 'a>]) -> Vec<BTreeSet<&'a str>> {
    let mut files: HashMap<u64, BTreeSet<&'a str>> = HashMap::new();
    for step in steps.iter().filter(|step| step.end == End::Answered) {
        let asked = step.called.asked;
        if let (Some(put), Some(file)) = (asked.did.texts.put, asked.file.as_deref()) {
            files.entry(put).or_default().insert(file);
        }
    }
    let mut copies: Vec<_> = files
        .into_values()
        .filter(|files| files.len() > 1)
        .collect();
    copies.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    copies.dedup();
    copies
}
