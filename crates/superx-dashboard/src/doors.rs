//! What a click on a picture opens: a page and the place in it, the page
//! Sessions with a search, or a session.

use serde::Serialize;
use ts_rs::TS;

use crate::facts::SessionName;

/// The page Sessions.
const SESSIONS: &str = "/sessions";
/// On it, Work by product and task.
const WORK: &str = "/sessions#work";
/// On it, What could be better.
const BETTER: &str = "/sessions#better";
/// The page Long view, at Which model does what.
const MODELS: &str = "/long#models";
/// The page Long view, at You, 30 days.
const YOU: &str = "/long#you";
/// The page System.
const SYSTEM: &str = "/system";

/// What a click opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Door {
    /// A page, and the place in it.
    Page {
        /// Its address: `/long#models`.
        to: String,
    },
    /// The page Sessions with a search.
    Find {
        /// What stands in the search.
        find: String,
    },
    /// The page of one session.
    Session {
        /// Its agent.
        agent: String,
        /// The agent's own key for it.
        key: String,
    },
    /// The conversation of one session, at its newest line.
    Talk {
        /// Its agent.
        agent: String,
        /// The agent's own key for it.
        key: String,
    },
}

impl Door {
    fn page(to: &str) -> Self {
        Self::Page { to: to.to_string() }
    }

    /// The page Sessions.
    #[must_use]
    pub fn sessions() -> Self {
        Self::page(SESSIONS)
    }

    /// The page Sessions, at Work by product and task.
    #[must_use]
    pub fn work() -> Self {
        Self::page(WORK)
    }

    /// The page Sessions, at What could be better.
    #[must_use]
    pub fn better() -> Self {
        Self::page(BETTER)
    }

    /// The page Long view, at Which model does what.
    #[must_use]
    pub fn models() -> Self {
        Self::page(MODELS)
    }

    /// The page Long view, at You, 30 days.
    #[must_use]
    pub fn you() -> Self {
        Self::page(YOU)
    }

    /// The page System.
    #[must_use]
    pub fn system() -> Self {
        Self::page(SYSTEM)
    }

    /// The page of a session.
    #[must_use]
    pub fn session(name: &SessionName) -> Self {
        Self::Session {
            agent: name.agent.to_string(),
            key: name.key.to_string(),
        }
    }

    /// The conversation of a session, at its newest line.
    #[must_use]
    pub fn talk(name: &SessionName) -> Self {
        Self::Talk {
            agent: name.agent.to_string(),
            key: name.key.to_string(),
        }
    }
}
