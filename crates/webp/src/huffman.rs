//! Length-limited Huffman codes, as DEFLATE and VP8L use them (copied from
//! the PNG crate, which keeps its own so that neither codec depends on the other).
//!
//! Code lengths come from the package-merge algorithm, which gives the optimal
//! prefix code under a maximum length (15 bits for literals and distances, 7 for
//! the code-length alphabet). Codes follow the canonical order of RFC 1951 §3.2.2.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "indexes are symbols below the alphabet size and code lengths are at most 15"
)]

/// Optimal code lengths for `freqs`, each at most `max_bits`. Symbols with zero
/// frequency get length 0. A single used symbol gets length 1.
///
/// Package-merge needs no tree: the leaves chosen at each level are always the
/// lightest ones, so a leaf's length is the number of levels whose chosen
/// prefix includes it. Only the order of leaves and packages in each level's
/// list is kept, which makes this cheap enough to price many candidate blocks.
pub(crate) fn code_lengths(freqs: &[u32], max_bits: u8) -> Vec<u8> {
    let mut lengths = vec![0_u8; freqs.len()];
    let mut leaves: Vec<(u64, usize)> = freqs
        .iter()
        .enumerate()
        .filter(|&(_, &f)| f > 0)
        .map(|(symbol, &f)| (u64::from(f), symbol))
        .collect();
    match leaves.len() {
        0 => return lengths,
        1 => {
            lengths[leaves[0].1] = 1;
            return lengths;
        }
        _ => {}
    }
    leaves.sort_unstable();
    if huffman_lengths(&leaves, max_bits, &mut lengths) {
        return lengths;
    }
    lengths.fill(0);
    let n = leaves.len();
    let levels = usize::from(max_bits.max(1));
    // Level `t`'s list in weight order, as leaf (true) or package (false);
    // level 0 holds the leaves alone. Lists never exceed 2n items.
    let width = 2 * n;
    let mut kinds = vec![false; levels * width];
    let mut lens = vec![0_usize; levels];
    kinds[..n].fill(true);
    lens[0] = n;
    let mut weights: Vec<u64> = leaves.iter().map(|&(w, _)| w).collect();
    let mut next = Vec::with_capacity(width);
    for t in 1..levels {
        next.clear();
        let row = &mut kinds[t * width..(t + 1) * width];
        let pairs = weights.len() / 2;
        let (mut i, mut j) = (0, 0);
        // Merged by weight; on ties leaves come first.
        while i < n || j < pairs {
            let package = if j < pairs { weights[2 * j] + weights[2 * j + 1] } else { u64::MAX };
            if j >= pairs || (i < n && leaves[i].0 <= package) {
                row[next.len()] = true;
                next.push(leaves[i].0);
                i += 1;
            } else {
                next.push(package);
                j += 1;
            }
        }
        lens[t] = next.len();
        std::mem::swap(&mut weights, &mut next);
    }

    // The top list's first 2n - 2 items are chosen; each chosen package
    // chooses the two items it was made of, one level down.
    let mut chosen = (2 * n - 2).min(lens[levels - 1]);
    for t in (0..levels).rev() {
        let row = &kinds[t * width..t * width + chosen];
        let chosen_leaves = row.iter().filter(|&&leaf| leaf).count();
        for &(_, symbol) in &leaves[..chosen_leaves] {
            lengths[symbol] += 1;
        }
        chosen = 2 * (chosen - chosen_leaves);
    }
    lengths
}

/// Plain Huffman code lengths for `leaves` (sorted by weight, at least two),
/// written to `lengths`, in linear time. Ties take leaves first, as
/// package-merge does, and the lengths are the ones package-merge finds when
/// none exceeds `max_bits` (`matches_the_tree_based_package_merge` checks
/// this). Returns false, with `lengths` partly written, when some length
/// would exceed `max_bits`.
fn huffman_lengths(leaves: &[(u64, usize)], max_bits: u8, lengths: &mut [u8]) -> bool {
    let n = leaves.len();
    // Nodes 0..n are the leaves, n.. the merged nodes in the order made;
    // merged weights never decrease, so two queues replace a heap.
    let mut weight = vec![0_u64; 2 * n - 1];
    let mut parent = vec![0_usize; 2 * n - 1];
    for (w, &(leaf, _)) in weight.iter_mut().zip(leaves) {
        *w = leaf;
    }
    let (mut next_leaf, mut next_node) = (0, n);
    for made in n..2 * n - 1 {
        let mut pick = || {
            // On ties leaves come first, as in package-merge.
            if next_leaf < n && (next_node >= made || weight[next_leaf] <= weight[next_node]) {
                next_leaf += 1;
                next_leaf - 1
            } else {
                next_node += 1;
                next_node - 1
            }
        };
        let (a, b) = (pick(), pick());
        weight[made] = weight[a] + weight[b];
        parent[a] = made;
        parent[b] = made;
    }
    // Depths from the root down: parents are made after their children.
    let mut depth = vec![0_u8; 2 * n - 1];
    for node in (0..2 * n - 2).rev() {
        depth[node] = depth[parent[node]] + 1;
        if depth[node] > max_bits {
            return false;
        }
    }
    for (&d, &(_, symbol)) in depth.iter().zip(leaves) {
        lengths[symbol] = d;
    }
    true
}

/// Canonical codes for `lengths`, bit-reversed so they can be written LSB first.
pub(crate) fn canonical_codes(lengths: &[u8]) -> Vec<u16> {
    let mut count = [0_u16; 16];
    for &length in lengths {
        count[usize::from(length)] += 1;
    }
    count[0] = 0;
    let mut next = [0_u16; 16];
    let mut code = 0_u16;
    for bits in 1..16 {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    lengths
        .iter()
        .map(|&length| {
            if length == 0 {
                return 0;
            }
            let code = next[usize::from(length)];
            next[usize::from(length)] += 1;
            code.reverse_bits() >> (16 - u16::from(length))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{canonical_codes, code_lengths};

    /// Package-merge with an explicit tree: the reference `code_lengths` must match.
    fn reference_lengths(freqs: &[u32], max_bits: u8) -> Vec<u8> {
        let mut lengths = vec![0_u8; freqs.len()];
        let mut leaves: Vec<(u64, usize)> = freqs
            .iter()
            .enumerate()
            .filter(|&(_, &f)| f > 0)
            .map(|(symbol, &f)| (u64::from(f), symbol))
            .collect();
        match leaves.len() {
            0 => return lengths,
            1 => {
                lengths[leaves[0].1] = 1;
                return lengths;
            }
            _ => {}
        }
        leaves.sort_unstable();
        let mut children: Vec<Option<(usize, usize)>> = vec![None; leaves.len()];
        let leaf_items: Vec<(u64, usize)> =
            leaves.iter().enumerate().map(|(node, &(weight, _))| (weight, node)).collect();
        let mut list = leaf_items.clone();
        for _ in 1..max_bits {
            let mut packages = Vec::new();
            for &[a, b] in list.as_chunks::<2>().0 {
                children.push(Some((a.1, b.1)));
                packages.push((a.0 + b.0, children.len() - 1));
            }
            let mut merged = Vec::new();
            let (mut i, mut j) = (0, 0);
            while i < leaf_items.len() || j < packages.len() {
                if j >= packages.len() || (i < leaf_items.len() && leaf_items[i].0 <= packages[j].0)
                {
                    merged.push(leaf_items[i]);
                    i += 1;
                } else {
                    merged.push(packages[j]);
                    j += 1;
                }
            }
            list = merged;
        }
        let mut stack = Vec::new();
        for &(_, node) in list.iter().take(2 * leaves.len() - 2) {
            stack.push(node);
            while let Some(node) = stack.pop() {
                match children[node] {
                    Some((a, b)) => {
                        stack.push(a);
                        stack.push(b);
                    }
                    None => lengths[leaves[node].1] += 1,
                }
            }
        }
        lengths
    }

    #[test]
    fn matches_the_tree_based_package_merge() {
        // A small xorshift generator: skewed, flat and sparse frequency sets.
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for round in 0..3000 {
            let len = [19, 30, 286][round % 3];
            let freqs: Vec<u32> = (0..len)
                .map(|_| {
                    let r = next();
                    match round % 4 {
                        0 => (r % 1000) as u32,
                        1 => {
                            if r % 3 == 0 {
                                0
                            } else {
                                1 << (r % 20)
                            }
                        }
                        2 => {
                            if r % 10 == 0 {
                                (r % 50) as u32
                            } else {
                                0
                            }
                        }
                        _ => (r % 3) as u32,
                    }
                })
                .collect();
            // 7 bits is the code-length alphabet's limit (19 symbols).
            for max_bits in if len == 19 { vec![7, 15] } else { vec![15] } {
                assert_eq!(code_lengths(&freqs, max_bits), reference_lengths(&freqs, max_bits));
            }
        }
    }

    fn kraft(lengths: &[u8]) -> f64 {
        lengths.iter().filter(|&&l| l > 0).map(|&l| 0.5_f64.powi(i32::from(l))).sum()
    }

    #[test]
    fn builds_optimal_codes() {
        // Classic example: frequencies 1, 1, 2, 4 give lengths 3, 3, 2, 1.
        assert_eq!(code_lengths(&[1, 1, 2, 4], 15), vec![3, 3, 2, 1]);
        assert_eq!(code_lengths(&[0, 5, 0], 15), vec![0, 1, 0]);
        assert_eq!(code_lengths(&[0, 0], 15), vec![0, 0]);
        assert_eq!(code_lengths(&[3, 3], 15), vec![1, 1]);
    }

    #[test]
    fn respects_the_length_limit() {
        // Fibonacci weights force a skewed tree 30 levels deep without a limit.
        let mut freqs = vec![1_u32, 1];
        while freqs.len() < 30 {
            let next = freqs[freqs.len() - 1] + freqs[freqs.len() - 2];
            freqs.push(next);
        }
        for max_bits in [7, 15] {
            let lengths = code_lengths(&freqs, max_bits);
            assert!(lengths.iter().all(|&l| (1..=max_bits).contains(&l)), "{lengths:?}");
            assert!((kraft(&lengths) - 1.0).abs() < 1e-12, "complete code");
        }
    }

    #[test]
    fn makes_canonical_prefix_codes() {
        // RFC 1951 example: lengths (3, 3, 3, 3, 3, 2, 4, 4) give codes
        // 010, 011, 100, 101, 110, 00, 1110, 1111 (here bit-reversed).
        let codes = canonical_codes(&[3, 3, 3, 3, 3, 2, 4, 4]);
        let reversed = |code: u16, bits: u16| code.reverse_bits() >> (16 - bits);
        assert_eq!(
            codes,
            vec![
                reversed(0b010, 3),
                reversed(0b011, 3),
                reversed(0b100, 3),
                reversed(0b101, 3),
                reversed(0b110, 3),
                reversed(0b00, 2),
                reversed(0b1110, 4),
                reversed(0b1111, 4),
            ]
        );
    }
}
