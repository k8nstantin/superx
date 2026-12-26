//! What can go wrong with a call, and what is known when it does.
//!
//! A write that got no answer may still land. So every failure says which of
//! two things it means: not done, or not known. A write that is not known to be
//! done is sent again as it is ([`crate::Batch`], [`crate::Directory`]), never
//! made anew from the same lines.

use std::fmt;
use std::time::Duration;

use surrealdb::types::{AlreadyExistsError, QueryError, RecordId, ToSql};

/// The kernel's result.
pub type Result<T> = std::result::Result<T, KernelError>;

/// What a call of the seam ([`crate::Substrate`]) gives back.
pub type Answer<T> = std::result::Result<T, Failure>;

/// The calls of the seam, by name. An error carries the one that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Call {
    /// Open a socket, sign in, choose the database.
    Connect,
    /// A page of the types.
    Types,
    /// Types by their names.
    TypesNamed,
    /// A cursor type by its name.
    CursorType,
    /// A page of the names in the state ledger.
    Names,
    /// The newest values of one entity.
    Values,
    /// The newest positions of some sessions.
    Positions,
    /// The newest row of the module ledger for one module.
    ModuleRecord,
    /// The one write.
    Write,
    /// A row of the module ledger.
    Ledger,
    /// A page of lines without their texts.
    Heads,
    /// The texts of some lines.
    Texts,
    /// A page of the names sessions were given.
    SessionNames,
}

impl fmt::Display for Call {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Connect => "connect",
            Self::Types => "types",
            Self::TypesNamed => "types_named",
            Self::CursorType => "cursor_type",
            Self::Names => "names",
            Self::Values => "values",
            Self::Positions => "positions",
            Self::ModuleRecord => "module_record",
            Self::Write => "write",
            Self::Ledger => "ledger",
            Self::Heads => "heads",
            Self::Texts => "texts",
            Self::SessionNames => "session_names",
        })
    }
}

/// What is known of a call that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It did nothing.
    NotDone,
    /// It may have been done, or may still be.
    NotKnown,
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotDone => "not done",
            Self::NotKnown => "not known whether done",
        })
    }
}

/// Why a call failed.
#[derive(Debug, thiserror::Error)]
pub enum Failure {
    /// No answer inside the limit.
    #[error("no answer in {} s", .after.as_secs())]
    TimedOut {
        /// The limit it ran into.
        after: Duration,
    },
    /// The connection went away while the call waited.
    #[error("the connection was lost: {0}")]
    Lost(Box<surrealdb::Error>),
    /// No connection could be made.
    #[error("no connection: {0}")]
    NoConnection(Box<surrealdb::Error>),
    /// The engine refused it, and why.
    #[error("refused: {0}")]
    Refused(Box<surrealdb::Error>),
    /// A row with this id is there already. The engine gives the id as text.
    #[error("{id} is there already")]
    Exists {
        /// The id, as the engine writes it.
        id: String,
    },
    /// Another write got in between; this one may be sent again.
    #[error("another write came first")]
    Conflict,
    /// The message is larger than the client sends.
    #[error("too large to send: {0}")]
    TooLarge(Box<surrealdb::Error>),
    /// A value nests deeper than the engine reads. Never sent.
    #[error("{} nests {levels} levels, over the {most} the engine reads", .row.to_sql())]
    TooDeep {
        /// The row it is in.
        row: RecordId,
        /// How deep the value nests.
        levels: usize,
        /// The most the engine reads.
        most: usize,
    },
    /// The write holds more parts than the engine reads. Never sent.
    #[error("{} brings the write to {parts} parts, over the {most} the engine reads", .row.to_sql())]
    TooManyParts {
        /// The row that went over.
        row: RecordId,
        /// The parts counted up to it.
        parts: usize,
        /// The most the engine reads.
        most: usize,
    },
}

impl Failure {
    /// Whether the call is known to have done nothing.
    #[must_use]
    pub fn outcome(&self) -> Outcome {
        match self {
            Self::TimedOut { .. } | Self::Lost(_) => Outcome::NotKnown,
            Self::NoConnection(_)
            | Self::Refused(_)
            | Self::Exists { .. }
            | Self::Conflict
            | Self::TooLarge(_)
            | Self::TooDeep { .. }
            | Self::TooManyParts { .. } => Outcome::NotDone,
        }
    }

    /// Whether the same rows would fail the same way however often they are
    /// sent.
    #[must_use]
    pub fn is_final(&self) -> bool {
        match self {
            Self::Refused(_)
            | Self::Exists { .. }
            | Self::TooLarge(_)
            | Self::TooDeep { .. }
            | Self::TooManyParts { .. } => true,
            Self::TimedOut { .. } | Self::Lost(_) | Self::NoConnection(_) | Self::Conflict => false,
        }
    }

    /// A call the client itself gave back an error for: the message was too
    /// large to send, or the connection went. Told by the error's kind.
    pub(crate) fn of_request(error: surrealdb::Error) -> Self {
        if error.is_connection() {
            Self::Lost(Box::new(error))
        } else if error.is_validation() {
            Self::TooLarge(Box::new(error))
        } else {
            Self::Refused(Box::new(error))
        }
    }

    /// Why a transaction failed, from the errors of its statements in their
    /// order; `None` when there are none.
    ///
    /// One statement holds the cause, and it is often not the first: the
    /// healthy ones and the COMMIT only say they were not executed. When every
    /// one says so, the write lost to another: 3.1.4 has no kind for that.
    pub(crate) fn of_transaction(errors: Vec<surrealdb::Error>) -> Option<Self> {
        if errors.is_empty() {
            return None;
        }
        let cause = errors
            .into_iter()
            .find(|error| !only_says_not_executed(error));
        Some(match cause {
            None => Self::Conflict,
            Some(error) => match error.already_exists_details() {
                Some(AlreadyExistsError::Record { id }) => Self::Exists { id: id.clone() },
                _ => Self::Refused(Box::new(error)),
            },
        })
    }
}

/// Whether a statement's error says no more than that it was not executed.
fn only_says_not_executed(error: &surrealdb::Error) -> bool {
    matches!(
        error.query_details(),
        Some(QueryError::NotExecuted | QueryError::Cancelled | QueryError::TransactionConflict)
    )
}

/// Every error of the kernel.
#[derive(Debug, thiserror::Error)]
pub enum KernelError {
    /// A call failed: which, on what, and what is known of it.
    #[error("{call} of {on}: {}: {failure}", .failure.outcome())]
    Call {
        /// The call.
        call: Call,
        /// What it was about: ids and names, never content.
        on: String,
        /// Why it failed.
        failure: Failure,
    },
    /// No type of this name was ever made. The kernel's own are made by
    /// [`crate::Kernel::seed_types`].
    #[error("there is no type {uid}")]
    UnknownType {
        /// The type's name.
        uid: String,
    },
    /// A row was read whose shape is not the one its kind has. It is never
    /// taken for a default.
    #[error("{on} is not of the shape {expected}")]
    WrongShape {
        /// What was read.
        on: String,
        /// The shape it should have.
        expected: &'static str,
    },
    /// The log could not be started.
    #[error(transparent)]
    Log(#[from] crate::log::LogError),
}

impl KernelError {
    /// What is known of the call; `None` when no call failed.
    #[must_use]
    pub fn outcome(&self) -> Option<Outcome> {
        self.failure().map(Failure::outcome)
    }

    /// Why the call failed; `None` when no call failed.
    #[must_use]
    pub fn failure(&self) -> Option<&Failure> {
        match self {
            Self::Call { failure, .. } => Some(failure),
            Self::UnknownType { .. } | Self::WrongShape { .. } | Self::Log(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use surrealdb::Error;

    fn not_executed() -> Error {
        Error::query("not executed".to_string(), QueryError::NotExecuted)
    }

    #[test]
    fn the_cause_is_found_wherever_it_stands() {
        for at in 0..3 {
            let mut errors = vec![not_executed(), not_executed()];
            errors.insert(at, Error::internal("a field is wrong".to_string()));
            assert!(
                matches!(Failure::of_transaction(errors), Some(Failure::Refused(e)) if e.is_internal())
            );
        }
    }

    #[test]
    fn a_transaction_with_no_cause_is_a_conflict_on_both_engines() {
        let on_3_2 = Error::query("conflict".to_string(), QueryError::TransactionConflict);
        for last in [not_executed(), on_3_2] {
            let failure = Failure::of_transaction(vec![not_executed(), last]).expect("a failure");
            assert!(matches!(failure, Failure::Conflict));
            assert_eq!(failure.outcome(), Outcome::NotDone);
            assert!(!failure.is_final());
        }
        assert!(Failure::of_transaction(Vec::new()).is_none());
    }

    #[test]
    fn a_key_that_exists_is_told_by_its_kind() {
        let there = Error::already_exists(
            "there".to_string(),
            AlreadyExistsError::Record {
                id: "cursor:1".into(),
            },
        );
        let failure = Failure::of_transaction(vec![not_executed(), there]).expect("a failure");
        assert!(matches!(failure, Failure::Exists { id } if id == "cursor:1"));
    }

    #[test]
    fn only_a_silence_and_a_lost_connection_leave_it_unknown() {
        let lost = Failure::of_request(Error::connection("reset".to_string(), None));
        assert_eq!(lost.outcome(), Outcome::NotKnown);
        assert_eq!(
            Failure::TimedOut {
                after: Duration::ZERO
            }
            .outcome(),
            Outcome::NotKnown
        );
        let large = Failure::of_request(Error::validation("too long".to_string(), None));
        assert!(matches!(large, Failure::TooLarge(_)));
        assert_eq!(large.outcome(), Outcome::NotDone);
    }
}
