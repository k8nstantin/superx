//! Which captured rows are read whole, and how many together.

use superx_jeffe::value::Uuid;
use superx_jeffe::{LineHead, Lines};

use crate::instead::{kind_of_head, CAPTURE_ERROR};

/// The event an adapter writes for a line that is not of a conversation.
pub const TRANSCRIPT_EVENT: &str = "transcript_event";
/// The kinds of such lines that give facts.
const KINDS: [&str; 3] = ["attachment", "system", "pr-link"];

/// A row whose text is wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    /// Its id.
    pub id: Uuid,
    /// How many characters its text has.
    pub chars: u64,
}

/// Whether a row holds a line of a session, or a note of its capture: a
/// conversation has a place for it.
#[must_use]
pub fn is_wanted(lines: Lines, head: &LineHead) -> bool {
    match lines {
        Lines::Message => true,
        Lines::Event => {
            let of_a_session = [TRANSCRIPT_EVENT, CAPTURE_ERROR];
            head.event
                .as_deref()
                .is_some_and(|event| of_a_session.contains(&event))
        }
    }
}

/// Whether the line of this row gives facts.
#[must_use]
pub fn gives_facts(lines: Lines, head: &LineHead) -> bool {
    is_wanted(lines, head) && is_of_talk(kind_of_head(head))
}

/// Whether a line gives facts, and is of the conversation: every message, and
/// of the other lines those of three kinds. `kind` is what an event says.
#[must_use]
pub fn is_of_talk(kind: Option<&str>) -> bool {
    kind.is_none_or(|kind| KINDS.contains(&kind))
}

/// What kind of row it is: of a line, the line's own kind; else the event.
#[must_use]
pub fn kind(head: &LineHead) -> &str {
    let kind = head.kind.as_deref().or(head.event.as_deref());
    kind.unwrap_or(crate::rows::MESSAGE)
}

/// `wanted` in its order, parted so that each part has at most `most_chars`
/// characters and `most_rows` rows; a row that is longer is a part alone.
#[must_use]
pub fn batches(wanted: &[Wanted], most_chars: u64, most_rows: usize) -> Vec<&[Wanted]> {
    parted(wanted, |row| row.chars, most_chars, most_rows)
}

/// `rows` parted in the same way, whatever they are.
pub fn parted<T>(
    rows: &[T],
    chars_of: impl Fn(&T) -> u64,
    most_chars: u64,
    most_rows: usize,
) -> Vec<&[T]> {
    let mut parts = Vec::new();
    let mut rest = rows;
    while !rest.is_empty() {
        let mut chars = 0_u64;
        let fits = rest.iter().take(most_rows).take_while(|row| {
            chars = chars.saturating_add(chars_of(row));
            chars <= most_chars
        });
        let (part, after) = rest.split_at(fits.count().max(1));
        parts.push(part);
        rest = after;
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made::row;

    fn rows(chars: &[u64]) -> Vec<Wanted> {
        let id = row();
        chars
            .iter()
            .map(|chars| Wanted { id, chars: *chars })
            .collect()
    }

    fn parted(chars: &[u64]) -> Vec<Vec<u64>> {
        let rows = rows(chars);
        let parts = batches(&rows, 10, 3);
        parts
            .iter()
            .map(|part| part.iter().map(|row| row.chars).collect())
            .collect()
    }

    #[test]
    fn no_part_is_larger_than_asked_but_for_one_row_alone_and_no_row_is_left() {
        assert!(parted(&[]).is_empty());
        assert_eq!(parted(&[4, 6]), [vec![4, 6]]);
        assert_eq!(parted(&[4, 7, 3]), [vec![4], vec![7, 3]]);
        assert_eq!(parted(&[1, 20, 1]), [vec![1], vec![20], vec![1]]);
        assert_eq!(parted(&[20, 20]), [vec![20], vec![20]]);
        assert_eq!(parted(&[1, 1, 1, 1]), [vec![1, 1, 1], vec![1]]);
        assert_eq!(parted(&[u64::MAX, u64::MAX]).len(), 2);
    }

    #[test]
    fn every_line_has_a_place_and_those_of_three_kinds_are_of_the_conversation() {
        let head = |event: Option<&str>, kind: Option<&str>| LineHead {
            id: row(),
            at: chrono::DateTime::UNIX_EPOCH,
            event: event.map(ToString::to_string),
            kind: kind.map(ToString::to_string),
            chars: 1,
        };
        assert!(is_wanted(Lines::Message, &head(None, None)));
        assert!(is_of_talk(None));
        for kind in KINDS {
            let line = head(Some("transcript_event"), Some(kind));
            assert!(is_wanted(Lines::Event, &line) && is_of_talk(Some(kind)));
        }
        let other = head(Some("transcript_event"), Some("progress"));
        assert!(is_wanted(Lines::Event, &other) && !is_of_talk(Some("progress")));
        assert!(is_wanted(
            Lines::Event,
            &head(Some("transcript_event"), None)
        ));
        // A note of the capture is of the session, and gives no facts.
        let note = head(Some("capture_error"), None);
        assert!(is_wanted(Lines::Event, &note) && !gives_facts(Lines::Event, &note));
        assert!(gives_facts(Lines::Message, &head(None, None)));
        for (event, kind) in [
            (Some("message_captured"), Some("system")),
            (None, Some("system")),
        ] {
            assert!(
                !is_wanted(Lines::Event, &head(event, kind)),
                "{event:?} {kind:?}"
            );
        }
    }
}
