//! Products and main lines, on repositories the test makes with the real git.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

use superx_dashboard::commands::Machine;
use superx_dashboard::facts::Text;
use superx_dashboard::git::{main_line, repository, MainLine};
use superx_dashboard::landings::{landings, Known, Landing};
use superx_dashboard::params::{resolve, Params};
use superx_dashboard::product::{Kept, Products};
use superx_jeffe::value::Uuid;

use crate::rig::at;
use crate::standing::stood;

/// A folder of the test's own, gone when it is dropped, a failed test
/// included.
pub struct Scratch(PathBuf);

impl Scratch {
    pub fn new() -> Self {
        let path = std::env::temp_dir().join(format!("superx-dashboard-git-{}", Uuid::new_v7()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }

    pub fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let removed = std::fs::remove_dir_all(&self.0);
        assert!(
            removed.is_ok() || std::thread::panicking(),
            "scratch not removed: {removed:?}"
        );
    }
}

/// git for making a repository: its author Ann, no settings of this Mac.
pub fn git(folder: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(["-c", "user.name=Ann", "-c", "user.email=ann@example.org"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

pub fn repo(folder: &Path, origin: Option<&str>) {
    std::fs::create_dir_all(folder).unwrap();
    git(folder, &["init", "-q", "-b", "main"]);
    git(folder, &["config", "user.name", "Ann"]);
    if let Some(origin) = origin {
        git(folder, &["remote", "add", "origin", origin]);
    }
    commit(folder, "a.txt", "1\n2\n", "first");
}

pub fn commit(folder: &Path, file: &str, text: &str, subject: &str) {
    std::fs::write(folder.join(file), text).unwrap();
    git(folder, &["add", file]);
    git(folder, &["commit", "-q", "-m", subject]);
}

fn text(path: &Path) -> Text {
    path.to_str().unwrap().into()
}

fn params() -> Params {
    resolve(&HashMap::new()).unwrap().params
}

async fn looked_up(home: &Path, folders: &[&Path]) -> Products {
    let mut products = Products::new(Some(home.to_path_buf()));
    let all: BTreeSet<Text> = folders.iter().map(|folder| text(folder)).collect();
    for folder in products.unknown(&all) {
        products.look_up(&Machine, &folder).await.unwrap();
    }
    assert!(products.unknown(&all).is_empty(), "each is asked once");
    products
}

#[tokio::test]
async fn a_folder_is_the_product_of_its_repository_wherever_it_is_worked_in() {
    let scratch = Scratch::new();
    let work = scratch.at("work");
    let (kite, other) = (work.join("kite"), work.join("kite-two"));
    repo(&kite, Some("git@github.com:ann/kite.git"));
    repo(&other, Some("https://github.com/ann/kite"));
    let tree = scratch.at("trees/tail");
    let tree_name = tree.to_str().unwrap();
    git(&kite, &["worktree", "add", "-q", "-b", "7-tail", tree_name]);
    let alone = work.join("string");
    repo(&alone, None);
    let namesake = work.join("deep/kite");
    repo(&namesake, Some("git@github.com:bo/kite.git"));
    let below = kite.join("sub/folder");
    std::fs::create_dir_all(&below).unwrap();
    let plain = work.join("plain/notes");
    std::fs::create_dir_all(&plain).unwrap();
    let gone = work.join("gone/away");
    let nowhere = scratch.at("elsewhere/x");
    let all = [
        &kite, &other, &tree, &alone, &below, &plain, &gone, &nowhere, &namesake,
    ];
    let products = looked_up(&scratch.0, &all.map(PathBuf::as_path)).await;
    let of = |folder: &Path| products.of(folder.to_str().unwrap(), &params());
    let is = |name: &str, kept| Some((Text::from(name), kept));
    for folder in [&kite, &other, &tree, &below] {
        assert_eq!(of(folder), is("kite", Kept::Here), "{}", folder.display());
    }
    assert_eq!(of(&alone), is("string", Kept::Here));
    assert_eq!(of(&plain), is("plain", Kept::NotUnderGit));
    assert_eq!(of(&gone), is("gone", Kept::Gone));
    assert_eq!(of(&nowhere), None);
    // Gone from a repository, and from one that has others in it.
    repo(&work, Some("git@github.com:ann/all.git"));
    let (left, loose) = (kite.join("trees/old"), work.join("lost/deep"));
    let within = looked_up(&scratch.0, &[&loose, &left, &kite, &work]).await;
    let of_these = |folder: &Path| within.of(folder.to_str().unwrap(), &params());
    assert_eq!(of_these(&left), is("kite", Kept::Here));
    assert_eq!(of_these(&loose), is("lost", Kept::Gone));
    assert_eq!(of_these(&work), is("all", Kept::Here));
    assert_eq!(
        of(&namesake),
        is("github.com/bo/kite", Kept::Here),
        "another's of the same name"
    );
    let mut renamed = params();
    renamed.products.insert("string".into(), "cord".into());
    let cord = products.of(alone.to_str().unwrap(), &renamed);
    assert_eq!(cord, is("cord", Kept::Here));
}

#[tokio::test]
async fn folders_right_below_the_home_folder_are_no_products_by_themselves() {
    let scratch = Scratch::new();
    let kite = scratch.at("kite");
    repo(&kite, None);
    let loose = scratch.at("loose/notes");
    let products = looked_up(&scratch.0, &[&kite, &loose]).await;
    assert_eq!(products.of(loose.to_str().unwrap(), &params()), None);
}

pub async fn line(folder: &Path, wanted: Option<&str>, before: Option<&MainLine>) -> MainLine {
    main_line(
        &Machine,
        &folder.join(".git"),
        wanted,
        at(-1_000_000_000),
        before,
    )
    .await
    .unwrap()
}

fn read(line: &MainLine) -> Vec<Landing> {
    let params = params();
    let known = Known {
        own_names: &["Ann"],
        hub: None,
        patterns: &params.task_patterns,
        is_task: &|task| task == "8",
    };
    landings(line, &known)
}

#[tokio::test]
async fn the_landings_of_a_repository_are_its_merges_squashes_and_reverts() {
    let scratch = Scratch::new();
    let kite = scratch.at("kite");
    repo(&kite, None);
    git(&kite, &["checkout", "-q", "-b", "feat/7-tail"]);
    commit(&kite, "b.txt", "1\n2\n3\n", "one step");
    commit(&kite, "b.txt", "1\n2\n3\n4\n", "another");
    git(&kite, &["checkout", "-q", "main"]);
    let merge = "Merge pull request #3 from ann/feat/7-tail";
    git(
        &kite,
        &["merge", "-q", "--no-ff", "-m", merge, "feat/7-tail"],
    );
    commit(&kite, "c.txt", "1\n", "kite: a string (#8) (#9)");
    git(&kite, &["revert", "--no-edit", "HEAD"]);
    let own = line(&kite, None, None).await;
    assert_eq!(own.name, "refs/heads/main");
    let landings = read(&own);
    let seen: Vec<_> = landings
        .iter()
        .map(|l| {
            (
                l.task.as_deref(),
                l.added,
                l.removed,
                l.stayed(),
                l.takes_out,
            )
        })
        .collect();
    let expected = [
        (None, 2, 0, 2, false),
        (Some("7"), 4, 0, 4, false),
        (Some("8"), 1, 0, 0, false),
        (Some("8"), 0, 1, 0, true),
    ];
    assert_eq!(seen, expected);
    assert!(landings.iter().all(|landing| landing.is_own));

    git(&kite, &["checkout", "-q", "-b", "trunk", "main~1"]);
    let named = line(&kite, Some("trunk"), None).await;
    assert_eq!(
        (named.name.as_str(), named.commits.len()),
        ("refs/heads/trunk", 3)
    );
    let same = line(&kite, Some("trunk"), Some(&named)).await;
    assert_eq!(same, named);
}

#[tokio::test]
async fn a_clone_is_read_at_what_its_origin_has_and_a_shallow_one_without_its_edge() {
    let scratch = Scratch::new();
    let kite = scratch.at("kite");
    repo(&kite, None);
    git(&kite, &["branch", "-m", "main", "develop"]);
    commit(&kite, "b.txt", "1\n", "second");
    let clone = scratch.at("clone");
    let from = format!("file://{}", kite.display());
    let to = clone.to_str().unwrap();
    git(&scratch.0, &["clone", "-q", "--depth", "1", &from, to]);
    let shallow = line(&clone, None, None).await;
    assert_eq!(shallow.name, "refs/remotes/origin/develop");
    assert!(
        shallow.commits.is_empty(),
        "the edge would read as if it had brought every file"
    );
    let missing = main_line(&Machine, &clone, Some("nowhere"), at(0), None).await;
    assert!(missing.is_err());
}

#[tokio::test]
async fn no_program_a_repository_names_is_run_and_nothing_in_it_changes() {
    let scratch = Scratch::new();
    let kite = scratch.at("kite");
    repo(&kite, None);
    let ran = scratch.at("ran");
    let program = scratch.at("program.sh");
    let script = format!("#!/bin/sh\ntouch {}\ncat\n", ran.display());
    std::fs::write(&program, script).unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let program = program.to_str().unwrap();
    for name in [
        "core.fsmonitor",
        "gpg.program",
        "diff.odd.command",
        "diff.odd.textconv",
        "diff.external",
        "core.pager",
        "core.sshCommand",
        "credential.helper",
    ] {
        git(&kite, &["config", name, program]);
    }
    git(&kite, &["config", "log.showSignature", "true"]);
    let plain = [
        "-c",
        "core.fsmonitor=false",
        "-c",
        "diff.external=",
        "status",
        "--porcelain",
    ];
    std::fs::write(kite.join(".gitattributes"), "*.txt diff=odd\n").unwrap();
    std::fs::write(kite.join("a.txt"), "changed\n").unwrap();
    let before = git(&kite, &plain);
    git(&kite, &["status", "--porcelain"]);
    assert!(ran.exists(), "git run plainly does run it");
    std::fs::remove_file(&ran).unwrap();
    let index = std::fs::metadata(kite.join(".git/index")).unwrap();
    let found = repository(&Machine, &kite).await.unwrap().unwrap();
    assert_eq!(found.user.as_deref(), Some("Ann"));
    let line = line(&kite, None, None).await;
    assert_eq!(line.commits.len(), 1);
    let standing = stood(&kite, &line, &params()).await;
    assert_eq!((standing.files, standing.left_out), (1, 0));
    assert!(!ran.exists(), "a program of the repository ran");
    let after = std::fs::metadata(kite.join(".git/index")).unwrap();
    assert_eq!(after.modified().unwrap(), index.modified().unwrap());
    assert_eq!(git(&kite, &plain), before);
}
