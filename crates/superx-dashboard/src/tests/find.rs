use super::*;
use crate::made::{at, fallbacks, zone};
use crate::who::Whos;
use serde_json::json;
use superx_jeffe::Lines;

fn words(typed: &str) -> Words {
    Words::typed(typed).unwrap()
}

fn line(text: &str) -> (Place, LineText) {
    let line = json!({ "type": "assistant", "message": { "id": "r1",
        "content": [{ "type": "text", "text": text }] } });
    let place = Place {
        id: Uuid::new_v7(),
        lines: Lines::Message,
        at: Some(at(5)),
        step: None,
        chars: 10,
        whos: Whos::default(),
        is_talk: true,
    };
    let given = LineText {
        id: place.id,
        event: None,
        session: None,
        key: None,
        role: None,
        kind: None,
        text: Some(line.to_string()),
        instead: None,
    };
    (place, given)
}

/// The search for `typed` through lines of these texts, `hits` at most.
fn search(typed: &str, texts: &[&str], hits: usize) -> Search {
    let lines: Vec<_> = texts.iter().map(|text| line(text)).collect();
    let places: Vec<_> = lines.iter().map(|(place, _)| *place).collect();
    let texts = lines.into_iter().map(|(place, text)| (place.id, text));
    let look = Look {
        words: words(typed),
        agent: "claude_code".to_string(),
        zone: zone(),
    };
    let mut params = fallbacks();
    params.find.hits = hits;
    params.find.around_chars = 6;
    let begun = Search {
        left: places.len(),
        ..Search::default()
    };
    look.on(begun, &places, &texts.collect(), &params)
}

#[test]
fn words_are_found_in_any_letter_case_and_shown_as_the_line_has_them() {
    let split = |typed: &str, text| words(typed).split(text);
    assert_eq!(
        split("BIG kite", "a big Kite flies"),
        Some(("a ", "big Kite", " flies"))
    );
    assert_eq!(split("kite big", "a big kite"), None, "in their order");
    // This letter is three bytes long in small letters, and two as it is.
    assert_eq!(split("tail", "İİ Tail ä"), Some(("İİ ", "Tail", " ä")));
    assert_eq!(split("ä", "Ä"), Some(("", "Ä", "")));
    assert_eq!(Words::typed("  \n"), None);
}

#[test]
fn a_hit_says_when_and_who_and_what_stands_around_the_words() {
    let found = search("Kite", &["a very big kite flies high"], 5);
    let [hit] = found.hits.as_slice() else {
        panic!("{found:?}")
    };
    assert_eq!(hit.time.as_deref(), Some("26 December, 12:00:05"));
    assert_eq!((hit.who, &hit.tool), (Who::Wrote, &None));
    let around = (&*hit.before, &*hit.words, &*hit.after);
    assert_eq!(around, ("y big ", "kite", " flies"));
}

#[test]
fn the_newest_line_is_found_first_and_a_full_answer_looks_no_further() {
    let texts = ["kite 1", "none", "kite 2", "kite 3"];
    let found = search("kite", &texts, 2);
    let after: Vec<_> = found.hits.iter().map(|hit| &*hit.after).collect();
    assert_eq!(after, [" 3", " 2"]);
    assert_eq!(found.left, 2, "the line without them is still to be seen");
    let all = search("kite", &texts, 9);
    assert_eq!((all.hits.len(), all.left), (3, 0));
}

#[test]
fn the_next_question_is_for_the_lines_before_those_seen() {
    let places: Vec<_> = (0..5).map(|_| line("x").0).collect();
    let most = Most {
        lines: 2,
        chars: 100,
    };
    let at = |left| Search {
        left,
        ..Search::default()
    };
    assert_eq!(at(5).next(&places, 9, most), places.get(3..5));
    assert_eq!(at(1).next(&places, 9, most), places.get(0..1));
    assert_eq!(at(0).next(&places, 9, most), None);
    assert_eq!(at(5).next(&places, 0, most), None, "the answer is full");
}
