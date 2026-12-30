//! Generated spec inputs: which values to try, and how to shrink a failure.
//!
//! A `given` without a value stands for every value of its type (ADR-0053).
//! This module picks the values. It knows nothing of specs or the
//! interpreter: it works on [`Domain`]s of integers, a `Bool` being the
//! integers 0 and 1, and the [`runner`](crate::runner) turns those into
//! arguments.
//!
//! Everything here is a pure function of the seed, so a spec tries the same
//! inputs on every run and every machine.

use tuo_mir::{InputDomain, SpecInput};
use tuo_mir_interp::Value;

/// The inclusive range one input is drawn from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Domain {
    min: i128,
    max: i128,
}

impl Domain {
    pub(crate) fn of(input: &SpecInput) -> Self {
        match input.domain {
            InputDomain::Bool => Self { min: 0, max: 1 },
            InputDomain::Int { min, max, .. } => Self { min, max },
        }
    }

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

/// The argument for `input` holding `value`.
pub(crate) fn argument(input: &SpecInput, value: i128) -> Value {
    match input.domain {
        InputDomain::Bool => Value::Bool(value != 0),
        InputDomain::Int { kind, .. } => Value::Int(value, kind),
    }
}

/// `value` as a tuonelang literal of `input`'s type.
pub(crate) fn literal(input: &SpecInput, value: i128) -> String {
    match input.domain {
        InputDomain::Bool => (value != 0).to_string(),
        InputDomain::Int { .. } => value.to_string(),
    }
}

/// The inputs one spec tries, in order.
pub(crate) struct Cases {
    domains: Vec<Domain>,
    seed: u64,
    planned: u32,
    /// Every combination, when there are no more of them than cases asked for.
    all: Option<Vec<Vec<i128>>>,
}

impl Cases {
    /// `count` cases (at least one) over `domains`, or every combination of
    /// their values if that is no more.
    pub(crate) fn new(domains: Vec<Domain>, count: u32, seed: u64) -> Self {
        let count = count.max(1);
        let combinations = domains
            .iter()
            .try_fold(1_u128, |product, domain| product.checked_mul(domain.size()));
        let all = combinations
            .filter(|&combinations| combinations <= u128::from(count))
            .map(|_| every_combination(&domains));
        let planned = all.as_ref().map_or(count, |all| {
            u32::try_from(all.len()).unwrap_or(count).min(count)
        });
        Self {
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
    /// through the edges of every range together. The rest draw each input on
    /// its own. An input's draw depends only on the seed, the case and its
    /// position, so a `given` added after it does not disturb it.
    pub(crate) fn values(&self, index: u32) -> Vec<i128> {
        if let Some(all) = &self.all {
            return all.get(index as usize).cloned().unwrap_or_default();
        }
        let edges: Vec<Vec<i128>> = self.domains.iter().map(|domain| domain.edges()).collect();
        let walk = edges.iter().map(Vec::len).max().unwrap_or(0);
        if (index as usize) < walk {
            return edges
                .iter()
                .map(|edges| edges[index as usize % edges.len()])
                .collect();
        }
        let mut values: Vec<i128> = Vec::with_capacity(self.domains.len());
        for (position, (&domain, edges)) in self.domains.iter().zip(&edges).enumerate() {
            let stream = mix(self.seed ^ mix(u64::from(index) << 32 | position as u64));
            let value = draw(domain, edges, &values, &mut Random(stream));
            values.push(value);
        }
        values
    }
}

/// Every combination of the domains' values, simplest first.
fn every_combination(domains: &[Domain]) -> Vec<Vec<i128>> {
    let mut all = vec![Vec::new()];
    for domain in domains {
        let size = usize::try_from(domain.size()).unwrap_or(usize::MAX);
        // `simplest` walks outwards, so it needs steps for the longer side.
        let values = domain.simplest(size);
        all = all
            .into_iter()
            .flat_map(|prefix: Vec<i128>| {
                values.iter().map(move |&value| {
                    let mut next = prefix.clone();
                    next.push(value);
                    next
                })
            })
            .collect();
    }
    all
}

/// Draw one value. A quarter are edges and an eighth sit at or beside an
/// earlier input, since equal and adjacent inputs are where comparisons go
/// wrong. A quarter are uniform, and the rest are spread evenly over
/// magnitudes: uniform 64-bit integers are almost all enormous.
fn draw(domain: Domain, edges: &[i128], earlier: &[i128], random: &mut Random) -> i128 {
    match random.below(8) {
        0 | 1 => edges[index(random.below(edges.len() as u128))],
        2 if !earlier.is_empty() => {
            let near = earlier[index(random.below(earlier.len() as u128))];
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
/// "Simpler" is lexicographic: the first input as near zero as it can be, then
/// the second, and so on. Every accepted step makes the inputs simpler in that
/// order, so the search ends.
pub(crate) fn shrink(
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
    use super::*;

    const INT: Domain = Domain {
        min: i64::MIN as i128,
        max: i64::MAX as i128,
    };

    fn range(min: i128, max: i128) -> Domain {
        Domain { min, max }
    }

    fn all_values(cases: &Cases) -> Vec<Vec<i128>> {
        (0..cases.planned())
            .map(|index| cases.values(index))
            .collect()
    }

    #[test]
    fn small_domains_are_covered_completely_and_simplest_first() {
        let cases = Cases::new(vec![range(0, 1), range(-2, 1)], 100, 7);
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
        let cases = Cases::new(vec![range(10, 40)], 100, 7);
        let mut values = all_values(&cases).concat();
        assert_eq!(values.first(), Some(&10));
        values.sort_unstable();
        assert_eq!(values, (10..=40).collect::<Vec<_>>());
    }

    #[test]
    fn cases_start_simple_then_take_the_ends_of_the_range() {
        let cases = Cases::new(vec![INT, INT], 100, 1);
        assert!(!cases.exhaustive());
        let all = all_values(&cases);
        assert_eq!(all[0], [0, 0]);
        assert_eq!(all[1], [1, 1]);
        assert_eq!(all[2], [-1, -1]);
        assert_eq!(all[3], [INT.max, INT.max]);
        assert_eq!(all[4], [INT.min, INT.min]);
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
                let cases = Cases::new(vec![domain, INT, domain], 200, seed);
                for values in all_values(&cases) {
                    assert!(domain.contains(values[0]), "{values:?} for {domain:?}");
                    assert!(INT.contains(values[1]), "{values:?}");
                    assert!(domain.contains(values[2]), "{values:?} for {domain:?}");
                }
            }
        }
    }

    #[test]
    fn values_spread_over_magnitudes_and_signs() {
        let cases = Cases::new(vec![INT], 100, spec_seed("a spec", 0, 0));
        let values = all_values(&cases).concat();
        let count = |test: &dyn Fn(i128) -> bool| values.iter().filter(|&&v| test(v)).count();
        assert!(count(&|v| v.abs() < 1000) >= 10, "{values:?}");
        assert!(count(&|v| v.abs() > 1 << 40) >= 20, "{values:?}");
        assert!(count(&|v| v > 0) >= 25, "{values:?}");
        assert!(count(&|v| v < 0) >= 25, "{values:?}");
    }

    #[test]
    fn a_later_input_does_not_disturb_an_earlier_one() {
        let one = Cases::new(vec![INT], 100, 9);
        let two = Cases::new(vec![INT, INT], 100, 9);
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
        let best = shrink(&[INT, INT], vec![1 << 60, 1 << 59], &mut |values| {
            runs += 1;
            runs <= 20 && values[0] > 1000
        });
        assert!(best[0] > 1000 && best[0] < 1 << 60, "{best:?}");
        assert!(runs < 2000, "{runs}");
    }
}
