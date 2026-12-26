//! What is under a root: which file is a transcript, which a side file, and
//! whose each is. No kernel and no clock.
//!
//! Under a root is one folder for each project. `PROJECT/SESSION.jsonl` is a
//! session's transcript, and so is every `*.jsonl` at any depth under
//! `PROJECT/SESSION/subagents/`. Every other regular file under a project is a
//! side file, kept whole. A link is not followed.
//!
//! The folders are walked with a list of those still to do. One that cannot
//! be listed fails alone, and nothing is concluded from what was not seen.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use superx_jeffe::value::Uuid;
use tokio::sync::watch;

use crate::disk::{list, look, Entry, Files, Version};
use crate::{Error, Result};

/// The folder in a session's own folder that holds its subagents' transcripts.
const SUBAGENTS: &str = "subagents";
/// What a transcript's name ends in.
const JSON_LINES: &str = "jsonl";

/// Whose a file is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
    /// A session's, by its id.
    Session(String),
    /// Of no session: the agent's.
    Agent,
}

impl Owner {
    /// The session's id, when it is a session.
    #[must_use]
    pub fn session(&self) -> Option<&str> {
        match self {
            Self::Session(key) => Some(key),
            Self::Agent => None,
        }
    }
}

/// How a file is captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Line by line, as it grows.
    Transcript,
    /// Whole, each time it changed.
    Side,
}

/// One file: where it is, what it is and whose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Whose it is.
    pub owner: Owner,
    /// How it is captured.
    pub kind: Kind,
    /// Its project's folder.
    pub project: PathBuf,
    /// Its full path.
    pub path: PathBuf,
}

impl Place {
    /// The file at `path` in the folder of `project`: none when it is not in
    /// there.
    #[must_use]
    pub fn of(project: &Path, path: &Path) -> Option<Self> {
        let mut parts = path.strip_prefix(project).ok()?.iter();
        let (first, second, third) = (parts.next()?, parts.next(), parts.next());
        let is_lines = path.extension().is_some_and(|e| e == JSON_LINES);
        let (kind, owner) = match (second, third) {
            (None, _) if is_lines => (Kind::Transcript, session(path.file_stem()?)),
            (Some(second), Some(_)) if is_lines && second == SUBAGENTS => {
                (Kind::Transcript, session(first))
            }
            (Some(_), _) if is_uuid(first) => (Kind::Side, session(first)),
            (_, _) => (Kind::Side, Owner::Agent),
        };
        Some(Self {
            owner,
            kind,
            project: project.to_path_buf(),
            path: path.to_path_buf(),
        })
    }

    /// The file at `path`, its project not known: what [`Place::of`] says of
    /// it, unless a folder above the project is itself named as a session or
    /// as the subagents' folder is.
    #[must_use]
    pub fn by_path_alone(kind: Kind, path: &Path) -> Option<Self> {
        let folder = path.parent()?;
        let is_session = |above: &Path, next: Option<&OsStr>| match kind {
            Kind::Transcript => next.is_some_and(|n| n == SUBAGENTS),
            Kind::Side => above.file_name().is_some_and(is_uuid),
        };
        let mut found = None;
        let mut below = None;
        // Upwards, so that the last one found is the topmost.
        for above in folder.ancestors() {
            if is_session(above, below) {
                found = above.file_name().zip(above.parent());
            }
            below = above.file_name();
        }
        let (owner, project) = match (found, kind) {
            (Some((name, project)), _) => (session(name), project),
            (None, Kind::Transcript) => (session(path.file_stem()?), folder),
            (None, Kind::Side) => (Owner::Agent, folder),
        };
        Some(Self {
            owner,
            kind,
            project: project.to_path_buf(),
            path: path.to_path_buf(),
        })
    }

    /// The path as the database and the log hold it.
    #[must_use]
    pub fn key(&self) -> String {
        key(&self.path)
    }

    /// Where its session's own transcript is, whichever file of the session
    /// this one is: none for a file of no session.
    #[must_use]
    pub fn locator(&self) -> Option<PathBuf> {
        let session = self.owner.session()?;
        Some(self.project.join(format!("{session}.{JSON_LINES}")))
    }
}

/// `path` as the database and the log hold it.
#[must_use]
pub fn key(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn session(name: &OsStr) -> Owner {
    Owner::Session(name.to_string_lossy().into_owned())
}

/// Whether `name` has the shape Claude Code gives a session's id.
fn is_uuid(name: &OsStr) -> bool {
    let same = |name: &str| {
        // The parser takes a UUID without its hyphens or in braces too.
        let read = name.parse::<Uuid>();
        read.is_ok_and(|uuid| uuid.to_string().eq_ignore_ascii_case(name))
    };
    name.to_str().is_some_and(same)
}

/// How a walk goes.
#[derive(Clone, Copy)]
pub struct Walk<'a> {
    /// Where the projects are.
    pub roots: &'a [PathBuf],
    /// The deepest folder looked into, counted from its project's.
    pub folder_depth_max: u64,
    /// The time limit of one listing and of one look.
    pub limit: Duration,
    /// The files not looked at and the folders not listed this time.
    pub left_alone: &'a BTreeSet<PathBuf>,
    /// The stop, honoured between two of them.
    pub stop: &'a watch::Receiver<bool>,
}

/// A file seen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The file.
    pub place: Place,
    /// Its version now: none when it was left alone or could not be looked at.
    pub version: Option<Version>,
}

/// The files of one owner, each kind in the order of their paths.
#[derive(Debug, Default)]
pub struct Theirs<'a> {
    /// Its transcripts.
    pub transcripts: Vec<&'a Seen>,
    /// Its side files.
    pub side: Vec<&'a Seen>,
}

impl Theirs<'_> {
    /// Of an owner without files.
    pub const NONE: Self = Self {
        transcripts: Vec::new(),
        side: Vec::new(),
    };

    /// Any one of them, the same each time.
    #[must_use]
    pub fn first(&self) -> Option<&Seen> {
        let first = self.transcripts.first().or_else(|| self.side.first());
        first.copied()
    }
}

/// What a walk found.
#[derive(Debug, Default)]
pub struct Walked {
    /// Every file seen, by its path as text: a session's own transcript comes
    /// before what lies in the folder of the same name.
    files: BTreeMap<OsString, Seen>,
    /// The folders that could not be listed, and why.
    pub failed_folders: Vec<(PathBuf, Error)>,
    /// The files that could not be looked at, and why.
    pub failed_files: Vec<(Place, Error)>,
    /// The folders whose files were not seen.
    unlisted: BTreeSet<PathBuf>,
    /// The roots that were walked: none when a stop cut it short, so that
    /// nothing counts as gone.
    walked: Vec<PathBuf>,
}

impl Walked {
    /// The files seen, by their owners in the order of the owners' keys.
    #[must_use]
    pub fn by_owner(&self) -> BTreeMap<Owner, Theirs<'_>> {
        let mut out: BTreeMap<Owner, Theirs<'_>> = BTreeMap::new();
        for seen in self.files.values() {
            let theirs = out.entry(seen.place.owner.clone()).or_default();
            match seen.place.kind {
                Kind::Transcript => theirs.transcripts.push(seen),
                Kind::Side => theirs.side.push(seen),
            }
        }
        out
    }

    /// Every file seen, in the order of their paths.
    pub fn files(&self) -> impl Iterator<Item = &Seen> {
        self.files.values()
    }

    /// Whether the file or folder at `path` is under a root that was walked.
    #[must_use]
    pub fn is_looked_for(&self, path: &Path) -> bool {
        self.walked.iter().any(|root| path.starts_with(root))
    }

    /// How many files were seen.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether none was.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Whether nothing waits at `path` any more: no file was seen there, and
    /// it and every folder above it were listed or are gone.
    #[must_use]
    pub fn is_gone(&self, path: &Path) -> bool {
        !self.files.contains_key(path.as_os_str())
            && self.is_looked_for(path)
            && !path.ancestors().any(|at| self.unlisted.contains(at))
    }

    fn unlisted(&mut self, folder: PathBuf, why: Option<Error>) {
        if let Some(why) = why {
            self.failed_folders.push((folder.clone(), why));
        }
        self.unlisted.insert(folder);
    }
}

/// A folder still to do.
struct Folder {
    path: PathBuf,
    /// Its project's folder; none for a root.
    project: Option<PathBuf>,
    /// How deep it is, counted from its project's.
    depth: u64,
}

impl Folder {
    /// The folder `name` in this one.
    fn inner(&self, name: &OsStr) -> Self {
        let path = self.path.join(name);
        match &self.project {
            Some(project) => Self {
                project: Some(project.clone()),
                depth: self.depth.saturating_add(1),
                path,
            },
            None => Self {
                project: Some(path.clone()),
                depth: 0,
                path,
            },
        }
    }
}

/// Every file under the roots, each with its version now. A root that is not
/// there holds none, and so does a folder that is gone since it was listed.
pub async fn walk(files: &Arc<dyn Files>, how: Walk<'_>) -> Walked {
    let mut out = Walked {
        walked: how.roots.to_vec(),
        ..Walked::default()
    };
    let root = |path: &PathBuf| Folder {
        path: path.clone(),
        project: None,
        depth: 0,
    };
    let mut to_do: Vec<Folder> = how.roots.iter().map(root).collect();
    // It ends: every folder is done once, and a link to one is not followed.
    while let Some(folder) = to_do.pop() {
        if *how.stop.borrow() {
            break;
        }
        if how.left_alone.contains(&folder.path) {
            out.unlisted(folder.path, None);
            continue;
        }
        match how.list(files, &folder).await {
            Ok(entries) => {
                how.go_through(files, &folder, entries, &mut to_do, &mut out)
                    .await
            }
            Err(e) => out.unlisted(folder.path, Some(e)),
        }
    }
    if *how.stop.borrow() {
        out.walked.clear();
    }
    out
}

impl Walk<'_> {
    async fn list(&self, files: &Arc<dyn Files>, folder: &Folder) -> Result<Vec<Entry>> {
        if folder.depth > self.folder_depth_max {
            return Err(Error::FolderTooDeep {
                path: folder.path.clone(),
                max: self.folder_depth_max,
            });
        }
        list(files, &folder.path, self.limit).await
    }

    /// What `folder` holds: its folders are to be done, its files looked at. A
    /// file that lies in a root itself is no project's, and is not seen.
    async fn go_through(
        &self,
        files: &Arc<dyn Files>,
        folder: &Folder,
        entries: Vec<Entry>,
        to_do: &mut Vec<Folder>,
        out: &mut Walked,
    ) {
        for entry in entries {
            let name = match entry {
                Entry::Folder(name) => {
                    to_do.push(folder.inner(&name));
                    continue;
                }
                Entry::File(name) => name,
            };
            let of = |project: &PathBuf| Place::of(project, &folder.path.join(&name));
            let Some(place) = folder.project.as_ref().and_then(of) else {
                continue; // a file in a root itself: Claude Code keeps none there
            };
            if *self.stop.borrow() {
                return;
            }
            self.see(files, place, out).await;
        }
    }

    async fn see(&self, files: &Arc<dyn Files>, place: Place, out: &mut Walked) {
        let version = if self.left_alone.contains(&place.path) {
            None
        } else {
            match look(files, &place.path, self.limit).await {
                Ok(None) => return, // gone since it was listed
                Ok(version) => version,
                Err(e) => {
                    out.failed_files.push((place.clone(), e));
                    None
                }
            }
        };
        let seen = Seen { place, version };
        let path = seen.place.path.clone().into_os_string();
        out.files.insert(path, seen);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::disk::Disk;

    const S: &str = "0a1b2c3d-0000-4000-8000-00000000000a";
    const T: &str = "0a1b2c3d-0000-4000-8000-00000000000b";

    /// A scratch folder, removed when dropped, a failed test included.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "superx-claude-code-tree-{}",
                superx_jeffe::value::Uuid::new_v7()
            ));
            std::fs::create_dir_all(&dir).expect("scratch");
            Self(dir)
        }

        fn put(&self, at: &str) -> PathBuf {
            let path = self.0.join(at);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
            std::fs::write(&path, b"{}\n").expect("write");
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let removed = std::fs::remove_dir_all(&self.0);
            assert!(
                removed.is_ok() || std::thread::panicking(),
                "scratch {} not removed: {removed:?}",
                self.0.display()
            );
        }
    }

    /// A file or folder shut, opened again when dropped.
    struct Shut(PathBuf);

    impl Shut {
        fn new(at: &Path) -> Self {
            std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o000)).expect("shut");
            Self(at.to_path_buf())
        }
    }

    impl Drop for Shut {
        fn drop(&mut self) {
            let opened = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
            assert!(opened.is_ok() || std::thread::panicking(), "{opened:?}");
        }
    }

    async fn walked(roots: &[PathBuf], depth: u64, left_alone: &[&Path]) -> Walked {
        let files: Arc<dyn Files> = Arc::new(Disk);
        let left_alone = left_alone.iter().map(|p| p.to_path_buf()).collect();
        let (_never, stop) = watch::channel(false);
        let how = Walk {
            roots,
            folder_depth_max: depth,
            limit: crate::params::fallback(None).params.call_limit(),
            left_alone: &left_alone,
            stop: &stop,
        };
        walk(&files, how).await
    }

    fn all(w: &Walked) -> Vec<(String, Kind, Option<String>)> {
        let of = |s: &Seen| {
            let session = s.place.owner.session().map(str::to_string);
            let at = s.place.path.strip_prefix(&s.place.project);
            (key(at.expect("in its project")), s.place.kind, session)
        };
        w.files.values().map(of).collect()
    }

    /// Every place of the format, with what the file there is and whose.
    fn cases() -> Vec<(String, Kind, Option<&'static str>)> {
        use Kind::{Side, Transcript};
        vec![
            (format!("{S}.jsonl"), Transcript, Some(S)),
            ("odd-name.jsonl".to_string(), Transcript, Some("odd-name")),
            (format!("{S}/subagents/agent-1.jsonl"), Transcript, Some(S)),
            (
                format!("{S}/subagents/workflows/r1/journal.jsonl"),
                Transcript,
                Some(S),
            ),
            (
                format!("{S}/subagents/subagents/agent-2.jsonl"),
                Transcript,
                Some(S),
            ),
            (format!("{S}/subagents/agent-1.meta.json"), Side, Some(S)),
            (format!("{S}/tool-results/a.txt"), Side, Some(S)),
            (format!("{S}/tool-results/{T}/b.txt"), Side, Some(S)),
            (format!("{S}/tool-results/lines.jsonl"), Side, Some(S)),
            (format!("{S}/lines.jsonl"), Side, Some(S)),
            (format!("{S}/subagents.jsonl"), Side, Some(S)),
            ("memory/MEMORY.md".to_string(), Side, None),
            ("memory/lines.jsonl".to_string(), Side, None),
            ("loose.json".to_string(), Side, None),
            (".jsonl".to_string(), Side, None),
            (format!("{S}.txt"), Side, None),
        ]
    }

    #[tokio::test]
    async fn every_file_is_a_transcript_or_a_side_file_and_has_one_owner() {
        let root = Scratch::new();
        for (at, ..) in cases() {
            root.put(&format!("-proj/{at}"));
        }
        root.put("not-in-a-project.jsonl");
        std::os::unix::fs::symlink(root.0.join("-proj"), root.0.join("-linked")).expect("a link");
        let file = root.0.join(format!("-proj/{S}.jsonl"));
        let linked = root.0.join("-proj/linked.jsonl");
        std::os::unix::fs::symlink(file, linked).expect("a link");
        let w = walked(std::slice::from_ref(&root.0), 16, &[]).await;
        let mut wanted: Vec<_> = cases()
            .into_iter()
            .map(|(at, kind, session)| (at, kind, session.map(str::to_string)))
            .collect();
        let mut found = all(&w);
        wanted.sort();
        found.sort();
        assert_eq!(found, wanted);
        assert!(w.failed_files.is_empty() && w.failed_folders.is_empty());
    }

    #[test]
    fn a_path_alone_says_the_same_owner_as_the_path_in_its_project() {
        for (at, kind, session) in cases() {
            let project = Path::new("/r/projects/-proj");
            let path = project.join(&at);
            let of = Place::of(project, &path).expect("in there");
            assert_eq!((of.kind, of.owner.session()), (kind, session), "{at}");
            let alone = Place::by_path_alone(kind, &path).expect("a file");
            assert_eq!(alone.owner, of.owner, "{at}");
            assert_eq!(alone.locator(), of.locator(), "{at}");
        }
        assert!(Place::of(Path::new("/a"), Path::new("/b/c")).is_none());
    }

    #[test]
    fn a_session_is_named_by_the_shape_of_a_uuid_with_its_hyphens_and_no_other() {
        assert!(is_uuid(OsStr::new(S)));
        for other in ["memory", &S.replace('-', ""), &format!("{{{S}}}"), "x", ""] {
            assert!(!is_uuid(OsStr::new(other)), "{other}");
        }
    }

    #[tokio::test]
    async fn a_folder_one_deeper_than_allowed_fails_alone() {
        let root = Scratch::new();
        root.put(&format!("-p/{S}/subagents/a/deep.jsonl"));
        root.put(&format!("-p/{S}/subagents/near.jsonl"));
        assert_eq!(walked(std::slice::from_ref(&root.0), 3, &[]).await.len(), 2);
        let w = walked(std::slice::from_ref(&root.0), 2, &[]).await;
        assert_eq!(w.len(), 1);
        assert_eq!(w.failed_folders.len(), 1);
        let (folder, why) = &w.failed_folders[0];
        assert_eq!(*folder, root.0.join(format!("-p/{S}/subagents/a")));
        assert!(matches!(why, Error::FolderTooDeep { max: 2, .. }), "{why}");
    }

    #[tokio::test]
    async fn what_cannot_be_listed_fails_alone_and_what_is_in_it_is_not_gone() {
        let root = Scratch::new();
        let hidden = root.put(&format!("-p/{S}/subagents/a.jsonl"));
        let seen = root.put("-p/b.jsonl");
        let absent = root.0.join("-p/never.jsonl");
        let folder = root.0.join(format!("-p/{S}/subagents"));
        {
            let _shut = Shut::new(&folder);
            let w = walked(std::slice::from_ref(&root.0), 16, &[]).await;
            assert_eq!(w.len(), 1);
            assert_eq!(w.failed_folders.len(), 1);
            assert!(!w.is_gone(&hidden), "it may be there");
            assert!(!w.is_gone(&folder) && !w.is_gone(&seen));
            assert!(w.is_gone(&absent));
        }
        let w = walked(std::slice::from_ref(&root.0), 16, &[&folder, &seen]).await;
        assert!(w.failed_folders.is_empty() && !w.is_gone(&hidden));
        assert_eq!(
            w.files[seen.as_os_str()].version,
            None,
            "left alone, and there"
        );
        let elsewhere = Path::new("/another/root/x.jsonl");
        assert!(!w.is_gone(elsewhere), "of no root that was walked");
    }

    #[tokio::test]
    async fn a_root_that_is_not_there_holds_none_and_the_other_is_walked() {
        let root = Scratch::new();
        root.put("one/-p/a.jsonl");
        let roots = [root.0.join("absent"), root.0.join("one")];
        let w = walked(&roots, 16, &[]).await;
        assert_eq!((w.len(), w.failed_folders.len()), (1, 0));
    }

    #[tokio::test]
    async fn a_walk_that_was_stopped_concludes_nothing() {
        let root = Scratch::new();
        root.put("-p/a.jsonl");
        let files: Arc<dyn Files> = Arc::new(Disk);
        let (_stop, stopped) = watch::channel(true);
        let how = Walk {
            roots: std::slice::from_ref(&root.0),
            folder_depth_max: 16,
            limit: crate::params::fallback(None).params.call_limit(),
            left_alone: &BTreeSet::new(),
            stop: &stopped,
        };
        let w = walk(&files, how).await;
        assert!(w.is_empty() && !w.is_gone(&root.0.join("-p/never.jsonl")));
    }
}
