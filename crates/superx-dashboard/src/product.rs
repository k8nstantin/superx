//! Which product and task a folder and a branch are.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use crate::commands::{Commands, NotSaid};
use crate::facts::Text;
use crate::git::{self, Repository};
use crate::params::Params;
use crate::patterns::Patterns;

/// Whether a product's work can be seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kept {
    /// It is a repository on this Mac.
    Here,
    /// Its folder is in no repository.
    NotUnderGit,
    /// Its folder is no longer there.
    Gone,
}

/// Where a folder leads.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Leads {
    /// To the repository git keeps there.
    Repository(PathBuf),
    /// To none: it is there, and not under git.
    Nowhere,
    /// It is no longer there.
    Gone {
        /// The nearest folder above it that is.
        above: PathBuf,
        /// The repository git keeps there.
        within: Option<PathBuf>,
    },
}

impl Leads {
    /// Whether its work can be seen, for a folder of `product`: one gone from a
    /// product that is there is still of the repository found there.
    fn kept(&self, product: Option<&Path>) -> Kept {
        match self {
            Self::Repository(_) => Kept::Here,
            Self::Nowhere => Kept::NotUnderGit,
            Self::Gone { above, within } => {
                let is_there = product.is_none_or(|product| above.starts_with(product));
                if is_there && within.is_some() {
                    Kept::Here
                } else {
                    Kept::Gone
                }
            }
        }
    }
}

/// Every folder that was looked up, and every repository found.
#[derive(Debug, Clone, Default)]
pub struct Products {
    folders: HashMap<Text, Leads>,
    /// The product each folder is that leads to no repository.
    named: HashMap<Text, (Text, Kept)>,
    repositories: BTreeMap<PathBuf, (Repository, Text)>,
    home: Option<PathBuf>,
}

impl Products {
    /// Nothing looked up yet; `home` is the operator's home folder, whose own
    /// folders are no products by themselves.
    #[must_use]
    pub fn new(home: Option<PathBuf>) -> Self {
        Self {
            home,
            ..Self::default()
        }
    }

    /// Those of `folders` that were not looked up.
    #[must_use]
    pub fn unknown(&self, folders: &BTreeSet<Text>) -> Vec<Text> {
        let is_new = |folder: &&Text| !self.folders.contains_key(*folder);
        folders.iter().filter(is_new).cloned().collect()
    }

    /// Looks `folder` up: git is asked once, and three times for a repository
    /// that is new. The answer is held.
    ///
    /// # Errors
    ///
    /// git is not there or did not answer in time; the folder is asked for
    /// again.
    pub async fn look_up(&mut self, commands: &dyn Commands, folder: &Text) -> Result<(), NotSaid> {
        let (nearest, is_there) = nearest(Path::new(&**folder)).await;
        let found = git::repository(commands, &nearest).await?;
        let within = found.map(|repository| {
            let common = repository.common.clone();
            self.take(repository);
            common
        });
        let leads = match (is_there, within) {
            (true, Some(common)) => Leads::Repository(common),
            (true, None) => Leads::Nowhere,
            (false, within) => Leads::Gone {
                above: nearest,
                within,
            },
        };
        self.folders.insert(folder.clone(), leads);
        self.name_the_others();
        Ok(())
    }

    /// Holds a repository, named after its origin or its folder. Two of one
    /// name and different addresses are told apart by whose they are.
    fn take(&mut self, repository: Repository) {
        if self.repositories.contains_key(&repository.common) {
            return;
        }
        let address = repository.origin.as_deref().map(address);
        let name = match &address {
            Some(address) => last_part(address).to_string(),
            None => folder_name(&repository.common),
        };
        let is_other = |held: &Repository| held.origin.as_deref().map(self::address) != address;
        let is_taken = self
            .repositories
            .values()
            .any(|(held, named)| **named == *name && is_other(held));
        let name = match (is_taken, &address) {
            (true, Some(address)) => address.clone(),
            (true, None) => repository.common.display().to_string(),
            (false, _) => name,
        };
        let key = repository.common.clone();
        self.repositories.insert(key, (repository, name.into()));
    }

    /// The folders without a repository named again: a repository found since
    /// can say where products are.
    fn name_the_others(&mut self) {
        let named = self.folders.iter().filter_map(|(folder, leads)| {
            let product = self.beside_a_repository(Path::new(&**folder));
            let kept = leads.kept(product);
            let name = product?.file_name()?.to_string_lossy();
            (kept != Kept::Here).then(|| (folder.clone(), (Text::from(&*name), kept)))
        });
        self.named = named.collect();
    }

    /// The first folder in `path` below a folder that holds a known repository,
    /// but for the home folder itself.
    fn beside_a_repository<'p>(&self, path: &'p Path) -> Option<&'p Path> {
        let holds_one = |folder: &Path| {
            let is_home = self
                .home
                .as_ref()
                .is_some_and(|home| home.starts_with(folder));
            let mut holders = self
                .repositories
                .keys()
                .filter_map(|common| worktree(common).parent());
            !is_home && holders.any(|holder| holder == folder)
        };
        let below = path.ancestors().zip(path.ancestors().skip(1));
        let (product, _) = below.filter(|(_, above)| holds_one(above)).last()?;
        Some(product)
    }

    /// The product a folder is, under the name the operator gives it, and
    /// whether its work can be seen; none when it is none, or was not looked
    /// up.
    #[must_use]
    pub fn of(&self, folder: &str, params: &Params) -> Option<(Text, Kept)> {
        if let Some((name, kept)) = self.named.get(folder) {
            return Some((renamed(name, params), *kept));
        }
        let common = match self.folders.get(folder)? {
            Leads::Repository(common) => common,
            Leads::Gone { within, .. } => within.as_ref()?,
            Leads::Nowhere => return None,
        };
        let (_, name) = self.repositories.get(common)?;
        Some((renamed(name, params), Kept::Here))
    }

    /// The product whose repository holds `path`, asked of git or not; none for
    /// a path in no repository known here.
    #[must_use]
    pub fn holding(&self, path: &Path, params: &Params) -> Option<Text> {
        // `~` is the home folder, as a shell writes it.
        let in_home = path.strip_prefix("~").ok().zip(self.home.as_ref());
        let in_home = in_home.map(|(rest, home)| home.join(rest));
        let path = in_home.as_deref().unwrap_or(path);
        let looked_up = path.ancestors().find_map(|folder| {
            let (name, kept) = self.of(folder.to_str()?, params)?;
            (kept == Kept::Here).then_some(name)
        });
        looked_up.or_else(|| {
            let mut all = self.repositories.iter();
            let (_, (_, name)) = all.find(|(common, _)| path.starts_with(worktree(common)))?;
            Some(renamed(name, params))
        })
    }

    /// Every repository, with the name of its product.
    pub fn repositories<'a>(
        &'a self,
        params: &'a Params,
    ) -> impl Iterator<Item = (Text, &'a Repository)> {
        let named =
            |(repository, name): &'a (Repository, Text)| (renamed(name, params), repository);
        self.repositories.values().map(named)
    }
}

#[cfg(test)]
impl Products {
    /// Folders, each `/w/NAME`, that are repositories with an origin of that
    /// name on github.com.
    pub(crate) fn made(names: &[&str]) -> Self {
        let mut made = Self::default();
        for name in names {
            let common = PathBuf::from(format!("/w/{name}/.git"));
            made.take(Repository {
                common: common.clone(),
                origin: Some(format!("git@github.com:ann/{name}.git")),
                user: Some("Ann".into()),
            });
            let folder = format!("/w/{name}").into();
            made.folders.insert(folder, Leads::Repository(common));
        }
        made
    }
}

fn renamed(name: &Text, params: &Params) -> Text {
    let other = params.products.get(&**name);
    other.map_or_else(|| name.clone(), |other| other.as_str().into())
}

/// `path`, or the nearest folder above it that is there, and whether `path`
/// itself is.
async fn nearest(path: &Path) -> (PathBuf, bool) {
    for folder in path.ancestors() {
        match tokio::fs::metadata(folder).await {
            Ok(there) if there.is_dir() => return (folder.to_path_buf(), folder == path),
            Ok(_) => {
                let above = folder.parent().unwrap_or(folder);
                return (above.to_path_buf(), folder == path);
            }
            Err(_) => {}
        }
    }
    (PathBuf::from("/"), false)
}

/// The folder a repository is worked in, from the one git keeps it in.
fn worktree(common: &Path) -> &Path {
    if common.file_name().is_some_and(|name| name == ".git") {
        common.parent().unwrap_or(common)
    } else {
        common
    }
}

fn folder_name(common: &Path) -> String {
    let folder = worktree(common);
    let name = folder.file_name().unwrap_or(folder.as_os_str());
    name.to_string_lossy().into_owned()
}

/// `host/owner/name` of the address of an origin, however it is written.
#[must_use]
pub fn address(origin: &str) -> String {
    let origin = origin.trim().trim_end_matches('/');
    let origin = origin.strip_suffix(".git").unwrap_or(origin);
    let after_scheme = origin.split_once("://").map(|(_, after)| after);
    let address = match after_scheme {
        Some(after) => after.to_string(),
        // git@host:owner/name
        None => origin.replacen(':', "/", 1),
    };
    let without_user = match address.split_once('@') {
        Some((user, after)) if !user.contains('/') => after.to_string(),
        Some(_) | None => address,
    };
    // `ssh.HOST` is where a host answers when its own port is closed.
    let address = without_user.trim_start_matches('/');
    let host = address
        .strip_prefix("ssh.")
        .filter(|host| host.contains('.'));
    host.unwrap_or(address).to_string()
}

fn last_part(address: &str) -> &str {
    address.rsplit('/').next().unwrap_or(address)
}

/// `owner/name` of an address on github.com.
#[must_use]
pub fn on_github(origin: &str) -> Option<String> {
    let address = address(origin);
    let name = address.strip_prefix("github.com/")?;
    let is_name = |part: &str| !part.is_empty() && !part.starts_with('-');
    let (owner, repository) = name.split_once('/')?;
    (is_name(owner) && is_name(repository) && !repository.contains('/')).then(|| name.to_string())
}

/// The task a branch is: what a pattern finds in its name, else the branch.
/// None for a main line.
#[must_use]
pub fn task_of(branch: &str, main_line: Option<&str>, patterns: &Patterns) -> Option<Text> {
    let is_main = |name: &str| {
        let own = name.strip_prefix("refs/heads/").unwrap_or(name);
        let remote = name.strip_prefix("refs/remotes/").unwrap_or(name);
        let remote = remote.split_once('/').map_or(remote, |(_, branch)| branch);
        branch == own || branch == remote
    };
    if branch == "main" || branch == "master" || main_line.is_some_and(is_main) {
        return None;
    }
    Some(patterns.first(branch).unwrap_or(branch).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_address_is_one_however_it_is_written() {
        for origin in [
            "https://github.com/ann/kite.git",
            "https://github.com/ann/kite/",
            "https://token@github.com/ann/kite",
            "ssh://git@github.com/ann/kite.git",
            "git@github.com:ann/kite.git\n",
            "git@ssh.github.com:ann/kite.git",
        ] {
            assert_eq!(address(origin), "github.com/ann/kite", "{origin}");
            assert_eq!(on_github(origin).as_deref(), Some("ann/kite"), "{origin}");
        }
        assert_eq!(address("/w/kite.git"), "w/kite");
        for other in [
            "git@example.org:ann/kite.git",
            "/w/kite",
            "https://github.com/ann",
            "git@github.com:-x/kite",
        ] {
            assert_eq!(on_github(other), None, "{other}");
        }
    }

    #[test]
    fn a_branch_is_its_issue_or_itself_and_a_main_line_is_no_task() {
        let patterns = crate::made::fallbacks().task_patterns;
        let task = |branch: &str, main: Option<&str>| task_of(branch, main, &patterns);
        assert_eq!(task("feat/12-tail", None).as_deref(), Some("12"));
        assert_eq!(task("ABC-7-tail", None).as_deref(), Some("ABC-7"));
        assert_eq!(task("a-tail", None).as_deref(), Some("a-tail"));
        assert_eq!(task("main", None), None);
        assert_eq!(task("sandbox", Some("refs/remotes/origin/sandbox")), None);
        assert_eq!(task("sandbox", Some("origin/sandbox")), None);
        assert_eq!(
            task("sandbox", Some("origin/main")).as_deref(),
            Some("sandbox")
        );
    }
}
