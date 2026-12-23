//! Which stretches of a table can hold a word, without reading them (#606).
//!
//! No index covers text, so a word that is rare or nowhere was looked for
//! in every row: 89 s on the live instance (2026-12-22). Here each run of
//! rows, in id order, keeps one bit for every piece of one, two and three
//! bytes that stands somewhere in its text. A run that lacks a piece of a
//! word cannot hold the word. One that has them all may hold it, and is
//! read: the bits only spare a search rows, they never answer it.
//!
//! A run is 8 KiB whatever it holds, and is closed once it is well filled,
//! so the memory follows the text and not the rows: about 1% of it.

use superx_kernel::types::Uuid;

/// The bits of one run: a piece's place among them is its hash, 16 bits.
const BITS: usize = u16::MAX as usize + 1;

/// A run is closed once this many of its bits are set, four in ten: a word
/// of six bytes then passes by chance one time in forty, one of ten bytes
/// one in fifteen hundred.
const FULL_BITS: usize = BITS / 10 * 4;

/// And at this many rows, so that reading one stays one small read.
pub(crate) const RUN_ROWS: u32 = 1_000; // skill-allow: §9-const — read-path bound, not a policy tunable

/// Rows whose ids lie from `first` to `last`, both held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stretch {
    pub first: Uuid,
    pub last: Uuid,
    /// The rows in it, as far as they are known.
    pub rows: u32,
}

/// The rows of one table noted so far.
#[derive(Debug, Default)]
pub(crate) struct Runs {
    runs: Vec<Run>,
    /// A row was met that no run can hold: a search reads the whole table.
    unsure: bool,
}

/// Where a row was noted, for the text that follows later.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Noted(usize);

#[derive(Debug)]
struct Run {
    span: Stretch,
    bits: Pieces,
    set: usize,
    /// Its rows whose text has not been noted yet: until then it may hold
    /// any word.
    awaited: u32,
}

/// The pieces of a text, or of all the texts of a run: a bit for each.
#[derive(Debug)]
pub(crate) struct Pieces(Box<[u64]>);

impl Pieces {
    fn none() -> Self {
        Self(vec![0; BITS / 64].into_boxed_slice())
    }

    /// Those of `text`, in the case a word is looked for in. It reads the
    /// text byte by byte: not for an async thread.
    pub(crate) fn of(text: &str) -> Self {
        let mut pieces = Self::none();
        for bit in places(text) {
            if let Some(word) = pieces.0.get_mut(bit / 64) {
                *word |= 1 << (bit % 64);
            }
        }
        pieces
    }

    /// Those of `other` too; how many there are then.
    fn add(&mut self, other: &Self) -> usize {
        self.0
            .iter_mut()
            .zip(&other.0)
            .map(|(word, more)| {
                *word |= more;
                word.count_ones() as usize
            })
            .sum()
    }

    fn holds(&self, places: &[usize]) -> bool {
        places.iter().all(|bit| self.0.get(bit / 64).is_none_or(|word| word & (1 << (bit % 64)) != 0))
    }
}

impl Run {
    fn new(id: Uuid) -> Self {
        Self { span: Stretch { first: id, last: id, rows: 0 }, bits: Pieces::none(), set: 0, awaited: 0 }
    }

    fn note(&mut self, pieces: &Pieces) {
        self.set = self.bits.add(pieces);
    }

    fn may_hold(&self, places: &[usize]) -> bool {
        self.awaited > 0 || self.bits.holds(places)
    }
}

/// The longest piece of a text that is noted, in bytes.
const PIECE: usize = 3; // skill-allow: §9-const — read-path bound, not a policy tunable

/// The place of each piece of `text` that is `len` bytes long.
fn places_of(text: &str, len: usize) -> impl Iterator<Item = usize> + '_ {
    text.as_bytes().windows(len).map(|piece| {
        // The leading 1 tells pieces of different lengths apart.
        let piece = piece.iter().fold(1_u32, |n, byte| (n << 8) | u32::from(*byte));
        // Fibonacci hashing: the top 16 bits of the product.
        (piece.wrapping_mul(0x9E37_79B1) >> 16) as usize
    })
}

/// The place of every piece of `text`.
fn places(text: &str) -> impl Iterator<Item = usize> + '_ {
    (1..=PIECE).flat_map(|len| places_of(text, len))
}

impl Runs {
    /// Note the row `id`: the pieces of its text, or `None` for one that
    /// comes later by [`Runs::follow`].
    pub(crate) fn note(&mut self, id: Uuid, pieces: Option<&Pieces>) -> Noted {
        // A row can commit after one with a later id (#183). One before the
        // run's first starts a run: it never stretches this one over rows
        // that lie in others.
        let closed = |run: &Run| run.set >= FULL_BITS || run.span.rows >= RUN_ROWS || id < run.span.first;
        if self.runs.last().is_none_or(closed) {
            self.runs.push(Run::new(id));
        }
        if let Some(run) = self.runs.last_mut() {
            run.span.last = run.span.last.max(id);
            run.span.rows += 1;
            match pieces {
                Some(pieces) => run.note(pieces),
                None => run.awaited += 1,
            }
        }
        Noted(self.runs.len() - 1)
    }

    /// The text of a row noted without it.
    pub(crate) fn follow(&mut self, noted: Noted, pieces: &Pieces) {
        if let Some(run) = self.runs.get_mut(noted.0) {
            run.note(pieces);
            run.awaited = run.awaited.saturating_sub(1);
        }
    }

    /// Something was met that these runs cannot account for: from now on a
    /// search reads the whole table. Whether that is new.
    pub(crate) fn doubt(&mut self) -> bool {
        !std::mem::replace(&mut self.unsure, true)
    }

    /// The runs that may hold `word`, by their last id, newest first; `None`
    /// when only the whole table is sure to hold every row. `word` is in the
    /// case the texts were noted in.
    pub(crate) fn may_hold(&self, word: &str) -> Option<Vec<Stretch>> {
        if self.unsure {
            return None;
        }
        let places: Vec<usize> = places(word).collect();
        let mut held: Vec<Stretch> = self.runs.iter().filter(|run| run.may_hold(&places)).map(|run| run.span).collect();
        held.sort_by_key(|span| std::cmp::Reverse(span.last));
        Some(held)
    }

    /// How many runs there are, and the memory their bits take.
    pub(crate) fn size(&self) -> (usize, usize) {
        (self.runs.len(), self.runs.len() * BITS / 8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> Uuid {
        format!("{:032x}", (0x0190_0000_0000_7000_8000_u128 << 48) + n).parse().expect("uuid")
    }

    /// Wherever a word stands, whatever its bytes, the run that holds it is
    /// among those named, and a word nowhere names next to none.
    #[test]
    fn a_word_is_always_in_a_run_that_may_hold_it() {
        let mut runs = Runs::default();
        let text = |n: u128| format!("row {n} says {} and ends", n * 7919 % 10_007);
        for n in 0..5_000 {
            runs.note(id(n), Some(&Pieces::of(&text(n))));
        }
        for n in [0, 999, 1_000, 2_500, 4_999] {
            let row = text(n);
            for (from, to) in [(0, row.len()), (4, 12), (row.len() - 3, row.len()), (2, 4), (0, 1), (3, 3)] {
                let named = runs.may_hold(&row[from..to]).expect("sure");
                assert!(named.iter().any(|s| s.first <= id(n) && id(n) <= s.last), "{:?} of row {n}", &row[from..to]);
            }
        }
        for nowhere in ["zebra-kumquat", "zk", "q"] {
            assert_eq!(runs.may_hold(nowhere).expect("sure"), [], "{nowhere}");
        }
        runs.note(id(5_000), Some(&Pieces::of(&"naïve ΣΊΣΥΦΟΣ 漢字".to_lowercase())));
        assert_eq!(runs.may_hold("漢字").expect("sure").len(), 1);
        assert_eq!(runs.may_hold("ïve").expect("sure").len(), 1);
    }

    /// Runs come newest first, are closed when filled, and one that waits
    /// for a text may hold any word until it comes.
    #[test]
    fn a_run_that_waits_for_a_text_may_hold_any_word() {
        let mut runs = Runs::default();
        for n in 0..1_500 {
            runs.note(id(n), Some(&Pieces::of("hay")));
        }
        let all = runs.may_hold("hay").expect("sure");
        assert_eq!(all.iter().map(|s| (s.first, s.last, s.rows)).collect::<Vec<_>>(), [(id(1_000), id(1_499), 500), (id(0), id(999), 1_000)]);
        let noted = runs.note(id(1_500), None);
        assert_eq!(runs.may_hold("needle").expect("sure").len(), 1);
        runs.follow(noted, &Pieces::of("a needle"));
        assert_eq!(runs.may_hold("needle").expect("sure").len(), 1);
        assert_eq!(runs.may_hold("thread").expect("sure").len(), 0);
        // A row with a lot of its own closes the run.
        let rich: String = (0..60_000_u32).map(|n| char::from_u32(0x4E00 + n % 20_000).expect("a letter")).collect();
        runs.note(id(1_501), Some(&Pieces::of(&rich)));
        runs.note(id(1_502), Some(&Pieces::of("next")));
        assert_eq!(runs.may_hold("next").expect("sure")[0].first, id(1_502));
        // A row far older than the rest is a run of its own.
        runs.note(id(5), Some(&Pieces::of("late")));
        let late = runs.may_hold("late").expect("sure");
        assert_eq!(late.iter().map(|s| (s.first, s.last)).collect::<Vec<_>>(), [(id(5), id(5))]);
        assert!(runs.doubt());
        assert!(!runs.doubt(), "said once");
        assert_eq!(runs.may_hold("hay"), None, "a row no run can hold: the whole table");
    }
}
