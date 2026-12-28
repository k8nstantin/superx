//! Who refused a call.

use crate::facts::Done;
use crate::params::{Params, Refusal};

/// Whether a call was refused, and so did not run.
pub(crate) fn is_refused(done: &Done, params: &Params) -> bool {
    refused_by(done, params).is_some()
}

/// Who refused, by the kind the agent notes: how each begins, and who it is.
const REFUSERS: [(&str, &str); 3] = [
    ("user", "you"),
    ("automode", "auto mode"),
    ("permission", "a permission rule"),
];
/// Who refused when the kind is none of them.
const REFUSER: &str = "the agent's program";

/// Who refused a call; none for one that failed.
pub(crate) fn refused_by<'p>(done: &Done, params: &'p Params) -> Option<&'p str> {
    if let Some(kind) = &done.heard.denied {
        let known = REFUSERS.iter().find(|(begins, _)| kind.starts_with(begins));
        return Some(known.map_or(REFUSER, |(_, by)| by));
    }
    let error = done.error.as_deref()?;
    let is_one = |refusal: &&Refusal| {
        error.starts_with(&refusal.begins)
            && refusal
                .holds
                .as_ref()
                .is_none_or(|holds| error.contains(holds))
    };
    let refusal = params.refusals.iter().find(is_one);
    refusal.map(|refusal| refusal.by.as_str())
}
