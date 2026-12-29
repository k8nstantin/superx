use super::*;
use crate::made::{at, Made};

const HOUR: i64 = 3_600;

#[test]
fn each_range_begins_where_its_name_says() {
    let made = Made::new();
    let work = made.work(0);
    for (range, hours, said) in [
        (Range::Hour, 1, "last hour"),
        (Range::SixHours, 6, "last 6 hours"),
        (Range::Day, 24, "last 24 hours"),
        (Range::Week, 168, "last 7 days"),
    ] {
        assert_eq!(range.from(&work), at(-hours * HOUR), "{range:?}");
        assert_eq!(range.said(&work), said);
    }
    assert_eq!(Range::All.from(&work), work.from);
    assert_eq!(
        Range::All.said(&work),
        "all 30 days, since 26 November 2026"
    );
    assert!(Range::Month.from(&work) >= work.from);
    for range in Range::EVERY {
        assert_eq!(Range::named(range.name()), Some(range));
        let written = serde_json::to_value(range).unwrap();
        assert_eq!(written, range.name(), "the address and the answer agree");
    }
    assert_eq!(Range::named("2h"), None);
}

#[test]
fn a_range_never_begins_before_what_is_held() {
    let mut made = Made::new();
    made.params.days = 1;
    let work = made.work(0);
    assert_eq!(Range::Week.from(&work), work.from);
}

#[test]
fn the_newest_are_counted_over_every_session() {
    let mut made = Made::new();
    made.reply("one", ("r1", -10), |_| {});
    made.say("two", -20, vec![crate::facts::Fact::Message(at(-20))]);
    made.say("two", -30, vec![crate::facts::Fact::Message(at(-30))]);
    for (rows, from) in [(1, Some(-10)), (2, Some(-20)), (3, Some(-30)), (4, None)] {
        made.params.newest_rows = rows;
        let work = made.work(0);
        let wanted = from.map_or(work.from, at);
        assert_eq!(Range::Newest.from(&work), wanted, "{rows}");
    }
}

#[test]
fn all_is_all_there_is_and_says_since_when() {
    let mut made = Made::new();
    made.params.days = 3_650;
    made.reply("one", ("r1", -200 * 24 * HOUR), |_| {});
    made.reply("one", ("r2", -10), |_| {});
    let work = made.work(0);
    let first_day = at(-200 * 24 * HOUR - 12 * HOUR);
    assert_eq!(Range::All.from(&work), first_day, "the start of its day");
    assert_eq!(work.replies.len(), 2, "the oldest reply is held");
    let said = Range::All.said(&work);
    assert_eq!(said, "all 200 days, since 9 June 2026");
    assert_eq!(all(&work), "all 200 days");
}

#[test]
fn a_first_day_is_called_so() {
    let mut made = Made::new();
    made.reply("one", ("r1", -10), |_| {});
    assert_eq!(all(&made.work(0)), "the first day");
}
