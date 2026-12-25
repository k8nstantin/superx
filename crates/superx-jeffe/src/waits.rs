//! How long a type that lost to another program's write waits before it is
//! written again.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::time::Duration;

use crate::error::{Failure, KernelError, Result};
use crate::kernel::Kernel;

/// The waits of one seeding. Each is drawn between the first and a most that
/// doubles, so that programs which lost together do not write again together;
/// all of them together stay inside one limit.
#[derive(Debug)]
pub(crate) struct Waits {
    first: Duration,
    most: Duration,
    left: Duration,
}

impl Waits {
    /// Waits of `first` at least, and `in_all` together at most.
    pub(crate) fn new(first: Duration, in_all: Duration) -> Self {
        Self {
            first,
            most: first,
            left: in_all,
        }
    }

    /// The next wait, `draw` saying where between its least and its most it
    /// lies; `None` when what is left is shorter than a first wait.
    fn next(&mut self, draw: u32) -> Option<Duration> {
        if self.left < self.first {
            return None;
        }
        let spread = self.most.min(self.left).saturating_sub(self.first);
        let wait = self.first + spread.saturating_mul(draw) / u32::MAX;
        self.left = self.left.saturating_sub(wait);
        // The parameter retry-factor of specs/rules/code.xml.
        self.most = self.most.saturating_mul(2);
        Some(wait)
    }
}

/// A number no other program draws at the same moment: std seeds each
/// `RandomState` at random.
fn draw() -> u32 {
    let [a, b, c, d, ..] = RandomState::new().build_hasher().finish().to_ne_bytes();
    u32::from_ne_bytes([a, b, c, d])
}

impl Kernel {
    /// The waits of one seeding, at the limits in force.
    pub(crate) fn waits(&self) -> Waits {
        Waits::new(self.limits.retry, self.limits.seed)
    }

    /// Waits before what lost to another write is written again.
    ///
    /// # Errors
    ///
    /// The refusal itself, at once, when it is no conflict or when no wait is
    /// left.
    pub(crate) async fn wait_out(
        &self,
        waits: &mut Waits,
        on: &str,
        refusal: KernelError,
    ) -> Result<()> {
        let wait = match refusal.failure() {
            Some(Failure::Conflict) => waits.next(draw()),
            Some(_) | None => None,
        };
        let Some(wait) = wait else {
            return Err(refusal);
        };
        tracing::warn!(
            on,
            error = %refusal,
            wait_ms = wait.as_millis(),
            "a type was not made; it is looked for and written again after the wait"
        );
        tokio::time::sleep(wait).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::limits::Limits;

    /// Every wait at the limits nobody set, and the first of them.
    fn all(draw: u32) -> (Vec<Duration>, Duration) {
        let Limits { retry, seed, .. } = Limits::default();
        let mut waits = Waits::new(retry, seed);
        (std::iter::from_fn(|| waits.next(draw)).collect(), retry)
    }

    #[test]
    fn the_longest_waits_double_and_end_with_the_limit() {
        let (waits, first) = all(u32::MAX);
        assert_eq!(waits, [first, 2 * first, 4 * first, 3 * first]);
    }

    #[test]
    fn the_shortest_waits_are_the_first_one_again() {
        let (waits, first) = all(0);
        assert_eq!(waits, [first; 10]);
    }

    #[test]
    fn no_wait_is_under_the_first_and_all_stay_inside_the_limit() {
        let in_all = Limits::default().seed;
        for draw in [0, 1, u32::MAX / 3, u32::MAX / 2, u32::MAX - 1, u32::MAX] {
            let (waits, first) = all(draw);
            assert!(waits.iter().all(|wait| *wait >= first), "{waits:?}");
            let sum: Duration = waits.iter().sum();
            assert!(sum <= in_all && sum + first > in_all, "{waits:?}");
        }
    }

    #[test]
    fn a_limit_shorter_than_a_first_wait_leaves_none() {
        let Limits { retry, seed, .. } = Limits::default();
        assert_eq!(Waits::new(seed, retry).next(0), None);
    }

    #[test]
    fn two_draws_differ() {
        let drawn: std::collections::HashSet<u32> = (0..16).map(|_| draw()).collect();
        assert!(drawn.len() > 1);
    }
}
