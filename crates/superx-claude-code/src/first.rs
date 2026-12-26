//! The owners a pass sees for the first time: their sessions and what their
//! newest positions say, asked for as one set.

use std::collections::BTreeMap;

use superx_jeffe::value::RecordId;
use superx_jeffe::{Directory, SessionName};

use crate::going::{Going, InFlight};
use crate::owner::{Held, On};
use crate::rows::{reaches_of, versions_of};
use crate::tree::{self, Owner, Theirs};
use crate::waits::Of;
use crate::Result;

/// The owners of `theirs` not in `held` yet and not waiting, held from now on.
/// When the ask fails, the set waits together; a position of the wrong shape
/// fails its owner alone, and nothing is written for it.
pub async fn sights(
    going: &mut Going<'_>,
    directory: &mut Directory,
    theirs: &BTreeMap<Owner, Theirs<'_>>,
    held: &mut BTreeMap<Owner, Held>,
) {
    let is_new = |owner: &Owner| !held.contains_key(owner) && !going.is_owner_waiting(owner);
    let set: Vec<(&Owner, &Theirs<'_>)> = theirs.iter().filter(|(o, _)| is_new(o)).collect();
    if set.is_empty() || going.is_cut() {
        return;
    }
    *going.in_flight = Some(InFlight::FirstSights);
    let found = match ask(&going.on, directory, &set).await {
        Ok(found) => found,
        Err(e) => return going.first_sights_failed(set.iter().map(|(owner, _)| *owner), &e),
    };
    for ((owner, _), found) in set.into_iter().zip(found) {
        match found {
            Ok(found) => {
                going.waits.end(&Of::Owner(owner.clone()));
                held.insert(owner.clone(), found);
            }
            Err(e) => going.owner_failed(owner, &e),
        }
    }
}

/// What each owner of `set` is gone on with: its session, made when it is
/// new, and what its newest positions say; nothing of any when a stop comes
/// between two calls.
async fn ask(
    on: &On<'_>,
    directory: &mut Directory,
    set: &[(&Owner, &Theirs<'_>)],
) -> Result<Vec<Result<Held>>> {
    let session = |(owner, theirs): &(&Owner, &Theirs<'_>)| {
        Some(SessionName {
            key: owner.session()?.to_string(),
            locator: tree::key(&theirs.first()?.place.locator()?),
        })
    };
    let names: Vec<SessionName> = set.iter().filter_map(session).collect();
    let sessions = directory.sessions(on.kernel, &names).await?;
    let owners = set.iter().map(|(owner, _)| *owner);
    let entities = entities_of(owners, sessions, &on.ids.agent);
    let mut positions = Vec::with_capacity(2);
    for cursor_type in [&on.ids.offset_type, &on.ids.version_type] {
        if on.is_stopped() {
            return Ok(Vec::new());
        }
        positions.push(on.kernel.positions(cursor_type, &entities).await?);
    }
    let versions = positions.pop().into_iter().flatten();
    let offsets = positions.pop().into_iter().flatten();
    let each = entities.into_iter().zip(offsets.zip(versions));
    let held = each.map(|(entity, (offsets, versions))| {
        let reaches = reaches_of(offsets.as_ref())?;
        let versions = versions_of(versions.as_ref())?;
        Ok(Held::new(entity, reaches, versions))
    });
    Ok(held.collect())
}

/// The entity of each of `owners`, in their order: the next of `sessions`,
/// which has one for each that is a session, or `agent`.
pub fn entities_of<'a>(
    owners: impl Iterator<Item = &'a Owner>,
    sessions: Vec<RecordId>,
    agent: &RecordId,
) -> Vec<RecordId> {
    let mut sessions = sessions.into_iter();
    let entity = |owner: &Owner| match owner {
        Owner::Session(_) => sessions.next(),
        Owner::Agent => Some(agent.clone()),
    };
    owners.filter_map(entity).collect()
}
