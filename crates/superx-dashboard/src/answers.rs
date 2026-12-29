//! The answers of the pages, each computed once for each state of the facts.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::Serialize;

/// The state of the facts an answer is of, and when it was computed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment {
    /// How often the facts had changed.
    pub changes: u64,
    /// The time.
    pub now: DateTime<Utc>,
}

/// An answer, as it is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// Tells it from every other: its ETag.
    pub mark: String,
    /// Its JSON.
    pub body: String,
}

/// A page and its range; no range, for a page that has none.
pub type Named = (&'static str, &'static str);

/// The last answer of each page, of each range.
#[derive(Debug, Default)]
pub struct Answers(Mutex<BTreeMap<Named, (Moment, Answer)>>);

impl Answers {
    /// The answer of `page` at `at`: the one held, when the facts are the same
    /// and it is younger than `most`; else computed. Those who ask at the same
    /// time wait for one another. Computation, for a thread that may be kept
    /// busy.
    ///
    /// # Errors
    ///
    /// The answer cannot be written as JSON.
    pub fn of<T: Serialize>(
        &self,
        page: Named,
        (at, most): (Moment, Duration),
        compute: impl FnOnce() -> T,
    ) -> serde_json::Result<Answer> {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_new = |moment: &Moment| {
            let age = (at.now - moment.now).to_std();
            moment.changes == at.changes && age.is_ok_and(|age| age < most)
        };
        if let Some((_, answer)) = held.get(&page).filter(|(moment, _)| is_new(moment)) {
            return Ok(answer.clone());
        }
        let body = serde_json::to_string(&compute())?;
        let mut hasher = DefaultHasher::new();
        body.hash(&mut hasher);
        let mark = format!("\"{:016x}\"", hasher.finish());
        let answer = Answer { mark, body };
        held.insert(page, (at, answer.clone()));
        Ok(answer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::secs;
    use chrono::TimeDelta;

    #[test]
    fn an_answer_is_held_until_the_facts_change_or_it_is_old() {
        let answers = Answers::default();
        let most = secs(5);
        let mut computed = 0;
        let mut ask = |changes, moment, said: &str| {
            let now = DateTime::UNIX_EPOCH + TimeDelta::seconds(moment);
            let compute = || {
                computed += 1;
                said.to_string()
            };
            let moment = Moment { changes, now };
            answers
                .of(("today", ""), (moment, most), compute)
                .expect("an answer")
        };
        let first = ask(1, 0, "a");
        assert_eq!(first.body, "\"a\"");
        assert_eq!(ask(1, 4, "b"), first);
        assert_eq!(ask(1, 5, "a"), first, "computed again, and the same");
        let changed = ask(2, 5, "b");
        assert_ne!(changed.mark, first.mark);
        assert_eq!(ask(2, 6, "c"), changed);
        assert_eq!(computed, 3);
    }
}
