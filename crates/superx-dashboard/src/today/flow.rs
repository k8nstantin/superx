//! Where the tokens of the last seven days went: from the product, through the
//! model and its effort, to the kind of token, as wide as the estimated cost.

use std::collections::BTreeMap;

use serde::Serialize;
use ts_rs::TS;

use crate::board::{SMALL_PART, WEEK};
use crate::labels;
use crate::rates::Cost;
use crate::say::{cost, percent, tokens, Amount};
use crate::sums::{share, Sum};
use crate::today::{legend, Kind as Legend, Page};
use crate::work::Mind;

/// The section.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Flow {
    /// What it shows, and the whole.
    pub line: String,
    /// The tokens its widths leave out.
    pub left_out: Option<String>,
    /// The products, the models and the kinds of tokens.
    pub columns: Vec<Vec<Node>>,
    /// The bands from one column to the next.
    pub bands: Vec<Band>,
    /// The models that are in it.
    pub legend: Vec<Legend>,
}

/// One place of a column.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Node {
    /// Its name.
    pub name: String,
    /// Its tokens.
    pub tokens: String,
    /// Its colour; none for a product.
    pub colour: Option<String>,
    /// Its estimated cost, which is its height.
    pub cost: Amount,
    /// That cost as it stands beside the name.
    pub said: String,
    /// The names and numbers behind it.
    pub hover: String,
}

/// One band.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export, export_to = "../ui/src/generated/")]
pub struct Band {
    /// The column it begins at: 0 or 1.
    pub column: u8,
    /// Its place in that column, and in the next.
    pub from: u32,
    /// Its place in the next column.
    pub to: u32,
    /// Its estimated cost, which is its width.
    pub cost: f64,
    /// Its names and numbers.
    pub hover: String,
}

/// The kinds of tokens, each with its colour, its part of a cost and its tokens.
type Kind = (
    &'static str,
    &'static str,
    fn(&Cost) -> f64,
    fn(&Sum) -> u64,
);

/// The kinds of tokens, in their order.
pub(super) const KINDS: [Kind; 4] = [
    (
        "Storing context",
        "#F4F7FF",
        |cost| cost.storing,
        |sum| sum.stored,
    ),
    (
        "Writing text and code",
        "#8FB0FF",
        |cost| cost.writing,
        |sum| sum.written.saturating_sub(sum.thinking),
    ),
    (
        "Thinking",
        "#5B82F0",
        |cost| cost.thinking,
        |sum| sum.thinking,
    ),
    (
        "Reading context",
        "#4C64B4",
        |cost| cost.reading,
        |sum| sum.read.saturating_sub(sum.stored),
    ),
];

fn place(place: usize) -> u32 {
    u32::try_from(place).unwrap_or(u32::MAX)
}

pub(super) fn flow(page: &Page<'_, '_>) -> Flow {
    let work = page.work;
    let mut parts: BTreeMap<(String, &Mind), Sum> = BTreeMap::new();
    for worked in work.since(work.now - WEEK) {
        let product = worked
            .place
            .product
            .as_deref()
            .unwrap_or(labels::NO_PRODUCT);
        let part = parts
            .entry((product.to_string(), &worked.mind))
            .or_default();
        part.add(worked);
    }
    let mut whole = Sum::default();
    let mut minds: BTreeMap<&Mind, Sum> = BTreeMap::new();
    let mut products: BTreeMap<&str, Sum> = BTreeMap::new();
    for ((product, mind), sum) in &parts {
        whole.join(sum);
        minds.entry(mind).or_default().join(sum);
        products.entry(product).or_default().join(sum);
    }
    let minds = by_cost(minds);
    let groups = groups(by_cost(products), whole.cost.total());
    let mut bands = Vec::new();
    for (from, group) in groups.iter().enumerate() {
        for (to, (mind, _)) in minds.iter().enumerate() {
            let of = |(product, _): &(&str, Sum)| parts.get(&((*product).to_string(), *mind));
            let mut sum = Sum::default();
            group
                .products
                .iter()
                .filter_map(of)
                .for_each(|part| sum.join(part));
            let name = labels::mind(work, mind).whole();
            bands.extend(band(
                (0, from, to),
                &sum,
                &format!("{}, {name}", group.name),
            ));
        }
    }
    for (from, (mind, sum)) in minds.iter().enumerate() {
        bands.extend(kind_bands(from, &labels::mind(work, mind).whole(), sum));
    }
    Flow {
        line: format!(
            "From product, through model and effort, to the kind of token. The width is the estimated cost, {} in all, because written, read and stored tokens weigh differently.",
            cost(whole.cost.total())
        ),
        left_out: labels::left_out(work, &whole),
        columns: vec![
            groups.iter().map(Group::node).collect(),
            minds.iter().map(|(mind, sum)| mind_node(page, mind, sum)).collect(),
            KINDS.iter().map(|kind| kind_node(kind, &whole)).collect(),
        ],
        bands,
        legend: legend(page, work.since(work.now - WEEK)),
    }
}

/// The bands from a model to the kinds of its tokens.
fn kind_bands(from: usize, name: &str, sum: &Sum) -> Vec<Band> {
    let kinds = KINDS.iter().enumerate();
    let bands = kinds.map(|(to, (kind, _, part, count))| {
        let width = part(&sum.cost);
        let (cost_said, count) = (cost(width), tokens(count(sum)));
        Band {
            column: 1,
            from: place(from),
            to: place(to),
            cost: width,
            hover: format!(
                "{name}, {}: {cost_said}, {count} tokens",
                kind.to_lowercase()
            ),
        }
    });
    bands.filter(|band| band.cost > 0.0).collect()
}

fn band((column, from, to): (u8, usize, usize), sum: &Sum, name: &str) -> Option<Band> {
    let width = sum.cost.total();
    (width > 0.0).then(|| Band {
        column,
        from: place(from),
        to: place(to),
        cost: width,
        hover: format!("{name}: {}, {}", cost(width), written_read(sum)),
    })
}

fn written_read(sum: &Sum) -> String {
    format!(
        "{} tokens written, {} read",
        tokens(sum.written),
        tokens(sum.read)
    )
}

/// The largest estimated cost first.
fn by_cost<K>(sums: BTreeMap<K, Sum>) -> Vec<(K, Sum)> {
    let mut sums: Vec<(K, Sum)> = sums.into_iter().collect();
    sums.sort_by(|(_, a), (_, b)| {
        let by_cost = b.cost.total().total_cmp(&a.cost.total());
        by_cost.then_with(|| b.written.cmp(&a.written))
    });
    sums
}

/// Products that share one place of the first column.
struct Group<'p> {
    name: String,
    products: Vec<(&'p str, Sum)>,
}

/// Each product for itself, and the small ones together at the end.
fn groups(products: Vec<(&str, Sum)>, whole: f64) -> Vec<Group<'_>> {
    let is_small = |(_, sum): &(&str, Sum)| sum.cost.total() < whole * SMALL_PART;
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
    fn node(&self) -> Node {
        let mut sum = Sum::default();
        self.products.iter().for_each(|(_, part)| sum.join(part));
        let each = self.products.iter().map(|(name, sum)| {
            format!("{name}: {}, {}", cost(sum.cost.total()), written_read(sum))
        });
        let usd = sum.cost.total();
        Node {
            name: self.name.clone(),
            tokens: written_read(&sum),
            colour: None,
            cost: Amount::cost(usd),
            said: cost(usd),
            hover: each.collect::<Vec<_>>().join("\n"),
        }
    }
}

fn mind_node(page: &Page<'_, '_>, mind: &Mind, sum: &Sum) -> Node {
    let label = labels::mind(page.work, mind);
    let usd = sum.cost.total();
    let said = match (sum.without_cost, usd > 0.0) {
        (0, _) | (_, true) => cost(usd),
        (_, false) => "cost not known".to_string(),
    };
    Node {
        hover: format!("{}: {said}, {}", label.whole(), written_read(sum)),
        name: label.whole(),
        tokens: written_read(sum),
        colour: Some(label.colour),
        cost: Amount::cost(usd),
        said,
    }
}

fn kind_node((name, colour, part, count): &Kind, whole: &Sum) -> Node {
    let usd = part(&whole.cost);
    let said = match share(usd, whole.cost.total()) {
        Some(share) => format!("{}, {}", cost(usd), percent(share)),
        None => cost(usd),
    };
    let tokens = format!("{} tokens", tokens(count(whole)));
    Node {
        name: (*name).to_string(),
        hover: format!("{name}: {said}, {tokens}"),
        tokens,
        colour: Some((*colour).to_string()),
        cost: Amount::cost(usd),
        said,
    }
}
