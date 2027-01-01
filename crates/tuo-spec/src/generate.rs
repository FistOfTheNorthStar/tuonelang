//! Generated spec inputs: which values to try, and how to shrink a failure.
//!
//! A `given` without a value stands for every value of its type (ADR-0053).
//! This module picks the values. It knows nothing of specs: a value is a
//! [`Tree`] of plain numbers, read through the [`InputDomain`] it belongs to,
//! and the [`runner`](crate::runner) asks for it as an argument or as source.
//!
//! Integers are the core: a [`Domain`] is a range of them, a `Bool` is the
//! integers 0 and 1, and [`shrink_integers`] works on nothing else. What
//! structs, enums, arrays and text add is the shape around the numbers.
//!
//! Everything here is a pure function of the seed, so a spec tries the same
//! inputs on every run and every machine.

use std::cmp::Ordering;

use tuo_mir::{Constructor, InputDomain};
use tuo_mir_interp::Value;
use tuo_types::FloatKind;

/// The most elements a generated `Array` has, and the most characters a
/// generated text has.
const MAX_LEN: usize = 16;

/// The most edge values any one input contributes.
const MAX_EDGES: usize = 24;

/// One generated value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Tree {
    /// A `Bool` as 0 or 1, an integer, a `Char` as its scalar value, or a
    /// float as the bits of its `f64`.
    Leaf(i128),
    /// The elements of an array, the characters of a text, or the fields of a
    /// struct.
    List(Vec<Tree>),
    /// A variant's index and its fields.
    Variant(usize, Vec<Tree>),
}

impl Tree {
    fn children(&self) -> &[Self] {
        match self {
            Self::Leaf(_) => &[],
            Self::List(items) | Self::Variant(_, items) => items,
        }
    }

    fn children_mut(&mut self) -> &mut [Self] {
        match self {
            Self::Leaf(_) => &mut [],
            Self::List(items) | Self::Variant(_, items) => items,
        }
    }

    fn leaf(&self) -> i128 {
        match self {
            Self::Leaf(value) => *value,
            Self::List(_) | Self::Variant(..) => 0,
        }
    }

    fn float(&self) -> f64 {
        f64::from_bits(u64::try_from(self.leaf()).unwrap_or(0))
    }
}

fn float_leaf(value: f64) -> Tree {
    Tree::Leaf(i128::from(value.to_bits()))
}

/// The domain of child `index` of a value of `domain`.
fn child_domain<'d>(domain: &'d InputDomain, tree: &Tree, index: usize) -> &'d InputDomain {
    match (domain, tree) {
        (InputDomain::Array(item) | InputDomain::FixedArray(item, _), _) => item,
        (InputDomain::Struct(constructor), _) => &constructor.fields[index].1,
        (InputDomain::Enum(variants), Tree::Variant(variant, _)) => {
            &variants[*variant].fields[index].1
        }
        // Text is made of characters; nothing else has children.
        _ => &InputDomain::Char,
    }
}

/// The range of a `Bool` or an integer domain.
fn integers(domain: &InputDomain) -> Option<Domain> {
    match *domain {
        InputDomain::Bool => Some(Domain { min: 0, max: 1 }),
        InputDomain::Int { min, max, .. } => Some(Domain { min, max }),
        _ => None,
    }
}

/// The inclusive range one integer is drawn from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Domain {
    min: i128,
    max: i128,
}

impl Domain {
    /// The simplest value: the one nearest zero.
    fn origin(self) -> i128 {
        0.clamp(self.min, self.max)
    }

    fn contains(self, value: i128) -> bool {
        (self.min..=self.max).contains(&value)
    }

    fn size(self) -> u128 {
        self.max.abs_diff(self.min) + 1
    }

    /// How far from simplest `value` is. Smaller is simpler, and of two
    /// values equally far from the origin the greater one is simpler.
    fn rank(self, value: i128) -> (u128, bool) {
        (value.abs_diff(self.origin()), value < self.origin())
    }

    /// Up to `count` values, simplest first.
    fn simplest(self, count: usize) -> Vec<i128> {
        let origin = self.origin();
        let reach = i128::try_from(count).unwrap_or(i128::MAX);
        std::iter::once(origin)
            .chain((1..=reach).flat_map(|step| [origin + step, origin - step]))
            .filter(|&value| self.contains(value))
            .take(count)
            .collect()
    }

    /// The values most likely to matter: the simplest three, then the ends of
    /// the range and their neighbours.
    fn edges(self) -> Vec<i128> {
        let origin = self.origin();
        let mut edges = Vec::new();
        for value in [
            origin,
            origin + 1,
            origin - 1,
            self.max,
            self.min,
            self.max - 1,
            self.min + 1,
        ] {
            if self.contains(value) && !edges.contains(&value) {
                edges.push(value);
            }
        }
        edges
    }
}

/// The argument that passes `tree`, a value of `domain`.
pub(crate) fn argument(domain: &InputDomain, tree: &Tree) -> Value {
    let children = || -> Vec<Value> {
        tree.children()
            .iter()
            .enumerate()
            .map(|(index, child)| argument(child_domain(domain, tree, index), child))
            .collect()
    };
    match domain {
        InputDomain::Bool => Value::Bool(tree.leaf() != 0),
        InputDomain::Int { kind, .. } => Value::Int(tree.leaf(), *kind),
        InputDomain::Float(kind) => Value::Float(tree.float(), *kind),
        InputDomain::Char => Value::Char(character(tree)),
        InputDomain::Str | InputDomain::String => Value::Str(text(tree).into_bytes()),
        InputDomain::Array(_) | InputDomain::FixedArray(..) => Value::Array(children()),
        // A struct literal builds variant 0 of its type.
        InputDomain::Struct(_) => Value::Variant {
            variant: 0,
            fields: children(),
        },
        InputDomain::Enum(_) => Value::Variant {
            variant: match tree {
                Tree::Variant(variant, _) => u32::try_from(*variant).unwrap_or(0),
                Tree::Leaf(_) | Tree::List(_) => 0,
            },
            fields: children(),
        },
    }
}

/// `tree` as a tuonelang expression of its type.
pub(crate) fn literal(domain: &InputDomain, tree: &Tree) -> String {
    match domain {
        InputDomain::Bool => (tree.leaf() != 0).to_string(),
        InputDomain::Int { .. } => tree.leaf().to_string(),
        // `{:?}` is the shortest form that reads back as the same float.
        InputDomain::Float(kind) => float_text(*kind, tree.float()),
        InputDomain::Char => format!("'{}'", escaped(character(tree), '\'')),
        InputDomain::Str => quoted(tree),
        InputDomain::String => format!("std::string::from_str({})", quoted(tree)),
        InputDomain::Array(item) | InputDomain::FixedArray(item, _) => {
            let items: Vec<String> = tree.children().iter().map(|t| literal(item, t)).collect();
            format!("[{}]", items.join(", "))
        }
        InputDomain::Struct(constructor) => {
            let fields = fields(constructor, tree);
            if fields.is_empty() {
                format!("{} {{}}", constructor.path)
            } else {
                format!("{} {{ {fields} }}", constructor.path)
            }
        }
        InputDomain::Enum(variants) => {
            let Tree::Variant(variant, _) = tree else {
                return String::new();
            };
            let constructor = &variants[*variant];
            if constructor.fields.is_empty() {
                constructor.path.clone()
            } else {
                format!("{} {{ {} }}", constructor.path, fields(constructor, tree))
            }
        }
    }
}

fn fields(constructor: &Constructor, tree: &Tree) -> String {
    let fields: Vec<String> = constructor
        .fields
        .iter()
        .zip(tree.children())
        .map(|((name, domain), value)| format!("{name}: {}", literal(domain, value)))
        .collect();
    fields.join(", ")
}

fn character(tree: &Tree) -> char {
    u32::try_from(tree.leaf())
        .ok()
        .and_then(char::from_u32)
        .unwrap_or(char::REPLACEMENT_CHARACTER)
}

fn text(tree: &Tree) -> String {
    tree.children().iter().map(character).collect()
}

fn text_tree(text: &str) -> Tree {
    Tree::List(
        text.chars()
            .map(|c| Tree::Leaf(i128::from(u32::from(c))))
            .collect(),
    )
}

fn quoted(tree: &Tree) -> String {
    let inner: String = text(tree).chars().map(|c| escaped(c, '"')).collect();
    format!("\"{inner}\"")
}

/// `c` as it is written between `quote`s.
fn escaped(c: char, quote: char) -> String {
    if matches!(c, '"' | '\'') && c != quote {
        c.to_string()
    } else {
        c.escape_debug().to_string()
    }
}

/// How many values `domain` has, or `None` if that is not worth counting:
/// arrays and texts have no longest value, so no run covers them all.
fn size(domain: &InputDomain) -> Option<u128> {
    let product = |constructor: &Constructor| {
        constructor
            .fields
            .iter()
            .try_fold(1_u128, |product, (_, domain)| {
                product.checked_mul(size(domain)?)
            })
    };
    match domain {
        InputDomain::Bool | InputDomain::Int { .. } => integers(domain).map(Domain::size),
        InputDomain::FixedArray(item, len) => size(item)?.checked_pow(u32::try_from(*len).ok()?),
        InputDomain::Struct(constructor) => product(constructor),
        InputDomain::Enum(variants) => variants
            .iter()
            .try_fold(0_u128, |sum, variant| sum.checked_add(product(variant)?)),
        InputDomain::Float(_)
        | InputDomain::Char
        | InputDomain::Str
        | InputDomain::String
        | InputDomain::Array(_) => None,
    }
}

/// Every value of `domain`, simplest first. Only for a domain with a small
/// [`size`].
fn every_value(domain: &InputDomain) -> Vec<Tree> {
    let combinations = |constructor: &Constructor| {
        let fields: Vec<&InputDomain> = constructor.fields.iter().map(|(_, d)| d).collect();
        every_combination(&fields)
    };
    match domain {
        InputDomain::Bool | InputDomain::Int { .. } => {
            let range = integers(domain).unwrap_or(Domain { min: 0, max: 0 });
            let size = usize::try_from(range.size()).unwrap_or(usize::MAX);
            range.simplest(size).into_iter().map(Tree::Leaf).collect()
        }
        InputDomain::FixedArray(item, len) => every_combination(&vec![&**item; *len])
            .into_iter()
            .map(Tree::List)
            .collect(),
        InputDomain::Struct(constructor) => combinations(constructor)
            .into_iter()
            .map(Tree::List)
            .collect(),
        InputDomain::Enum(variants) => by_simplicity(variants)
            .into_iter()
            .flat_map(|index| {
                combinations(&variants[index])
                    .into_iter()
                    .map(move |fields| Tree::Variant(index, fields))
            })
            .collect(),
        InputDomain::Float(_)
        | InputDomain::Char
        | InputDomain::Str
        | InputDomain::String
        | InputDomain::Array(_) => Vec::new(),
    }
}

/// The variants' indices, simplest first: those without fields, then the
/// rest, each in declaration order.
fn by_simplicity(variants: &[Constructor]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..variants.len()).collect();
    order.sort_by_key(|&index| !variants[index].fields.is_empty());
    order
}

/// The simplest value of `domain`.
fn simplest(domain: &InputDomain) -> Tree {
    let of_fields = |constructor: &Constructor| -> Vec<Tree> {
        constructor
            .fields
            .iter()
            .map(|(_, domain)| simplest(domain))
            .collect()
    };
    match domain {
        InputDomain::Bool => Tree::Leaf(0),
        InputDomain::Int { min, max, .. } => Tree::Leaf(0.clamp(*min, *max)),
        InputDomain::Float(_) => float_leaf(0.0),
        InputDomain::Char => Tree::Leaf(i128::from(u32::from('a'))),
        InputDomain::Str | InputDomain::String | InputDomain::Array(_) => Tree::List(Vec::new()),
        InputDomain::FixedArray(item, len) => Tree::List(vec![simplest(item); *len]),
        InputDomain::Struct(constructor) => Tree::List(of_fields(constructor)),
        InputDomain::Enum(variants) => {
            let first = by_simplicity(variants).first().copied().unwrap_or(0);
            Tree::Variant(first, of_fields(&variants[first]))
        }
    }
}

/// The values of `domain` most likely to matter, simplest first.
fn edges(domain: &InputDomain) -> Vec<Tree> {
    // Fields take their edges together, as a spec's inputs do.
    let of_fields = |constructor: &Constructor| -> Vec<Vec<Tree>> {
        let fields: Vec<Vec<Tree>> = constructor
            .fields
            .iter()
            .map(|(_, domain)| edges(domain))
            .collect();
        let longest = fields.iter().map(Vec::len).max().unwrap_or(1);
        (0..longest)
            .map(|step| {
                fields
                    .iter()
                    .map(|edges| edges[step % edges.len()].clone())
                    .collect()
            })
            .collect()
    };
    let mut found = match domain {
        InputDomain::Bool | InputDomain::Int { .. } => integers(domain)
            .map(Domain::edges)
            .unwrap_or_default()
            .into_iter()
            .map(Tree::Leaf)
            .collect(),
        InputDomain::Float(kind) => {
            let (most, least) = match kind {
                FloatKind::F32 => (f64::from(f32::MAX), f64::from(f32::from_bits(1))),
                FloatKind::F64 => (f64::MAX, f64::from_bits(1)),
            };
            [
                0.0,
                1.0,
                -1.0,
                most,
                -most,
                0.5,
                -0.5,
                in_kind(*kind, 0.1),
                least,
                -0.0,
            ]
            .into_iter()
            .map(float_leaf)
            .collect()
        }
        InputDomain::Char => ['a', 'A', '0', ' ', '\n', '\0', '\u{e9}', '\u{1f642}']
            .into_iter()
            .map(|c| Tree::Leaf(i128::from(u32::from(c))))
            .collect(),
        InputDomain::Str | InputDomain::String => [
            "",
            "a",
            "0",
            " ",
            "aa",
            "ab",
            "-1",
            "a b",
            "\n",
            "\u{e9}",
            "aaaaaaaaaaaaaaaa",
        ]
        .into_iter()
        .map(text_tree)
        .collect(),
        InputDomain::Array(item) => {
            let mut row = edges(item);
            row.truncate(MAX_LEN);
            let first = row[0].clone();
            let mut found = vec![
                Tree::List(Vec::new()),
                Tree::List(vec![first.clone()]),
                Tree::List(vec![first.clone(); 2]),
                Tree::List(row.clone()),
                Tree::List(vec![first; MAX_LEN]),
            ];
            found.extend(row.into_iter().skip(1).map(|edge| Tree::List(vec![edge])));
            found
        }
        InputDomain::FixedArray(item, len) => {
            let row = edges(item);
            let mut found: Vec<Tree> = row
                .iter()
                .map(|edge| Tree::List(vec![edge.clone(); *len]))
                .collect();
            let mixed = row.iter().cycle().take(*len).cloned().collect();
            found.insert(1, Tree::List(mixed));
            found
        }
        InputDomain::Struct(constructor) => {
            of_fields(constructor).into_iter().map(Tree::List).collect()
        }
        // Every variant once before any variant twice.
        InputDomain::Enum(variants) => {
            let mut per_variant: Vec<_> = by_simplicity(variants)
                .into_iter()
                .map(|index| (index, of_fields(&variants[index]).into_iter()))
                .collect();
            let mut found = Vec::new();
            loop {
                let before = found.len();
                for (index, payloads) in &mut per_variant {
                    found.extend(payloads.next().map(|fields| Tree::Variant(*index, fields)));
                }
                if found.len() == before || found.len() >= MAX_EDGES {
                    break found;
                }
            }
        }
    };
    let mut distinct: Vec<Tree> = Vec::new();
    for tree in found.drain(..) {
        if !distinct.contains(&tree) {
            distinct.push(tree);
        }
    }
    distinct.truncate(MAX_EDGES);
    distinct
}

/// `value` rounded to a float of `kind`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "rounding to the narrower kind is the point"
)]
fn in_kind(kind: FloatKind, value: f64) -> f64 {
    match kind {
        FloatKind::F32 => f64::from(value as f32),
        FloatKind::F64 => value,
    }
}

/// The shortest text that reads back as `value` in `kind`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "an `F32` input holds an `f32` value exactly"
)]
fn float_text(kind: FloatKind, value: f64) -> String {
    match kind {
        FloatKind::F32 => format!("{:?}", value as f32),
        FloatKind::F64 => format!("{value:?}"),
    }
}

/// The inputs one spec tries, in order.
pub(crate) struct Cases<'d> {
    domains: Vec<&'d InputDomain>,
    edges: Vec<Vec<Tree>>,
    seed: u64,
    planned: u32,
    /// Every combination, when there are no more of them than cases asked for.
    all: Option<Vec<Vec<Tree>>>,
}

impl<'d> Cases<'d> {
    /// `count` cases (at least one) over `domains`, or every combination of
    /// their values if that is no more.
    pub(crate) fn new(domains: Vec<&'d InputDomain>, count: u32, seed: u64) -> Self {
        let count = count.max(1);
        let combinations = domains
            .iter()
            .try_fold(1_u128, |product, domain| product.checked_mul(size(domain)?));
        let all = combinations
            .filter(|&combinations| combinations <= u128::from(count))
            .map(|_| every_combination(&domains));
        let planned = all.as_ref().map_or(count, |all| {
            u32::try_from(all.len()).unwrap_or(count).min(count)
        });
        Self {
            edges: domains.iter().map(|domain| edges(domain)).collect(),
            domains,
            seed,
            planned,
            all,
        }
    }

    pub(crate) fn planned(&self) -> u32 {
        self.planned
    }

    /// Whether the planned cases are every value there is.
    pub(crate) fn exhaustive(&self) -> bool {
        self.all.is_some()
    }

    /// The inputs of case `index`, from 0.
    ///
    /// Case 0 is the simplest value of every input, and the next few walk
    /// through the edges of every input together. The rest draw each input on
    /// its own. An input's draw depends only on the seed, the case, its
    /// position and the inputs before it, so a `given` added after it does not
    /// disturb it.
    pub(crate) fn values(&self, index: u32) -> Vec<Tree> {
        if let Some(all) = &self.all {
            return all.get(index as usize).cloned().unwrap_or_default();
        }
        let walk = self.edges.iter().map(Vec::len).max().unwrap_or(0);
        if (index as usize) < walk {
            return self
                .edges
                .iter()
                .map(|edges| edges[index as usize % edges.len()].clone())
                .collect();
        }
        let mut earlier = Earlier::default();
        let mut values: Vec<Tree> = Vec::with_capacity(self.domains.len());
        for (position, (&domain, edges)) in self.domains.iter().zip(&self.edges).enumerate() {
            let stream = mix(self.seed ^ mix(u64::from(index) << 32 | position as u64));
            values.push(draw(domain, edges, &mut earlier, &mut Random(stream)));
        }
        values
    }
}

/// Every combination of the domains' values, simplest first.
fn every_combination(domains: &[&InputDomain]) -> Vec<Vec<Tree>> {
    let mut all = vec![Vec::new()];
    for domain in domains {
        let values = every_value(domain);
        all = all
            .into_iter()
            .flat_map(|prefix: Vec<Tree>| {
                values.iter().map(move |value| {
                    let mut next = prefix.clone();
                    next.push(value.clone());
                    next
                })
            })
            .collect();
    }
    all
}

/// What a case has drawn so far. Equal and neighbouring values are where
/// comparisons go wrong, and an integer beside an array is often an index into
/// it or an element of it, so later draws sometimes start from earlier ones.
#[derive(Default)]
struct Earlier<'d> {
    /// Every integer, and the characters of texts as the bytes they often are.
    integers: Vec<i128>,
    /// The lengths of arrays and texts, as their `len` counts them.
    lengths: Vec<i128>,
    /// Every other value, with the domain it belongs to.
    others: Vec<(&'d InputDomain, Tree)>,
}

impl<'d> Earlier<'d> {
    fn add(&mut self, domain: &'d InputDomain, tree: &Tree) {
        if integers(domain).is_some() {
            self.integers.push(tree.leaf());
            return;
        }
        let length = match domain {
            InputDomain::Str | InputDomain::String => Some(text(tree).len()),
            InputDomain::Array(_) => Some(tree.children().len()),
            InputDomain::Char => {
                self.integers.push(tree.leaf());
                None
            }
            _ => None,
        };
        self.lengths
            .extend(length.and_then(|length| i128::try_from(length).ok()));
        for (index, child) in tree.children().iter().enumerate() {
            self.add(child_domain(domain, tree, index), child);
        }
        self.others.push((domain, tree.clone()));
    }
}

/// Draw one value of `domain`, whose edges are `edges`, and note it in
/// `earlier`.
fn draw<'d>(
    domain: &'d InputDomain,
    edges: &[Tree],
    earlier: &mut Earlier<'d>,
    random: &mut Random,
) -> Tree {
    if let Some(range) = integers(domain) {
        let value = draw_integer(range, edges, earlier, random);
        earlier.integers.push(value);
        return Tree::Leaf(value);
    }
    let choice = random.below(8);
    if choice == 0 || (choice == 1 && matches!(domain, InputDomain::Float(_))) {
        let edge = edges[index(random.below(edges.len() as u128))].clone();
        earlier.add(domain, &edge);
        return edge;
    }
    if choice == 2 {
        let alike: Vec<&Tree> = earlier
            .others
            .iter()
            .filter(|(other, _)| *other == domain)
            .map(|(_, tree)| tree)
            .collect();
        if !alike.is_empty() {
            let mut near = alike[index(random.below(alike.len() as u128))].clone();
            // Half the time a shorter one: texts often differ in their ends.
            if let (true, Tree::List(items)) = (resizable(domain), &mut near)
                && random.below(2) == 0
            {
                items.pop();
            }
            earlier.add(domain, &near);
            return near;
        }
    }
    match domain {
        InputDomain::Float(kind) => {
            let value = draw_float(*kind, random);
            earlier.add(domain, &float_leaf(value));
            float_leaf(value)
        }
        InputDomain::Char => {
            let alphabet = index(random.below(ALPHABETS.len() as u128 + 1));
            let value = draw_character(alphabet, random);
            earlier.add(domain, &value);
            value
        }
        InputDomain::Str | InputDomain::String => {
            let alphabet = index(random.below(ALPHABETS.len() as u128 + 1));
            let characters = (0..draw_length(random))
                .map(|_| draw_character(alphabet, random))
                .collect();
            let value = Tree::List(characters);
            earlier.add(domain, &value);
            value
        }
        InputDomain::Array(item) => {
            let len = draw_length(random);
            draw_elements(domain, item, len, earlier, random)
        }
        InputDomain::FixedArray(item, len) => draw_elements(domain, item, *len, earlier, random),
        InputDomain::Struct(constructor) => {
            let value = Tree::List(draw_fields(constructor, earlier, random));
            earlier.others.push((domain, value.clone()));
            value
        }
        InputDomain::Enum(variants) => {
            let variant = index(random.below(variants.len() as u128));
            let value = Tree::Variant(variant, draw_fields(&variants[variant], earlier, random));
            earlier.others.push((domain, value.clone()));
            value
        }
        InputDomain::Bool | InputDomain::Int { .. } => simplest(domain),
    }
}

/// Whether values of `domain` differ in length.
fn resizable(domain: &InputDomain) -> bool {
    matches!(
        domain,
        InputDomain::Array(_) | InputDomain::Str | InputDomain::String
    )
}

fn draw_fields<'d>(
    constructor: &'d Constructor,
    earlier: &mut Earlier<'d>,
    random: &mut Random,
) -> Vec<Tree> {
    constructor
        .fields
        .iter()
        .map(|(_, domain)| draw(domain, &edges(domain), earlier, random))
        .collect()
}

/// An array of `len` drawn elements. One in eight is in order, because many
/// functions only accept those and a drawn array rarely is.
fn draw_elements<'d>(
    domain: &'d InputDomain,
    item: &'d InputDomain,
    len: usize,
    earlier: &mut Earlier<'d>,
    random: &mut Random,
) -> Tree {
    let item_edges = edges(item);
    let mut items: Vec<Tree> = (0..len)
        .map(|_| draw(item, &item_edges, earlier, random))
        .collect();
    if integers(item).is_some() && random.below(8) == 0 {
        items.sort_by_key(Tree::leaf);
    }
    let value = Tree::List(items);
    if matches!(domain, InputDomain::Array(_)) {
        earlier.lengths.push(i128::try_from(len).unwrap_or(0));
    }
    earlier.others.push((domain, value.clone()));
    value
}

/// Half the lengths are at most 4: short values are where most mistakes show,
/// and they are quicker to run and to read.
fn draw_length(random: &mut Random) -> usize {
    let most = if random.below(2) == 0 { 4 } else { MAX_LEN };
    index(random.below(most as u128 + 1))
}

/// What the characters of one text are drawn from, so that a text of digits
/// or of words is as likely as a jumble. One more choice, past the end, is any
/// character at all.
const ALPHABETS: [&str; 5] = [
    "0123456789",
    "abcdefghijklmnopqrstuvwxyz",
    "ab",
    "0123456789abcdefghijklmnopqrstuvwxyz,;:.-_/= \n",
    PRINTABLE,
];

/// The printable ASCII characters and the common white space, simplest first.
const PRINTABLE: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 \
                         !\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~\n\t\r";

fn draw_character(alphabet: usize, random: &mut Random) -> Tree {
    let value = match ALPHABETS.get(alphabet) {
        Some(alphabet) => alphabet
            .chars()
            .nth(index(random.below(alphabet.len() as u128)))
            .map_or(0, u32::from),
        None => {
            // Spread over magnitudes: most scalar values are rare scripts.
            let range = Domain {
                min: 0,
                max: i128::from(u32::from(char::MAX)),
            };
            u32::try_from(by_magnitude(range, random)).unwrap_or(0)
        }
    };
    // The surrogates are the one gap among the scalar values.
    let value = char::from_u32(value).unwrap_or(char::REPLACEMENT_CHARACTER);
    Tree::Leaf(i128::from(u32::from(value)))
}

/// A finite float: a third whole numbers up to a million, a third numbers up to
/// a thousand with a short fraction, and a third spread over every magnitude.
fn draw_float(kind: FloatKind, random: &mut Random) -> f64 {
    let small = Domain {
        min: -1_000_000,
        max: 1_000_000,
    };
    match random.below(3) {
        0 => as_float(by_magnitude(small, random)),
        1 => {
            let near = Domain {
                min: -1000,
                max: 1000,
            };
            let divisor = [2.0, 4.0, 10.0, 100.0][index(random.below(4))];
            in_kind(kind, as_float(by_magnitude(near, random)) / divisor)
        }
        _ => loop {
            let bits = random.next();
            let value = match kind {
                FloatKind::F64 => f64::from_bits(bits),
                FloatKind::F32 => f64::from(f32::from_bits((bits >> 32) as u32)),
            };
            if value.is_finite() {
                break value;
            }
        },
    }
}

/// An integer no larger than 2^53 as the equal float.
#[expect(
    clippy::cast_precision_loss,
    reason = "every caller stays where floats hold integers exactly"
)]
fn as_float(value: i128) -> f64 {
    value as f64
}

/// Draw one integer. A quarter are edges and an eighth sit at or beside an
/// earlier number. A quarter are uniform, and the rest are spread evenly over
/// magnitudes: uniform 64-bit integers are almost all enormous.
fn draw_integer(
    domain: Domain,
    edges: &[Tree],
    earlier: &Earlier<'_>,
    random: &mut Random,
) -> i128 {
    let numbers = &earlier.integers;
    match random.below(8) {
        0 | 1 => edges[index(random.below(edges.len() as u128))].leaf(),
        2 if !(numbers.is_empty() && earlier.lengths.is_empty()) => {
            let lengths =
                numbers.is_empty() || (!earlier.lengths.is_empty() && random.below(2) == 0);
            let near = if lengths { &earlier.lengths } else { numbers };
            let near = near[index(random.below(near.len() as u128))];
            let offset = [0, 0, 1, -1][index(random.below(4))];
            (near + offset).clamp(domain.min, domain.max)
        }
        3 | 4 => domain
            .min
            .saturating_add_unsigned(random.below(domain.size())),
        _ => by_magnitude(domain, random),
    }
}

/// A value whose distance from the origin has an evenly chosen bit length.
fn by_magnitude(domain: Domain, random: &mut Random) -> i128 {
    let origin = domain.origin();
    let (above, below) = (domain.max.abs_diff(origin), domain.min.abs_diff(origin));
    let up = below == 0 || (above != 0 && random.below(2) == 0);
    let reach = if up { above } else { below };
    let bits = random.below(u128::from(u128::BITS - reach.leading_zeros()) + 1);
    let distance = if bits == 0 {
        0
    } else {
        let low = 1_u128 << (bits - 1);
        let high = (low * 2 - 1).min(reach);
        low + random.below(high - low + 1)
    };
    if up {
        origin.saturating_add_unsigned(distance)
    } else {
        origin.saturating_sub_unsigned(distance)
    }
}

/// A number below some slice's length, as an index into it.
fn index(value: u128) -> usize {
    usize::try_from(value).unwrap_or(0)
}

/// The seed for a spec's inputs: its name, its position among its namesakes,
/// and the seed asked for. Never the clock.
pub(crate) fn spec_seed(name: &str, ordinal: u32, seed: u64) -> u64 {
    // FNV-1a over the name's bytes.
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    mix(hash ^ mix(u64::from(ordinal) ^ mix(seed)))
}

/// The splitmix64 output function: every bit of the result depends on every
/// bit of `state`.
fn mix(state: u64) -> u64 {
    let mut z = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// A splitmix64 stream.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        let out = mix(self.0);
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        out
    }

    /// A value below `bound`, which is not zero. The remainder's bias is at
    /// most one part in 2^63, since no domain has more than 2^64 values.
    fn below(&mut self, bound: u128) -> u128 {
        let wide = u128::from(self.next()) << 64 | u128::from(self.next());
        wide % bound
    }
}

/// How many of the simplest values are tried outright before searching.
const SMALL: usize = 12;

/// How far below a failure the search looks, one value at a time, before it
/// settles.
const NEARBY: u128 = 32;

/// Find a simpler failure than `start`, which fails.
///
/// `fails` says whether some inputs still fail the same way. It must answer
/// `false` once the caller will run no more, which ends the search at the best
/// failure found so far.
///
/// "Simpler" is [`order`], input by input: the first input as simple as it can
/// be, then the second, and so on. Every accepted step makes the inputs simpler
/// in that order, so the search ends.
pub(crate) fn shrink(
    domains: &[&InputDomain],
    start: Vec<Tree>,
    fails: &mut dyn FnMut(&[Tree]) -> bool,
) -> Vec<Tree> {
    let only_integers = domains.iter().all(|domain| integers(domain).is_some());
    let mut shrinker = Shrinker {
        domains,
        best: start,
        fails,
    };
    loop {
        let before = shrinker.best.clone();
        shrinker.shapes();
        shrinker.integers();
        shrinker.characters();
        shrinker.floats();
        if only_integers || shrinker.best == before {
            return shrinker.best;
        }
    }
}

/// Which of two values of `domain` is simpler: the lesser.
///
/// A shorter array or text is, and then the one whose first difference is;
/// the variant that comes first in [`by_simplicity`]; the integer nearer zero;
/// the character earlier in [`PRINTABLE`]; and a float as [`float_rank`] says.
fn order(domain: &InputDomain, a: &Tree, b: &Tree) -> Ordering {
    if let Some(range) = integers(domain) {
        return range.rank(a.leaf()).cmp(&range.rank(b.leaf()));
    }
    let by_children = || {
        let pairs = a.children().iter().zip(b.children()).enumerate();
        pairs
            .map(|(index, (x, y))| order(child_domain(domain, a, index), x, y))
            .find(|order| order.is_ne())
            .unwrap_or(Ordering::Equal)
    };
    match (domain, a, b) {
        (InputDomain::Float(kind), ..) => {
            float_rank(*kind, a.float()).cmp(&float_rank(*kind, b.float()))
        }
        (InputDomain::Char, ..) => character_rank(a.leaf()).cmp(&character_rank(b.leaf())),
        (InputDomain::Enum(variants), Tree::Variant(x, _), Tree::Variant(y, _)) if x != y => {
            let rank = |variant: usize| (!variants[variant].fields.is_empty(), variant);
            rank(*x).cmp(&rank(*y))
        }
        _ => (a.children().len().cmp(&b.children().len())).then_with(by_children),
    }
}

/// How far from simplest a character is.
fn character_rank(value: i128) -> i128 {
    PRINTABLE
        .chars()
        .position(|c| i128::from(u32::from(c)) == value)
        .and_then(|position| i128::try_from(position).ok())
        .unwrap_or(value + PRINTABLE.len() as i128)
}

/// The greatest whole number up to which a kind holds every whole number.
fn whole_limit(kind: FloatKind) -> i128 {
    match kind {
        FloatKind::F32 => 1 << 24,
        FloatKind::F64 => 1 << 53,
    }
}

/// `value` as an integer, if it is a whole number within [`whole_limit`].
#[expect(
    clippy::cast_possible_truncation,
    reason = "the value is a whole number in range"
)]
fn whole(kind: FloatKind, value: f64) -> Option<i128> {
    let small = value.abs() <= as_float(whole_limit(kind));
    (small && value.fract() == 0.0).then_some(value as i128)
}

/// How far from simplest a float is. Whole numbers come first, nearest zero
/// before further, and then the rest: fewest digits, then the exponent nearest
/// zero, then the least digits. Of two that tie, the positive one is simpler.
fn float_rank(kind: FloatKind, value: f64) -> (bool, u128, u128, u128, bool) {
    let negative = value.is_sign_negative();
    if let Some(whole) = whole(kind, value) {
        return (false, whole.unsigned_abs(), 0, 0, negative);
    }
    let decimal = Decimal::of(kind, value);
    (
        true,
        u128::from(decimal.digits.max(1).ilog10()),
        u128::from(decimal.exponent.unsigned_abs()) * 2 + u128::from(decimal.exponent > 0),
        u128::from(decimal.digits),
        negative,
    )
}

/// A float as a person writes it: `digits` with the point after the first one,
/// times ten to the `exponent`.
#[derive(Clone, Copy)]
struct Decimal {
    negative: bool,
    digits: u64,
    exponent: i32,
}

impl Decimal {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "an `F32` input holds an `f32` value exactly"
    )]
    fn of(kind: FloatKind, value: f64) -> Self {
        let text = match kind {
            FloatKind::F32 => format!("{:e}", (value as f32).abs()),
            FloatKind::F64 => format!("{:e}", value.abs()),
        };
        let (digits, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        Self {
            negative: value.is_sign_negative(),
            digits: digits.replace('.', "").parse().unwrap_or(0),
            exponent: exponent.parse().unwrap_or(0),
        }
    }

    /// The nearest float of `kind`, if it is finite.
    fn value(self, kind: FloatKind) -> Option<f64> {
        let shift = i32::try_from(self.digits.max(1).ilog10()).unwrap_or(0);
        let text = format!("{}e{}", self.digits, self.exponent - shift);
        let value = match kind {
            FloatKind::F32 => f64::from(text.parse::<f32>().ok()?),
            FloatKind::F64 => text.parse().ok()?,
        };
        value
            .is_finite()
            .then_some(if self.negative { -value } else { value })
    }
}

/// A search for simpler failing inputs, holding the best so far.
struct Shrinker<'a> {
    domains: &'a [&'a InputDomain],
    best: Vec<Tree>,
    fails: &'a mut dyn FnMut(&[Tree]) -> bool,
}

/// Where a value is among the inputs: the input's position, then a child's
/// position at each step inwards.
type Path = Vec<usize>;

fn at<'t>(inputs: &'t [Tree], path: &[usize]) -> &'t Tree {
    let mut tree = &inputs[path[0]];
    for &step in &path[1..] {
        tree = &tree.children()[step];
    }
    tree
}

fn put(inputs: &mut [Tree], path: &[usize], value: Tree) {
    let mut tree = &mut inputs[path[0]];
    for &step in &path[1..] {
        tree = &mut tree.children_mut()[step];
    }
    *tree = value;
}

impl<'a> Shrinker<'a> {
    /// Every value in the inputs with its domain, each before its children.
    fn nodes(&self) -> Vec<(Path, &'a InputDomain)> {
        fn walk<'d>(
            domain: &'d InputDomain,
            tree: &Tree,
            path: &Path,
            nodes: &mut Vec<(Path, &'d InputDomain)>,
        ) {
            nodes.push((path.clone(), domain));
            for (index, child) in tree.children().iter().enumerate() {
                let mut path = path.clone();
                path.push(index);
                walk(child_domain(domain, tree, index), child, &path, nodes);
            }
        }
        let mut nodes = Vec::new();
        for (position, (&domain, tree)) in self.domains.iter().zip(&self.best).enumerate() {
            walk(domain, tree, &vec![position], &mut nodes);
        }
        nodes
    }

    /// Keep `next` if it is simpler than the best and still fails.
    fn attempt(&mut self, next: Vec<Tree>) -> bool {
        let simpler = self
            .domains
            .iter()
            .zip(next.iter().zip(&self.best))
            .map(|(domain, (next, best))| order(domain, next, best))
            .find(|order| order.is_ne())
            == Some(Ordering::Less);
        let accepted = simpler && (self.fails)(&next);
        if accepted {
            self.best = next;
        }
        accepted
    }

    /// Put `value` at `path`; if that does not fail, put it at every place that
    /// holds what `path` holds, since a failure can depend on their being equal.
    fn replace(&mut self, path: &[usize], domain: &InputDomain, value: &Tree) -> bool {
        let old = at(&self.best, path).clone();
        if order(domain, value, &old).is_ge() {
            return false;
        }
        let mut next = self.best.clone();
        put(&mut next, path, value.clone());
        if self.attempt(next) {
            return true;
        }
        let equals: Vec<Path> = self
            .nodes()
            .into_iter()
            .filter(|(other, theirs)| *theirs == domain && *at(&self.best, other) == old)
            .map(|(other, _)| other)
            .collect();
        if equals.len() < 2 {
            return false;
        }
        let mut next = self.best.clone();
        for other in &equals {
            put(&mut next, other, value.clone());
        }
        self.attempt(next)
    }

    /// Simplify everything but the numbers: shorter arrays and texts, simpler
    /// variants, and whole values replaced by their type's simplest.
    fn shapes(&mut self) {
        let mut position = 0;
        // The nodes change as values do, but the ones already passed do not.
        while let Some((path, domain)) = self.nodes().into_iter().nth(position) {
            position += 1;
            if integers(domain).is_some() || self.replace(&path, domain, &simplest(domain)) {
                continue;
            }
            if let InputDomain::Enum(variants) = domain {
                self.simpler_variant(&path, domain, variants);
            }
            if resizable(domain) {
                self.shorten(&path, domain);
            }
            if let InputDomain::FixedArray(item, _) = domain {
                self.blank(&path, domain, &simplest(item));
            }
            if resizable(domain) || matches!(domain, InputDomain::FixedArray(..)) {
                self.reorder(&path, domain);
            }
        }
    }

    /// Try each simpler variant with each of its edge payloads.
    fn simpler_variant(&mut self, path: &[usize], domain: &InputDomain, variants: &[Constructor]) {
        for index in by_simplicity(variants) {
            if *at(&self.best, path) == Tree::Variant(index, Vec::new()) {
                return;
            }
            let only = InputDomain::Enum(vec![variants[index].clone()]);
            for edge in edges(&only) {
                let Tree::Variant(_, fields) = edge else {
                    continue;
                };
                if self.replace(path, domain, &Tree::Variant(index, fields)) {
                    return;
                }
            }
        }
    }

    /// Cut out runs of elements, the longest first, and then pairs.
    fn shorten(&mut self, path: &[usize], domain: &InputDomain) {
        let len = |shrinker: &Self| at(&shrinker.best, path).children().len();
        let mut run = len(self) / 2;
        while run > 0 {
            let mut start = 0;
            while start + run <= len(self) {
                if !self.cut(path, domain, &|index| (start..start + run).contains(&index)) {
                    start += 1;
                }
            }
            run /= 2;
        }
        // Brackets and mirrored letters only go together.
        let mut first = 0;
        while first < len(self) {
            let second = (first + 1..len(self))
                .find(|&second| self.cut(path, domain, &|index| index == first || index == second));
            if second.is_none() {
                first += 1;
            }
        }
    }

    /// Drop the elements `gone` names. If that does not fail, drop them and
    /// lower an integer input by as many, in case it is an index or a length;
    /// or drop them from every array of that length.
    fn cut(&mut self, path: &[usize], domain: &InputDomain, gone: &dyn Fn(usize) -> bool) -> bool {
        let keep = |tree: &Tree| {
            let kept = tree.children().iter().enumerate();
            Tree::List(
                kept.filter(|(index, _)| !gone(*index))
                    .map(|(_, item)| item.clone())
                    .collect(),
            )
        };
        let old = at(&self.best, path);
        let len = old.children().len();
        let new = keep(old);
        let removed = i128::try_from(len - new.children().len()).unwrap_or(0);
        if self.replace(path, domain, &new) {
            return true;
        }
        for (position, input) in self.domains.iter().enumerate() {
            let Some(range) = integers(input) else {
                continue;
            };
            let value = self.best[position].leaf() - removed;
            if range.contains(value) {
                let mut next = self.best.clone();
                put(&mut next, path, new.clone());
                next[position] = Tree::Leaf(value);
                if self.attempt(next) {
                    return true;
                }
            }
        }
        let peers: Vec<Path> = self
            .nodes()
            .into_iter()
            .filter(|(other, theirs)| {
                resizable(theirs) && at(&self.best, other).children().len() == len
            })
            .map(|(other, _)| other)
            .collect();
        if peers.len() < 2 {
            return false;
        }
        let mut next = self.best.clone();
        for peer in &peers {
            // One inside another is gone or changed by the time it is reached.
            if !peers
                .iter()
                .any(|p| p.len() < peer.len() && peer.starts_with(p))
            {
                let shorter = keep(at(&next, peer));
                put(&mut next, peer, shorter);
            }
        }
        self.attempt(next)
    }

    /// Set runs of a fixed array's elements to `simplest`, the longest first:
    /// what [`shorten`](Self::shorten) does for an array that cannot shrink.
    fn blank(&mut self, path: &[usize], domain: &InputDomain, simplest: &Tree) {
        let len = at(&self.best, path).children().len();
        let mut run = len / 2;
        while run > 0 {
            for start in 0..=len - run {
                let mut next = at(&self.best, path).clone();
                next.children_mut()[start..start + run].fill(simplest.clone());
                self.replace(path, domain, &next);
            }
            run /= 2;
        }
    }

    /// Swap elements that are out of order.
    fn reorder(&mut self, path: &[usize], domain: &InputDomain) {
        let len = at(&self.best, path).children().len();
        for first in 0..len {
            for second in first + 1..len {
                let mut swapped = at(&self.best, path).clone();
                if let Tree::List(items) = &mut swapped {
                    items.swap(first, second);
                }
                self.replace(path, domain, &swapped);
            }
        }
    }

    /// Bring every integer as near zero as the failure allows.
    fn integers(&mut self) {
        let (paths, ranges): (Vec<Path>, Vec<Domain>) = self
            .nodes()
            .into_iter()
            .filter_map(|(path, domain)| Some((path, integers(domain)?)))
            .unzip();
        let start = paths
            .iter()
            .map(|path| at(&self.best, path).leaf())
            .collect();
        let shape = self.best.clone();
        let with = |values: &[i128]| {
            let mut inputs = shape.clone();
            for (path, &value) in paths.iter().zip(values) {
                put(&mut inputs, path, Tree::Leaf(value));
            }
            inputs
        };
        let found = shrink_integers(&ranges, start, &mut |values| (self.fails)(&with(values)));
        self.best = with(&found);
    }

    /// Bring every character as near `a` as the failure allows.
    fn characters(&mut self) {
        for (path, domain) in self.nodes() {
            if !matches!(domain, InputDomain::Char) {
                continue;
            }
            for simpler in PRINTABLE.chars() {
                let simpler = Tree::Leaf(i128::from(u32::from(simpler)));
                if self.replace(&path, domain, &simpler) {
                    break;
                }
            }
            let value = at(&self.best, &path).leaf();
            if character_rank(value) >= PRINTABLE.len() as i128 {
                self.number(&path, domain, value, 0, value, &|value| {
                    char::from_u32(u32::try_from(value).ok()?).map(|_| Tree::Leaf(value))
                });
            }
        }
    }

    /// Make every float a whole number near zero, or as short as the failure
    /// allows.
    fn floats(&mut self) {
        for (path, domain) in self.nodes() {
            let InputDomain::Float(kind) = *domain else {
                continue;
            };
            let limit = whole_limit(kind);
            let whole_leaf = |value: i128| Some(float_leaf(as_float(value)));
            let value = at(&self.best, &path).float();
            if whole(kind, value).is_none() {
                let nearest = [value.trunc(), value.floor(), value.ceil()];
                let far = as_float(limit).copysign(value);
                for next in nearest.into_iter().chain([far, -far, 0.0, 1.0, -1.0]) {
                    if whole(kind, next).is_some() && self.replace(&path, domain, &float_leaf(next))
                    {
                        break;
                    }
                }
            }
            let value = at(&self.best, &path).float();
            if let Some(whole) = whole(kind, value) {
                self.number(&path, domain, whole, -limit, limit, &whole_leaf);
                continue;
            }
            self.replace(&path, domain, &float_leaf(-value));
            self.fewer_digits(&path, domain, kind);
        }
    }

    /// Shorten a float that no whole number can stand in for.
    fn fewer_digits(&mut self, path: &[usize], domain: &InputDomain, kind: FloatKind) {
        let decimal = Decimal::of(kind, at(&self.best, path).float());
        let count = decimal.digits.max(1).ilog10();
        'rounded: for dropped in (1..=count).rev() {
            let unit = 10_u64.pow(dropped);
            for digits in [decimal.digits / unit, decimal.digits / unit + 1] {
                let shorter = Decimal { digits, ..decimal };
                // `9.7` rounds up to `10`, one place further left.
                let carried = digits.max(1).ilog10() > count - dropped;
                let shorter = Decimal {
                    exponent: shorter.exponent + i32::from(carried),
                    ..shorter
                };
                if let Some(value) = shorter.value(kind)
                    && self.replace(path, domain, &float_leaf(value))
                {
                    break 'rounded;
                }
            }
        }
        let decimal = Decimal::of(kind, at(&self.best, path).float());
        self.number(
            path,
            domain,
            i128::from(decimal.exponent),
            -400,
            400,
            &|exponent| {
                let exponent = i32::try_from(exponent).ok()?;
                Decimal {
                    exponent,
                    ..decimal
                }
                .value(kind)
                .map(float_leaf)
            },
        );
        let decimal = Decimal::of(kind, at(&self.best, path).float());
        let count = decimal.digits.max(1).ilog10();
        let least = i128::from(10_u64.pow(count));
        self.number(
            path,
            domain,
            i128::from(decimal.digits),
            least,
            least * 10 - 1,
            &|digits| {
                let digits = u64::try_from(digits).ok()?;
                Decimal { digits, ..decimal }.value(kind).map(float_leaf)
            },
        );
    }

    /// Search `min..=max` from `start` for the number nearest zero whose value
    /// `make` builds can stand at `path`.
    fn number(
        &mut self,
        path: &[usize],
        domain: &InputDomain,
        start: i128,
        min: i128,
        max: i128,
        make: &dyn Fn(i128) -> Option<Tree>,
    ) {
        shrink_integers(&[Domain { min, max }], vec![start], &mut |values| {
            make(values[0]).is_some_and(|value| self.replace(path, domain, &value))
        });
    }
}

/// Find simpler integers than `start` that still fail, each within its domain:
/// the first as near zero as it can be, then the second, and so on.
fn shrink_integers(
    domains: &[Domain],
    start: Vec<i128>,
    fails: &mut dyn FnMut(&[i128]) -> bool,
) -> Vec<i128> {
    let mut best = start;
    loop {
        let before = best.clone();
        for first in 0..domains.len() {
            descend(domains, &mut best, first, Partner::None, fails);
        }
        for first in 0..domains.len() {
            for second in first + 1..domains.len() {
                descend(domains, &mut best, first, Partner::With(second), fails);
                descend(domains, &mut best, first, Partner::Against(second), fails);
                trade(domains, &mut best, first, second, fails);
            }
            descend(domains, &mut best, first, Partner::All, fails);
        }
        if best == before {
            return best;
        }
    }
}

/// What else moves when an input does. A failure can depend on two inputs at
/// once: `a == b` breaks if only one of them moves, and `a + b` overflowing
/// survives `a` shrinking only if `b` grows.
#[derive(Clone, Copy)]
enum Partner {
    None,
    /// The other input moves by the same amount, keeping the difference.
    With(usize),
    /// The other input moves the opposite way, keeping the sum.
    Against(usize),
    /// Every later input moves by the same amount, keeping their order.
    All,
}

/// Move input `first` towards its origin as far as the failure allows.
fn descend(
    domains: &[Domain],
    best: &mut Vec<i128>,
    first: usize,
    partner: Partner,
    fails: &mut dyn FnMut(&[i128]) -> bool,
) {
    let domain = domains[first];
    let mut attempt = |best: &mut Vec<i128>, value: i128| -> bool {
        if !domain.contains(value) || domain.rank(value) >= domain.rank(best[first]) {
            return false;
        }
        let mut next = best.clone();
        let change = value - next[first];
        next[first] = value;
        match partner {
            Partner::None => {}
            Partner::With(second) => next[second] += change,
            Partner::Against(second) => next[second] -= change,
            Partner::All => next[first + 1..].iter_mut().for_each(|v| *v += change),
        }
        if !domains.iter().zip(&next).all(|(d, &v)| d.contains(v)) {
            return false;
        }
        let failed = fails(&next);
        if failed {
            *best = next;
        }
        failed
    };

    for value in domain.simplest(SMALL) {
        if attempt(best, value) {
            return;
        }
    }
    let origin = domain.origin();
    // The mirror image: a positive counterexample reads better.
    let mirrored = origin + (origin - best[first]);
    attempt(best, mirrored);
    let towards = |value: i128, by: u128| {
        if value < origin {
            value.saturating_add_unsigned(by)
        } else {
            value.saturating_sub_unsigned(by)
        }
    };
    loop {
        // Halve the distance, then halve the step, as a binary search does.
        // The value one nearer is tried too, or a failure needing an even
        // number would stop at the first odd one.
        let mut step = origin.abs_diff(best[first]) / 2;
        while step > 0 {
            let here = best[first];
            if !attempt(best, towards(here, step)) && !attempt(best, towards(here, step + 1)) {
                step /= 2;
            }
        }
        // A failure that comes round every few values, as `x % 10 == 7` does,
        // needs a step of that length.
        let here = best[first];
        if !(1..=NEARBY).any(|step| attempt(best, towards(here, step))) {
            return;
        }
    }
}

/// Make input `first` one of the simplest values by sending `second` to an end
/// of its range: the way from `(2^62, 2^62)` to `(1, 2^63 - 1)`.
fn trade(
    domains: &[Domain],
    best: &mut Vec<i128>,
    first: usize,
    second: usize,
    fails: &mut dyn FnMut(&[i128]) -> bool,
) {
    let domain = domains[first];
    for value in domain.simplest(SMALL) {
        if domain.rank(value) >= domain.rank(best[first]) {
            return;
        }
        for end in [domains[second].max, domains[second].min] {
            let mut next = best.clone();
            next[first] = value;
            next[second] = end;
            if fails(&next) {
                *best = next;
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tuo_types::IntKind;

    use super::*;

    const MIN: i128 = i64::MIN as i128;
    const MAX: i128 = i64::MAX as i128;
    const INT: InputDomain = InputDomain::Int {
        kind: IntKind::I64,
        min: MIN,
        max: MAX,
    };

    fn range(min: i128, max: i128) -> InputDomain {
        InputDomain::Int {
            kind: IntKind::I64,
            min,
            max,
        }
    }

    fn all_trees(cases: &Cases<'_>) -> Vec<Vec<Tree>> {
        (0..cases.planned())
            .map(|index| cases.values(index))
            .collect()
    }

    fn all_values(cases: &Cases<'_>) -> Vec<Vec<i128>> {
        all_trees(cases)
            .iter()
            .map(|trees| trees.iter().map(Tree::leaf).collect())
            .collect()
    }

    #[test]
    fn small_domains_are_covered_completely_and_simplest_first() {
        let negative = range(-2, 1);
        let cases = Cases::new(vec![&InputDomain::Bool, &negative], 100, 7);
        assert!(cases.exhaustive());
        assert_eq!(cases.planned(), 8);
        assert_eq!(
            all_values(&cases),
            [
                [0, 0],
                [0, 1],
                [0, -1],
                [0, -2],
                [1, 0],
                [1, 1],
                [1, -1],
                [1, -2]
            ]
        );
        // A range on one side of zero is covered to its far end.
        let positive = range(10, 40);
        let cases = Cases::new(vec![&positive], 100, 7);
        let mut values = all_values(&cases).concat();
        assert_eq!(values.first(), Some(&10));
        values.sort_unstable();
        assert_eq!(values, (10..=40).collect::<Vec<_>>());
    }

    #[test]
    fn cases_start_simple_then_take_the_ends_of_the_range() {
        let cases = Cases::new(vec![&INT, &INT], 100, 1);
        assert!(!cases.exhaustive());
        let all = all_values(&cases);
        assert_eq!(all[0], [0, 0]);
        assert_eq!(all[1], [1, 1]);
        assert_eq!(all[2], [-1, -1]);
        assert_eq!(all[3], [MAX, MAX]);
        assert_eq!(all[4], [MIN, MIN]);
    }

    #[test]
    fn every_value_lies_in_its_domain() {
        for domain in [
            INT,
            range(0, i128::from(u64::MAX)),
            range(-1000, 1000),
            range(500, 70_000),
            range(-90_000, -3),
            range(5, 5),
        ] {
            for seed in 0..50 {
                let cases = Cases::new(vec![&domain, &INT, &domain], 200, seed);
                for values in all_values(&cases) {
                    assert!(
                        integers(&domain).expect("integers").contains(values[0]),
                        "{values:?} for {domain:?}"
                    );
                    assert!((MIN..=MAX).contains(&values[1]), "{values:?}");
                    assert!(
                        integers(&domain).expect("integers").contains(values[2]),
                        "{values:?} for {domain:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn values_spread_over_magnitudes_and_signs() {
        let cases = Cases::new(vec![&INT], 100, spec_seed("a spec", 0, 0));
        let values = all_values(&cases).concat();
        let count = |test: &dyn Fn(i128) -> bool| values.iter().filter(|&&v| test(v)).count();
        assert!(count(&|v| v.abs() < 1000) >= 10, "{values:?}");
        assert!(count(&|v| v.abs() > 1 << 40) >= 20, "{values:?}");
        assert!(count(&|v| v > 0) >= 25, "{values:?}");
        assert!(count(&|v| v < 0) >= 25, "{values:?}");
    }

    #[test]
    fn a_later_input_does_not_disturb_an_earlier_one() {
        let one = Cases::new(vec![&INT], 100, 9);
        let two = Cases::new(vec![&INT, &INT], 100, 9);
        for index in 0..100 {
            assert_eq!(one.values(index)[0], two.values(index)[0]);
        }
    }

    #[test]
    fn the_seed_depends_on_the_name_the_position_and_the_request() {
        let base = spec_seed("a", 0, 0);
        assert_eq!(base, spec_seed("a", 0, 0));
        assert_ne!(base, spec_seed("b", 0, 0));
        assert_ne!(base, spec_seed("a", 1, 0));
        assert_ne!(base, spec_seed("a", 0, 1));
    }

    #[test]
    fn shrinking_stops_when_the_caller_does() {
        let mut runs = 0;
        let best = shrink(
            &[&INT, &INT],
            vec![Tree::Leaf(1 << 60), Tree::Leaf(1 << 59)],
            &mut |values| {
                runs += 1;
                runs <= 20 && values[0].leaf() > 1000
            },
        );
        let first = best[0].leaf();
        assert!(first > 1000 && first < 1 << 60, "{best:?}");
        assert!(runs < 2000, "{runs}");
    }

    /// The declarations the types below use.
    const TYPES: &str = "struct Empty {}\n\
         struct Point { x: Int, y: U8 }\n\
         struct Pair[A, B] { left: A, right: B }\n\
         enum Shape { Line { length: Int, tag: String }, Dot, At { p: Point, on: Bool } }\n";

    /// The domain a spec's `given x: {ty};` lowers to, and the values of
    /// `literals` as a program that names them as written evaluates them.
    fn compiled(ty: &str, literals: &[String]) -> (InputDomain, Vec<Value>) {
        let mut program = format!("{TYPES}spec \"s\" {{ given x: {ty}; then true; }}\n");
        for (index, literal) in literals.iter().enumerate() {
            program.push_str(&format!("fn v{index}() -> {ty} {{ {literal} }}\n"));
        }
        let mut map = tuo_source::SourceMap::new();
        let file = map.intern_file("test.tuo");
        let id = map.add_source(file, program.clone()).expect("interns");
        let lowered = match crate::runner::front_end(&map, &[id]) {
            Ok(lowered) => lowered,
            Err(problems) => panic!("{ty}: {:?}\n{program}", problems[0]),
        };
        let specs = &lowered.specs;
        assert!(specs.skipped.is_empty(), "{ty}: {:?}", specs.skipped);
        let domain = specs.specs[0].assertions[0].inputs[0].domain.clone();
        let interpreter = tuo_mir_interp::Interpreter::new(&specs.program, &lowered.types)
            .expect("the program verifies");
        let values = (0..literals.len())
            .map(|index| {
                interpreter
                    .run(&format!("v{index}"), Vec::new())
                    .unwrap_or_else(|error| panic!("{ty}: {} {error:?}", literals[index]))
            })
            .collect();
        (domain, values)
    }

    #[test]
    fn every_literal_is_the_value_it_was_printed_from() {
        for ty in [
            "Bool",
            "I64",
            "U64",
            "Float",
            "F32",
            "Char",
            "Str",
            "String",
            "Array[Int]",
            "Array[Float]",
            "Array[String]",
            "Array[Shape]",
            "[U8; 3]",
            "[Point; 2]",
            "[[Bool; 2]; 2]",
            "Empty",
            "Point",
            "Pair[Str, Array[Int]]",
            "Shape",
            "Option[Str]",
            "Option[Option[Int]]",
            "Result[Array[Int], Shape]",
        ] {
            let (domain, _) = compiled(ty, &[]);
            let mut trees: Vec<Tree> = all_trees(&Cases::new(vec![&domain], 400, 3)).concat();
            trees.extend(edges(&domain));
            let literals: Vec<String> = trees.iter().map(|t| literal(&domain, t)).collect();
            let (_, values) = compiled(ty, &literals);
            for ((tree, literal), value) in trees.iter().zip(&literals).zip(&values) {
                // `render` tells `-0.0` from `0.0`, which are equal.
                let expected = argument(&domain, tree);
                assert_eq!(value, &expected, "{ty}: {literal}");
                assert_eq!(value.render(), expected.render(), "{ty}: {literal}");
            }
        }
    }

    #[test]
    fn what_is_generated_varies_and_stays_within_bounds() {
        let (text_domain, _) = compiled("Str", &[]);
        let texts: Vec<String> = all_trees(&Cases::new(vec![&text_domain], 100, 5))
            .iter()
            .map(|trees| text(&trees[0]))
            .collect();
        let count = |test: &dyn Fn(&str) -> bool| texts.iter().filter(|t| test(t)).count();
        assert!(texts.iter().all(|t| t.chars().count() <= MAX_LEN));
        assert!(count(&|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit())) >= 5);
        assert!(count(&|t| !t.is_ascii()) >= 5, "{texts:?}");
        assert!(count(&|t| t.len() > 8) >= 10, "{texts:?}");

        let float = InputDomain::Float(FloatKind::F64);
        let floats: Vec<f64> = all_trees(&Cases::new(vec![&float], 300, 5))
            .iter()
            .map(|trees| trees[0].float())
            .collect();
        assert!(floats.iter().all(|f| f.is_finite()));
        let count = |test: &dyn Fn(f64) -> bool| floats.iter().filter(|&&f| test(f)).count();
        assert!(count(&|f| f.fract() == 0.0 && f.abs() < 1e6) >= 50);
        assert!(count(&|f| f.fract() != 0.0 && f.abs() < 1e3) >= 50);
        assert!(count(&|f| f.abs() > 1e100) >= 20);

        // An enum's variants all appear, and its edges lead with each of them.
        let (shape, _) = compiled("Shape", &[]);
        let variant = |tree: &Tree| match tree {
            Tree::Variant(variant, _) => *variant,
            other => panic!("{other:?}"),
        };
        let first: Vec<usize> = edges(&shape).iter().take(3).map(variant).collect();
        assert_eq!(first, [1, 0, 2]);
    }

    #[test]
    fn an_integer_is_often_an_index_into_an_earlier_array() {
        let array = InputDomain::Array(Box::new(INT));
        let cases = Cases::new(vec![&array, &INT], 1000, 2);
        let near = all_trees(&cases)
            .iter()
            .filter(|trees| {
                let len = trees[0].children().len() as i128;
                len > 1 && (len - 1..=len + 1).contains(&trees[1].leaf())
            })
            .count();
        assert!(near >= 30, "{near}");
    }

    #[test]
    fn fixed_shapes_are_covered_completely_when_small() {
        for (ty, expected) in [
            ("[Bool; 3]", 8),
            ("Option[Bool]", 3),
            ("Pair[Bool, Option[Bool]]", 6),
            ("Empty", 1),
        ] {
            let (domain, _) = compiled(ty, &[]);
            let cases = Cases::new(vec![&domain], 100, 0);
            let trees = all_trees(&cases).concat();
            assert!(cases.exhaustive(), "{ty}");
            assert_eq!(trees.len(), expected, "{ty}");
            assert_eq!(trees[0], simplest(&domain), "{ty}");
            for (index, tree) in trees.iter().enumerate() {
                assert!(!trees[..index].contains(tree), "{ty}: {tree:?}");
            }
        }
        // There is always a longer array, so none of these is ever complete.
        for ty in ["Array[Bool]", "Str", "Option[String]"] {
            let (domain, _) = compiled(ty, &[]);
            assert!(
                !Cases::new(vec![&domain], 1_000_000, 0).exhaustive(),
                "{ty}"
            );
        }
    }
}
