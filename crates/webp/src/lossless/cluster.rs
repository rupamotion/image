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

use super::codes::{Histogram, Meta, Symbol};

/// At most this many tiles get their own histogram; coarser tiles above it.
const MAX_TILES: usize = 2600;
/// Clusters left for the exhaustive pairwise merging.
const GREEDY_CLUSTERS: usize = 48;
/// The lighter weight of the estimated cost of codes' headers in that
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

struct Cluster {
    histogram: Histogram,
    cost: f64,
}

/// Bits of each symbol under `h`'s statistics, for remapping tiles: the five
/// alphabets one after another.
fn bit_table(h: &Histogram) -> Vec<f32> {
    h.counts
        .iter()
        .flat_map(|counts| {
            let total: u64 = counts.iter().map(|&c| u64::from(c)).sum();
            let log_total = (total.max(1) as f64).log2();
            counts.iter().map(move |&c| {
                if c == 0 {
                    (log_total + 4.0) as f32
                } else {
                    (log_total - f64::from(c).log2()) as f32
                }
            })
        })
        .collect()
}

/// The symbols a tile uses, as positions in a [`bit_table`], and their counts.
fn used_symbols(tile: &Histogram) -> Vec<(u32, f32)> {
    let mut out = Vec::new();
    let mut offset = 0;
    for counts in &tile.counts {
        for (i, &c) in counts.iter().enumerate() {
            if c > 0 {
                out.push(((offset + i) as u32, c as f32));
            }
        }
        offset += counts.len();
    }
    out
}

fn cost_under(used: &[(u32, f32)], table: &[f32]) -> f32 {
    used.iter().map(|&(i, c)| c * table[i as usize]).sum()
}

/// Clusters the tiles of `bits`: the group of each tile, in one or two
/// clusterings worth coding.
pub(crate) fn cluster(
    symbols: &[Symbol],
    width: usize,
    height: usize,
    cache_bits: u8,
    bits: u8,
) -> Vec<Meta> {
    let tiles_w = width.div_ceil(1 << bits);
    let tiles_h = height.div_ceil(1 << bits);
    let mut tiles = vec![Histogram::new(cache_bits); tiles_w * tiles_h];
    let mut pos = 0;
    for &s in symbols {
        let (x, y) = (pos % width, pos / width);
        tiles[(y >> bits) * tiles_w + (x >> bits)].add(s);
        pos += s.pixels();
    }
    let used: Vec<usize> =
        (0..tiles.len()).filter(|&t| tiles[t].counts[0].iter().any(|&c| c > 0)).collect();

    // Entropy bins: tiles with similar statistics start in one cluster when
    // merging them saves bits.
    let mut clusters: Vec<Cluster> = Vec::new();
    let mut bins: Vec<Option<usize>> = vec![None; 64];
    let bpp: Vec<[f64; 3]> = used
        .iter()
        .map(|&t| {
            let h = &tiles[t];
            let n = h.counts[0].iter().map(|&c| f64::from(c)).sum::<f64>().max(1.0);
            let e = |c: &[u32]| {
                let total: u32 = c.iter().sum();
                if total == 0 {
                    return 0.0;
                }
                (super::codes::nlog2n(total)
                    - c.iter().map(|&x| super::codes::nlog2n(x)).sum::<f64>())
                    / n
            };
            [e(&h.counts[0]), e(&h.counts[1]), e(&h.counts[2])]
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
    for (k, &t) in used.iter().enumerate() {
        let mut key = 0;
        for c in 0..3 {
            let span = (hi[c] - lo[c]).max(1e-9);
            let q = (((bpp[k][c] - lo[c]) / span * 4.0) as usize).min(3);
            key = key * 4 + q;
        }
        let h = &tiles[t];
        let cost = h.cost();
        if let Some(c) = bins[key] {
            let merged = clusters[c].histogram.merged_cost(h, 1.0);
            if merged < clusters[c].cost + cost {
                clusters[c].histogram.merge(h);
                clusters[c].cost = merged;
            } else {
                clusters.push(Cluster { histogram: h.clone(), cost });
            }
        } else {
            bins[key] = Some(clusters.len());
            clusters.push(Cluster { histogram: h.clone(), cost });
        }
    }

    // Stochastic merging down to a size the exhaustive search can handle.
    let mut seed = 0x2545_f491_u32;
    let mut misses = 0;
    while clusters.len() > GREEDY_CLUSTERS && misses < 64 {
        let mut best: Option<(f64, usize, usize)> = None;
        for _ in 0..16 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let a = seed as usize % clusters.len();
            let b = (seed >> 16) as usize % clusters.len();
            if a == b {
                continue;
            }
            let gain = clusters[a].cost + clusters[b].cost
                - clusters[a].histogram.merged_cost(&clusters[b].histogram, 1.0);
            if gain > 0.0 && best.is_none_or(|(g, _, _)| gain > g) {
                best = Some((gain, a, b));
            }
        }
        match best {
            Some((_, a, b)) => {
                merge_into(&mut clusters, a.min(b), a.max(b));
                misses = 0;
            }
            None => misses += 1,
        }
    }
    // Then the best pair at a time, finished at two weights of the codes'
    // headers: as estimated, and lighter, since more groups often pay than
    // the estimate says (the more so as the remapping fits them to their
    // tiles). Both are worth coding.
    let histograms: Vec<Histogram> = clusters.into_iter().map(|c| c.histogram).collect();
    let sparse: Vec<Vec<(u32, f32)>> = used.iter().map(|&t| used_symbols(&tiles[t])).collect();
    let mut metas: Vec<Meta> = Vec::new();
    for header in [1.0, LIGHT_HEADER_WEIGHT] {
        let groups = finish(histograms.clone(), &tiles, &used, &sparse, cache_bits, header);
        if metas.iter().all(|m| m.tiles != groups) {
            metas.push(Meta { bits, tiles: groups });
        }
    }
    metas
}

/// Merges the best pair of `clusters` at a time while a merge saves bits,
/// with the codes' headers weighted by `header`; then remaps each tile to
/// the cluster whose statistics code it best, and the clusters again from
/// their tiles, while that changes anything. The group of each tile,
/// numbered in order of first use.
fn finish(
    mut clusters: Vec<Histogram>,
    tiles: &[Histogram],
    used: &[usize],
    sparse: &[Vec<(u32, f32)>],
    cache_bits: u8,
    header: f64,
) -> Vec<u16> {
    let n = clusters.len();
    let mut costs: Vec<f64> = clusters.iter().map(|h| h.cost_with(header)).collect();
    let gain_of = |c: &[Histogram], costs: &[f64], a: usize, b: usize| {
        costs[a] + costs[b] - c[a].merged_cost(&c[b], header)
    };
    let mut gains = vec![f64::NEG_INFINITY; n * n];
    for a in 0..n {
        for b in a + 1..n {
            gains[a * n + b] = gain_of(&clusters, &costs, a, b);
        }
    }
    let mut alive: Vec<bool> = vec![true; n];
    loop {
        let mut best = (0.0, 0, 0);
        for a in 0..n {
            if !alive[a] {
                continue;
            }
            for b in a + 1..n {
                if alive[b] && gains[a * n + b] > best.0 {
                    best = (gains[a * n + b], a, b);
                }
            }
        }
        if best.0 <= 0.0 {
            break;
        }
        let (_, a, b) = best;
        let other = std::mem::replace(&mut clusters[b], Histogram::new(0));
        clusters[a].merge(&other);
        costs[a] = clusters[a].cost_with(header);
        alive[b] = false;
        for c in 0..n {
            if alive[c] && c != a {
                let (lo, hi) = (c.min(a), c.max(a));
                gains[lo * n + hi] = gain_of(&clusters, &costs, lo, hi);
            }
        }
    }
    let mut clusters: Vec<Histogram> =
        clusters.into_iter().zip(alive).filter(|(_, a)| *a).map(|(h, _)| h).collect();

    let mut groups = vec![0_u16; tiles.len()];
    for round in 0..REMAP_ROUNDS {
        let tables: Vec<Vec<f32>> = clusters.iter().map(bit_table).collect();
        let before = groups.clone();
        for (k, &t) in used.iter().enumerate() {
            let mut best = (f32::INFINITY, 0);
            for (c, table) in tables.iter().enumerate() {
                let cost = cost_under(&sparse[k], table);
                if cost < best.0 {
                    best = (cost, c);
                }
            }
            groups[t] = best.1 as u16;
        }
        if round + 1 == REMAP_ROUNDS || (round > 0 && groups == before) {
            break;
        }
        let mut next = vec![Histogram::new(cache_bits); clusters.len()];
        for &t in used {
            next[usize::from(groups[t])].merge(&tiles[t]);
        }
        clusters = next.into_iter().filter(|h| h.counts[0].iter().any(|&c| c > 0)).collect();
    }
    // Number the groups in order of first use, dropping unused ones.
    let mut renumber = vec![u16::MAX; clusters.len().max(1)];
    let mut next = 0_u16;
    for g in &mut groups {
        let r = &mut renumber[usize::from(*g)];
        if *r == u16::MAX {
            *r = next;
            next += 1;
        }
        *g = *r;
    }
    groups
}

fn merge_into(clusters: &mut Vec<Cluster>, keep: usize, gone: usize) {
    let other = clusters.swap_remove(gone);
    let c = &mut clusters[keep];
    c.histogram.merge(&other.histogram);
    c.cost = c.histogram.cost();
}
