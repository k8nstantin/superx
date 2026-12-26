//! How far everything is captured at a moment, and what waits: for status.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::owner::Held;
use crate::rows::Reach;
use crate::tree::{Kind, Owner, Place, Walked};
use crate::waits::{Of, Trouble, Waits};

/// One transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcript {
    /// Its session's id.
    pub session: Option<String>,
    /// Its path.
    pub file: String,
    /// How far it is captured; none while that is not known.
    pub captured: Option<Reach>,
    /// Why it, or its owner, waits.
    pub failed: Option<Trouble>,
}

/// One side file that is there and not captured as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    /// Its session's id, when it has one.
    pub session: Option<String>,
    /// Its path.
    pub file: String,
    /// Why it, or its owner, waits.
    pub failed: Option<Trouble>,
}

/// All of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Progress {
    /// Every transcript seen or named by a position.
    pub transcripts: Vec<Transcript>,
    /// How many side files the positions name.
    pub side_files_captured: usize,
    /// The side files that wait.
    pub side_files_waiting: Vec<Waiting>,
    /// The folders that could not be listed.
    pub folders: Vec<(PathBuf, Trouble)>,
}

/// What a moment is made of.
#[derive(Clone, Copy)]
pub struct Moment<'a> {
    /// What is held of each owner.
    pub held: &'a BTreeMap<Owner, Held>,
    /// What waits.
    pub waits: &'a Waits,
    /// What the last whole walk found.
    pub walked: &'a Walked,
}

impl Moment<'_> {
    /// How far everything is at this moment.
    #[must_use]
    pub fn progress(&self) -> Progress {
        Progress {
            transcripts: self.transcripts(),
            side_files_captured: self.held.values().map(|h| h.versions().len()).sum(),
            side_files_waiting: self.side_files_waiting(),
            folders: self.folders(),
        }
    }

    /// Why the file at `path`, or its owner, waits.
    fn trouble(&self, path: &Path, owner: &Owner) -> Option<Trouble> {
        let own = self.waits.of(&Of::File(path.to_path_buf()));
        own.or_else(|| self.waits.of(&Of::Owner(owner.clone())))
    }

    fn transcripts(&self) -> Vec<Transcript> {
        let one = |path: &str, owner: &Owner| Transcript {
            session: owner.session().map(str::to_string),
            file: path.to_string(),
            captured: self.held.get(owner).map(|h| h.reach(path)),
            failed: self.trouble(Path::new(path), owner),
        };
        let mut out = Vec::new();
        let mut named = BTreeSet::new();
        for (owner, held) in self.held {
            for path in held.reaches().keys() {
                named.insert(path.as_str());
                out.push(one(path, owner));
            }
        }
        for place in self.places(Kind::Transcript) {
            let path = place.key();
            if !named.contains(path.as_str()) {
                out.push(one(&path, &place.owner));
            }
        }
        out
    }

    fn places(&self, kind: Kind) -> impl Iterator<Item = &Place> {
        let places = self.walked.files().map(|seen| &seen.place);
        places.filter(move |place| place.kind == kind)
    }

    fn side_files_waiting(&self) -> Vec<Waiting> {
        let is_captured = |place: &Place, version| {
            let held = self.held.get(&place.owner);
            held.is_some_and(|h| h.versions().get(&place.key()) == Some(version))
        };
        let mut out = Vec::new();
        for seen in self.walked.files() {
            let failed = self.trouble(&seen.place.path, &seen.place.owner);
            // One that was not looked at waits when it, and not another, failed.
            let waits = match &seen.version {
                Some(version) => !is_captured(&seen.place, version),
                None => failed.is_some(),
            };
            if seen.place.kind == Kind::Side && waits {
                out.push(Waiting {
                    session: seen.place.owner.session().map(str::to_string),
                    file: seen.place.key(),
                    failed,
                });
            }
        }
        out
    }

    fn folders(&self) -> Vec<(PathBuf, Trouble)> {
        let folders = self.waits.folders();
        folders
            .map(|(path, why)| (path.to_path_buf(), why))
            .collect()
    }
}
