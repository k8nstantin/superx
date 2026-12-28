//! git, gh and the adapters as a test says they answer: one repository on
//! GitHub with one landing, one pull request and one issue, and adapters that
//! are up to date.

use std::collections::BTreeMap;
use std::future::pending;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use superx_dashboard::commands::{Commands, NotSaid, Said};

use crate::gate::Act;

/// The commands told apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Program {
    Git,
    Gh,
    Adapter,
}

#[derive(Default)]
struct State {
    acts: BTreeMap<Program, Act>,
    held: Option<PathBuf>,
    tip: String,
    asked: Vec<(Program, String)>,
}

#[derive(Clone, Default)]
pub struct Programs(Arc<Mutex<State>>);

impl Programs {
    /// What becomes of every call of `program` from here on.
    pub fn always(&self, program: Program, act: Act) {
        self.0.lock().unwrap().acts.insert(program, act);
    }

    /// git never answers for this folder.
    pub fn holds(&self, folder: PathBuf) {
        self.0.lock().unwrap().held = Some(folder);
    }

    /// The main line moves to the commit `tip`.
    pub fn moves_to(&self, tip: &str) {
        self.0.lock().unwrap().tip = tip.into();
    }

    /// The calls of `program` since this was last asked, by their arguments.
    pub fn asked(&self, program: Program) -> Vec<String> {
        let mut state = self.0.lock().unwrap();
        let all = std::mem::take(&mut state.asked);
        let (its, others) = all.into_iter().partition(|(of, _)| *of == program);
        state.asked = others;
        let its: Vec<(Program, String)> = its;
        its.into_iter().map(|(_, args)| args).collect()
    }

    async fn pass(&self, program: Program, args: String) -> Result<(), NotSaid> {
        let act = {
            let mut state = self.0.lock().unwrap();
            state.asked.push((program, args));
            state.acts.get(&program).copied().unwrap_or(Act::Pass)
        };
        match act {
            Act::Pass => Ok(()),
            Act::Refuse => Err(NotSaid::NotThere),
            Act::Hold => pending().await,
        }
    }
}

#[async_trait]
impl Commands for Programs {
    async fn git(&self, folder: &Path, args: &[&str]) -> Said {
        if self.0.lock().unwrap().held.as_deref() == Some(folder) {
            self.0
                .lock()
                .unwrap()
                .asked
                .push((Program::Git, "held".into()));
            return pending().await;
        }
        self.pass(Program::Git, args.join(" ")).await?;
        let tip = format!("c{}", self.0.lock().unwrap().tip);
        Ok(match args {
            [.., "--git-common-dir"] => "/w/kite/.git\n".into(),
            [.., "remote.origin.url"] => "git@github.com:ann/kite.git\n".into(),
            [.., "user.name"] => "Ann\n".into(),
            [.., "--is-shallow-repository"] => "false\n".into(),
            ["log", ..] => format!("\u{1e}{tip}\u{1f}t1\u{1f}p\u{1f}Ann\u{1f}2026-12-26T10:00:00Z\u{1f}a tail (#7)\u{1f}\u{1f}\n9\t2\ta.rs\n"),
            ["rev-list", ..] => format!("1798279200 {tip} p\n"),
            ["ls-tree", ..] => "a.rs\n".into(),
            ["blame", ..] => format!("{tip} 1) one\n{tip} 2) two\n"),
            [_, "--symbolic-full-name", ..] => "refs/remotes/origin/main\n".into(),
            _ => tip,
        })
    }

    async fn gh(&self, args: &[&str]) -> Said {
        self.pass(Program::Gh, args.join(" ")).await?;
        let open = r#"[{"number":7,"title":"A long tail","isDraft":false,"headRefName":"7-tail","createdAt":"2026-12-26T09:00:00Z",
            "additions":9,"deletions":2,"mergeable":"MERGEABLE","statusCheckRollup":[{"status":"COMPLETED","conclusion":"SUCCESS"}]}]"#;
        Ok(match args {
            ["issue", ..] => {
                r#"[{"number":7,"title":"A longer tail","state":"OPEN","closedAt":null}]"#.into()
            }
            [_, _, _, "open", ..] => open.into(),
            _ => "[]".into(),
        })
    }

    async fn adapter(&self, program: &Path, _: &Path) -> Said {
        self.pass(Program::Adapter, program.display().to_string())
            .await?;
        Ok(r#"{"running":true,"pass_error":null,"transcripts":[]}"#.into())
    }

    async fn listens(&self, _port: u16) -> bool {
        true
    }
}
