//! Length-limited Huffman codes for DEFLATE.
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

    // Arena of nodes: leaves first (node i is leaf i), then packages.
    let mut children: Vec<Option<(usize, usize)>> = vec![None; leaves.len()];
    let leaf_items: Vec<(u64, usize)> =
        leaves.iter().enumerate().map(|(node, &(weight, _))| (weight, node)).collect();
    let mut list = leaf_items.clone();
    for _ in 1..max_bits {
        let mut packages = Vec::with_capacity(list.len() / 2);
        for &[a, b] in list.as_chunks::<2>().0 {
            children.push(Some((a.1, b.1)));
            packages.push((a.0 + b.0, children.len() - 1));
        }
        list = merge(&leaf_items, &packages);
    }

    // Each selected item adds one bit to every leaf below it.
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

/// Merges two lists sorted by weight; on ties leaves come first.
fn merge(leaves: &[(u64, usize)], packages: &[(u64, usize)]) -> Vec<(u64, usize)> {
    let mut merged = Vec::with_capacity(leaves.len() + packages.len());
    let (mut i, mut j) = (0, 0);
    while i < leaves.len() || j < packages.len() {
        if j >= packages.len() || (i < leaves.len() && leaves[i].0 <= packages[j].0) {
            merged.push(leaves[i]);
            i += 1;
        } else {
            merged.push(packages[j]);
            j += 1;
        }
    }
    merged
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
