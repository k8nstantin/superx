//! What one call changed of the work: the lines and the files.

use crate::did::{Edit, Shell, Written};
use crate::today::boxes::is_refused;
use crate::tools::{is_work, Does};
use crate::work::{Called, Work};

/// What a call changed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Change<'a> {
    /// Lines put in, where that is known.
    pub added: u64,
    /// Lines taken out, where that is known.
    pub replaced: u64,
    /// How many of its writes do not say how many lines they took out.
    pub unsaid: u64,
    /// Whether it changed a file where it lies.
    pub is_rewrite: bool,
    /// The files, those it names.
    pub files: Vec<&'a str>,
}

/// An edit that changed no line.
const NOTHING: Edit = Edit {
    added: 0,
    replaced: Some(0),
};

impl<'a> Change<'a> {
    /// What `called` changed; none when it changed nothing of the work.
    #[must_use]
    pub fn of(work: &Work<'_>, called: &Called<'a>) -> Option<Self> {
        match work.params.tools.does(&called.asked.tool) {
            Does::Write => Self::of_an_edit(work, called),
            Does::Shell => Self::of_a_command(work, called),
            Does::Read | Does::Other => None,
        }
    }

    fn of_an_edit(work: &Work<'_>, called: &Called<'a>) -> Option<Self> {
        let file = writes(work, called)?;
        // What the agent recorded goes before what the call says.
        let recorded = called.done.and_then(|done| done.edit);
        let edit = recorded.or(called.asked.did.edit)?;
        (edit != NOTHING).then(|| Self {
            added: edit.added,
            replaced: edit.replaced.unwrap_or(0),
            unsaid: u64::from(edit.replaced.is_none()),
            is_rewrite: edit.replaced != Some(0),
            files: vec![file],
        })
    }

    fn of_a_command(work: &Work<'_>, called: &Called<'a>) -> Option<Self> {
        let written = of_the_work(work, shell(work, called)?)?;
        let rewrites = written.iter().filter(|written| !written.is_whole).count();
        Some(Self {
            added: written.iter().filter_map(|written| written.added).sum(),
            replaced: 0,
            unsaid: crate::len64(rewrites),
            is_rewrite: rewrites > 0,
            files: written
                .iter()
                .filter_map(|written| written.file.as_deref())
                .collect(),
        })
    }
}

/// The file of the work a call of a writing tool writes; none when it is no
/// file of the work, and when the call failed.
pub fn writes<'a>(work: &Work<'_>, called: &Called<'a>) -> Option<&'a str> {
    let failed = called.done.is_some_and(|done| done.error.is_some());
    let file = called.asked.file.as_deref();
    file.filter(|file| !failed && is_work(file, work))
}

/// What the command of a call does; none when it was refused, and so did not
/// run.
pub fn shell<'a>(work: &Work<'_>, called: &Called<'a>) -> Option<&'a Shell> {
    let shell = called.asked.did.shell.as_deref();
    let refused = |done| is_refused(done, work.params);
    shell.filter(|_| !called.done.is_some_and(refused))
}

/// What a command writes of the work: the files, or something it does not
/// name; none when it writes nothing of it.
pub fn of_the_work<'a>(work: &Work<'_>, shell: &'a Shell) -> Option<Vec<&'a Written>> {
    let is_of_it = |written: &&Written| {
        let file = written.file.as_deref();
        file.is_none_or(|file| is_work(file, work))
    };
    let written: Vec<&Written> = shell.writes.iter().flatten().filter(is_of_it).collect();
    (!written.is_empty()).then_some(written)
}

/// The files of the work a call only looks at.
#[must_use]
pub fn looks_at<'a>(work: &Work<'_>, called: &Called<'a>) -> Vec<&'a str> {
    match work.params.tools.does(&called.asked.tool) {
        Does::Read => called.asked.file.as_deref().into_iter().collect(),
        Does::Shell => {
            let looks =
                shell(work, called).filter(|shell| shell.writes.is_none() && shell.only_looks);
            let files = looks.into_iter().flat_map(|shell| &shell.looks_at);
            let most = work.params.spans.files_of_a_call;
            files.take(most).map(|file| &**file).collect()
        }
        Does::Write | Does::Other => Vec::new(),
    }
}
