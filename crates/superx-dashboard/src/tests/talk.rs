use super::*;
use crate::held::{Held, Owned};
use crate::made::{at, zone};
use serde_json::json;
use superx_jeffe::Lines;

fn name() -> SessionName {
    SessionName::parse("claude_code/one").unwrap()
}

fn row(n: i64) -> Uuid {
    format!("{:012x}70008000{n:012x}", at(n).timestamp_millis())
        .parse()
        .unwrap()
}

/// The texts of a session, row `n` made and written `n` seconds after noon.
fn texts(lines: &[(i64, serde_json::Value)]) -> HashMap<Uuid, LineText> {
    let text = |(n, line): &(i64, serde_json::Value)| {
        let mut line = line.clone();
        line["timestamp"] = json!(at(*n));
        let text = LineText {
            id: row(*n),
            event: None,
            session: None,
            key: None,
            role: None,
            kind: None,
            text: Some(line.to_string()),
            instead: None,
        };
        (row(*n), text)
    };
    lines.iter().map(text).collect()
}

fn held(texts: &HashMap<Uuid, LineText>) -> Held {
    let held = Held::new().unwrap();
    let owned = |line: &LineText| Owned {
        session: name(),
        line: line.clone(),
    };
    let lines: Vec<_> = texts.values().map(owned).collect();
    held.put(Lines::Message, &lines, 0);
    held
}

fn said(id: &str, text: &str) -> serde_json::Value {
    json!({ "type": "assistant", "effort": "high", "message": { "id": id, "model": "m-1",
        "usage": { "output_tokens": 7 }, "content": [{ "type": "text", "text": text }] } })
}

fn page(held: &Held, texts: &HashMap<Uuid, LineText>, wish: Wish, start: Start) -> Talk {
    let chosen = choose(held, &name(), wish, start, 500).unwrap();
    let clock = Clock {
        now: at(60),
        zone: zone(),
    };
    talk(held, clock, &chosen, texts)
}

fn four() -> HashMap<Uuid, LineText> {
    texts(&[
        (
            1,
            json!({ "type": "user", "promptSource": "typed", "message": { "content": "Go." } }),
        ),
        (2, said("r1", "I look.")),
        (3, said("r1", "Done.")),
        (4, said("r2", "More.")),
    ])
}

#[test]
fn a_page_has_its_lines_with_their_time_and_who_wrote_at_the_first_line_of_a_reply() {
    let texts = four();
    let page = page(&held(&texts), &texts, Wish::default(), Start::End);
    assert_eq!((page.first, page.of, page.is_afresh), (0, 4, false));
    assert_eq!(page.present, [Who::You, Who::Wrote]);
    let times: Vec<_> = page
        .lines
        .iter()
        .filter_map(|line| line.time.as_deref())
        .collect();
    assert_eq!(times, ["12:00:01", "12:00:02", "12:00:03", "12:00:04"]);
    let heads: Vec<_> = page.lines.iter().map(|line| line.head.is_some()).collect();
    assert_eq!(heads, [false, true, false, true]);
    let head = page.lines[1].head.as_ref().unwrap();
    assert_eq!(head.effort.as_deref(), Some("high"));
    assert_eq!(page.lines[2].colour.as_ref(), Some(&head.colour));
    assert_eq!(page.lines[0].colour, None);
    assert_eq!(page.lines[3].row, row(4).to_string());
}

#[test]
fn a_mark_shows_its_lines_alone_and_the_marks_there_are_stay() {
    let texts = four();
    let wish = Wish {
        is_everything: false,
        only: [Who::You].into_iter().collect(),
    };
    let page = page(&held(&texts), &texts, wish, Start::End);
    assert_eq!((page.lines.len(), page.of), (1, 1));
    assert_eq!(page.present, [Who::You, Who::Wrote]);
}

#[test]
fn a_question_holds_no_more_rows_than_the_reader_gives() {
    let held = held(&four());
    let chosen = choose(&held, &name(), Wish::default(), Start::End, 3).unwrap();
    assert_eq!((chosen.first, chosen.places.len(), chosen.of), (1, 3, 4));
}

#[test]
fn a_session_or_a_row_that_is_not_held_is_said() {
    let held = held(&four());
    let other = SessionName::parse("claude_code/two").unwrap();
    let none = choose(&held, &other, Wish::default(), Start::End, 500);
    assert_eq!(none, Err(NotThere::Session));
    let none = choose(&held, &name(), Wish::default(), Start::Row(row(9)), 500);
    assert_eq!(none, Err(NotThere::Row));
}
