//! How large a token of each model is, for the picture of one text cut by
//! each of them.

use serde::Serialize;
use ts_rs::TS;

use crate::labels;
use crate::work::{Mind, Work};

use super::Num;

/// One model's token.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Token {
    /// The model.
    pub name: String,
    /// Its colour.
    pub colour: String,
    /// The characters it holds; none with too few replies to say.
    pub chars: Option<f64>,
    /// Whether that is about: its lines do not count the tokens of thinking.
    pub is_about: bool,
    /// Whether it is the one size.
    pub is_one: bool,
    /// The replies of text alone it is measured on.
    pub replies: Num,
    /// How many are needed.
    pub least: Num,
}

/// Each model's, the most tokens written first.
#[must_use]
pub fn tokens(work: &Work<'_>) -> Vec<Token> {
    let sizes = &work.sizes;
    let mut models: Vec<_> = sizes.models.iter().collect();
    models.sort_by_key(|(_, counted)| std::cmp::Reverse(counted.written));
    let token = |(model, counted): (&Option<crate::facts::Text>, &crate::size::Counted)| {
        let mind = Mind {
            model: model.clone(),
            effort: None,
        };
        let label = labels::mind(work, &mind);
        Token {
            name: label.model,
            colour: label.colour,
            chars: counted.size(sizes.least),
            is_about: counted.is_about,
            is_one: sizes.one.as_ref().is_some_and(|(one, _)| one == model),
            replies: Num(counted.replies),
            least: Num(sizes.least),
        }
    };
    models.into_iter().map(token).collect()
}
