use super::*;
use crate::made::at;
use crate::who::Who;

/// The row `n`, its line written at `secs`.
fn place(n: u8, secs: Option<i64>) -> Place {
    Place {
        id: id(n),
        lines: Lines::Message,
        at: secs.map(at),
        step: None,
        chars: 10,
        whos: [Who::Wrote].into_iter().collect(),
        is_talk: true,
    }
}

/// The id of a row made `n` seconds after noon.
fn id(n: u8) -> Uuid {
    let made = at(i64::from(n)).timestamp_millis();
    format!("{made:012x}70008000{n:012x}")
        .parse()
        .expect("an id")
}

fn name(key: &str) -> SessionName {
    SessionName::parse(&format!("claude_code/{key}")).expect("a name")
}

const MOST: Most = Most {
    lines: 3,
    chars: 100,
};

fn ids(places: &[Place]) -> Vec<Uuid> {
    places.iter().map(|place| place.id).collect()
}

#[test]
fn lines_stand_by_their_own_time_then_by_their_row_and_one_without_a_time_after_the_row_before_it()
{
    let mut places = Places::default();
    let one = name("one");
    for (n, secs) in [
        (5, Some(3)),
        (1, Some(4)),
        (2, None),
        (4, Some(3)),
        (3, Some(9)),
    ] {
        places.put(&one, place(n, secs));
    }
    let own = places.of(&one, Wish::default()).expect("a session");
    // 4 and 5 were written at 3; 1 at 4 and 2 behind it; 3 at 9.
    assert_eq!(ids(&own), [4, 5, 1, 2, 3].map(id));
    assert_eq!(places.of(&name("two"), Wish::default()), None);
}

#[test]
fn numbered_lines_stand_by_their_number_whatever_time_they_say() {
    let mut places = Places::default();
    let one = name("one");
    for (n, step) in [(1, 7), (2, 3), (3, 7)] {
        let numbered = Place {
            step: Some(step),
            ..place(n, Some(i64::from(n)))
        };
        places.put(&one, numbered);
    }
    let own = places.of(&one, Wish::default()).expect("a session");
    assert_eq!(ids(&own), [2, 1, 3].map(id));
}

#[test]
fn everything_adds_the_other_lines_and_a_mark_takes_its_own_alone() {
    let mut places = Places::default();
    let one = name("one");
    places.put(&one, place(1, Some(1)));
    let mut other = place(2, Some(2));
    other.is_talk = false;
    other.whos = [Who::Program].into_iter().collect();
    places.put(&one, other);
    let of = |is_everything, only: &[Who]| {
        let only = only.iter().copied().collect();
        let wish = Wish {
            is_everything,
            only,
        };
        places.of(&one, wish).expect("a session").len()
    };
    assert_eq!(of(false, &[]), 1);
    assert_eq!(of(true, &[]), 2);
    assert_eq!(of(true, &[Who::Program]), 1);
    assert_eq!(of(false, &[Who::Program]), 0);
    assert_eq!(places.find(id(2)).map(|(name, _)| name), Some(&one));
    assert_eq!(places.find(id(9)), None);
}

#[test]
fn rows_older_than_the_window_go_and_a_session_with_none_left_goes_with_them() {
    let mut places = Places::default();
    places.put(&name("old"), place(1, Some(1)));
    for n in [1, 5] {
        places.put(&name("one"), place(n, Some(i64::from(n))));
    }
    places.forget(at(5));
    let own = places.of(&name("one"), Wish::default());
    assert_eq!(ids(&own.expect("a session")), [id(5)]);
    assert_eq!(places.of(&name("old"), Wish::default()), None);
}

fn six() -> Vec<Place> {
    (0..6).map(|n| place(n, Some(i64::from(n)))).collect()
}

fn lines(places: &[Place], from: Start) -> Range<usize> {
    let cut = cut(places, from, MOST).expect("a stretch");
    assert!(!cut.is_afresh);
    cut.lines
}

#[test]
fn each_way_to_ask_gives_its_stretch_and_no_more_lines_than_an_answer_holds() {
    let six = six();
    assert_eq!(lines(&six, Start::End), 3..6);
    assert_eq!(lines(&six, Start::Before(3)), 0..3);
    assert_eq!(lines(&six, Start::Before(2)), 0..2);
    assert_eq!(lines(&six, Start::At(1)), 1..4);
    assert_eq!(lines(&six, Start::At(9)), 6..6);
    assert_eq!(lines(&six, Start::Row(id(4))), 4..6);
    assert_eq!(cut(&six, Start::Row(id(9)), MOST), None);
    assert_eq!(lines(&six, Start::Time(at(2))), 2..5);
    assert_eq!(lines(&six, Start::Time(at(99))), 3..6, "past the last line");
    assert_eq!(lines(&[], Start::End), 0..0);
}

#[test]
fn what_came_after_a_line_is_given_and_anew_when_lines_came_in_before_it() {
    let six = six();
    assert_eq!(lines(&six, Start::After(id(3), 3)), 4..6);
    assert_eq!(lines(&six, Start::After(id(5), 5)), 6..6, "nothing came");
    // The page holds row 5 at place 4: one came in before it.
    let anew = cut(&six, Start::After(id(5), 4), MOST).expect("a stretch");
    assert!(anew.is_afresh);
    assert_eq!(anew.lines, 3..6);
    let gone = cut(&six, Start::After(id(9), 5), MOST).expect("a stretch");
    assert!(gone.is_afresh, "its row was let go");
}

#[test]
fn an_answer_holds_no_more_characters_than_asked_but_for_one_line_alone() {
    let mut places = six();
    places[4].chars = 95;
    places[2].chars = 500;
    assert_eq!(lines(&places, Start::End), 5..6);
    assert_eq!(lines(&places, Start::Before(5)), 4..5);
    assert_eq!(lines(&places, Start::At(2)), 2..3, "a longer line alone");
    assert_eq!(lines(&places, Start::At(0)), 0..2);
}
