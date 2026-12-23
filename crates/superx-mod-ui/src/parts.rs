//! The tasks that run for the life of the module, owned together: each is
//! waited for, and one that crashes is said, by its name, where its page
//! would only have gone stale.

use std::collections::HashMap;
use std::future::Future;

use tokio::task::{Id, JoinError, JoinSet};

/// The module's tasks. Dropped, it ends them.
#[derive(Default)]
pub(crate) struct Parts {
    running: JoinSet<()>,
    names: HashMap<Id, &'static str>,
}

impl Parts {
    /// Run `part`, called `name`. It ends by itself on the module's stop.
    pub(crate) fn run(&mut self, name: &'static str, part: impl Future<Output = ()> + Send + 'static) {
        let id = self.running.spawn(part).id();
        self.names.insert(id, name);
    }

    /// The next part that crashes, and how; `None` once all have ended.
    async fn crashed(&mut self) -> Option<(&'static str, JoinError)> {
        // bounded-by: the parts; each is met once.
        while let Some(ended) = self.running.join_next_with_id().await {
            if let Err(e) = ended {
                return Some((self.names.get(&e.id()).copied().unwrap_or("unnamed"), e));
            }
        }
        None
    }

    /// Wait for every part to end, and log each that crashes. The others
    /// go on.
    pub(crate) async fn watched(mut self) {
        while let Some((part, error)) = self.crashed().await {
            tracing::error!(target: "ui", part, %error, "a part of the ui module crashed; it stays down until the module restarts");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A part that crashes is named, and the others run to their end.
    #[tokio::test]
    async fn a_part_that_crashes_is_named_and_the_others_go_on() {
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        let (tell, told) = tokio::sync::oneshot::channel::<()>();
        let mut parts = Parts::default();
        parts.run("the steady one", async move {
            wait.await.expect("told to go on");
            tell.send(()).expect("heard");
        });
        parts.run("the broken one", async { assert_eq!("broken", "whole") });
        let (name, error) = parts.crashed().await.expect("one crashed");
        assert_eq!((name, error.is_panic()), ("the broken one", true));
        go.send(()).expect("still running");
        assert!(parts.crashed().await.is_none(), "no other crashed");
        told.await.expect("it ran to its end");
    }
}
