//! Where the tokens of the last seven days went: from the product, through the
//! model and its effort, to the kind of token. It has two sides, the tokens
//! written and the tokens read, and its widths are tokens as counted.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use ts_rs::TS;

use crate::board::{SMALL_PART, WEEK};
use crate::doors::Door;
use crate::labels;
use crate::say::{percent, Amount};
use crate::states::State;
use crate::sums::{share, Both, Sum};
use crate::today::{legend, Kind as Legend, Page};
use crate::work::Mind;

/// The colour of writing text and code.
pub(super) const WRITING: &str = "#8FB0FF";
/// The colour of thinking.
pub(super) const THINKING: &str = "#5B82F0";
/// The colour of reading context.
pub(super) const READING: &str = "#4C64B4";
/// The colour of storing context.
pub(super) const STORING: &str = "#F4F7FF";

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Flow {
    /// The sides, in the order of the switch: written, read.
    pub sides: Vec<Side>,
    /// The models that what is in one size leaves out.
    pub left_out: Option<String>,
    /// The models that are in it.
    pub legend: Vec<Legend>,
}

/// One side of the switch.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Side {
    /// Its name on the switch.
    pub name: String,
    /// The sum, which stands in the title.
    pub whole: Amount,
    /// The products, the models and the kinds of tokens.
    pub columns: Vec<Vec<Node>>,
    /// The bands from one column to the next.
    pub bands: Vec<Band>,
}

/// One place of a column.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Node {
    /// Its name.
    pub name: String,
    /// Its colour; none for a product.
    pub colour: Option<String>,
    /// Its tokens of this side; as counted, they are its height.
    pub tokens: Amount,
    /// Its share of the sum.
    pub said: String,
    /// The names and numbers behind it.
    pub hover: String,
    /// What a click on it opens; nothing for a kind of token.
    pub opens: Option<Door>,
}

/// One band.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Band {
    /// The column it begins at: 0 or 1.
    pub column: u8,
    /// Its place in that column.
    pub from: u32,
    /// Its place in the next column.
    pub to: u32,
    /// Its tokens as counted, which are its width.
    pub tokens: f64,
    /// Whether a session that runs now feeds it.
    pub is_live: bool,
    /// Its names and numbers.
    pub hover: String,
}

/// A kind of token: its name, its colour, and its tokens of a sum.
struct KindOf {
    name: &'static str,
    colour: &'static str,
    of: fn(&Sum) -> Both,
}

/// A side: its name, its tokens of a sum, what a share of it is called, and
/// its kinds.
struct SideOf {
    name: &'static str,
    of: fn(&Sum) -> Both,
    share_of: &'static str,
    kinds: [KindOf; 2],
}

const SIDES: [SideOf; 2] = [
    SideOf {
        name: "Written",
        of: Sum::written_both,
        share_of: "of the tokens written",
        kinds: [
            KindOf {
                name: "Writing text and code",
                colour: WRITING,
                of: Sum::text_both,
            },
            KindOf {
                name: "Thinking",
                colour: THINKING,
                of: Sum::thinking_both,
            },
        ],
    },
    SideOf {
        name: "Read",
        of: Sum::read_both,
        share_of: "of the tokens read",
        kinds: [
            KindOf {
                name: "Reading context",
                colour: READING,
                of: Sum::reading_both,
            },
            KindOf {
                name: "Storing context",
                colour: STORING,
                of: Sum::stored_both,
            },
        ],
    },
];

/// The kinds of tokens with their colours, in the order of the sides.
pub(super) fn kinds() -> Vec<Legend> {
    let kinds = SIDES.iter().flat_map(|side| &side.kinds);
    kinds
        .map(|kind| Legend {
            name: kind.name.to_string(),
            colour: kind.colour.to_string(),
        })
        .collect()
}

/// What was used by each product with each model and effort.
type Parts<'w> = BTreeMap<(&'w str, &'w Mind), Sum>;
/// The product and the model of each session that runs now.
type Live<'w> = BTreeSet<(&'w str, &'w Mind)>;

fn place(place: usize) -> u32 {
    u32::try_from(place).unwrap_or(u32::MAX)
}

fn product(name: Option<&str>) -> &str {
    name.unwrap_or(labels::NO_PRODUCT)
}

pub(super) fn flow(page: &Page<'_, '_>) -> Flow {
    let work = page.work;
    let from = work.now - WEEK;
    let mut parts: Parts<'_> = BTreeMap::new();
    let mut whole = Sum::default();
    for worked in work.since(from) {
        let at = (product(worked.place.product.as_deref()), &worked.mind);
        parts.entry(at).or_default().add(worked);
        whole.add(worked);
    }
    // A session that runs now feeds the band of what its last reply is of.
    let running = work
        .sessions
        .iter()
        .filter(|seen| seen.state == State::Running);
    let last = running.filter_map(|seen| work.last_own(seen));
    let live: Live<'_> = last
        .map(|last| (product(last.place.product.as_deref()), &last.mind))
        .collect();
    Flow {
        sides: SIDES
            .iter()
            .map(|of| side(page, of, &parts, &live))
            .collect(),
        left_out: labels::left_out(work, &whole),
        legend: legend(page, work.since(from)),
    }
}

/// The sums of `parts` by one of their two names, the most tokens of a side
/// first, without those that have none.
fn most_first<'w, K: Ord + Copy>(
    parts: &Parts<'w>,
    key: impl Fn(&(&'w str, &'w Mind)) -> K,
    width: impl Fn(&Sum) -> u64,
) -> Vec<(K, Sum)> {
    let mut sums: BTreeMap<K, Sum> = BTreeMap::new();
    for (at, sum) in parts {
        sums.entry(key(at)).or_default().join(sum);
    }
    let mut sums: Vec<(K, Sum)> = sums.into_iter().collect();
    sums.retain(|(_, sum)| width(sum) > 0);
    sums.sort_by_key(|(_, sum)| std::cmp::Reverse(width(sum)));
    sums
}

fn side(page: &Page<'_, '_>, of: &SideOf, parts: &Parts<'_>, live: &Live<'_>) -> Side {
    let width = |sum: &Sum| (of.of)(sum).n;
    let mut whole = Sum::default();
    parts.values().for_each(|sum| whole.join(sum));
    let minds = most_first(parts, |(_, mind)| *mind, width);
    let products = most_first(parts, |(product, _)| *product, width);
    let groups = groups(products, width(&whole), width);
    let mut bands = Vec::new();
    for (from, group) in groups.iter().enumerate() {
        for (to, (mind, _)) in minds.iter().enumerate() {
            let at = group.products.iter().map(|(product, _)| (*product, *mind));
            let mut sum = Sum::default();
            at.clone()
                .filter_map(|at| parts.get(&at))
                .for_each(|part| sum.join(part));
            let name = format!("{}, {}", group.name, labels::mind(page.work, mind).whole());
            bands.extend((width(&sum) > 0).then(|| Band {
                column: 0,
                from: place(from),
                to: place(to),
                tokens: width(&sum) as f64,
                is_live: at.clone().any(|at| live.contains(&at)),
                hover: format!("{name}: {}", used(page, &sum)),
            }));
        }
    }
    for (from, (mind, sum)) in minds.iter().enumerate() {
        let is_live = live.iter().any(|(_, running)| running == mind);
        bands.extend(kind_bands(page, of, (from, mind, sum), is_live));
    }
    let node = |group: &Group<'_>| group.node(page, of, &whole);
    Side {
        name: of.name.to_string(),
        whole: page.work.amount((of.of)(&whole)),
        columns: vec![
            groups.iter().map(node).collect(),
            minds
                .iter()
                .map(|(mind, sum)| mind_node(page, of, (mind, sum), &whole))
                .collect(),
            of.kinds
                .iter()
                .map(|kind| kind_node(page, of, kind, &whole))
                .collect(),
        ],
        bands,
    }
}

/// The bands from a model to the kinds of its tokens.
fn kind_bands(
    page: &Page<'_, '_>,
    of: &SideOf,
    (from, mind, sum): (usize, &Mind, &Sum),
    is_live: bool,
) -> Vec<Band> {
    let name = labels::mind(page.work, mind).whole();
    let bands = of.kinds.iter().enumerate().map(|(to, kind)| {
        let tokens = page.work.amount((kind.of)(sum));
        Band {
            column: 1,
            from: place(from),
            to: place(to),
            tokens: tokens.n,
            is_live,
            hover: format!(
                "{name}, {}: {} tokens{}",
                kind.name.to_lowercase(),
                tokens.short,
                tokens.beside()
            ),
        }
    });
    bands.filter(|band| band.tokens > 0.0).collect()
}

/// `1.2M tokens written (1.5M in one size), 30M read (36M in one size), 2.1M
/// stored (2.5M in one size)`.
fn used(page: &Page<'_, '_>, sum: &Sum) -> String {
    let said = |both: Both, what: &str| {
        let amount = page.work.amount(both);
        format!("{} {what}{}", amount.short, amount.beside())
    };
    format!(
        "{}, {}, {}",
        said(sum.written_both(), "tokens written"),
        said(sum.read_both(), "read"),
        said(sum.stored_both(), "stored")
    )
}

/// A share of the sum of a side, as it stands beside a name.
fn part_of(of: &SideOf, sum: &Sum, whole: &Sum) -> String {
    let part = share((of.of)(sum).n as f64, (of.of)(whole).n as f64);
    part.map_or_else(String::new, percent)
}

/// Products that share one place of the first column.
struct Group<'p> {
    name: String,
    products: Vec<(&'p str, Sum)>,
}

/// Each product for itself, and the small ones together at the end.
fn groups(products: Vec<(&str, Sum)>, whole: u64, width: impl Fn(&Sum) -> u64) -> Vec<Group<'_>> {
    let is_small = |(_, sum): &(&str, Sum)| (width(sum) as f64) < whole as f64 * SMALL_PART;
    let (small, large): (Vec<_>, Vec<_>) = products.into_iter().partition(is_small);
    let mut groups: Vec<Group<'_>> = Vec::new();
    for (name, sum) in large {
        groups.push(Group {
            name: name.to_string(),
            products: vec![(name, sum)],
        });
    }
    if let Some((largest, _)) = small.first() {
        let name = match small.len() {
            1 => (*largest).to_string(),
            all => format!("{largest} and {} more", all - 1),
        };
        groups.push(Group {
            name,
            products: small,
        });
    }
    groups
}

impl Group<'_> {
    fn node(&self, page: &Page<'_, '_>, of: &SideOf, whole: &Sum) -> Node {
        let mut sum = Sum::default();
        self.products.iter().for_each(|(_, part)| sum.join(part));
        let each = self.products.iter();
        let each = each.map(|(name, sum)| format!("{name}: {}", used(page, sum)));
        Node {
            name: self.name.clone(),
            colour: None,
            tokens: page.work.amount((of.of)(&sum)),
            said: part_of(of, &sum, whole),
            hover: each.collect::<Vec<_>>().join("\n"),
            opens: self.products.first().map(|(largest, _)| Door::Find {
                find: (*largest).to_string(),
            }),
        }
    }
}

fn mind_node(page: &Page<'_, '_>, of: &SideOf, (mind, sum): (&Mind, &Sum), whole: &Sum) -> Node {
    let label = labels::mind(page.work, mind);
    let is_captured = sum.written == 0 || sum.written_with_thinking > 0;
    let thinking = if is_captured {
        ""
    } else {
        "; thinking not captured"
    };
    Node {
        hover: format!("{}: {}{thinking}", label.whole(), used(page, sum)),
        name: label.whole(),
        colour: Some(label.colour),
        tokens: page.work.amount((of.of)(sum)),
        said: part_of(of, sum, whole),
        opens: Some(Door::models()),
    }
}

fn kind_node(page: &Page<'_, '_>, of: &SideOf, kind: &KindOf, whole: &Sum) -> Node {
    let tokens = page.work.amount((kind.of)(whole));
    let part = share(tokens.n, (of.of)(whole).n as f64);
    let said = part.map_or_else(String::new, percent);
    Node {
        name: kind.name.to_string(),
        colour: Some(kind.colour.to_string()),
        hover: format!(
            "{}: {} tokens{}, {said} {}",
            kind.name,
            tokens.short,
            tokens.beside(),
            of.share_of
        ),
        tokens,
        said,
        opens: None,
    }
}
