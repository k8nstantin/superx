//! A seam in front of the file system: it fails or holds the listings and the
//! looks a test says, and counts them.

use std::collections::BTreeSet;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use superx_claude_code::disk::{Disk, Entry, Files, Version};

#[derive(Default)]
struct State {
    failing: BTreeSet<PathBuf>,
    held: BTreeSet<PathBuf>,
    asked: Vec<PathBuf>,
}

/// The disk, but for what a test says of a path.
#[derive(Clone, Default)]
pub struct Looks {
    state: Arc<Mutex<State>>,
    changed: Arc<Condvar>,
    /// Told when one is held.
    pub holds: Arc<tokio::sync::Notify>,
}

impl Looks {
    /// Every listing of, or look at, `path` fails from now on.
    pub fn fails(&self, path: &Path) {
        self.state
            .lock()
            .expect("its state")
            .failing
            .insert(path.to_path_buf());
    }

    /// Every listing of, or look at, `path` is held from now on.
    pub fn holds_at(&self, path: &Path) {
        self.state
            .lock()
            .expect("its state")
            .held
            .insert(path.to_path_buf());
    }

    /// Lets everything through again, what is held too.
    pub fn forget(&self) {
        let mut state = self.state.lock().expect("its state");
        state.failing.clear();
        state.held.clear();
        self.changed.notify_all();
    }

    /// The paths asked for since this was last asked.
    pub fn asked(&self) -> Vec<PathBuf> {
        std::mem::take(&mut self.state.lock().expect("its state").asked)
    }

    fn at(&self, path: &Path) -> Result<()> {
        let mut state = self.state.lock().expect("its state");
        state.asked.push(path.to_path_buf());
        if state.held.contains(path) {
            self.holds.notify_one();
        }
        // It ends with the test, whose guard lets everything through.
        while state.held.contains(path) {
            state = self.changed.wait(state).expect("its state");
        }
        if state.failing.contains(path) {
            return Err(Error::new(ErrorKind::PermissionDenied, "made to fail"));
        }
        Ok(())
    }
}

/// Lets everything through when dropped, so that no thread stays held after a
/// failed test.
pub struct LetGo(pub Looks);

impl Drop for LetGo {
    fn drop(&mut self) {
        self.0.forget();
    }
}

impl Files for Looks {
    fn list(&self, folder: &Path) -> Result<Vec<Entry>> {
        self.at(folder)?;
        Disk.list(folder)
    }

    fn look(&self, path: &Path) -> Result<Option<Version>> {
        self.at(path)?;
        Disk.look(path)
    }
}
