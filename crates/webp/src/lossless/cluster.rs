//! Meta prefix codes: one histogram per tile of the image, clustered into
//! the groups of codes that cost least overall.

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
    reason = "style lints relaxed for dense codec arithmetic; tile and cluster indexes stay below their counts"
)]

use std::ops::Range;

use super::codes::{AlphabetStats, Cost, Histogram, Meta, nlog2n};
use super::refs::Coding;
use crate::parallel;

/// At most this many tiles get their own histogram; coarser tiles above it.
const MAX_TILES: usize = 2600;
/// Clusters at which merging random pairs stops.
const GREEDY_CLUSTERS: usize = 48;
/// Clusters left for the merging that compares every pair (fewer made mosaics
/// of many palettes larger).
const EXHAUSTIVE: usize = 512;
/// How many clusters of similar color each is compared with above that.
const NEAR: usize = 16;
/// The lighter weight of the estimated cost of codes' headers in the final
/// merging (measured on our corpus).
const LIGHT_HEADER_WEIGHT: f64 = 0.6;
/// Most rounds of remapping tiles to clusters and clusters to their tiles.
const REMAP_ROUNDS: usize = 10;

/// Tile size bits of at least `bits` that keep the tile count bounded.
pub(crate) fn tile_bits(width: usize, height: usize, bits: u8) -> u8 {
    let mut bits = bits.clamp(2, 9);
    while bits < 9 && width.div_ceil(1 << bits) * height.div_ceil(1 << bits) > MAX_TILES {
        bits += 1;
    }
    bits
}

/// The used symbols of a histogram and their counts: tiles use few of the up
/// to 2100 symbols. Built so that the cost of two merged takes time only for
/// the symbols they share.
#[derive(Clone, Default)]
struct Stats {
    /// Used symbols, ascending, as positions in a histogram's counts.
    symbols: Vec<u16>,
    counts: Vec<u32>,
    /// One bit per position of the counts, set for used symbols.
    bits: Vec<u64>,
    /// Used symbols before each word of `bits`.
    before: Vec<u16>,
    alphabets: [AlphabetStats; 5],
    extra_bits: u64,
    /// Sums of the red, green and blue of the pixels where symbols start, and
    /// their number.
    color: [u64; 4],
}

impl Stats {
    fn new(histogram: &Histogram, color: [u64; 4]) -> Self {
        let mut out = Self {
            alphabets: histogram.alphabets().map(AlphabetStats::of),
            extra_bits: histogram.extra_bits,
            color,
            ..Self::default()
        };
        for counts in histogram.counts().chunks(64) {
            out.before.push(out.symbols.len() as u16);
            let base = 64 * out.bits.len();
            let mut word = 0;
            for (i, &count) in counts.iter().enumerate().filter(|&(_, &c)| c > 0) {
                word |= 1 << i;
                out.symbols.push((base + i) as u16);
                out.counts.push(count);
            }
            out.bits.push(word);
        }
        out
    }

    /// The count of a used symbol: that of the bit just above those of the
    /// mask `under`, in word `w`.
    fn count(&self, w: usize, under: u64) -> u32 {
        self.counts[usize::from(self.before[w]) + (self.bits[w] & under).count_ones() as usize]
    }

    /// The statistics of all of `parts` (at least one) together.
    fn merged(parts: &[&Self], layout: &Layout) -> Self {
        let mut histogram = layout.empty.clone();
        let mut color = [0; 4];
        for part in parts {
            part.add_to(&mut histogram);
            for (sum, more) in color.iter_mut().zip(part.color) {
                *sum += more;
            }
        }
        Self::new(&histogram, color)
    }

    fn cost(&self) -> Cost {
        let mut cost = Cost::symbols(self.extra_bits as f64);
        for alphabet in &self.alphabets {
            cost.add(alphabet.cost());
        }
        cost
    }

    /// A place on a line on which similar mean colors are mostly close: their
    /// bits interleaved.
    fn color_key(&self) -> u32 {
        let [sums @ .., n] = self.color;
        let mean = sums.map(|sum| (sum / n.max(1)) as u32);
        (0..8).rev().fold(0, |key, bit| {
            mean.iter().fold(key, |key, channel| key << 1 | (channel >> bit & 1))
        })
    }

    fn add_to(&self, histogram: &mut Histogram) {
        for (&symbol, &count) in self.symbols.iter().zip(&self.counts) {
            histogram.counts_mut()[usize::from(symbol)] += count;
        }
        histogram.extra_bits += self.extra_bits;
    }
}

/// Where histograms with one color cache size keep their alphabets.
struct Layout {
    empty: Histogram,
    ranges: [Range<usize>; 5],
}

impl Layout {
    fn new(cache_bits: u8) -> Self {
        let empty = Histogram::new(cache_bits);
        Self { ranges: empty.ranges(), empty }
    }

    /// Estimated cost of the symbols and codes of `a` and `b` merged.
    fn cost(&self, a: &Stats, b: &Stats) -> Cost {
        let mut cost = Cost::symbols((a.extra_bits + b.extra_bits) as f64);
        for ((range, x), y) in self.ranges.iter().zip(&a.alphabets).zip(&b.alphabets) {
            // As if they shared no symbol, then corrected for those they do.
            let mut both = AlphabetStats {
                total: x.total + y.total,
                max: x.max.max(y.max),
                used: x.used + y.used,
                zero_runs: 0,
                sum_nlogn: x.sum_nlogn + y.sum_nlogn,
            };
            // Whether the symbol before the word is used; a run of zeros
            // starts after each used symbol, and at the first.
            let mut last_used = 1;
            for w in range.start / 64..range.end.div_ceil(64) {
                let (in_a, in_b) = (a.bits[w], b.bits[w]);
                let used = in_a | in_b;
                let inside = u64::MAX >> (64 - (range.end - 64 * w).min(64));
                both.zero_runs += (!used & (used << 1 | last_used) & inside).count_ones();
                last_used = used >> 63;
                let mut shared = in_a & in_b;
                both.used -= shared.count_ones();
                while shared != 0 {
                    let under = shared.isolate_lowest_one() - 1;
                    shared &= shared - 1;
                    let (m, n) = (a.count(w, under), b.count(w, under));
                    both.max = both.max.max(m + n);
                    both.sum_nlogn += nlog2n(m + n) - nlog2n(m) - nlog2n(n);
                }
            }
            cost.add(both.cost());
        }
        cost
    }
}

/// The statistics of an image's symbols per tile of `1 << bits` pixels.
pub(crate) struct Tiles {
    bits: u8,
    across: usize,
    stats: Vec<Stats>,
}

impl Tiles {
    pub(crate) fn new(coding: &Coding<'_>, bits: u8) -> Self {
        let width = coding.width;
        let across = width.div_ceil(1 << bits);
        let down = (coding.argb.len() / width).div_ceil(1 << bits);
        // Symbols come row by row, so only one row of tiles is open.
        let empty = Histogram::new(coding.cache_bits);
        let mut open = vec![(empty.clone(), [0; 4]); across];
        let mut tiles = Vec::with_capacity(across * down);
        let mut close = |open: &mut Vec<(Histogram, [u64; 4])>| {
            for (histogram, color) in open {
                tiles.push(Stats::new(histogram, std::mem::take(color)));
                histogram.clone_from(&empty);
            }
        };
        let mut row = 0;
        for (at, symbol) in coding.symbols() {
            while (at / width) >> bits > row {
                close(&mut open);
                row += 1;
            }
            let (histogram, color) = &mut open[(at % width) >> bits];
            histogram.add(symbol);
            let pixel = coding.argb[at];
            for (sum, shift) in color.iter_mut().zip([16, 8, 0]) {
                *sum += u64::from(pixel >> shift & 0xff);
            }
            color[3] += 1;
        }
        for _ in row..down {
            close(&mut open);
        }
        Self { bits, across, stats: tiles }
    }

    /// The statistics of tiles twice as large each way.
    pub(crate) fn doubled(&self, cache_bits: u8) -> Self {
        let layout = Layout::new(cache_bits);
        let across = self.across.div_ceil(2);
        let down = self.stats.len() / self.across;
        let mut tiles = Vec::with_capacity(across * down.div_ceil(2));
        for y in (0..down).step_by(2) {
            for x in (0..self.across).step_by(2) {
                let parts: Vec<&Stats> = [(0, 0), (1, 0), (0, 1), (1, 1)]
                    .into_iter()
                    .filter(|(dx, dy)| x + dx < self.across && y + dy < down)
                    .map(|(dx, dy)| &self.stats[(y + dy) * self.across + x + dx])
                    .collect();
                tiles.push(Stats::merged(&parts, &layout));
            }
        }
        Self { bits: self.bits + 1, across, stats: tiles }
    }
}

struct Cluster {
    stats: Stats,
    cost: f64,
}

/// Clusters `tiles`: the group of each tile and the statistics of each
/// group, in one or two clusterings worth coding.
pub(crate) fn cluster(tiles: &Tiles, cache_bits: u8) -> Vec<(Meta, Vec<Histogram>)> {
    let layout = Layout::new(cache_bits);
    let used: Vec<usize> =
        (0..tiles.stats.len()).filter(|&t| !tiles.stats[t].symbols.is_empty()).collect();
    let stats: Vec<&Stats> = used.iter().map(|&t| &tiles.stats[t]).collect();
    let mut clusters = binned(&stats, &layout);
    merge_random(&mut clusters, &layout);
    let clusters = merge_near(clusters, &layout);
    // Finished at two weights of the codes' headers: as estimated, and
    // lighter, since more groups often pay than the estimate says (the more
    // so as the remapping fits them to their tiles). Both are worth coding.
    let costs = pair_costs(&clusters, &layout);
    let mut found = parallel::map(&[1.0, LIGHT_HEADER_WEIGHT], |&weight| {
        let merged = merge_best(clusters.clone(), &costs, &layout, weight);
        remap(&merged, &stats, cache_bits)
    });
    found.dedup();
    found
        .into_iter()
        .map(|groups| {
            let mut meta = Meta { bits: tiles.bits, tiles: vec![0; tiles.stats.len()] };
            // A tile where no symbol starts repeats the one before it, which
            // is cheapest to write.
            let mut symbols = used.iter().zip(&groups).peekable();
            let mut last = 0;
            for (t, tile) in meta.tiles.iter_mut().enumerate() {
                if let Some((_, &group)) = symbols.next_if(|&(&u, _)| u == t) {
                    last = group;
                }
                *tile = last;
            }
            let mut histograms = vec![Histogram::new(cache_bits); meta.groups()];
            for (tile, &group) in stats.iter().zip(&groups) {
                tile.add_to(&mut histograms[usize::from(group)]);
            }
            (meta, histograms)
        })
        .collect()
}

/// Entropy bins: tiles with similar statistics start in one cluster when
/// merging them saves bits.
fn binned(stats: &[&Stats], layout: &Layout) -> Vec<Cluster> {
    // Bits per pixel of green, red and blue.
    let bpp: Vec<[f64; 3]> = stats
        .iter()
        .map(|tile| {
            let [green, red, blue, ..] = &tile.alphabets;
            let n = f64::from(green.total.max(1));
            [green, red, blue].map(|c| (nlog2n(c.total) - c.sum_nlogn) / n)
        })
        .collect();
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for b in &bpp {
        for c in 0..3 {
            lo[c] = lo[c].min(b[c]);
            hi[c] = hi[c].max(b[c]);
        }
    }
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut bins: Vec<Option<usize>> = vec![None; 64];
    for (tile, bpp) in stats.iter().zip(&bpp) {
        let mut key = 0;
        for c in 0..3 {
            let span = (hi[c] - lo[c]).max(1e-9);
            let q = (((bpp[c] - lo[c]) / span * 4.0) as usize).min(3);
            key = key * 4 + q;
        }
        let cost = tile.cost().with_header(1.0);
        if let Some(c) = bins[key] {
            let merged = layout.cost(&clusters[c].stats, tile).with_header(1.0);
            if merged < clusters[c].cost + cost {
                let stats = Stats::merged(&[&clusters[c].stats, tile], layout);
                clusters[c] = Cluster { stats, cost: merged };
                continue;
            }
        } else {
            bins[key] = Some(clusters.len());
        }
        clusters.push(Cluster { stats: (*tile).clone(), cost });
    }
    clusters
}

/// Merges random pairs that save bits, down to [`GREEDY_CLUSTERS`] or until
/// such pairs get rare.
fn merge_random(clusters: &mut Vec<Cluster>, layout: &Layout) {
    let mut seed = 0x2545_f491_u32;
    let mut misses = 0;
    while clusters.len() > GREEDY_CLUSTERS && misses < 64 {
        let mut best: Option<(f64, usize, usize, f64)> = None;
        for _ in 0..16 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let a = seed as usize % clusters.len();
            let b = (seed >> 16) as usize % clusters.len();
            if a == b {
                continue;
            }
            let merged = layout.cost(&clusters[a].stats, &clusters[b].stats).with_header(1.0);
            let gain = clusters[a].cost + clusters[b].cost - merged;
            if gain > 0.0 && best.is_none_or(|(g, ..)| gain > g) {
                best = Some((gain, a.min(b), a.max(b), merged));
            }
        }
        match best {
            Some((_, keep, gone, cost)) => {
                let other = clusters.swap_remove(gone);
                let stats = Stats::merged(&[&clusters[keep].stats, &other.stats], layout);
                clusters[keep] = Cluster { stats, cost };
                misses = 0;
            }
            None => misses += 1,
        }
    }
}

/// Brings the clusters down to [`EXHAUSTIVE`] by merging those of similar
/// mean color that lose least, so that the work stays bounded where random
/// pairs rarely save bits: there, tiles share symbols (cached colors above
/// all) only with the few of nearly the same color.
fn merge_near(mut clusters: Vec<Cluster>, layout: &Layout) -> Vec<Stats> {
    while clusters.len() > EXHAUSTIVE {
        clusters.sort_by_key(|c| c.stats.color_key());
        // The best partner of each among the next few.
        let places: Vec<usize> = (0..clusters.len()).collect();
        let mut pairs = parallel::map(&places, |&a| {
            let mut best = (f64::NEG_INFINITY, a, a, 0.0);
            for b in (a + 1..clusters.len()).take(NEAR) {
                let merged = layout.cost(&clusters[a].stats, &clusters[b].stats).with_header(1.0);
                let gain = clusters[a].cost + clusters[b].cost - merged;
                if gain > best.0 {
                    best = (gain, a, b, merged);
                }
            }
            best
        });
        // The best quarter of them, each cluster in one pair only.
        pairs.sort_by(|x, y| y.0.total_cmp(&x.0));
        pairs.truncate(clusters.len() / 4);
        let mut paired = vec![false; clusters.len()];
        let mut excess = clusters.len() - EXHAUSTIVE;
        for (_, a, b, cost) in pairs {
            if excess == 0 || a == b || paired[a] || paired[b] {
                continue;
            }
            let gone = std::mem::take(&mut clusters[b].stats);
            let stats = Stats::merged(&[&clusters[a].stats, &gone], layout);
            clusters[a] = Cluster { stats, cost };
            (paired[a], paired[b]) = (true, true);
            excess -= 1;
        }
        clusters.retain(|c| !c.stats.symbols.is_empty());
    }
    clusters.into_iter().map(|c| c.stats).collect()
}

/// The cost of every pair of clusters merged (`a < b` at `a · n + b`), and
/// of each alone (at `a · n + a`).
fn pair_costs(clusters: &[Stats], layout: &Layout) -> Vec<Cost> {
    let n = clusters.len();
    let rows: Vec<usize> = (0..n).collect();
    let rows = parallel::map(&rows, |&a| {
        let mut row = vec![Cost::default(); n];
        row[a] = clusters[a].cost();
        for b in a + 1..n {
            row[b] = layout.cost(&clusters[a], &clusters[b]);
        }
        row
    });
    rows.concat()
}

/// Merges the best pair of `clusters` at a time while a merge saves bits,
/// with the codes' headers weighted by `weight`.
fn merge_best(
    mut clusters: Vec<Stats>,
    pair_costs: &[Cost],
    layout: &Layout,
    weight: f64,
) -> Vec<Stats> {
    let n = clusters.len();
    let mut costs: Vec<f64> = (0..n).map(|a| pair_costs[a * n + a].with_header(weight)).collect();
    let mut gains = vec![f64::NEG_INFINITY; n * n];
    for a in 0..n {
        for b in a + 1..n {
            gains[a * n + b] = costs[a] + costs[b] - pair_costs[a * n + b].with_header(weight);
        }
    }
    let mut alive: Vec<bool> = vec![true; n];
    // The best partner after each cluster, so that a merge looks again only
    // at the rows it changes.
    let best_of = |gains: &[f64], a: usize| {
        let mut best = (0.0, 0);
        for (b, &gain) in gains[a * n..(a + 1) * n].iter().enumerate() {
            if gain > best.0 {
                best = (gain, b);
            }
        }
        best
    };
    let mut best: Vec<(f64, usize)> = (0..n).map(|a| best_of(&gains, a)).collect();
    loop {
        let mut top = (0.0, 0, 0);
        for (a, &(gain, b)) in best.iter().enumerate() {
            if gain > top.0 {
                top = (gain, a, b);
            }
        }
        let (gain, a, b) = top;
        if gain <= 0.0 {
            break;
        }
        let gone = std::mem::take(&mut clusters[b]);
        clusters[a] = Stats::merged(&[&clusters[a], &gone], layout);
        costs[a] = clusters[a].cost().with_header(weight);
        alive[b] = false;
        best[b] = (0.0, 0);
        gains[b * n..(b + 1) * n].fill(f64::NEG_INFINITY);
        for c in 0..n {
            gains[c * n + b] = f64::NEG_INFINITY;
            if alive[c] && c != a {
                let merged = layout.cost(&clusters[a], &clusters[c]).with_header(weight);
                gains[c.min(a) * n + c.max(a)] = costs[a] + costs[c] - merged;
            }
        }
        for c in 0..n {
            if !alive[c] {
                continue;
            }
            let partner = best[c].1;
            if c == a || partner == a || partner == b {
                best[c] = best_of(&gains, c);
            } else if c < a {
                let gain = gains[c * n + a];
                if gain > best[c].0
                    || (gain.total_cmp(&best[c].0).is_eq() && gain > 0.0 && a < partner)
                {
                    best[c] = (gain, a);
                }
            }
        }
    }
    clusters.into_iter().zip(alive).filter(|(_, alive)| *alive).map(|(c, _)| c).collect()
}

/// Bits of each symbol under `h`'s statistics, for remapping tiles.
fn bit_table(h: &Histogram) -> Vec<f32> {
    let mut table = vec![0.0; h.counts().len()];
    for range in h.ranges() {
        let counts = &h.counts()[range.clone()];
        let total: u64 = counts.iter().map(|&c| u64::from(c)).sum();
        let log_total = (total.max(1) as f64).log2();
        for (bits, &c) in table[range].iter_mut().zip(counts) {
            *bits = if c == 0 {
                (log_total + 4.0) as f32
            } else {
                (log_total - f64::from(c).log2()) as f32
            };
        }
    }
    table
}

/// The bits of `tile` under `table`, or any larger value once they exceed
/// `limit`.
fn cost_under(tile: &Stats, table: &[f32], limit: f32) -> f32 {
    let mut bits = 0.0;
    for (symbols, counts) in tile.symbols.chunks(16).zip(tile.counts.chunks(16)) {
        for (&symbol, &count) in symbols.iter().zip(counts) {
            bits += count as f32 * table[usize::from(symbol)];
        }
        if bits > limit {
            break;
        }
    }
    bits
}

/// Maps each tile to the cluster whose statistics code it best, and makes
/// the clusters again from their tiles, while that changes anything. The
/// group of each tile, numbered in order of first use.
fn remap(clusters: &[Stats], stats: &[&Stats], cache_bits: u8) -> Vec<u16> {
    let mut histograms = vec![Histogram::new(cache_bits); clusters.len()];
    for (cluster, histogram) in clusters.iter().zip(&mut histograms) {
        cluster.add_to(histogram);
    }
    let mut groups = vec![0_u16; stats.len()];
    for round in 0..REMAP_ROUNDS {
        let tables: Vec<Vec<f32>> = histograms.iter().map(bit_table).collect();
        let mut changed = false;
        for (tile, group) in stats.iter().zip(&mut groups) {
            // Starting from its group so far, most others are ruled out early.
            let mut best = usize::from(*group).min(tables.len() - 1);
            let mut least = cost_under(tile, &tables[best], f32::INFINITY);
            for (c, table) in tables.iter().enumerate() {
                let bits = cost_under(tile, table, least);
                if bits < least || (bits.total_cmp(&least).is_eq() && c < best) {
                    (least, best) = (bits, c);
                }
            }
            changed |= usize::from(*group) != best;
            *group = best as u16;
        }
        if round + 1 == REMAP_ROUNDS || (round > 0 && !changed) {
            break;
        }
        let mut next = vec![Histogram::new(cache_bits); histograms.len()];
        for (tile, &group) in stats.iter().zip(&groups) {
            tile.add_to(&mut next[usize::from(group)]);
        }
        // Numbered again without the clusters left empty.
        let mut renumber = vec![0; next.len()];
        histograms.clear();
        for (histogram, number) in next.into_iter().zip(&mut renumber) {
            *number = histograms.len() as u16;
            if histogram.counts().iter().any(|&c| c > 0) {
                histograms.push(histogram);
            }
        }
        for group in &mut groups {
            *group = renumber[usize::from(*group)];
        }
    }
    let mut renumber = vec![u16::MAX; histograms.len()];
    let mut next = 0_u16;
    for group in &mut groups {
        let number = &mut renumber[usize::from(*group)];
        if *number == u16::MAX {
            *number = next;
            next += 1;
        }
        *group = *number;
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::{Cluster, EXHAUSTIVE, Layout, Stats, merge_near};
    use crate::lossless::codes::{Histogram, Symbol};
    use crate::tests::noise;

    fn stats(pixels: impl Iterator<Item = u32>) -> Stats {
        let mut histogram = Histogram::new(3);
        let mut color = [0; 4];
        for (i, pixel) in (0..).zip(pixels) {
            histogram.add(match i % 4 {
                0 => Symbol::Cache((pixel % 8) as u16),
                1 => Symbol::Copy { len: (pixel % 4096 + 1) as u16, code: pixel % 9000 + 1 },
                _ => Symbol::Literal(pixel),
            });
            color[0] += u64::from(pixel >> 16 & 0xff);
            color[3] += 1;
        }
        Stats::new(&histogram, color)
    }

    #[test]
    fn merged_costs_match_merged_statistics() {
        let layout = Layout::new(3);
        for seed in 1..40 {
            // Few symbols and many, alike and different.
            let mask = 0xffff_ffff_u32 >> (seed % 4 * 5) & 0x3f3f_3f3f << (seed % 3);
            let a = stats(noise(seed * 7, seed).map(|p| p & mask));
            let b = stats(noise(200 - seed, seed + 99).map(|p| p & mask));
            let merged = Stats::merged(&[&a, &b], &layout);
            for weight in [0.6, 1.0] {
                let (cost, exact) = (layout.cost(&a, &b), merged.cost());
                let difference = cost.with_header(weight) - exact.with_header(weight);
                assert!(difference.abs() < 1e-6, "{seed}: {cost:?} {exact:?}");
            }
        }
    }

    #[test]
    fn bounds_the_clusters_compared_with_each_other() {
        // Tiles of a few colors each that no other has: no merge saves bits,
        // which once left all of them to a quadratic search.
        let layout = Layout::new(3);
        let clusters = (0..2600)
            .map(|i| {
                let stats = stats(noise(64, i + 1).map(|p| p | 0xff00_0000));
                let cost = stats.cost().with_header(1.0);
                Cluster { stats, cost }
            })
            .collect();
        assert_eq!(merge_near(clusters, &layout).len(), EXHAUSTIVE);
    }
}
