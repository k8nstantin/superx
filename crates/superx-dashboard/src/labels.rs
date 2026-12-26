//! What a model, a task and a session are called on the pages.

use crate::facts::Text;
use crate::ground::Ground;
use crate::sums::Sum;
use crate::tasks::Task;
use crate::work::{Mind, Place, Seen, Work};

/// The colour of a model that is not in the table.
pub const NO_ROW: &str = "#B9C8F7";
/// The name of what is of no product.
pub const NO_PRODUCT: &str = "No product";
/// The name of a model no line names.
const NO_MODEL: &str = "Model not known";

/// A model and its effort, as the pages show them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    /// The model's name.
    pub model: String,
    /// `high effort` without the word: `extra high`.
    pub effort: Option<String>,
    /// Its colour.
    pub colour: String,
}

impl Label {
    /// `Opus 5.6, high`.
    #[must_use]
    pub fn whole(&self) -> String {
        match &self.effort {
            Some(effort) => format!("{}, {effort}", self.model),
            None => self.model.clone(),
        }
    }
}

/// How `mind` is called.
#[must_use]
pub fn mind(work: &Work<'_>, mind: &Mind) -> Label {
    let row = work.model(mind.model.as_deref());
    let own = || mind.model.as_deref().unwrap_or(NO_MODEL).to_string();
    let effort = mind.effort.as_deref().map(|effort| match effort {
        "xhigh" => "extra high".to_string(),
        other => other.to_string(),
    });
    Label {
        model: row.map_or_else(own, |row| row.name.clone()),
        effort,
        colour: row.map_or_else(|| NO_ROW.to_string(), |row| row.colour.clone()),
    }
}

/// `kite 7`; `kite, no task`; `No product`.
#[must_use]
pub fn place(place: &Place) -> String {
    match (&place.product, &place.task) {
        (Some(product), Some(task)) => format!("{product} {task}"),
        (Some(product), None) => format!("{product}, no task"),
        (None, _) => NO_PRODUCT.to_string(),
    }
}

/// The task of a place, among `tasks`.
#[must_use]
pub fn task_at<'t, 'w, 'a>(tasks: &'t [Task<'w, 'a>], place: &Place) -> Option<&'t Task<'w, 'a>> {
    let (product, key) = (place.product.as_ref()?, place.task.as_ref()?);
    tasks
        .iter()
        .find(|task| task.product == *product && task.key == *key)
}

/// What a session is of, where one word is needed: the product and the branch
/// with the most tokens written.
#[must_use]
pub fn session_place(work: &Work<'_>, seen: &Seen<'_>) -> (Place, Option<Text>) {
    let mut sums: Vec<((Place, Option<Text>), u64)> = Vec::new();
    for worked in work.replies_of(seen) {
        let at = (worked.place.clone(), worked.reply.piece.branch.clone());
        let written = worked.reply.piece.tokens.written;
        match sums.iter_mut().find(|(known, _)| *known == at) {
            Some((_, sum)) => *sum += written,
            None => sums.push((at, written)),
        }
    }
    let most = sums.into_iter().max_by_key(|(_, written)| *written);
    most.map_or_else(|| (Place::default(), None), |(at, _)| at)
}

/// `kite 7, a long tail`.
#[must_use]
pub fn session(work: &Work<'_>, tasks: &[Task<'_, '_>], seen: &Seen<'_>) -> String {
    let (at, _) = session_place(work, seen);
    let title = task_at(tasks, &at).and_then(|task| task.title.clone());
    title.map_or_else(|| place(&at), |title| format!("{}, {title}", place(&at)))
}

/// What the sums of a page leave out: tokens of models not in the table.
#[must_use]
pub fn left_out(work: &Work<'_>, sum: &Sum) -> Option<String> {
    if sum.without_cost == 0 {
        return None;
    }
    let unknown = work.replies.iter().filter(|worked| worked.cost.is_none());
    let mut names: Vec<String> = unknown
        .map(|worked| mind(work, &worked.mind).model)
        .collect();
    names.sort();
    names.dedup();
    Some(format!(
        "Without {} tokens of {}, whose rates are not known.",
        crate::say::tokens(sum.without_cost),
        names.join(", ")
    ))
}

/// The ground of a product.
#[must_use]
pub fn ground<'g, 'a>(grounds: &'g [Ground<'a>], product: &str) -> Option<&'g Ground<'a>> {
    grounds.iter().find(|ground| *ground.product == *product)
}
