//! What a part of a line is: who wrote it, or what happened there.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One form of a line, each with a sign of its own on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[ts(export, rename = "TalkWho", export_to = "../ui/src/generated/")]
#[serde(rename_all = "snake_case")]
pub enum Who {
    /// The operator's turn.
    You,
    /// A turn the operator wrote while the agent worked.
    Queued,
    /// The operator stopped the agent.
    Stopped,
    /// The model's text.
    Wrote,
    /// The model's thinking.
    Thought,
    /// A call the model made.
    Called,
    /// What a call gave.
    Answered,
    /// The same of a call that failed.
    Failed,
    /// The same of a call that was refused.
    Refused,
    /// Put in by the agent's program.
    Program,
    /// The context was emptied.
    Emptied,
    /// Carried over when the context was emptied.
    Carried,
    /// A pull request.
    Pull,
    /// A line of a helper agent, whatever else it is.
    Helper,
}

impl Who {
    /// Every one, in the order the page names them.
    pub const EVERY: [Self; 14] = [
        Self::You,
        Self::Queued,
        Self::Stopped,
        Self::Wrote,
        Self::Thought,
        Self::Called,
        Self::Answered,
        Self::Failed,
        Self::Refused,
        Self::Program,
        Self::Emptied,
        Self::Carried,
        Self::Pull,
        Self::Helper,
    ];

    /// Its name in an address.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::You => "you",
            Self::Queued => "queued",
            Self::Stopped => "stopped",
            Self::Wrote => "wrote",
            Self::Thought => "thought",
            Self::Called => "called",
            Self::Answered => "answered",
            Self::Failed => "failed",
            Self::Refused => "refused",
            Self::Program => "program",
            Self::Emptied => "emptied",
            Self::Carried => "carried",
            Self::Pull => "pull",
            Self::Helper => "helper",
        }
    }

    /// The one of this name; none when none has it.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::EVERY.into_iter().find(|who| who.name() == name)
    }

    fn bit(self) -> u16 {
        let place = Self::EVERY.iter().take_while(|who| **who != self).count();
        1_u16.rotate_left(u32::try_from(place).unwrap_or(0))
    }
}

/// Several of them, held small: one stands with each row of 30 days.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Whos(u16);

impl Whos {
    /// Adds one.
    pub fn add(&mut self, who: Who) {
        self.0 |= who.bit();
    }

    /// Adds every one of `others`.
    pub fn join(&mut self, others: Self) {
        self.0 |= others.0;
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether one of them is among `others`.
    #[must_use]
    pub fn meets(self, others: Self) -> bool {
        self.0 & others.0 != 0
    }

    /// They, in their order.
    pub fn each(self) -> impl Iterator<Item = Who> {
        let holds = move |who: &Who| self.0 & who.bit() != 0;
        Who::EVERY.into_iter().filter(holds)
    }

    /// Those named in `names`, parted by commas; the first name that is none.
    ///
    /// # Errors
    ///
    /// The name that none has.
    pub fn named(names: &str) -> Result<Self, String> {
        let mut whos = Self::default();
        for name in names.split(',').filter(|name| !name.is_empty()) {
            whos.add(Who::named(name).ok_or_else(|| name.to_string())?);
        }
        Ok(whos)
    }
}

impl FromIterator<Who> for Whos {
    fn from_iter<T: IntoIterator<Item = Who>>(whos: T) -> Self {
        let mut all = Self::default();
        whos.into_iter().for_each(|who| all.add(who));
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_is_told_from_every_other_and_found_by_its_name() {
        for who in Who::EVERY {
            let alone: Whos = [who].into_iter().collect();
            assert_eq!(alone.each().collect::<Vec<_>>(), [who]);
            assert_eq!(Who::named(who.name()), Some(who));
            let others: Whos = Who::EVERY.into_iter().filter(|w| *w != who).collect();
            assert!(!alone.meets(others) && !others.is_empty());
            // The page and the address say the same name.
            assert_eq!(serde_json::json!(who), who.name());
        }
    }

    #[test]
    fn names_in_an_address_are_read_and_a_wrong_one_is_said() {
        let two = Whos::named("wrote,you").expect("two names");
        assert_eq!(two.each().collect::<Vec<_>>(), [Who::You, Who::Wrote]);
        assert!(Whos::named("").expect("no name").is_empty());
        assert_eq!(Whos::named("you,them"), Err("them".to_string()));
    }
}
