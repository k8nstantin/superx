//! What is older than the window is held until it is forgotten, for up to an
//! hour after a start; it changes nothing the page says.

use super::tests::{page_of, sized, week};
use crate::facts::Fact;
use crate::made::{asked, at, done, on, text_alone, Made, DAY};
use crate::marks::Mark;
use serde_json::Value;

/// Facts of 40 days ago: replies of text alone of a model that also works in
/// the window, and of one that does not; turns, a call, a stop and a context
/// emptied; in a session of their own and in one that goes on in the window.
fn old(made: &mut Made) {
    let then = -40 * DAY;
    for n in 0..30_i64 {
        let (old, gone) = (format!("old{n}"), format!("gone{n}"));
        let secs = then + n * 60;
        made.turn("one", secs - 5, "go");
        made.reply("one", (&old, secs), |piece| {
            text_alone("claude-opus-5-6", 900, 100)(piece);
            on("kite", "7-a")(piece);
        });
        made.turn("before", secs - 5, "go");
        made.reply("before", (&gone, secs), |piece| {
            text_alone("claude-opus-5", 400, 100)(piece);
            on("reel", "1-old")(piece);
            piece.tokens.cached = 300_000;
        });
    }
    made.call(
        "before",
        "c-old",
        asked("gone29", then + 1_800, "cargo test"),
        Some(done(then + 1_830)),
    );
    made.say(
        "before",
        then + 1_900,
        vec![Fact::Stopped(at(then + 1_900))],
    );
    made.say(
        "one",
        then + 1_950,
        vec![Fact::Mark(at(then + 1_950), Mark::Emptied(None))],
    );
}

#[test]
fn what_is_older_than_the_window_changes_nothing_the_page_says() {
    let mut made = week();
    sized(&mut made);
    let without = page_of(&made);
    let sizes = made.work(0).sizes;
    old(&mut made);
    assert_eq!(made.work(0).sizes.one, sizes.one);
    let with = page_of(&made);
    let changed = changed(&json(&with), &json(&without));
    assert!(changed.is_empty(), "these changed: {changed:#?}");
}

fn json(page: &super::Today) -> Value {
    serde_json::to_value(page).expect("a page is JSON")
}

/// Where two answers differ: the place, and what is there in each.
fn changed(with: &Value, without: &Value) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![(String::new(), with, without)];
    while let Some((place, with, without)) = open.pop() {
        match (with, without) {
            (Value::Object(a), Value::Object(b)) if a.len() == b.len() => {
                for (name, part) in a {
                    let other = b.get(name).unwrap_or(&Value::Null);
                    open.push((format!("{place}/{name}"), part, other));
                }
            }
            (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
                for (n, (part, other)) in a.iter().zip(b).enumerate() {
                    open.push((format!("{place}/{n}"), part, other));
                }
            }
            (a, b) if a == b => {}
            (a, b) => {
                let short = |value: &Value| value.to_string().chars().take(300).collect::<String>();
                found.push(format!("{place}: {} | without: {}", short(a), short(b)));
            }
        }
    }
    found
}
