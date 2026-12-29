//! What still stands of a landing, on repositories the test makes with the
//! real git.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use superx_dashboard::commands::{Commands, Machine, NotSaid, Said};
use superx_dashboard::git::{Commit, MainLine};
use superx_dashboard::params::{resolve, Params};
use superx_dashboard::standing::{standing, Asking, Basis, Standing};

use crate::repositories::{commit, git, line, repo, Scratch};

/// The real git, that has no answer in time when it is asked to blame
/// `odd.rs`.
struct Odd;

#[async_trait]
impl Commands for Odd {
    async fn git(&self, folder: &Path, args: &[&str]) -> Said {
        if args.first() == Some(&"blame") && args.last() == Some(&"odd.rs") {
            return Err(NotSaid::TimedOut(1));
        }
        Machine.git(folder, args).await
    }
    async fn gh(&self, _: &[&str]) -> Said {
        Err(NotSaid::NotThere)
    }
    async fn adapter(&self, _: &Path, _: &Path) -> Said {
        Err(NotSaid::NotThere)
    }
    async fn listens(&self, _: u16) -> bool {
        false
    }
}

pub async fn stood(folder: &Path, line: &MainLine, params: &Params) -> Standing {
    let commands: Arc<dyn Commands> = Arc::new(Odd);
    let common = folder.join(".git");
    let asking = Asking {
        commands: &commands,
        common: &common,
        not_code: &params.not_code,
        limit: Duration::from_secs(60),
    };
    let basis = Basis {
        tip: line.tip.clone(),
        from: line.from,
        own_names: Vec::new(),
        comparing: params.comparing,
        not_code: params.not_code.texts(),
    };
    let wanted: Vec<&Commit> = line.commits.iter().collect();
    standing(&asking, line, &wanted, basis).await.unwrap()
}

fn params() -> Params {
    resolve(&HashMap::new()).unwrap().params
}

/// The lines that landed and those kept, of the landing with this first line.
fn of(line: &MainLine, standing: &Standing, subject: &str) -> (u64, u64) {
    let mut all = line.commits.iter();
    let landing = all.find(|commit| commit.subject == subject).unwrap();
    let stood = standing.landings[&landing.id];
    (stood.landed, stood.kept)
}

#[tokio::test]
async fn lines_are_of_the_landing_that_brought_them_a_merge_and_a_move_included() {
    let scratch = Scratch::new();
    let kite = scratch.at("kite");
    repo(&kite, None);
    git(&kite, &["checkout", "-q", "-b", "7-tail"]);
    commit(&kite, "tail.rs", "1\n2\n3\n4\n", "a tail");
    commit(&kite, "tail.rs", "1\n2\n3\nfour\n", "a better tail");
    git(&kite, &["checkout", "-q", "main"]);
    git(
        &kite,
        &["merge", "-q", "--no-ff", "-m", "merge 7-tail", "7-tail"],
    );
    git(&kite, &["mv", "tail.rs", "long tail.rs"]);
    git(&kite, &["commit", "-q", "-m", "moved"]);
    commit(&kite, "long tail.rs", "1\n2\nthree\nfour\n", "third");
    commit(&kite, "Cargo.lock", "x\ny\n", "locked");
    let line = line(&kite, None, None).await;
    let standing = stood(&kite, &line, &params()).await;
    let of = |subject| of(&line, &standing, subject);
    assert_eq!(of("first"), (2, 2), "the first commit has no parent");
    assert_eq!(of("merge 7-tail"), (4, 3), "both commits of its branch");
    assert_eq!(of("moved"), (0, 0));
    assert_eq!(of("third"), (1, 1));
    assert_eq!(of("locked"), (0, 0), "no code");
    assert_eq!((standing.files, standing.left_out), (2, 0));
}

#[tokio::test]
async fn a_file_without_an_answer_or_past_the_bound_is_counted_as_left_out() {
    let scratch = Scratch::new();
    let kite = scratch.at("kite");
    repo(&kite, None);
    commit(&kite, "b.rs", "1\n", "second");
    commit(&kite, "odd.rs", "1\n2\n3\n", "odd");
    let line = line(&kite, None, None).await;
    let held = stood(&kite, &line, &params()).await;
    assert_eq!((held.files, held.left_out), (2, 1));
    assert_eq!(of(&line, &held, "odd"), (0, 0), "neither landed nor gone");
    assert_eq!(of(&line, &held, "second"), (1, 1));
    let mut fewer = params();
    fewer.comparing.standing_files = 1;
    let bound = stood(&kite, &line, &fewer).await;
    assert_eq!((bound.files, bound.left_out), (1, 2));
}

#[tokio::test]
async fn a_port_is_listened_at_once_a_program_listens_there() {
    // Bound all the time, so that no other test is given the same port.
    let own = tokio::net::TcpSocket::new_v4().unwrap();
    own.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let port = own.local_addr().unwrap().port();
    assert!(!Machine.listens(port).await);
    let _listening = own.listen(1).unwrap();
    assert!(Machine.listens(port).await);
}
