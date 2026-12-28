//! Which model the lines that landed are of, and what became of everything it
//! wrote. A landing is of the models that wrote on its task, each by its share
//! of the tokens; one without a task, of those that wrote in its product since
//! the landing before it.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, TimeDelta, Utc};

use crate::facts::Text;
use crate::ground::Ground;
use crate::landings::Landing;
use crate::standing::Stood;
use crate::sums::share;
use crate::work::{Place, Work};

/// A model's own id; none when no line says it.
pub type Id = Option<Text>;

/// What became of what one model wrote.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Fate {
    /// The tokens it wrote.
    pub written: u64,
    /// Of those, the ones of work that landed.
    pub landed_tokens: u64,
    /// Of those, the ones of work that is still written to.
    pub in_work: u64,
    /// Of those that landed, the share that its landings kept.
    pub kept_tokens: f64,
    /// The operator's turns it answered first.
    pub turns: u64,
    /// Of those, the ones that went into landings.
    pub landed_turns: u64,
    /// Of these, the share that the landings kept.
    pub kept_turns: f64,
    /// Its lines.
    pub lines: Lines,
}

/// Lines that landed, a landing's shared among its models.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Lines {
    /// Those that landed.
    pub landed: f64,
    /// Of those, the ones still there.
    pub kept: f64,
}

impl Lines {
    fn add(&mut self, stood: Stood, share: f64) {
        self.landed += stood.landed as f64 * share;
        self.kept += stood.kept as f64 * share;
    }
}

/// What became of everything that was written.
#[derive(Debug, Default)]
pub struct Credits<'w> {
    /// Of each model.
    pub models: BTreeMap<&'w Id, Fate>,
    /// The lines of each model in each product.
    pub products: BTreeMap<(Text, &'w Id), Lines>,
    /// The products that are not judged yet: what still stands of their main
    /// line is not known, and nothing of them is counted.
    pub not_judged: Vec<Text>,
    /// The files that were not read.
    pub left_out: usize,
}

impl Credits<'_> {
    /// Whether what was done at `place` is counted.
    #[must_use]
    pub fn counts(&self, place: &Place) -> bool {
        let product = place.product.as_ref();
        !product.is_some_and(|product| self.not_judged.contains(product))
    }
}

/// A reply with its tokens, or a turn.
#[derive(Debug, Clone, Copy)]
struct Piece<'w> {
    at: DateTime<Utc>,
    place: &'w Place,
    model: &'w Id,
    tokens: u64,
    turns: u64,
}

/// The pieces of one product, or of none, in the order of time.
#[derive(Default)]
struct Pieces<'w> {
    all: Vec<Piece<'w>>,
    /// The places of those that went into a landing.
    used: HashSet<usize>,
}

/// What became of everything `work` holds.
#[must_use]
pub fn credits<'w>(work: &'w Work<'_>, grounds: &[Ground<'_>]) -> Credits<'w> {
    let mut credits = Credits::default();
    let unknown = |ground: &&Ground<'_>| ground.has_repository && ground.standing.is_none();
    let not_judged = grounds.iter().filter(unknown);
    credits.not_judged = not_judged.map(|ground| ground.product.clone()).collect();
    let mut by_product = pieces(work, &mut credits);
    for ground in grounds {
        let Some(standing) = ground.standing else {
            continue;
        };
        let Some(pieces) = by_product.get_mut(&Some(&ground.product)) else {
            continue;
        };
        credits.left_out += standing.left_out;
        let judged = ground.own_landings().filter_map(|landing| {
            let stood = standing.landings.get(&landing.id)?;
            Some((landing, *stood))
        });
        let judged: Vec<(&Landing, Stood)> = judged.collect();
        share_out(&mut credits, (&ground.product, pieces), &judged, work.from);
    }
    let hours = i64::try_from(work.params.comparing.busy_hours).unwrap_or(i64::MAX);
    let busy = TimeDelta::try_hours(hours).and_then(|span| work.now.checked_sub_signed(span));
    for (product, pieces) in &by_product {
        let has_repository = product.is_some_and(|product| {
            let mut all = grounds.iter();
            all.any(|ground| ground.product == *product && ground.has_repository)
        });
        if has_repository {
            still_in_work(&mut credits, pieces, busy);
        }
    }
    credits
}

/// Every reply and turn that counts, by its product; and what each model wrote
/// and answered in all.
fn pieces<'w>(
    work: &'w Work<'_>,
    credits: &mut Credits<'w>,
) -> HashMap<Option<&'w Text>, Pieces<'w>> {
    let replies = work.replies.iter().map(|worked| Piece {
        at: worked.at(),
        place: &worked.place,
        model: &worked.mind.model,
        tokens: worked.reply.piece.tokens.written,
        turns: 0,
    });
    let turns = work.turns.iter().filter_map(|turn| {
        let mind = turn.mind.as_ref()?;
        Some(Piece {
            at: turn.at,
            place: &turn.place,
            model: &mind.model,
            tokens: 0,
            turns: 1,
        })
    });
    let mut by_product: HashMap<Option<&Text>, Pieces<'_>> = HashMap::new();
    for piece in replies.chain(turns) {
        if !credits.counts(piece.place) {
            continue;
        }
        let fate = credits.models.entry(piece.model).or_default();
        fate.written += piece.tokens;
        fate.turns += piece.turns;
        let pieces = by_product.entry(piece.place.product.as_ref()).or_default();
        pieces.all.push(piece);
    }
    for pieces in by_product.values_mut() {
        pieces.all.sort_by_key(|piece| piece.at);
    }
    by_product
}

/// Tokens and turns by the model they are of.
type ByModel<'w> = BTreeMap<&'w Id, (u64, u64)>;

impl<'w> Pieces<'w> {
    /// What was written on each task.
    fn by_task(&self) -> HashMap<&'w Text, ByModel<'w>> {
        let mut by_task: HashMap<&Text, ByModel<'_>> = HashMap::new();
        for piece in &self.all {
            if let Some(task) = &piece.place.task {
                add(by_task.entry(task).or_default(), piece);
            }
        }
        by_task
    }

    /// The pieces that are `its` and went into no landing yet: from here on
    /// they did.
    fn take(&mut self, is_its: impl Fn(&Piece<'_>) -> bool) -> ByModel<'w> {
        let mut into = ByModel::new();
        for (place, piece) in self.all.iter().enumerate() {
            if is_its(piece) && self.used.insert(place) {
                add(&mut into, piece);
            }
        }
        into
    }
}

fn add<'w>(to: &mut ByModel<'w>, piece: &Piece<'w>) {
    let (tokens, turns) = to.entry(piece.model).or_default();
    *tokens += piece.tokens;
    *turns += piece.turns;
}

/// Gives each landing of a product, the oldest first, to the models it is of.
fn share_out<'w>(
    credits: &mut Credits<'w>,
    (product, pieces): (&Text, &mut Pieces<'w>),
    landings: &[(&Landing, Stood)],
    from: DateTime<Utc>,
) {
    let by_task = pieces.by_task();
    let task_of = |landing: &Landing| {
        let task = landing.task.as_ref();
        task.and_then(|task| by_task.get_key_value(task))
    };
    let last_of: HashMap<&Text, &str> = landings
        .iter()
        .filter_map(|(landing, _)| Some((*task_of(landing)?.0, landing.id.as_str())))
        .collect();
    let mut before = from;
    for (landing, stood) in landings {
        let task = task_of(landing);
        let into = if let Some((task, _)) = task {
            // What came after the last landing of a task was still for it.
            let is_last = last_of.get(task).is_some_and(|last| *last == landing.id);
            pieces.take(|piece| {
                piece.place.task.as_ref() == Some(*task) && (is_last || piece.at <= landing.at)
            })
        } else {
            pieces.take(|piece| before < piece.at && piece.at <= landing.at)
        };
        before = landing.at;
        let of = task.map_or(&into, |(_, all)| all);
        credits.lines(product, *stood, of);
        credits.landed(*stood, &into);
    }
}

impl<'w> Credits<'w> {
    /// The lines of a landing, to the models `of` whom it is, each by its
    /// share of their tokens.
    fn lines(&mut self, product: &Text, stood: Stood, of: &ByModel<'w>) {
        let all: u64 = of.values().map(|(tokens, _)| tokens).sum();
        for (model, (tokens, _)) in of {
            let Some(share) = share(*tokens as f64, all as f64) else {
                continue;
            };
            let fate = self.models.entry(model).or_default();
            fate.lines.add(stood, share);
            let own = self.products.entry((product.clone(), model));
            own.or_default().add(stood, share);
        }
    }

    /// What went `into` a landing, and the share of it that the landing kept.
    fn landed(&mut self, stood: Stood, into: &ByModel<'w>) {
        let kept = share(stood.kept as f64, stood.landed as f64).unwrap_or(0.0);
        for (model, (tokens, turns)) in into {
            let fate = self.models.entry(model).or_default();
            fate.landed_tokens += tokens;
            fate.kept_tokens += *tokens as f64 * kept;
            fate.landed_turns += turns;
            fate.kept_turns += *turns as f64 * kept;
        }
    }
}

/// Counts what went into no landing of a task that was written to since
/// `busy`: what is left over never landed.
fn still_in_work<'w>(credits: &mut Credits<'w>, pieces: &Pieces<'w>, busy: Option<DateTime<Utc>>) {
    let new = pieces
        .all
        .iter()
        .filter(|piece| busy.is_none_or(|busy| piece.at > busy));
    let tasks: HashSet<&Option<Text>> = new.map(|piece| &piece.place.task).collect();
    for (place, piece) in pieces.all.iter().enumerate() {
        if tasks.contains(&piece.place.task) && !pieces.used.contains(&place) {
            credits.models.entry(piece.model).or_default().in_work += piece.tokens;
        }
    }
}

#[cfg(test)]
#[path = "../tests/credit.rs"]
mod tests;
