//! One owner's turn in a pass: its batch kept from before, then each of its
//! transcripts, then its side files. What a try of a file does is
//! [`crate::follow`]'s; what becomes of one that failed is [`Going`]'s.

use std::collections::BTreeSet;
use std::ops::ControlFlow;
use std::path::Path;

use crate::follow::{follow, follow_side_files, Changed};
use crate::going::{Going, InFlight};
use crate::owner::{send_kept, Held};
use crate::tree::{Owner, Place, Seen, Theirs, Walked};
use crate::waits::Of;
use crate::Error;

/// The turn of `owner`, whose files are `theirs`, on what is `held` of it. It
/// ends where the owner begins to wait, or the pass ends.
pub async fn take(
    going: &mut Going<'_>,
    (owner, theirs): (&Owner, &Theirs<'_>),
    held: &mut Held,
    walked: &Walked,
) {
    if kept(going, owner, held).await.is_break() {
        return;
    }
    for seen in &theirs.transcripts {
        if transcript(going, seen, held).await.is_break() {
            return;
        }
    }
    if let Some(changed) = changed(going, theirs, held, walked) {
        side_files(going, owner, held, &changed).await;
    }
}

/// The batch kept, sent again. Refused for good, it is let go: its files have
/// failed, and the owner's others go on.
async fn kept(going: &mut Going<'_>, owner: &Owner, held: &mut Held) -> ControlFlow<()> {
    let owed = held.owed();
    if !owed.is_empty() {
        *going.in_flight = Some(InFlight::Kept(owner.clone()));
        match send_kept(&going.on, held, going.report).await {
            Ok(()) => {}
            Err(e) if e.is_refusal() => all_failed(going, held, &owed, &e).await,
            Err(e) => {
                going.owner_failed(owner, &e);
                return ControlFlow::Break(());
            }
        }
    }
    going.waits.end(&Of::Owner(owner.clone()));
    ControlFlow::Continue(())
}

async fn all_failed(going: &mut Going<'_>, held: &Held, places: &[Place], e: &Error) {
    for place in places {
        going.file_failed(Some(held), place, e).await;
    }
}

async fn transcript(going: &mut Going<'_>, seen: &Seen, held: &mut Held) -> ControlFlow<()> {
    if going.is_cut() {
        return ControlFlow::Break(());
    }
    let place = &seen.place;
    let Some(version) = seen.version else {
        return ControlFlow::Continue(()); // it waits, or could not be looked at
    };
    if going.is_waiting(place, version) {
        return ControlFlow::Continue(());
    }
    *going.in_flight = Some(InFlight::Transcript(place.clone()));
    match follow(&going.on, held, (place, version.bytes), going.report).await {
        Ok(()) => going.waits.end(&Of::File(place.path.clone())),
        Err(e) if is_of_the_file(&e) => going.file_failed(Some(held), place, &e).await,
        Err(e) => {
            going.owner_failed(&place.owner, &e);
            return ControlFlow::Break(());
        }
    }
    ControlFlow::Continue(())
}

/// The side files of `theirs` that are not captured as they are and do not
/// wait, and the paths of those captured that are gone; none when there is
/// nothing to try.
fn changed<'a>(
    going: &mut Going<'_>,
    theirs: &Theirs<'a>,
    held: &Held,
    walked: &Walked,
) -> Option<Changed<'a>> {
    let mut files = Vec::new();
    for seen in &theirs.side {
        let Some(version) = seen.version else {
            continue; // it waits, or could not be looked at
        };
        if held.versions().get(&seen.place.key()) == Some(&version) {
            going.waits.end(&Of::File(seen.place.path.clone()));
        } else if !going.is_waiting(&seen.place, version) {
            files.push((&seen.place, version));
        }
    }
    if files.is_empty() || going.is_cut() {
        return None;
    }
    let captured = held.versions().keys();
    let gone = captured.filter(|path| walked.is_gone(Path::new(path)));
    let gone: BTreeSet<String> = gone.cloned().collect();
    Some(Changed { files, gone })
}

async fn side_files(going: &mut Going<'_>, owner: &Owner, held: &mut Held, changed: &Changed<'_>) {
    *going.in_flight = Some(InFlight::SideFiles(owner.clone()));
    let mut failed = Vec::new();
    let tried = follow_side_files(&going.on, held, changed, &mut failed, going.report).await;
    for (place, version) in &changed.files {
        if held.versions().get(&place.key()) == Some(version) {
            going.waits.end(&Of::File(place.path.clone()));
        }
    }
    for each in &failed {
        all_failed(going, held, &each.places, &each.error).await;
    }
    if let Err(e) = tried {
        going.owner_failed(owner, &e);
    }
}

/// Whether `e` is of the file or the line tried, and not of the database: a
/// write refused for its own sake is.
fn is_of_the_file(e: &Error) -> bool {
    match e {
        Error::Kernel(_) => e.is_refusal(),
        Error::Io { .. }
        | Error::TimedOut { .. }
        | Error::LineTooLong { .. }
        | Error::FileTooLarge { .. } => true,
        Error::FolderTooDeep { .. }
        | Error::BadPosition { .. }
        | Error::BadSwitch
        | Error::NotJson { .. }
        | Error::Command(_) => false,
    }
}
