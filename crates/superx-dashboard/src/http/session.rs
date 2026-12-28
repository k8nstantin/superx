//! The answers of one session's pages: its head, a page of its conversation,
//! and one line whole.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::DateTime;
use superx_jeffe::value::Uuid;

use super::{built, failed, not_computed, Pages, INDEX};
use crate::apart;
use crate::facts::SessionName;
use crate::places::{Start, Wish};
use crate::say::Clock;
use crate::session::head;
use crate::shown::{taken, Part, Source};
use crate::talk::{choose, talk, NotThere};
use crate::who::Whos;

/// What a wrong address of a stretch is answered with.
const STRETCHES: &str =
    "a stretch of a conversation is one of end, n=PLACE, before=PLACE, id=ROW, \
     at=MILLISECONDS, after=ROW with n=PLACE";
/// The same of a session that is not held.
pub(super) const NO_SESSION: &str =
    "this session is not held: it has no line of the days that are read";
/// The same of a row.
pub(super) const NO_ROW: &str = "this line is not held";

/// What a page of a conversation is asked for.
#[derive(serde::Deserialize)]
pub(super) struct Asked {
    /// The newest lines; so is an address that names nothing.
    end: Option<String>,
    /// The lines from this place on; with `after`, where that row stood.
    n: Option<usize>,
    /// The lines right before this place.
    before: Option<usize>,
    /// The lines from this row on.
    id: Option<Uuid>,
    /// The lines from this moment on, in milliseconds since 1970.
    at: Option<i64>,
    /// What came after this row.
    after: Option<Uuid>,
    /// Every line, not the conversation alone.
    everything: Option<String>,
    /// Only lines that are one of these.
    only: Option<String>,
}

impl Asked {
    /// The stretch it names; none when it names two, or a moment that is none.
    fn start(&self) -> Option<Start> {
        let named = [
            self.end.as_ref().map(|_| Start::End),
            self.before.map(Start::Before),
            self.id.map(Start::Row),
        ];
        let own = match (self.after, self.n) {
            (Some(row), Some(place)) => Some(Start::After(row, place)),
            (None, Some(place)) => Some(Start::At(place)),
            (None, None) => None,
            (Some(_), None) => return None,
        };
        let time = match self.at {
            Some(at) => Some(Start::Time(DateTime::from_timestamp_millis(at)?)),
            None => None,
        };
        let mut named = named.into_iter().chain([own, time]).flatten();
        let start = named.next().unwrap_or(Start::End);
        named.next().is_none().then_some(start)
    }

    /// Which lines are wanted; else the mark that is none.
    fn wish(&self) -> Result<Wish, String> {
        Ok(Wish {
            is_everything: self.everything.is_some(),
            only: Whos::named(self.only.as_deref().unwrap_or(""))?,
        })
    }
}

pub(super) fn wrong(said: impl Into<String>) -> Response {
    failed(StatusCode::BAD_REQUEST, said)
}

pub(super) fn not_there(said: &str) -> Response {
    failed(StatusCode::NOT_FOUND, said)
}

pub(super) fn named(agent: &str, key: &str) -> Option<SessionName> {
    SessionName::parse(&format!("{agent}/{key}"))
}

impl Pages {
    /// The moment, on this Mac's clock.
    pub(super) fn now(&self) -> Clock {
        Clock {
            now: (self.clock)(),
            zone: self.zone,
        }
    }
}

/// The page itself.
pub(super) async fn page() -> Response {
    built(INDEX)
}

/// The head of a session, with its strip. No call to the database.
pub(super) async fn head_answer(
    State(pages): State<Pages>,
    Path((agent, key)): Path<(String, String)>,
) -> Response {
    let Some(session) = named(&agent, &key) else {
        return not_there(NO_SESSION);
    };
    let limit = pages.held.params().params.command;
    let made = move || head(&pages.held, pages.now(), &session);
    match apart(limit, "the head of a session", made).await {
        Ok(Some(head)) => Json(head).into_response(),
        Ok(None) => not_there(NO_SESSION),
        Err(e) => not_computed(&e),
    }
}

/// A page of a conversation: one call for the texts of each of the two tables
/// its lines are in, none when it has no line.
pub(super) async fn talk_answer(
    State(pages): State<Pages>,
    Path((agent, key)): Path<(String, String)>,
    Query(asked): Query<Asked>,
) -> Response {
    let Some(session) = named(&agent, &key) else {
        return not_there(NO_SESSION);
    };
    let Some(start) = asked.start() else {
        return wrong(STRETCHES);
    };
    let wish = match asked.wish() {
        Ok(wish) => wish,
        Err(name) => return wrong(format!("“{name}” is no mark of a line")),
    };
    let limit = pages.held.params().params.command;
    let (held, most_rows) = (pages.held.clone(), pages.desk.most_rows());
    let choosing = move || choose(&held, &session, wish, start, most_rows);
    let chosen = match apart(limit, "a page of a conversation", choosing).await {
        Ok(Ok(chosen)) => chosen,
        Ok(Err(NotThere::Session)) => return not_there(NO_SESSION),
        Ok(Err(NotThere::Row)) => return not_there(NO_ROW),
        Err(e) => return not_computed(&e),
    };
    let texts = match pages.desk.texts(&chosen.places).await {
        Ok(texts) => texts,
        Err(e) => return not_computed(&e),
    };
    let made = move || talk(&pages.held, pages.now(), &chosen, &texts);
    match apart(limit, "a page of a conversation", made).await {
        Ok(talk) => Json(talk).into_response(),
        Err(e) => not_computed(&e),
    }
}

/// One line, nothing of it folded.
#[derive(serde::Serialize)]
struct Whole {
    parts: Vec<Part>,
}

/// One line whole: one call, by its id.
pub(super) async fn line_answer(State(pages): State<Pages>, Path(row): Path<String>) -> Response {
    let Ok(row) = row.parse::<Uuid>() else {
        return wrong("a line is named by the id of its row");
    };
    let found = pages
        .held
        .places()
        .find(row)
        .map(|(session, place)| (session.clone(), place));
    let Some((session, place)) = found else {
        return not_there(NO_ROW);
    };
    let mut texts = match pages.desk.texts(&[place]).await {
        Ok(texts) => texts,
        Err(e) => return not_computed(&e),
    };
    let resolved = pages.held.params();
    let made = move || {
        let line = texts.remove(&row);
        let source = Source {
            agent: &session.agent,
            kind: line.as_ref().and_then(|line| line.kind.as_deref()),
            is_talk: place.is_talk,
        };
        let text = line.as_ref().and_then(|line| line.text.as_deref());
        let parts = taken(text, source, &resolved.params.refusals, None).parts;
        Whole { parts }
    };
    let limit = pages.held.params().params.command;
    match apart(limit, "a line of a conversation", made).await {
        Ok(whole) => Json(whole).into_response(),
        Err(e) => not_computed(&e),
    }
}
