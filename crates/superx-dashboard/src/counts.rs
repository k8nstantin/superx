//! The tests a text reports, in the words of the two runners known here.

use crate::facts::Tests;

/// Every "N passed; M failed" of a cargo run, summed.
#[must_use]
pub fn cargo(text: &str) -> Option<Tests> {
    let mut all: Option<Tests> = None;
    for (at, between) in text.match_indices(" passed; ") {
        let (before, after) = text.split_at(at);
        let after = after.strip_prefix(between).unwrap_or(after);
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let (number, rest) = after.split_at(digits);
        if let (Some(passed), Ok(failed), true) = (
            ends_in(before),
            number.parse::<u64>(),
            rest.starts_with(" failed"),
        ) {
            let sum = all.get_or_insert(Tests::default());
            sum.passed = sum.passed.saturating_add(passed);
            sum.failed = sum.failed.saturating_add(failed);
        }
    }
    all
}

/// The "N passed" and "N failed" of a pytest run, summed.
#[must_use]
pub fn pytest(text: &str) -> Option<Tests> {
    let (passed, failed) = (sum_before(text, " passed"), sum_before(text, " failed"));
    (passed.is_some() || failed.is_some()).then(|| Tests {
        passed: passed.unwrap_or(0),
        failed: failed.unwrap_or(0),
    })
}

/// The sum of the numbers right before each `word`; none without one.
fn sum_before(text: &str, word: &str) -> Option<u64> {
    text.match_indices(word)
        .filter_map(|(at, _)| ends_in(text.split_at(at).0))
        .reduce(u64::saturating_add)
}

/// The number `text` ends in.
fn ends_in(text: &str) -> Option<u64> {
    let digits = text.bytes().rev().take_while(u8::is_ascii_digit).count();
    text.split_at(text.len() - digits).1.parse().ok()
}
