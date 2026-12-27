//! The table of models: what each is called, its colour, and how much its
//! context takes. It holds no rate: the pages count in tokens alone.

use serde::{Deserialize, Serialize};

/// One model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    /// The id the agents write.
    pub id: String,
    /// Its name on the pages.
    pub name: String,
    /// How many tokens its context takes, when that is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<u64>,
    /// Its colour, `#RRGGBB`.
    pub colour: String,
}

impl Model {
    /// Whether the row's names, size and colour can be those of a model.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        let digits = self.colour.strip_prefix('#').unwrap_or("");
        let is_colour = digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit());
        is_colour && self.context != Some(0) && !self.id.is_empty() && !self.name.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(more: &str) -> serde_json::Result<Model> {
        let text = format!(r##"{{"id":"m-1","name":"M 1","colour":"#8a63fe"{more}}}"##);
        serde_json::from_str(&text)
    }

    #[test]
    fn a_row_without_a_colour_a_name_or_a_context_is_not_sound() {
        let sound = model("").expect("a row");
        assert!(sound.is_sound());
        let with = |change: fn(&mut Model)| {
            let mut m = sound.clone();
            change(&mut m);
            m.is_sound()
        };
        assert!(!with(|m| m.colour = "blue".to_string()));
        assert!(!with(|m| m.context = Some(0)));
        assert!(!with(|m| m.id = String::new()));
        assert!(!with(|m| m.name = String::new()));
    }

    #[test]
    fn a_row_that_names_a_rate_is_no_row() {
        assert!(model(r#","context":1000"#).is_ok());
        for rate in [r#","in":4"#, r#","out":20"#, r#","cached":0.2"#] {
            assert!(model(rate).is_err(), "{rate}");
        }
    }
}
