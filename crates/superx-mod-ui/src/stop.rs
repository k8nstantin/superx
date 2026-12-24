//! The stop of the running UI, owned by its own process: one side asks for
//! it, every part of the server hears it.

use tokio::sync::watch;

/// The side that asks for the stop. Dropped, it is a stop: a part never
/// waits on a process that is no longer there to ask.
#[derive(Debug)]
pub struct Asking(watch::Sender<bool>);

/// The side that hears the stop; each part of the server holds one.
#[derive(Clone, Debug)]
pub struct Stop(watch::Receiver<bool>);

/// A stop not yet asked for: the side that asks and the side that hears.
#[must_use]
pub fn stop() -> (Asking, Stop) {
    let (asking, hearing) = watch::channel(false);
    (Asking(asking), Stop(hearing))
}

impl Asking {
    /// Ask every part to stop. Asked twice, it is asked once.
    pub fn ask(&self) {
        self.0.send_replace(true);
    }
}

impl Stop {
    /// Resolves once the stop is asked for, or the asking side is gone.
    pub async fn cancelled(mut self) {
        // bounded-by: the asking side; it asks, or it is dropped.
        while !*self.0.borrow_and_update() {
            if self.0.changed().await.is_err() {
                return;
            }
        }
    }

    /// Whether the stop was asked for, or the asking side is gone: for a
    /// loop that works in units.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow() || self.0.has_changed().is_err()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// Long enough for a stop already asked for to be heard.
    fn soon() -> Duration {
        crate::process::shutdown_bound()
    }

    /// A stop asked for is heard by every side that listens.
    #[tokio::test]
    async fn a_stop_asked_is_heard_by_every_listener() {
        let (asking, stop) = stop();
        let other = stop.clone();
        assert!(!stop.is_cancelled() && !other.is_cancelled(), "not asked yet");
        let pending = tokio::time::timeout(Duration::ZERO, stop.clone().cancelled()).await;
        assert!(pending.is_err(), "nothing is heard before it is asked");
        asking.ask();
        asking.ask();
        assert!(stop.is_cancelled() && other.is_cancelled());
        tokio::time::timeout(soon(), stop.cancelled()).await.expect("the first hears");
        tokio::time::timeout(soon(), other.cancelled()).await.expect("the second hears");
    }

    /// An asking side that is gone is a stop.
    #[tokio::test]
    async fn an_asking_side_dropped_is_a_stop() {
        let (asking, stop) = stop();
        drop(asking);
        assert!(stop.is_cancelled());
        tokio::time::timeout(soon(), stop.cancelled()).await.expect("heard");
    }
}
