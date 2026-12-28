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
    let denied = done.heard.denied.as_deref();
    refuser(denied, done.error.as_deref(), &params.refusals)
}

/// The same, by the kind the agent notes and by how the text of an error
/// begins.
pub(crate) fn refuser<'p>(
    denied: Option<&str>,
    error: Option<&str>,
    refusals: &'p [Refusal],
) -> Option<&'p str> {
    if let Some(kind) = denied {
        let known = REFUSERS.iter().find(|(begins, _)| kind.starts_with(begins));
        return Some(known.map_or(REFUSER, |(_, by)| by));
    }
    let error = error?;
    let is_one = |refusal: &&Refusal| {
        error.starts_with(&refusal.begins)
            && refusal
                .holds
                .as_ref()
                .is_none_or(|holds| error.contains(holds))
    };
    let refusal = refusals.iter().find(is_one);
    refusal.map(|refusal| refusal.by.as_str())
}
