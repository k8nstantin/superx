//! Expressions the operator sets, and what they find in a text.

use regex::Regex;

/// What an expression must be.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Form {
    /// Any: it only finds.
    Any,
    /// With one group, which is what it finds.
    OneGroup,
}

/// Expressions, tried in their order.
#[derive(Debug, Clone, Default)]
pub struct Patterns(Vec<Regex>);

impl Patterns {
    /// The expressions of `texts`, each of its form.
    pub(crate) fn parse(texts: &[String], form: Form) -> Option<Self> {
        let one = |text: &String| {
            let made = Regex::new(text).ok()?;
            let is_of_form = match form {
                Form::Any => true,
                Form::OneGroup => made.captures_len() == 2,
            };
            is_of_form.then_some(made)
        };
        texts.iter().map(one).collect::<Option<Vec<_>>>().map(Self)
    }

    /// The expressions, as written.
    #[must_use]
    pub fn texts(&self) -> Vec<String> {
        self.0.iter().map(ToString::to_string).collect()
    }

    /// Whether one of them finds something in `text`.
    #[must_use]
    pub fn find(&self, text: &str) -> bool {
        self.0.iter().any(|pattern| pattern.is_match(text))
    }

    /// What the first that finds something finds in `text`.
    #[must_use]
    pub fn first<'a>(&self, text: &'a str) -> Option<&'a str> {
        let found = |pattern: &Regex| Some(pattern.captures(text)?.get(1)?.as_str());
        self.0.iter().find_map(found)
    }

    /// Everything each of them finds in `text`, in their order.
    pub fn every<'a>(&'a self, text: &'a str) -> impl Iterator<Item = &'a str> {
        let all = move |pattern: &'a Regex| pattern.captures_iter(text);
        let group = |found: regex::Captures<'a>| found.get(1).map(|group| group.as_str());
        self.0.iter().flat_map(all).filter_map(group)
    }
}
