//! What a question of a page asks of the database, and the turn everything
//! that asks it waits for: one call at a time, whoever makes it.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};

use superx_jeffe::value::Uuid;
use superx_jeffe::{LineText, Lines, Reader};
use tokio::sync::Semaphore;

use crate::places::Place;
use crate::{Error, Result};

/// The turn at the database. Who asks first goes first; it is given back after
/// each call, so a long reading holds nobody for longer than one call lasts,
/// which the kernel limits.
#[derive(Debug)]
pub struct Turn(Semaphore);

impl Default for Turn {
    fn default() -> Self {
        Self(Semaphore::new(1))
    }
}

impl Turn {
    /// `call`, made once it is its turn.
    ///
    /// # Errors
    ///
    /// [`Error::NoTurn`]: no turn is given any more.
    pub async fn of<T>(&self, call: impl Future<Output = T>) -> Result<T> {
        let _mine = self.0.acquire().await.map_err(|_closed| Error::NoTurn)?;
        Ok(call.await)
    }
}

/// Asks for the texts a page shows, over a connection of its own: made with
/// the first question, and again after one that got no answer.
pub struct Desk {
    turn: Arc<Turn>,
    /// Another connection is made from it; none of its calls is made here.
    first: Reader,
    /// The connection, while nobody uses it.
    open: Mutex<Option<Reader>>,
}

impl Desk {
    /// A desk beside the reading of `reader`. No call.
    #[must_use]
    pub fn beside(reader: &Reader, turn: Arc<Turn>) -> Self {
        Self {
            turn,
            first: reader.clone(),
            open: Mutex::default(),
        }
    }

    /// The most rows one question is for.
    #[must_use]
    pub fn most_rows(&self) -> usize {
        self.first.most_texts()
    }

    /// The texts of these rows, by their ids: one call, by id, for each of the
    /// two tables they are in. A row without a text is not asked for.
    ///
    /// # Errors
    ///
    /// A call failed. It is not made again; after no answer the next question
    /// goes over a new connection.
    pub async fn texts(&self, places: &[Place]) -> Result<HashMap<Uuid, LineText>> {
        let mut texts = HashMap::new();
        for lines in [Lines::Message, Lines::Event] {
            let of_table = places.iter().filter(|place| place.lines == lines);
            let ids: Vec<Uuid> = of_table
                .filter(|place| place.chars > 0)
                .map(|place| place.id)
                .collect();
            if ids.is_empty() {
                continue;
            }
            let given = self.turn.of(self.ask(lines, &ids)).await??;
            texts.extend(given.into_iter().map(|text| (text.id, text)));
        }
        Ok(texts)
    }

    /// One question. Dropped before its answer, as when nobody waits for the
    /// page any more, its connection goes with it.
    async fn ask(&self, lines: Lines, ids: &[Uuid]) -> Result<Vec<LineText>> {
        let open = self.held().take();
        let reader = match open {
            Some(reader) => reader,
            None => self.first.again().await?,
        };
        let answer = reader.texts(lines, ids).await.map_err(Error::from);
        if !answer.as_ref().is_err_and(Error::is_unanswered) {
            *self.held() = Some(reader);
        }
        answer
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Option<Reader>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
