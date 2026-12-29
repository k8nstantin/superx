//! The answers that read many lines of a session: the search through it, and
//! its export.

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::Json;
use superx_jeffe::value::Uuid;
use tokio::time::Instant;

use super::session::{named, not_there, wrong, NO_ROW, NO_SESSION};
use super::{not_computed, Pages};
use crate::apart;
use crate::export::{Export, Named};
use crate::find::{Found, Look, Search, Words};
use crate::places::{Most, Place, Wish};
use crate::who::Whos;

/// What a search is asked.
#[derive(serde::Deserialize)]
pub(super) struct Sought {
    /// The words.
    q: String,
    /// The session, `AGENT/KEY`.
    session: String,
    /// The line it looks on from: only those before it.
    before: Option<Uuid>,
    /// Every line, not the conversation alone.
    everything: Option<String>,
}

/// The lines of a session that hold some words, the newest first: a call for
/// each batch of texts, one at a time, until the answer is full, the lines end
/// or its time is over.
pub(super) async fn find_answer(
    State(pages): State<Pages>,
    Query(asked): Query<Sought>,
) -> Response {
    let Some(words) = Words::typed(&asked.q) else {
        return wrong("a search needs words");
    };
    let session = asked.session.split_once('/');
    let Some(session) = session.and_then(|(agent, key)| named(agent, key)) else {
        return not_there(NO_SESSION);
    };
    let wish = Wish {
        is_everything: asked.everything.is_some(),
        only: Whos::default(),
    };
    let held = Arc::clone(&pages.held);
    let limit = held.params().params.command;
    let of = session.clone();
    let listing = move || held.places().of(&of, wish);
    let places = match apart(limit, "the lines of a search", listing).await {
        Ok(Some(places)) => places,
        Ok(None) => return not_there(NO_SESSION),
        Err(e) => return not_computed(&e),
    };
    let from = match asked.before {
        None => Some(places.len()),
        Some(row) => places.iter().position(|place| place.id == row),
    };
    let Some(left) = from else {
        return not_there(NO_ROW);
    };
    let look = Look {
        words,
        agent: session.agent.to_string(),
        zone: pages.zone,
    };
    match searched(&pages, look, &places, left).await {
        Ok(found) => Json(found).into_response(),
        Err(e) => not_computed(&e),
    }
}

async fn searched(
    pages: &Pages,
    look: Look,
    places: &[Place],
    left: usize,
) -> crate::Result<Found> {
    let resolved = pages.held.params();
    let params = &resolved.params;
    let most = Most {
        lines: pages.desk.most_rows(),
        chars: params.batch_chars,
    };
    let began = Instant::now();
    let mut search = Search {
        left,
        ..Search::default()
    };
    while let Some(batch) = search.next(places, params.find.hits, most) {
        if began.elapsed() >= params.find.limit() {
            break;
        }
        let texts = pages.desk.texts(batch).await?;
        let (look, batch, resolved) = (look.clone(), batch.to_vec(), Arc::clone(&resolved));
        let looking = move || look.on(search, &batch, &texts, &resolved.params);
        search = apart(params.command, "a search", looking).await?;
        tokio::time::sleep(params.paces.passes.with_more).await;
    }
    Ok(Found {
        looked: crate::len64(left.saturating_sub(search.left)),
        next: places
            .get(search.left)
            .filter(|_| search.left > 0)
            .map(|place| place.id.to_string()),
        hits: search.hits,
        first_read: pages.held.going().first_read,
    })
}

/// A session as a file that streams. One that nobody takes any more holds back
/// no other: the calls of all take turns at the desk.
pub(super) async fn export_answer(
    State(pages): State<Pages>,
    Path((agent, key)): Path<(String, String)>,
    Query(asked): Query<Named>,
) -> Response {
    let Some(session) = named(&agent, &key) else {
        return not_there(NO_SESSION);
    };
    let choices = match asked.choices() {
        Ok(choices) => choices,
        Err(said) => return wrong(said),
    };
    let limit = pages.held.params().params.command;
    let media = choices.form.media();
    let desk = Arc::clone(&pages.desk);
    let begun = move || {
        let clock = pages.now();
        Export::of(&pages.held, desk, clock, (&session, choices))
    };
    match apart(limit, "the head of an export", begun).await {
        Ok(Some(export)) => {
            let body = Body::from_stream(export.stream());
            ([(header::CONTENT_TYPE, media)], body).into_response()
        }
        Ok(None) => not_there(NO_SESSION),
        Err(e) => not_computed(&e),
    }
}
