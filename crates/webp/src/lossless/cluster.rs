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

/// Bits of each symbol under `h`'s statistics, for remapping tiles.
fn bit_table(h: &Histogram) -> [Vec<f32>; 5] {
    h.counts.each_ref().map(|counts| {
        let total: u64 = counts.iter().map(|&c| u64::from(c)).sum();
        let log_total = (total.max(1) as f64).log2();
        counts
            .iter()
            .map(|&c| {
                if c == 0 {
                    (log_total + 4.0) as f32
                } else {
                    (log_total - f64::from(c).log2()) as f32
                }
            })
            .collect()
    })
}

fn cost_under(tile: &Histogram, table: &[Vec<f32>; 5]) -> f64 {
    let mut total = 0.0;
    for (counts, bits) in tile.counts.iter().zip(table) {
        for (&c, &b) in counts.iter().zip(bits) {
            if c > 0 {
                total += f64::from(c) * f64::from(b);
            }
        }
    }
    total
}

/// Clusters the tiles of `bits` and returns the group of each tile.
pub(crate) fn cluster(
    symbols: &[Symbol],
    width: usize,
    height: usize,
    cache_bits: u8,
    bits: u8,
) -> Meta {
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
            let merged = clusters[c].histogram.merged_cost(h);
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
                - clusters[a].histogram.merged_cost(&clusters[b].histogram);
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
    // Then the best pair at a time, while a merge saves bits.
    let n = clusters.len();
    let mut gains = vec![f64::NEG_INFINITY; n * n];
    let gain_of = |c: &[Cluster], a: usize, b: usize| {
        c[a].cost + c[b].cost - c[a].histogram.merged_cost(&c[b].histogram)
    };
    for a in 0..n {
        for b in a + 1..n {
            gains[a * n + b] = gain_of(&clusters, a, b);
        }
    }
    let mut alive: Vec<bool> = vec![true; n];
    let mut slots: Vec<usize> = (0..n).collect();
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
        let (sa, sb) = (slots[a], slots[b]);
        let other = std::mem::replace(&mut clusters[sb].histogram, Histogram::new(0));
        clusters[sa].histogram.merge(&other);
        clusters[sa].cost = clusters[sa].histogram.cost();
        alive[b] = false;
        let _ = &mut slots;
        for c in 0..n {
            if alive[c] && c != a {
                let (lo, hi) = (c.min(a), c.max(a));
                gains[lo * n + hi] = gain_of(&clusters, slots[lo], slots[hi]);
            }
        }
    }
    let final_clusters: Vec<Histogram> =
        (0..n).filter(|&c| alive[c]).map(|c| clusters[slots[c]].histogram.clone()).collect();

    // Remap: each tile to the cluster whose statistics code it best.
    let tables: Vec<[Vec<f32>; 5]> = final_clusters.iter().map(bit_table).collect();
    let mut groups = vec![0_u16; tiles.len()];
    for &t in &used {
        let mut best = (f64::INFINITY, 0);
        for (c, table) in tables.iter().enumerate() {
            let cost = cost_under(&tiles[t], table);
            if cost < best.0 {
                best = (cost, c);
            }
        }
        groups[t] = best.1 as u16;
    }
    // Number the groups in order of first use, dropping unused ones.
    let mut renumber = vec![u16::MAX; final_clusters.len().max(1)];
    let mut next = 0_u16;
    for g in &mut groups {
        let r = &mut renumber[usize::from(*g)];
        if *r == u16::MAX {
            *r = next;
            next += 1;
        }
        *g = *r;
    }
    Meta { bits, tiles: groups }
}

fn merge_into(clusters: &mut Vec<Cluster>, keep: usize, gone: usize) {
    let other = clusters.swap_remove(gone);
    let c = &mut clusters[keep];
    c.histogram.merge(&other.histogram);
    c.cost = c.histogram.cost();
}
