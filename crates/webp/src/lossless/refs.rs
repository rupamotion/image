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

use rupamotion_image_core::Effort;

use super::codes::{
    DistanceCodes, Histogram, MAX_LENGTH, Meta, NUM_DISTANCE, NUM_LENGTH, NUM_LITERAL, Symbol,
    cache_size, prefix,
};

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

/// How many pixels from `i` on equal those `d` back, up to `max`.
fn match_len(argb: &[u32], i: usize, d: usize, max: usize) -> usize {
    let a = &argb[i - d..i - d + max];
    let b = &argb[i..i + max];
    a.iter().zip(b).take_while(|(x, y)| x == y).count()
}

/// Length of the match at distance `d` from every position, up to 4096.
fn runs_at(argb: &[u32], d: usize) -> Vec<u16> {
    let n = argb.len();
    let mut runs = vec![0_u16; n];
    for i in (d..n).rev() {
        if argb[i] == argb[i - d] {
            let next = runs.get(i + 1).copied().unwrap_or(0);
            runs[i] = (next + 1).min(MAX_LENGTH as u16);
        }
    }
    runs
}

/// The longest match at every position (length 0 when none of at least 2),
/// preferring the cheaper distance code among equally long ones.
struct Matches {
    len: Vec<u16>,
    dist: Vec<u32>,
}

fn find_matches(argb: &[u32], width: usize, chain: usize, codes: &DistanceCodes) -> Matches {
    let n = argb.len();
    let mut len = vec![0_u16; n];
    let mut dist = vec![0_u32; n];
    if n < 2 {
        return Matches { len, dist };
    }
    let mut head = vec![u32::MAX; 1 << HASH_BITS];
    let mut prev = vec![u32::MAX; n];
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
            len[i] = best_len as u16;
            dist[i] = best_dist as u32;
            (last_len, last_dist) = (best_len, best_dist);
        } else {
            (last_len, last_dist) = (0, 0);
        }
    }
    Matches { len, dist }
}

/// Bits of each symbol, from the counts of an earlier parse.
struct CostModel {
    alphabets: [Vec<f32>; 5],
    /// Bits of a copy's length, by length.
    lengths: Vec<f32>,
}

impl CostModel {
    fn new(histogram: &Histogram) -> Self {
        let alphabets = histogram.counts.each_ref().map(|counts| {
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

    fn length(&self, len: usize) -> f32 {
        self.lengths[len]
    }

    fn distance(&self, code: u32) -> f32 {
        let (p, extra, _) = prefix(code);
        debug_assert!(p < NUM_DISTANCE);
        self.alphabets[4][p] + extra as f32
    }
}

/// The cache index of every pixel found in a cache of `bits` bits, filled
/// with every pixel before it, as the decoder fills it.
fn cache_hits(argb: &[u32], bits: u8) -> Vec<u16> {
    const MISS: u16 = u16::MAX;
    if bits == 0 {
        return vec![MISS; argb.len()];
    }
    let mut cache = vec![0_u32; cache_size(bits)];
    argb.iter()
        .map(|&p| {
            let index = cache_index(p, bits);
            let hit = cache[index] == p;
            cache[index] = p;
            if hit { index as u16 } else { MISS }
        })
        .collect()
}

/// Symbols with every literal that the cache holds written as a cache hit.
fn with_cache(symbols: &[Symbol], argb: &[u32], hits: &[u16]) -> Vec<Symbol> {
    let mut pos = 0;
    symbols
        .iter()
        .map(|&s| {
            let out = match s {
                Symbol::Literal(_) if hits[pos] != u16::MAX => Symbol::Cache(hits[pos]),
                Symbol::Cache(_) => Symbol::Literal(argb[pos]),
                other => other,
            };
            pos += s.pixels();
            out
        })
        .collect()
}

/// Symbols with every cache hit written as the literal it stands for.
fn without_cache(symbols: &[Symbol], argb: &[u32]) -> Vec<Symbol> {
    let mut pos = 0;
    symbols
        .iter()
        .map(|&s| {
            let out = match s {
                Symbol::Cache(_) => Symbol::Literal(argb[pos]),
                other => other,
            };
            pos += s.pixels();
            out
        })
        .collect()
}

fn histogram(symbols: &[Symbol], cache_bits: u8) -> Histogram {
    let mut h = Histogram::new(cache_bits);
    for &s in symbols {
        h.add(s);
    }
    h
}

/// A quick greedy parse: the longest match where it is at least `min_len`.
fn greedy(argb: &[u32], matches: &Matches, codes: &DistanceCodes, min_len: usize) -> Vec<Symbol> {
    let mut symbols = Vec::new();
    let mut i = 0;
    while i < argb.len() {
        let len = usize::from(matches.len[i]);
        if len >= min_len {
            symbols
                .push(Symbol::Copy { len: len as u16, code: codes.code(matches.dist[i] as usize) });
            i += len;
        } else {
            symbols.push(Symbol::Literal(argb[i]));
            i += 1;
        }
    }
    symbols
}

/// Symbols for a sub-image: a quick greedy parse.
pub(crate) fn quick_symbols(argb: &[u32], width: usize) -> Vec<Symbol> {
    let codes = DistanceCodes::new(width);
    let matches = find_matches(argb, width, 8, &codes);
    greedy(argb, &matches, &codes, 3)
}

/// The cache size whose estimated cost is lowest for `symbols`.
fn best_cache_bits(symbols: &[Symbol], argb: &[u32], max_bits: u8) -> u8 {
    let mut best = (histogram(symbols, 0).cost(), 0);
    for bits in 1..=max_bits {
        let hits = cache_hits(argb, bits);
        let cost = histogram(&with_cache(symbols, argb, &hits), bits).cost();
        if cost < best.0 {
            best = (cost, bits);
        }
    }
    best.1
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

/// The cheapest parse under `models` (the one of each pixel given by `group`):
/// a shortest path over every pixel,
/// trying a literal (or cache hit) and copies from the longest match, the
/// pixel to the left and the pixel above.
fn shortest_path(
    argb: &[u32],
    width: usize,
    matches: &Matches,
    runs: [&[u16]; 2],
    hits: &[u16],
    models: &[CostModel],
    group: &dyn Fn(usize) -> usize,
    codes: &DistanceCodes,
    steps: &[u16],
) -> Vec<Symbol> {
    let n = argb.len();
    let mut cost = vec![f32::INFINITY; n + 1];
    // How each position is reached: copy length (0 for one pixel) and distance.
    let mut how = vec![(0_u16, 0_u32); n + 1];
    cost[0] = 0.0;
    let dist_costs: Vec<[f32; 2]> =
        models.iter().map(|m| [m.distance(codes.code(1)), m.distance(codes.code(width))]).collect();
    for i in 0..n {
        let g = group(i);
        let (model, dist_cost) = (&models[g], dist_costs[g]);
        let base = cost[i];
        let mut single = model.literal(argb[i]);
        if hits[i] != u16::MAX {
            single = single.min(model.cache(usize::from(hits[i])));
        }
        if base + single < cost[i + 1] {
            cost[i + 1] = base + single;
            how[i + 1] = (0, 0);
        }
        let candidates = [
            (usize::from(matches.len[i]), matches.dist[i] as usize, None),
            (usize::from(runs[0][i]), 1, Some(dist_cost[0])),
            (usize::from(runs[1].get(i).copied().unwrap_or(0)), width, Some(dist_cost[1])),
        ];
        for (k, &(max, d, known)) in candidates.iter().enumerate() {
            if max == 0 || d == 0 {
                continue;
            }
            // The longest match may be one of the other two.
            if k == 0 && (d == 1 || d == width) {
                continue;
            }
            if k == 2 && width == 1 {
                continue;
            }
            let dc = known.unwrap_or_else(|| model.distance(codes.code(d)));
            let start = base + dc;
            for &step in steps {
                let len = usize::from(step).min(max);
                let c = start + model.length(len);
                if c < cost[i + len] {
                    cost[i + len] = c;
                    how[i + len] = (len as u16, d as u32);
                }
                if len == max {
                    break;
                }
            }
        }
    }
    // Walk back from the end.
    let mut reversed = Vec::new();
    let mut j = n;
    while j > 0 {
        let (len, d) = how[j];
        if len == 0 {
            let i = j - 1;
            let model = &models[group(i)];
            let literal = model.literal(argb[i]);
            if hits[i] != u16::MAX && model.cache(usize::from(hits[i])) < literal {
                reversed.push(Symbol::Cache(hits[i]));
            } else {
                reversed.push(Symbol::Literal(argb[i]));
            }
            j -= 1;
        } else {
            reversed.push(Symbol::Copy { len, code: codes.code(d as usize) });
            j -= usize::from(len);
        }
    }
    reversed.reverse();
    reversed
}

/// A parse of the main image, the color cache size it uses, and its cost
/// estimated with one group of codes.
pub(crate) struct Parse {
    pub(crate) symbols: Vec<Symbol>,
    pub(crate) cache_bits: u8,
    cost: f64,
}

/// A parse that copies only runs of the pixel to the left or above, where at
/// least 3 long: for images where long-distance copies mislead the cost
/// model (noise, dithering), as libwebp's RLE parse.
fn runs_only(argb: &[u32], width: usize, runs: [&[u16]; 2], codes: &DistanceCodes) -> Vec<Symbol> {
    let mut symbols = Vec::new();
    let mut i = 0;
    while i < argb.len() {
        let (left, up) = (usize::from(runs[0][i]), usize::from(runs[1][i]));
        let (len, d) = if up > left && width < argb.len() { (up, width) } else { (left, 1) };
        if len >= 3 {
            symbols.push(Symbol::Copy { len: len as u16, code: codes.code(d) });
            i += len;
        } else {
            symbols.push(Symbol::Literal(argb[i]));
            i += 1;
        }
    }
    symbols
}

/// What parsing an image needs, found once: the pixels, matches, runs and
/// distance codes.
pub(crate) struct Parser {
    argb: Vec<u32>,
    width: usize,
    rounds: usize,
    codes: DistanceCodes,
    matches: Matches,
    runs_left: Vec<u16>,
    runs_up: Vec<u16>,
    steps: Vec<u16>,
}

impl Parser {
    pub(crate) fn new(argb: Vec<u32>, width: usize, effort: Effort) -> Self {
        let codes = DistanceCodes::new(width);
        let (chain, rounds) = match effort {
            Effort::Fast => (16, 0),
            Effort::Max => (512, 3),
            _ => (128, 2),
        };
        let matches = find_matches(&argb, width, chain, &codes);
        let (runs_left, runs_up) = if rounds == 0 {
            (Vec::new(), Vec::new())
        } else {
            let up = if width < argb.len() { runs_at(&argb, width) } else { vec![0; argb.len()] };
            (runs_at(&argb, 1), up)
        };
        Self { argb, width, rounds, codes, matches, runs_left, runs_up, steps: length_steps() }
    }

    /// The pixels being parsed.
    pub(crate) fn pixels(&self) -> &[u32] {
        &self.argb
    }

    pub(crate) const fn width(&self) -> usize {
        self.width
    }

    fn shortest_path(
        &self,
        hits: &[u16],
        models: &[CostModel],
        group: &dyn Fn(usize) -> usize,
    ) -> Vec<Symbol> {
        shortest_path(
            &self.argb,
            self.width,
            &self.matches,
            [&self.runs_left, &self.runs_up],
            hits,
            models,
            group,
            &self.codes,
            &self.steps,
        )
    }

    /// Rounds of shortest paths from `start`, each under the costs of the
    /// previous round's symbols, with a cache of `cache_bits`.
    fn improve(&self, start: &[Symbol], cache_bits: u8) -> Parse {
        let hits = cache_hits(&self.argb, cache_bits);
        let mut symbols = with_cache(start, &self.argb, &hits);
        let mut cost = histogram(&symbols, cache_bits).cost();
        for _ in 0..self.rounds {
            let model = CostModel::new(&histogram(&symbols, cache_bits));
            let next = self.shortest_path(&hits, &[model], &|_| 0);
            let next_cost = histogram(&next, cache_bits).cost();
            if next_cost >= cost {
                break;
            }
            cost = next_cost;
            symbols = next;
        }
        Parse { symbols, cache_bits, cost }
    }

    /// The parse of the main image: from a greedy parse, with the cache size
    /// that suits it, then rounds of shortest paths.
    pub(crate) fn parse(&self) -> Parse {
        let greedy_symbols = greedy(&self.argb, &self.matches, &self.codes, 3);
        let cache_bits = best_cache_bits(&greedy_symbols, &self.argb, MAX_CACHE_BITS);
        if self.rounds == 0 {
            let hits = cache_hits(&self.argb, cache_bits);
            let symbols = with_cache(&greedy_symbols, &self.argb, &hits);
            return Parse { symbols, cache_bits, cost: 0.0 };
        }
        self.improve(&greedy_symbols, cache_bits)
    }

    /// More parses worth coding after `first`: rounds started from runs only
    /// instead (where long-distance copies mislead the cost model: noise,
    /// dithering) when estimated cheaper, and the cheaper of the two without
    /// a color cache, since the estimate sees one group of codes and with
    /// codes per tile the cache gains less.
    pub(crate) fn more(&self, first: &Parse) -> Vec<Parse> {
        if self.rounds == 0 {
            return Vec::new();
        }
        let runs = [self.runs_left.as_slice(), self.runs_up.as_slice()];
        let seed = runs_only(&self.argb, self.width, runs, &self.codes);
        let from_runs = self.improve(&seed, best_cache_bits(&seed, &self.argb, MAX_CACHE_BITS));
        let use_runs = from_runs.cost < first.cost;
        let cheaper = if use_runs { &from_runs } else { first };
        let without = (cheaper.cache_bits > 0)
            .then(|| self.improve(&without_cache(&cheaper.symbols, &self.argb), 0));
        let mut out = Vec::new();
        if use_runs {
            out.push(from_runs);
        }
        out.extend(without);
        out
    }

    /// `parse` again under the costs of each tile's group of codes in
    /// `meta`: literals get cheaper where the codes fit them, so fewer short
    /// copies pay.
    pub(crate) fn reparse(&self, parse: &Parse, meta: &Meta) -> Option<Parse> {
        if self.rounds == 0 {
            return None;
        }
        let tiles_w = self.width.div_ceil(1 << meta.bits);
        let group = |i: usize| {
            let (x, y) = (i % self.width, i / self.width);
            usize::from(meta.tiles[(y >> meta.bits) * tiles_w + (x >> meta.bits)])
        };
        let groups = usize::from(meta.tiles.iter().copied().max().unwrap_or(0)) + 1;
        let mut histograms = vec![Histogram::new(parse.cache_bits); groups];
        let mut pos = 0;
        for &s in &parse.symbols {
            histograms[group(pos)].add(s);
            pos += s.pixels();
        }
        let models: Vec<CostModel> = histograms.iter().map(CostModel::new).collect();
        let hits = cache_hits(&self.argb, parse.cache_bits);
        let symbols = self.shortest_path(&hits, &models, &group);
        Some(Parse { symbols, cache_bits: parse.cache_bits, cost: parse.cost })
    }
}

#[cfg(test)]
mod tests {
    use super::{Parser, cache_hits};
    use crate::lossless::codes::{DistanceCodes, Symbol};
    use rupamotion_image_core::Effort;

    /// Expands symbols back into pixels, as a decoder would.
    pub(crate) fn expand(symbols: &[Symbol], width: usize, cache_bits: u8) -> Vec<u32> {
        let mut out: Vec<u32> = Vec::new();
        let mut cache = vec![0_u32; if cache_bits == 0 { 0 } else { 1 << cache_bits }];
        for &s in symbols {
            let start = out.len();
            match s {
                Symbol::Literal(p) => out.push(p),
                Symbol::Cache(i) => out.push(cache[usize::from(i)]),
                Symbol::Copy { len, code } => {
                    let d = DistanceCodes::distance(width, code);
                    for _ in 0..len {
                        out.push(out[out.len() - d]);
                    }
                }
            }
            if cache_bits > 0 {
                for &p in &out[start..] {
                    cache[super::cache_index(p, cache_bits)] = p;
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
            let parser = Parser::new(pixels.clone(), width, effort);
            let first = parser.parse();
            let more = parser.more(&first);
            for parsed in std::iter::once(&first).chain(&more) {
                assert_eq!(expand(&parsed.symbols, width, parsed.cache_bits), pixels, "{effort:?}");
            }
        }
        assert_eq!(cache_hits(&[0, 5, 0], 3)[0], cache_hits(&[0], 3)[0]);
    }
}
