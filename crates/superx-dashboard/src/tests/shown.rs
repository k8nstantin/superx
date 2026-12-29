use super::*;
use crate::made::fallbacks;

fn shown(line: Option<&str>, agent: &str, is_talk: bool, most: Option<usize>) -> Taken {
    let source = Source {
        agent,
        kind: is_talk.then_some("system"),
        is_talk,
    };
    taken(line, source, &fallbacks().refusals, most)
}

#[test]
fn a_long_text_is_folded_between_two_characters_and_says_how_many_it_has() {
    let four = Folded::of("ä€𝄞z", Some(3));
    assert_eq!((&*four.text, four.chars, four.is_folded), ("ä€𝄞", 4, true));
    let all = Folded::of("ä€𝄞z", Some(4));
    assert_eq!((&*all.text, all.chars, all.is_folded), ("ä€𝄞z", 4, false));
    let whole = Folded::of("ä€𝄞z", None);
    assert_eq!((&*whole.text, whole.is_folded), ("ä€𝄞z", false));
}

#[test]
fn a_line_that_is_not_of_its_form_is_shown_as_it_is_written() {
    for (line, agent) in [
        ("{ \"cut", "claude_code"),
        ("{}", "antigravity"),
        ("{ \"type\": \"assistant\" }", "another_agent"),
    ] {
        let taken = shown(Some(line), agent, true, None);
        let [part] = &*taken.parts else {
            panic!("one part of {line}")
        };
        assert_eq!(part.name.as_deref(), Some(NOT_READ));
        assert_eq!(part.words.text, line);
    }
}

#[test]
fn a_row_without_a_text_is_said_and_another_kind_is_shown_whole() {
    let empty = shown(None, "claude_code", true, None);
    assert_eq!(empty.parts[0].name.as_deref(), Some(NO_TEXT));
    let aside = |kind, line| {
        let from = Source {
            agent: "claude_code",
            kind: Some(kind),
            is_talk: false,
        };
        taken(Some(line), from, &[], None).parts.remove(0)
    };
    let line = r#"{"line":{"path":"p/a.txt","content":"one\ntwo"}}"#;
    let file = aside("file", line);
    let said = (file.name.as_deref(), file.said.as_deref());
    assert_eq!(said, (Some(KEPT), Some("p/a.txt")));
    assert_eq!(file.words.text, "one\ntwo");
    let odd = aside("file", "{}");
    assert_eq!(
        (odd.name.as_deref(), &*odd.words.text),
        (Some(PUT_IN), "{}")
    );
    let note = aside("capture_error", "{}");
    assert_eq!(note.name.as_deref(), Some(NOTED));
    let line = "{\"type\":\"progress\",\"n\":1}";
    let other = shown(Some(line), "claude_code", false, Some(5));
    assert_eq!(other.parts[0].who, Who::Program);
    assert_eq!(other.parts[0].words.text, "{\"typ");
    assert_eq!(other.parts[0].words.chars, 25);
}

#[test]
fn the_time_and_number_of_a_line_are_read_by_the_names_of_either_agent() {
    let claude = Stamp::of("{\"timestamp\":\"2026-12-26T12:00:07Z\",\"x\":[1]}");
    assert_eq!(claude.timestamp, Some(crate::made::at(7)));
    let other = Stamp::of("{\"created_at\":\"2026-12-26T12:00:07Z\",\"step_index\":4}");
    assert_eq!(
        (other.timestamp, other.step_index),
        (Some(crate::made::at(7)), Some(4))
    );
    assert_eq!(Stamp::of("no line"), Stamp::default());
}
