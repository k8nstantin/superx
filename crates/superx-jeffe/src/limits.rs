//! The limits an executable gives the kernel when it connects.
//!
//! They cannot live in the database they limit, so the executable reads them
//! from its own settings. Each is a whole number from 1 to its most; one that
//! is not runs on its fallback and is named, for the executable to log and to
//! show as refused.

use std::time::Duration;

/// One limit: its name, what it is when not given, and the most it may be.
#[derive(Debug, Clone, Copy)]
struct Limit {
    name: &'static str,
    fallback: u32,
    most: u32,
}

struct AllLimits {
    connect_secs: Limit,
    call_secs: Limit,
    batch_rows: Limit,
    batch_bytes: Limit,
    batch_parts: Limit,
    page_rows: Limit,
    read_items: Limit,
    retry_secs: Limit,
    seed_secs: Limit,
}

// skill-allow: §9-default — the fallbacks and the mosts of specs/kernel/624_superx_jeffe.xml, the element limits; the executable gives each
const LIMITS: AllLimits = AllLimits {
    connect_secs: Limit {
        name: "connect_secs",
        fallback: 10,
        most: 60,
    },
    call_secs: Limit {
        name: "call_secs",
        fallback: 10,
        most: 10,
    },
    batch_rows: Limit {
        name: "batch_rows",
        fallback: 500,
        most: 10_000,
    },
    batch_bytes: Limit {
        name: "batch_bytes",
        fallback: 16 << 20,
        most: 64 << 20,
    },
    batch_parts: Limit {
        name: "batch_parts",
        fallback: 250_000,
        most: 1_000_000,
    },
    page_rows: Limit {
        name: "page_rows",
        fallback: 1_000,
        most: 10_000,
    },
    read_items: Limit {
        name: "read_items",
        fallback: 500,
        most: 1_000,
    },
    retry_secs: Limit {
        name: "retry_secs",
        fallback: 1,
        most: 10,
    },
    seed_secs: Limit {
        name: "seed_secs",
        fallback: 10,
        most: 60,
    },
};

/// The limits as the operator set them; `None` is a limit not set.
#[derive(Debug, Clone, Copy, Default)]
pub struct Given {
    /// Seconds a connection may take to open.
    pub connect_secs: Option<i64>,
    /// Seconds any other call may take.
    pub call_secs: Option<i64>,
    /// Rows in one batch.
    pub batch_rows: Option<i64>,
    /// Bytes in one batch.
    pub batch_bytes: Option<i64>,
    /// Parts in one batch.
    pub batch_parts: Option<i64>,
    /// Rows in one page of types and names.
    pub page_rows: Option<i64>,
    /// Items in one request of values and positions.
    pub read_items: Option<i64>,
    /// Seconds before a type that lost to another write is written again.
    pub retry_secs: Option<i64>,
    /// Seconds one seeding may wait in all.
    pub seed_secs: Option<i64>,
}

/// The limits in force.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub(crate) connect: Duration,
    pub(crate) call: Duration,
    pub(crate) batch_rows: usize,
    pub(crate) batch_bytes: usize,
    pub(crate) batch_parts: usize,
    pub(crate) page_rows: u32,
    pub(crate) read_items: usize,
    pub(crate) retry: Duration,
    pub(crate) seed: Duration,
}

impl Limits {
    /// The limits in force for what was given, and the names of those that
    /// were refused and run on their fallback. No call.
    #[must_use]
    pub fn from_given(given: &Given) -> (Self, Vec<&'static str>) {
        let mut refused = Vec::new();
        let mut in_force = |limit: Limit, given: Option<i64>| {
            let Some(given) = given else {
                return limit.fallback;
            };
            match u32::try_from(given) {
                Ok(value) if (1..=limit.most).contains(&value) => value,
                Ok(_) | Err(_) => {
                    refused.push(limit.name);
                    limit.fallback
                }
            }
        };
        let connect = in_force(LIMITS.connect_secs, given.connect_secs);
        let call = in_force(LIMITS.call_secs, given.call_secs);
        let batch_rows = in_force(LIMITS.batch_rows, given.batch_rows);
        let batch_bytes = in_force(LIMITS.batch_bytes, given.batch_bytes);
        let batch_parts = in_force(LIMITS.batch_parts, given.batch_parts);
        let page_rows = in_force(LIMITS.page_rows, given.page_rows);
        let read_items = in_force(LIMITS.read_items, given.read_items);
        let retry = in_force(LIMITS.retry_secs, given.retry_secs);
        let seed = in_force(LIMITS.seed_secs, given.seed_secs);
        let limits = Self {
            connect: Duration::from_secs(u64::from(connect)),
            call: Duration::from_secs(u64::from(call)),
            batch_rows: size(batch_rows),
            batch_bytes: size(batch_bytes),
            batch_parts: size(batch_parts),
            page_rows,
            read_items: size(read_items),
            retry: Duration::from_secs(u64::from(retry)),
            seed: Duration::from_secs(u64::from(seed)),
        };
        (limits, refused)
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self::from_given(&Given::default()).0
    }
}

/// A limit as a size in memory: every most is far below what a size holds.
fn size(limit: u32) -> usize {
    usize::try_from(limit).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(value: i64) -> Given {
        let v = Some(value);
        Given {
            connect_secs: v,
            call_secs: v,
            batch_rows: v,
            batch_bytes: v,
            batch_parts: v,
            page_rows: v,
            read_items: v,
            retry_secs: v,
            seed_secs: v,
        }
    }

    #[test]
    fn what_is_not_from_one_to_its_most_runs_on_its_fallback_and_is_named_once() {
        for wrong in [0, -1, i64::MAX, i64::from(u32::MAX) + 1, (64 << 20) + 1] {
            let (limits, refused) = Limits::from_given(&all(wrong));
            assert_eq!(limits, Limits::default(), "given {wrong}");
            assert_eq!(
                refused,
                [
                    "connect_secs",
                    "call_secs",
                    "batch_rows",
                    "batch_bytes",
                    "batch_parts",
                    "page_rows",
                    "read_items",
                    "retry_secs",
                    "seed_secs"
                ]
            );
        }
        let (_, refused) = Limits::from_given(&Given {
            call_secs: Some(11),
            page_rows: Some(7),
            ..Given::default()
        });
        assert_eq!(
            refused,
            ["call_secs"],
            "the interface waits no longer than 10 s for a row"
        );
    }

    #[test]
    fn what_is_in_its_range_is_in_force() {
        let (limits, refused) = Limits::from_given(&all(1));
        assert!(refused.is_empty());
        assert_eq!((limits.connect.as_secs(), limits.call.as_secs()), (1, 1));
        assert_eq!((limits.retry.as_secs(), limits.seed.as_secs()), (1, 1));
        assert_eq!(
            (limits.batch_rows, limits.page_rows, limits.read_items),
            (1, 1, 1)
        );
        let (_, refused) = Limits::from_given(&Given {
            batch_bytes: Some(64 << 20),
            connect_secs: Some(60),
            ..Given::default()
        });
        assert!(refused.is_empty());
    }
}
