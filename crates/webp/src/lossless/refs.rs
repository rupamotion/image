//! Backward references: finding matches among ARGB pixels, choosing the
//! color cache size, and a near-optimal parse under a bit-cost model.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::type_complexity,
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    reason = "style lints relaxed for dense codec arithmetic; positions stay below the pixel count, lengths below 4096"
)]

use rupamotion_image_core::{Effort, Result};

use super::codes::{
    DistanceCodes, Histogram, MAX_LENGTH, Meta, NUM_DISTANCE, NUM_LENGTH, NUM_LITERAL, Symbol,
    cache_size, prefix,
};
use crate::alloc;

/// Farthest distance a copy can reach.
const WINDOW: usize = (1 << 20) - 120;
const HASH_BITS: u32 = 18;
/// The multiplier of the color cache hash.
const CACHE_MULTIPLIER: u32 = 0x1e35_a7bd;
/// Largest color cache, in bits.
pub(crate) const MAX_CACHE_BITS: u8 = 10;

fn hash2(a: u32, b: u32) -> usize {
    let h = a.wrapping_mul(0x9e37_79b1) ^ b.wrapping_mul(CACHE_MULTIPLIER).rotate_left(13);
    (h >> (32 - HASH_BITS)) as usize
}

/// The color cache index of `argb` for a cache of `bits` bits.
pub(crate) fn cache_index(argb: u32, bits: u8) -> usize {
    (argb.wrapping_mul(CACHE_MULTIPLIER) >> (32 - u32::from(bits))) as usize
}

/// One element of a parse in 32 bits, since a parse can hold one per pixel:
/// the distance of a copy in the low 20 bits and its length less one in the
/// high 12, or distance 0 for a single pixel, coded as a literal or through
/// the color cache. The pixel itself is looked up where the step is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Step(u32);

impl Step {
    pub(crate) const LITERAL: Self = Self(0);
    pub(crate) const CACHED: Self = Self(1 << 20);

    /// A copy of `len` pixels (1 to 4096) from `distance` back (1 to [`WINDOW`]).
    const fn copy(len: usize, distance: usize) -> Self {
        Self(((len as u32 - 1) << 20) | distance as u32)
    }

    /// Length and distance, or `None` for a single pixel.
    const fn as_copy(self) -> Option<(usize, usize)> {
        let distance = self.0 & 0xf_ffff;
        if distance == 0 {
            return None;
        }
        Some(((self.0 >> 20) as usize + 1, distance as usize))
    }

    const fn pixels(self) -> usize {
        match self.as_copy() {
            Some((len, _)) => len,
            None => 1,
        }
    }
}

/// An image and the steps that code it.
#[derive(Clone, Copy)]
pub(crate) struct Coding<'a> {
    pub(crate) argb: &'a [u32],
    pub(crate) width: usize,
    pub(crate) codes: &'a DistanceCodes,
    pub(crate) steps: &'a [Step],
    pub(crate) cache_bits: u8,
}

impl Coding<'_> {
    /// The symbols, each with the position it starts at.
    pub(crate) fn symbols(&self) -> impl Iterator<Item = (usize, Symbol)> {
        let mut pos = 0;
        self.steps.iter().map(move |&step| {
            let at = pos;
            pos += step.pixels();
            let symbol = match step.as_copy() {
                Some((len, distance)) => {
                    Symbol::Copy { len: len as u16, code: self.codes.code(distance) }
                }
                None if step == Step::CACHED => {
                    Symbol::Cache(cache_index(self.argb[at], self.cache_bits) as u16)
                }
                None => Symbol::Literal(self.argb[at]),
            };
            (at, symbol)
        })
    }

    pub(crate) fn histogram(&self) -> Histogram {
        let mut h = Histogram::new(self.cache_bits);
        for (_, symbol) in self.symbols() {
            h.add(symbol);
        }
        h
    }
}

/// How many pixels from `i` on equal those `d` back, up to `max`.
fn match_len(argb: &[u32], i: usize, d: usize, max: usize) -> usize {
    let a = &argb[i - d..i - d + max];
    let b = &argb[i..i + max];
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

/// Lengths of the matches at one distance, asked for at ascending positions,
/// so that they need no memory per pixel.
struct Runs {
    distance: usize,
    /// First mismatch at or after the last position asked for.
    end: usize,
}

impl Runs {
    const fn new(distance: usize) -> Self {
        Self { distance, end: 0 }
    }

    /// Length of the match at `i`, up to 4096.
    fn at(&mut self, argb: &[u32], i: usize) -> usize {
        if i < self.distance {
            return 0;
        }
        if self.end <= i {
            self.end = i;
            while self.end < argb.len() && argb[self.end] == argb[self.end - self.distance] {
                self.end += 1;
            }
        }
        (self.end - i).min(MAX_LENGTH)
    }
}

/// The longest match at every position, as a copy step (a literal when none
/// is at least 2 long), preferring the cheaper distance code among equally
/// long ones.
fn find_matches(
    argb: &[u32],
    width: usize,
    chain: usize,
    codes: &DistanceCodes,
) -> Result<Vec<Step>> {
    let n = argb.len();
    let mut matches = alloc::filled(Step::LITERAL, n)?;
    if n < 2 {
        return Ok(matches);
    }
    let mut head = vec![u32::MAX; 1 << HASH_BITS];
    let mut prev = alloc::filled(u32::MAX, n)?;
    let (mut last_len, mut last_dist) = (0_usize, 0_usize);
    for i in 0..n {
        let max = (n - i).min(MAX_LENGTH);
        let (mut best_len, mut best_dist) = (0_usize, 0_usize);
        // A long match continues from the previous pixel: take it as it is.
        if last_len > 64 && i >= last_dist {
            let mut l = last_len - 1;
            if l < max && argb[i + l] == argb[i + l - last_dist] {
                l += 1;
            }
            best_len = l.min(max);
            best_dist = last_dist;
        } else if max >= 2 {
            for d in [1, width] {
                if d <= i {
                    let l = match_len(argb, i, d, max);
                    if l > best_len {
                        best_len = l;
                        best_dist = d;
                    }
                }
            }
            if best_len < max && i + 1 < n {
                let mut candidate = head[hash2(argb[i], argb[i + 1])];
                let mut tries = chain;
                while candidate != u32::MAX && tries > 0 {
                    let pos = candidate as usize;
                    let d = i - pos;
                    if d > WINDOW {
                        break;
                    }
                    tries -= 1;
                    if argb[pos + best_len.min(max - 1)] == argb[i + best_len.min(max - 1)] {
                        let l = match_len(argb, i, d, max);
                        if l > best_len
                            || (l == best_len && l > 0 && codes.code(d) < codes.code(best_dist))
                        {
                            best_len = l;
                            best_dist = d;
                            if l == max {
                                break;
                            }
                        }
                    }
                    candidate = prev[pos];
                }
            }
        }
        if i + 1 < n {
            let h = hash2(argb[i], argb[i + 1]);
            prev[i] = head[h];
            head[h] = i as u32;
        }
        if best_len >= 2 {
            matches[i] = Step::copy(best_len, best_dist);
            (last_len, last_dist) = (best_len, best_dist);
        } else {
            (last_len, last_dist) = (0, 0);
        }
    }
    Ok(matches)
}

/// Bits of each symbol, from the counts of an earlier parse.
struct CostModel {
    alphabets: [Vec<f32>; 5],
    /// Bits of a copy's length, by length.
    lengths: Vec<f32>,
}

impl CostModel {
    fn new(histogram: &Histogram) -> Self {
        let alphabets = histogram.alphabets().map(|counts| {
            let total: u64 = counts.iter().map(|&c| u64::from(c)).sum();
            if total == 0 {
                return vec![0.0; counts.len()];
            }
            let log_total = (total as f64).log2();
            counts
                .iter()
                .map(|&c| {
                    if c == 0 {
                        (log_total + 2.0) as f32
                    } else {
                        (log_total - f64::from(c).log2()) as f32
                    }
                })
                .collect()
        });
        let lengths = (0..=MAX_LENGTH)
            .map(|len| {
                let (p, extra, _) = prefix(len.max(1) as u32);
                alphabets[0][NUM_LITERAL + p] + extra as f32
            })
            .collect();
        Self { alphabets, lengths }
    }

    fn literal(&self, argb: u32) -> f32 {
        self.alphabets[0][((argb >> 8) & 0xff) as usize]
            + self.alphabets[1][((argb >> 16) & 0xff) as usize]
            + self.alphabets[2][(argb & 0xff) as usize]
            + self.alphabets[3][(argb >> 24) as usize]
    }

    fn cache(&self, index: usize) -> f32 {
        self.alphabets[0][NUM_LITERAL + NUM_LENGTH + index]
    }

    /// The cheaper way to code the pixel `argb`, which the cache holds if
    /// `hit`, and its bits.
    fn single(&self, argb: u32, hit: bool, cache_bits: u8) -> (Step, f32) {
        let literal = self.literal(argb);
        if hit {
            let cached = self.cache(cache_index(argb, cache_bits));
            if cached < literal {
                return (Step::CACHED, cached);
            }
        }
        (Step::LITERAL, literal)
    }

    fn length(&self, len: usize) -> f32 {
        self.lengths[len]
    }

    fn distance(&self, code: u32) -> f32 {
        let (p, extra, _) = prefix(code);
        debug_assert!(p < NUM_DISTANCE);
        self.alphabets[4][p] + extra as f32
    }
}

/// Which pixels a cache of `bits` bits holds when they come, filled with
/// every pixel before them, as the decoder fills it: one bit per pixel, none
/// without a cache.
struct CacheHits(Vec<u64>);

impl CacheHits {
    fn new(argb: &[u32], bits: u8) -> Result<Self> {
        if bits == 0 {
            return Ok(Self(Vec::new()));
        }
        let mut cache = vec![0_u32; cache_size(bits)];
        let words = argb.chunks(64).map(|chunk| {
            let mut word = 0;
            for (i, &p) in chunk.iter().enumerate() {
                let slot = &mut cache[cache_index(p, bits)];
                word |= u64::from(*slot == p) << i;
                *slot = p;
            }
            word
        });
        Ok(Self(alloc::collected(words)?))
    }

    fn get(&self, i: usize) -> bool {
        self.0.get(i / 64).is_some_and(|word| (word >> (i % 64)) & 1 != 0)
    }
}

/// Codes every single pixel that `hits` holds through the cache, the others
/// as literals.
fn use_cache(steps: &mut [Step], hits: &CacheHits) {
    let mut pos = 0;
    for step in steps {
        if step.as_copy().is_none() {
            *step = if hits.get(pos) { Step::CACHED } else { Step::LITERAL };
        }
        pos += step.pixels();
    }
}

/// The steps `next` gives from the first pixel to the last. It is asked
/// twice for each, to allocate no more than they need.
fn steps_of(
    n: usize,
    next: impl Fn(&mut [Runs; 2], usize) -> Step,
    width: usize,
) -> Result<Vec<Step>> {
    let walk = |visit: &mut dyn FnMut(Step)| {
        let mut runs = [Runs::new(1), Runs::new(width)];
        let mut i = 0;
        while i < n {
            let step = next(&mut runs, i);
            visit(step);
            i += step.pixels();
        }
    };
    let mut count = 0;
    walk(&mut |_| count += 1);
    let mut steps = alloc::with_capacity(count)?;
    walk(&mut |step| steps.push(step));
    Ok(steps)
}

/// A quick greedy parse: the longest match where it is at least 3.
fn greedy(matches: &[Step], width: usize) -> Result<Vec<Step>> {
    let next = |_: &mut [Runs; 2], i: usize| {
        if matches[i].pixels() >= 3 { matches[i] } else { Step::LITERAL }
    };
    steps_of(matches.len(), next, width)
}

/// Steps for a sub-image: a quick greedy parse.
pub(crate) fn quick_steps(argb: &[u32], width: usize, codes: &DistanceCodes) -> Result<Vec<Step>> {
    greedy(&find_matches(argb, width, 8, codes)?, width)
}

/// Lengths from which a copy's cost changes: every length up to 16, then the
/// last length of each prefix code.
fn length_steps() -> Vec<u16> {
    let mut steps: Vec<u16> = (1..=16).collect();
    for len in 17..MAX_LENGTH {
        if prefix(len as u32).0 != prefix(len as u32 + 1).0 {
            steps.push(len as u16);
        }
    }
    steps.push(MAX_LENGTH as u16);
    steps
}

/// A parse of the main image, the color cache size it uses, and its cost
/// estimated with one group of codes.
pub(crate) struct Parse {
    pub(crate) steps: Vec<Step>,
    pub(crate) cache_bits: u8,
    cost: f64,
}

/// What parsing an image needs, found once: the pixels, matches and distance
/// codes.
pub(crate) struct Parser {
    argb: Vec<u32>,
    width: usize,
    rounds: usize,
    codes: DistanceCodes,
    matches: Vec<Step>,
    lengths: Vec<u16>,
}

impl Parser {
    pub(crate) fn new(argb: Vec<u32>, width: usize, effort: Effort) -> Result<Self> {
        let codes = DistanceCodes::new(width);
        let (chain, rounds) = match effort {
            Effort::Fast => (16, 0),
            Effort::Max => (512, 3),
            _ => (128, 2),
        };
        let matches = find_matches(&argb, width, chain, &codes)?;
        Ok(Self { argb, width, rounds, codes, matches, lengths: length_steps() })
    }

    pub(crate) const fn width(&self) -> usize {
        self.width
    }

    pub(crate) fn height(&self) -> usize {
        self.argb.len() / self.width
    }

    /// The image as `steps` code it.
    fn coding<'a>(&'a self, steps: &'a [Step], cache_bits: u8) -> Coding<'a> {
        Coding { argb: &self.argb, width: self.width, codes: &self.codes, steps, cache_bits }
    }

    /// The image as `parse` codes it.
    pub(crate) fn coded_by<'a>(&'a self, parse: &'a Parse) -> Coding<'a> {
        self.coding(&parse.steps, parse.cache_bits)
    }

    /// The cache size whose estimated cost is lowest for `steps`.
    fn best_cache_bits(&self, steps: &[Step]) -> u8 {
        let sizes: Vec<u8> = (0..=MAX_CACHE_BITS).collect();
        let costs = crate::parallel::map(&sizes, |&bits| {
            let mut cache = vec![0_u32; cache_size(bits)];
            let mut h = Histogram::new(bits);
            for (at, symbol) in self.coding(steps, 0).symbols() {
                let (mut symbol, mut pixels) = (symbol, 1);
                if let Symbol::Copy { len, .. } = symbol {
                    pixels = usize::from(len);
                }
                if bits > 0 {
                    for &p in &self.argb[at..at + pixels] {
                        let index = cache_index(p, bits);
                        if cache[index] == p && matches!(symbol, Symbol::Literal(_)) {
                            symbol = Symbol::Cache(index as u16);
                        }
                        cache[index] = p;
                    }
                }
                h.add(symbol);
            }
            h.cost()
        });
        let mut best = (f64::INFINITY, 0);
        for (cost, bits) in costs.into_iter().zip(sizes) {
            if cost < best.0 {
                best = (cost, bits);
            }
        }
        best.1
    }

    /// The cheapest parse under `models` (the one of each tile given by
    /// `meta`, the first without): a shortest path over every pixel, trying
    /// a literal (or cache hit) and copies from the longest match, the pixel
    /// to the left and the pixel above.
    fn shortest_path(
        &self,
        hits: &CacheHits,
        cache_bits: u8,
        models: &[CostModel],
        meta: Option<&Meta>,
    ) -> Result<Vec<Step>> {
        // A copy reaches at most 4096 ahead, so the costs of the next 8192
        // positions fit a ring; in 64 bits, as large images add up more bits
        // than 32-bit floats count exactly.
        const RING: usize = 2 * MAX_LENGTH;
        let (argb, width) = (self.argb.as_slice(), self.width);
        let n = argb.len();
        let mut cost = vec![f64::INFINITY; RING];
        cost[0] = 0.0;
        // How each position is reached: the step that ends there.
        let mut how = alloc::filled(Step::LITERAL, n + 1)?;
        let dist_costs: Vec<[f32; 2]> = models
            .iter()
            .map(|m| [m.distance(self.codes.code(1)), m.distance(self.codes.code(width))])
            .collect();
        let group = |x: usize, y: usize| meta.map_or(0, |meta| meta.group(x, y, width));
        let mut runs = [Runs::new(1), Runs::new(width)];
        for i in 0..n {
            let g = group(i % width, i / width);
            let (model, dist_cost) = (&models[g], dist_costs[g]);
            let base = std::mem::replace(&mut cost[i % RING], f64::INFINITY);
            let (step, bits) = model.single(argb[i], hits.get(i), cache_bits);
            let next = &mut cost[(i + 1) % RING];
            if base + f64::from(bits) < *next {
                *next = base + f64::from(bits);
                how[i + 1] = step;
            }
            // The longest match, unless it is one of the other two.
            let longest = self.matches[i].as_copy().filter(|&(_, d)| d != 1 && d != width);
            let left = runs[0].at(argb, i);
            let up = if width == 1 { 0 } else { runs[1].at(argb, i) };
            let candidates = [
                longest.map(|(len, d)| (len, d, model.distance(self.codes.code(d)))),
                (left > 0).then_some((left, 1, dist_cost[0])),
                (up > 0).then_some((up, width, dist_cost[1])),
            ];
            for (max, d, dist_bits) in candidates.into_iter().flatten() {
                let start = base + f64::from(dist_bits);
                for &len in &self.lengths {
                    let len = usize::from(len).min(max);
                    let c = start + f64::from(model.length(len));
                    let slot = &mut cost[(i + len) % RING];
                    if c < *slot {
                        *slot = c;
                        how[i + len] = Step::copy(len, d);
                    }
                    if len == max {
                        break;
                    }
                }
            }
        }
        // Walk back from the end, gathering the path at the end of `how`: a
        // step covers at least one pixel, so writing never overtakes reading.
        let (mut from, mut to) = (n, n + 1);
        while from > 0 {
            let step = how[from];
            to -= 1;
            how[to] = step;
            from -= step.pixels();
        }
        let len = n + 1 - to;
        if len < n / 2 {
            return alloc::copied(&how[to..]);
        }
        how.copy_within(to.., 0);
        how.truncate(len);
        Ok(how)
    }

    /// Rounds of shortest paths from `steps`, each under the costs of the
    /// previous round's symbols, with a cache of `cache_bits`.
    fn improve(&self, mut steps: Vec<Step>, cache_bits: u8) -> Result<Parse> {
        let hits = CacheHits::new(&self.argb, cache_bits)?;
        use_cache(&mut steps, &hits);
        let mut histogram = self.coding(&steps, cache_bits).histogram();
        let mut cost = histogram.cost();
        for _ in 0..self.rounds {
            let model = CostModel::new(&histogram);
            let next = self.shortest_path(&hits, cache_bits, &[model], None)?;
            histogram = self.coding(&next, cache_bits).histogram();
            let next_cost = histogram.cost();
            if next_cost >= cost {
                break;
            }
            cost = next_cost;
            steps = next;
        }
        Ok(Parse { steps, cache_bits, cost })
    }

    /// The parse of the main image: from a greedy parse, with the cache size
    /// that suits it, then rounds of shortest paths.
    pub(crate) fn parse(&self) -> Result<Parse> {
        let steps = greedy(&self.matches, self.width)?;
        let cache_bits = self.best_cache_bits(&steps);
        self.improve(steps, cache_bits)
    }

    /// A parse started from runs only (where long-distance copies mislead
    /// the cost model: noise, dithering), when estimated cheaper than `first`.
    pub(crate) fn reparse_runs(&self, first: &Parse) -> Result<Option<Parse>> {
        if self.rounds == 0 {
            return Ok(None);
        }
        let steps = self.runs_only()?;
        let cache_bits = self.best_cache_bits(&steps);
        let parse = self.improve(steps, cache_bits)?;
        Ok((parse.cost < first.cost).then_some(parse))
    }

    /// `parse` again without a color cache, if it has one: the estimate sees
    /// one group of codes, and with codes per tile the cache gains less.
    pub(crate) fn without_cache(&self, parse: &Parse) -> Result<Option<Parse>> {
        if self.rounds == 0 || parse.cache_bits == 0 {
            return Ok(None);
        }
        self.improve(alloc::copied(&parse.steps)?, 0).map(Some)
    }

    /// A parse that copies only runs of the pixel to the left or above,
    /// where at least 3 long, as libwebp's RLE parse.
    fn runs_only(&self) -> Result<Vec<Step>> {
        let next = |runs: &mut [Runs; 2], i: usize| {
            let (left, up) = (runs[0].at(&self.argb, i), runs[1].at(&self.argb, i));
            let (len, d) = if up > left { (up, self.width) } else { (left, 1) };
            if len >= 3 { Step::copy(len, d) } else { Step::LITERAL }
        };
        steps_of(self.argb.len(), next, self.width)
    }

    /// `parse` again under the costs of each tile's group of codes in
    /// `meta`: literals get cheaper where the codes fit them, so fewer short
    /// copies pay.
    pub(crate) fn reparse(&self, parse: &Parse, meta: &Meta) -> Result<Option<Parse>> {
        if self.rounds == 0 {
            return Ok(None);
        }
        let histograms = self.coded_by(parse).group_histograms(meta);
        let models: Vec<CostModel> = histograms.iter().map(CostModel::new).collect();
        let hits = CacheHits::new(&self.argb, parse.cache_bits)?;
        let steps = self.shortest_path(&hits, parse.cache_bits, &models, Some(meta))?;
        Ok(Some(Parse { steps, cache_bits: parse.cache_bits, cost: parse.cost }))
    }
}

#[cfg(test)]
mod tests {
    use super::{CacheHits, Coding, CostModel, Parser, Runs, Step};
    use crate::lossless::codes::{DistanceCodes, Histogram, Symbol};
    use crate::tests::noise;
    use rupamotion_image_core::Effort;

    /// Expands symbols back into pixels, as a decoder would.
    fn expand(coding: &Coding<'_>) -> Vec<u32> {
        let mut out: Vec<u32> = Vec::new();
        let bits = coding.cache_bits;
        let mut cache = vec![0_u32; if bits == 0 { 0 } else { 1 << bits }];
        for (start, s) in coding.symbols() {
            assert_eq!(start, out.len());
            match s {
                Symbol::Literal(p) => out.push(p),
                Symbol::Cache(i) => out.push(cache[usize::from(i)]),
                Symbol::Copy { len, code } => {
                    let d = DistanceCodes::distance(coding.width, code);
                    for _ in 0..len {
                        out.push(out[out.len() - d]);
                    }
                }
            }
            if bits > 0 {
                for &p in &out[start..] {
                    cache[super::cache_index(p, bits)] = p;
                }
            }
        }
        out
    }

    #[test]
    fn parses_reproduce_the_pixels() {
        let width = 37;
        let mut seed = 7_u32;
        let pixels: Vec<u32> = (0..width * 29)
            .map(|i| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let x = (i % width) as u32;
                if (seed >> 16).is_multiple_of(5) {
                    seed
                } else {
                    0xff00_0000 | (x / 4 * 0x01_0203)
                }
            })
            .collect();
        for effort in [Effort::Fast, Effort::Default, Effort::Max] {
            let parser = Parser::new(pixels.clone(), width, effort).unwrap();
            let first = parser.parse().unwrap();
            assert_eq!(expand(&parser.coded_by(&first)), pixels, "{effort:?}");
            let more =
                [parser.reparse_runs(&first).unwrap(), parser.without_cache(&first).unwrap()];
            for parse in more.iter().flatten() {
                assert_eq!(expand(&parser.coded_by(parse)), pixels, "{effort:?}");
            }
        }
    }

    #[test]
    fn steps_hold_the_longest_copies() {
        for (len, distance) in [(1, 1), (4096, super::WINDOW), (2, 16_384)] {
            assert_eq!(Step::copy(len, distance).as_copy(), Some((len, distance)));
        }
        assert_eq!(Step::LITERAL.as_copy(), None);
        assert_eq!((Step::CACHED.as_copy(), Step::CACHED.pixels()), (None, 1));
    }

    #[test]
    fn runs_match_a_search_at_every_position() {
        let pixels: Vec<u32> = (0..5000).map(|i| u32::from(i % 700 < 3)).collect();
        for distance in [1, 7, 700] {
            let mut runs = Runs::new(distance);
            for i in 0..pixels.len() {
                let expected = if i < distance {
                    0
                } else {
                    super::match_len(&pixels, i, distance, (pixels.len() - i).min(4096))
                };
                assert_eq!(runs.at(&pixels, i), expected, "{distance} {i}");
            }
        }
    }

    #[test]
    fn costs_stay_exact_in_large_images() {
        // Two megabytes of literals, then pixels where choices differ by
        // single bits: 32-bit floats cannot tell them apart there.
        let head: Vec<u32> = noise(560_000, 3).collect();
        let tail: Vec<u32> =
            noise(3000, 4).zip(0_u32..).map(|(n, i)| i / 3 % 5 + n % 2 * 0x0101).collect();
        let path = |argb: Vec<u32>| {
            let parser = Parser::new(argb, 500, Effort::Default).unwrap();
            let mut histogram = Histogram::new(0);
            for &n in &head[..50_000] {
                histogram.add(Symbol::Literal(n));
                histogram.add(Symbol::Copy { len: (n % 40 + 1) as u16, code: n % 3000 + 1 });
            }
            let hits = CacheHits::new(&[], 0).unwrap();
            let models = [CostModel::new(&histogram)];
            parser.shortest_path(&hits, 0, &models, None).unwrap()
        };
        let alone = path(tail.clone());
        let after = path([head.clone(), tail].concat());
        // A copy may start within the first pixels only without the head.
        let same = |steps: &[Step]| steps[steps.len() - alone.len() / 2..].to_vec();
        assert_eq!(same(&after), same(&alone));
    }

    #[test]
    fn cache_hits_are_seen_as_the_decoder_sees_them() {
        // An empty cache holds zeros.
        let hits = CacheHits::new(&[0, 5, 0, 5, 5], 3).unwrap();
        assert_eq!([0, 1, 4].map(|i| hits.get(i)), [true, false, true]);
        assert!(!CacheHits::new(&[0, 5], 0).unwrap().get(0));
    }
}
