//! The size of a token and the one size, over made-up replies whose sums are
//! worked out by hand.

use super::*;
use crate::made::{text_alone, Made};
use crate::sums::Sum;

const OPUS: &str = "claude-opus-5-6";
const FABLE: &str = "claude-fable-5-2";
const HAIKU: &str = "claude-haiku-5-5";

/// What makes a reply of text alone into one that does not count.
type Change = fn(&mut Piece);

fn model(id: &str) -> Option<Text> {
    Some(id.into())
}

/// `count` replies of `model` that each wrote `chars` characters of text alone
/// in 100 tokens.
fn texts(made: &mut Made, model: &str, count: i64, chars: u64) {
    for n in 0..count {
        let id = format!("{model}-{n}");
        made.reply("one", (&id, -1_000 + n), text_alone(model, chars, 100));
    }
}

/// Opus 5.6 with 3 characters a token and 7,000 tokens written, Fable 5.2 with
/// 2.5 and 3,000, of which one reply read 660 and stored 60 of them, and Haiku
/// 5.5 with one reply too few.
fn three_models() -> Made {
    let mut made = Made::new();
    texts(&mut made, OPUS, 20, 300);
    texts(&mut made, FABLE, 20, 250);
    texts(&mut made, HAIKU, 19, 200);
    made.reply("one", ("much", -500), |piece| {
        text_alone(OPUS, 9_000, 5_000)(piece);
        piece.wrote.called = true;
    });
    made.reply("one", ("read", -400), |piece| {
        text_alone(FABLE, 9_000, 1_000)(piece);
        piece.wrote.called = true;
        piece.tokens.cached = 600;
        piece.tokens.stored_hour = 60;
    });
    made
}

#[test]
fn a_size_is_made_of_the_replies_that_wrote_text_alone() {
    let mut made = Made::new();
    texts(&mut made, OPUS, 20, 300);
    // Each of these wrote 900 characters, and none counts.
    let others: [(&str, Change); 5] = [
        ("a call", |piece| piece.wrote.called = true),
        ("thinking", |piece| piece.tokens.thinking = Some(40)),
        ("thinking not said", |piece| piece.tokens.thinking = None),
        ("no text", |piece| piece.wrote.chars = 0),
        ("no tokens", |piece| piece.tokens.written = 0),
    ];
    for (id, change) in others {
        made.reply("one", (id, -100), |piece| {
            text_alone(OPUS, 900, 100)(piece);
            change(piece);
        });
    }
    // An agent whose lines do not count thinking says it by its text.
    for (n, thought) in [false, true].into_iter().cycle().take(40).enumerate() {
        made.reply("two", (&format!("g{n}"), -100), |piece| {
            text_alone("gemini-4-argon", 330, 100)(piece);
            piece.tokens.thinking = None;
            piece.wrote.thought = Some(thought);
        });
    }
    let work = made.work(0);
    let opus = work.sizes.models[&model(OPUS)];
    assert_eq!((opus.replies, opus.chars, opus.tokens), (20, 6_000, 2_000));
    assert_eq!((opus.written, opus.is_about), (2_400, false));
    assert_eq!(work.sizes.size(&model(OPUS)), Some(3.0));
    let argon = work.sizes.models[&model("gemini-4-argon")];
    assert_eq!((argon.replies, argon.is_about), (20, true));
    assert_eq!(work.sizes.size(&model("gemini-4-argon")), Some(3.3));
}

#[test]
fn a_model_with_too_few_replies_of_text_alone_has_no_size() {
    let mut made = three_models();
    let work = made.work(0);
    assert_eq!(work.sizes.size(&model(HAIKU)), None);
    assert_eq!(work.sizes.size(&model("never-seen")), None);
    drop(work);
    made.reply("one", ("one more", -1), text_alone(HAIKU, 200, 100));
    assert_eq!(made.work(0).sizes.size(&model(HAIKU)), Some(2.0));
    // How many are enough is a parameter.
    made.params.size.min_replies = 22;
    let work = made.work(0);
    assert_eq!(work.sizes.size(&model(HAIKU)), None);
    assert_eq!(work.sizes.one, None, "no model has 22");
    assert_eq!(work.replies[0].scale, Scale::Without(1));
}

#[test]
fn the_one_size_is_of_the_model_that_wrote_the_most_or_of_the_one_named() {
    let mut made = three_models();
    assert_eq!(made.work(0).sizes.one, Some((model(OPUS), 3.0)));
    made.params.size.model = FABLE.to_string();
    assert_eq!(made.work(0).sizes.one, Some((model(FABLE), 2.5)));
    // One that has no size cannot be the one size.
    made.params.size.model = HAIKU.to_string();
    assert_eq!(made.work(0).sizes.one, Some((model(OPUS), 3.0)));
    assert_eq!(Made::new().work(0).sizes.one, None);
}

#[test]
fn tokens_in_one_size_are_those_counted_times_the_size_over_the_one_size() {
    let mut made = three_models();
    made.reply("one", ("unheard", -300), text_alone("unheard-of", 10, 500));
    let work = made.work(0);
    let scale = |id: &str| work.sizes.scale(&model(id));
    assert_eq!(scale(OPUS), Scale::By(1.0));
    assert_eq!(scale(FABLE), Scale::By(2.5 / 3.0));
    // Each model without a size has a bit of its own.
    assert_eq!(
        (scale(HAIKU), scale("unheard-of")),
        (Scale::Without(1), Scale::Without(2))
    );
    let sum = Sum::of(&work.replies);
    assert_eq!((sum.written, sum.read, sum.stored), (12_400, 660, 60));
    // 7,000 of Opus 5.6 as they are, and five sixths of what Fable 5.2 used.
    for (one, by_hand) in [
        (sum.one.written, 9_500.0),
        (sum.one.read, 550.0),
        (sum.one.stored, 50.0),
    ] {
        assert!((one - by_hand).abs() < 1e-6, "{one} is not {by_hand}");
    }
    assert_eq!((sum.one.replies, sum.without), (42, 3));
    let written = work.amount(sum.written_both());
    assert_eq!(
        (written.short.as_str(), written.whole.as_str()),
        ("12k", "12,400 tokens")
    );
    let one = written.one.expect("the same in one size");
    assert_eq!(one.short, "9.5k");
    assert_eq!(
        one.whole,
        "9,500 tokens in one size, without Haiku 5.5, unheard-of: too few replies"
    );
    let said = crate::labels::left_out(&work, &sum);
    let left_out = "In one size without Haiku 5.5, unheard-of: too few replies to size.";
    assert_eq!(said.as_deref(), Some(left_out));
    // A sum of a model without a size alone is not 0 in one size.
    let haiku = work.replies.iter().filter(|w| w.mind.model == model(HAIKU));
    let haiku = work.amount(Sum::of(haiku).written_both());
    let one = haiku.one.expect("what is said in its place");
    assert_eq!(
        (haiku.short.as_str(), one.short.as_str(), one.whole.as_str()),
        ("1.9k", "—", "not in one size: too few replies of Haiku 5.5")
    );
    // And one of models with a size leaves nothing out.
    let opus = work.replies.iter().filter(|w| w.mind.model == model(OPUS));
    let opus = Sum::of(opus);
    assert_eq!(crate::labels::left_out(&work, &opus), None);
    let one = work.amount(opus.written_both()).one.expect("in one size");
    assert_eq!(one.whole, "7,000 tokens in one size");
}

#[test]
fn with_another_one_size_the_same_tokens_are_another_number() {
    let mut made = three_models();
    made.params.size.model = FABLE.to_string();
    let work = made.work(0);
    let sum = Sum::of(&work.replies);
    // Six fifths of the 7,000 of Opus 5.6, and Fable 5.2's 3,000 as they are.
    assert!(
        (sum.one.written - 11_400.0).abs() < 1e-6,
        "{}",
        sum.one.written
    );
    let twice = work.twice(|size| {
        let written = work.amount(sum.written_both());
        format!("{} written", size.of(&written))
    });
    assert_eq!(twice.counted, "12k written");
    assert_eq!(twice.one.as_deref(), Some("11k written"));
}

#[test]
fn a_model_no_longer_at_work_is_not_the_one_size_however_much_it_wrote() {
    let mut made = three_models();
    made.params.days = 3_650;
    let long_ago = -90 * crate::made::DAY;
    for n in 0..20 {
        let old = text_alone("claude-opus-5", 200, 100_000);
        made.reply("one", (&format!("old-{n}"), long_ago + n), old);
    }
    let work = made.work(0);
    let old = work.sizes.models[&model("claude-opus-5")];
    assert_eq!((old.written, old.lately), (2_000_000, 0));
    assert_eq!(work.sizes.one, Some((model(OPUS), 3.0)));
}
