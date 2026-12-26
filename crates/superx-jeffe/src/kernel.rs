//! The kernel: the seam, the limit on every call of it, and what is held.

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use surrealdb::engine::any::Any;
use surrealdb::types::{RecordId, RecordIdKey, ToSql, Uuid};
use surrealdb::Surreal;

use crate::connect::{open, Place};
use crate::error::{Answer, Call, Failure, KernelError, Result};
use crate::limits::Limits;
use crate::rows::{Draft, Rows};
use crate::stamp::{Clock, MachineClock, Stamper};
use crate::substrate::{Database, Substrate};
use crate::types::HeldTypes;
use crate::weigh::{self, Weight};

/// The database verbs. A copy shares the socket; [`Kernel::fork`] opens
/// another.
#[derive(Clone)]
pub struct Kernel {
    pub(crate) substrate: Arc<dyn Substrate>,
    pub(crate) limits: Limits,
    shared: Arc<Shared>,
}

/// What every copy and every fork of one kernel shares.
struct Shared {
    types: HeldTypes,
    stamps: Stamper,
}

impl fmt::Debug for Kernel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Kernel")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

/// How a keyed write ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Landed {
    /// This call wrote it.
    Now,
    /// An earlier try had written it, the one whose answer never came.
    Before,
}

impl Kernel {
    /// Connects to an instance and reads its types: three round trips under
    /// the limit for connecting, then `type_definition` in pages.
    ///
    /// # Errors
    ///
    /// [`KernelError::Call`] when nobody answers inside the limit, when the
    /// sign-in is refused, or when the types cannot be read.
    pub async fn connect(place: Place, limits: Limits) -> Result<Self> {
        let on = place.endpoint.clone();
        let db = limited(limits.connect, Call::Connect, &on, open(&place)).await?;
        tracing::info!(endpoint = %on, namespace = %place.namespace, database = %place.database, "connected");
        Self::over(
            Arc::new(Database::at(place, db)),
            limits,
            Box::new(MachineClock),
        )
        .await
    }

    /// Over a connection that is signed in and has its database chosen, as a
    /// test makes it. Reads the types.
    ///
    /// # Errors
    ///
    /// [`KernelError::Call`] when the types cannot be read.
    pub async fn from_db(db: Surreal<Any>, limits: Limits) -> Result<Self> {
        Self::over(
            Arc::new(Database::from_db(db)),
            limits,
            Box::new(MachineClock),
        )
        .await
    }

    /// Over any seam and any clock: what a test puts in front of the real ones.
    /// Reads the types.
    ///
    /// # Errors
    ///
    /// [`KernelError::Call`] when the types cannot be read.
    pub async fn over(
        substrate: Arc<dyn Substrate>,
        limits: Limits,
        clock: Box<dyn Clock>,
    ) -> Result<Self> {
        let shared = Arc::new(Shared {
            types: HeldTypes::default(),
            stamps: Stamper::new(clock),
        });
        let kernel = Self {
            substrate,
            limits,
            shared,
        };
        kernel.load_types().await?;
        Ok(kernel)
    }

    /// A second socket to the same place, sharing the held types and the maker
    /// of times, so times rise across both. A caller whose calls go unanswered
    /// goes on with a fork and drops the old one. Three round trips.
    ///
    /// # Errors
    ///
    /// [`KernelError::Call`] as for [`Kernel::connect`].
    pub async fn fork(&self) -> Result<Self> {
        let substrate = limited(
            self.limits.connect,
            Call::Connect,
            "a fork",
            self.substrate.connect(),
        )
        .await?;
        Ok(Self {
            substrate,
            limits: self.limits,
            shared: Arc::clone(&self.shared),
        })
    }

    pub(crate) fn types(&self) -> &HeldTypes {
        &self.shared.types
    }

    /// Rows to be put together for one write.
    pub(crate) fn draft(&self) -> Draft<'_> {
        Draft::new(&self.shared.stamps)
    }

    /// An id to be kept as the key of a write.
    pub(crate) fn new_key(&self) -> Uuid {
        self.shared.stamps.next().id
    }

    /// An id and a time for a row outside the one write.
    pub(crate) fn stamp(&self) -> crate::stamp::Stamp {
        self.shared.stamps.next()
    }

    /// One call of the seam under the limit.
    pub(crate) async fn ask<T>(
        &self,
        call: Call,
        on: &str,
        answer: impl Future<Output = Answer<T>>,
    ) -> Result<T> {
        limited(self.limits.call, call, on, answer).await
    }

    /// Weighs the rows and writes them, whole or not at all.
    pub(crate) async fn send(&self, rows: Rows, on: &str) -> Result<Weight> {
        let weight = weigh::check(&rows).map_err(|failure| KernelError::Call {
            call: Call::Write,
            on: on.to_string(),
            failure,
        })?;
        self.ask(Call::Write, on, self.substrate.write(rows))
            .await?;
        Ok(weight)
    }

    /// [`Kernel::send`] for rows that hold `keys`: refused because one of them
    /// is there means an earlier try had written them all.
    pub(crate) async fn send_keyed(
        &self,
        rows: Rows,
        keys: &[RecordId],
        on: &str,
    ) -> Result<Landed> {
        match self.send(rows, on).await {
            Ok(_) => Ok(Landed::Now),
            Err(KernelError::Call {
                failure: Failure::Exists { id },
                ..
            }) if keys.iter().any(|key| key.to_sql() == id) => Ok(Landed::Before),
            Err(error) => Err(error),
        }
    }

    /// Reads a table page by page in the order of its ids, from its first row
    /// to its last, and gives each row to `each`. A page that is not full is
    /// the last.
    pub(crate) async fn walk<R, P, F>(
        &self,
        call: Call,
        page: P,
        id_of: impl Fn(&R) -> &RecordId,
        mut each: impl FnMut(R),
    ) -> Result<()>
    where
        P: Fn(Uuid, u32) -> F,
        F: Future<Output = Answer<Vec<R>>>,
    {
        let limit = self.limits.page_rows;
        let mut next = Some(Uuid::from(uuid::Uuid::nil()));
        while let Some(from) = next {
            let rows = self.ask(call, "a page", page(from, limit)).await?;
            let full = u32::try_from(rows.len()).map_or(true, |rows| rows >= limit);
            next = match rows.last() {
                Some(last) if full => Some(uuid_of(id_of(last))?),
                Some(_) | None => None,
            };
            rows.into_iter().for_each(&mut each);
        }
        Ok(())
    }
}

/// A call under its time limit, its failure told with what it was about.
pub(crate) async fn limited<T>(
    after: Duration,
    call: Call,
    on: &str,
    answer: impl Future<Output = Answer<T>>,
) -> Result<T> {
    let failure = match tokio::time::timeout(after, answer).await {
        Ok(Ok(value)) => return Ok(value),
        Ok(Err(failure)) => failure,
        Err(_elapsed) => Failure::TimedOut { after },
    };
    Err(KernelError::Call {
        call,
        on: on.to_string(),
        failure,
    })
}

/// The UUID of a row's id: where the page after it starts.
pub(crate) fn uuid_of(id: &RecordId) -> Result<Uuid> {
    if let RecordIdKey::Uuid(uuid) = &id.key {
        Ok(*uuid)
    } else {
        Err(KernelError::WrongShape {
            on: id.to_sql(),
            expected: "a row whose id is a UUIDv7",
        })
    }
}
