//! Optimal Huffman tables for JPEG: code lengths of at most 16 bits from
//! package-merge, with no code made only of 1 bits (T.81 §C reserves it).

/// A Huffman table as JPEG stores it, with each symbol's code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Table {
    /// Number of codes of each length from 1 to 16 bits.
    pub(crate) counts: [u8; 16],
    /// Symbols in code order.
    pub(crate) symbols: Vec<u8>,
    /// (code, length) of each symbol; length 0 for symbols not in the table.
    pub(crate) codes: [(u16, u8); 256],
}

/// Longest code JPEG allows.
const MAX_LENGTH: usize = 16;

/// The optimal table for symbol frequencies `freqs`. Symbols that never occur
/// get no code; a table always has at least one symbol.
pub(crate) fn optimal(freqs: &[u32; 256]) -> Table {
    // Weights are doubled and a pseudo-symbol 256 of weight 1 is added: being
    // the lightest, it gets one of the longest codes, and being last in code
    // order among them, the all-ones code, which is then left unused.
    let mut leaves: Vec<(u64, u16)> = (0_u16..)
        .zip(freqs)
        .filter(|&(_, &f)| f > 0)
        .map(|(symbol, &f)| (u64::from(f) * 2, symbol))
        .collect();
    if leaves.is_empty() {
        leaves.push((2, 0));
    }
    leaves.push((1, 256));
    leaves.sort_unstable();
    let lengths = package_merge(&leaves, MAX_LENGTH);

    // Canonical codes: by length, then by symbol.
    let mut order: Vec<(u8, u16)> =
        leaves.iter().zip(&lengths).map(|(&(_, symbol), &length)| (length, symbol)).collect();
    order.sort_unstable();
    let mut counts = [0_u8; 16];
    let mut symbols = Vec::with_capacity(order.len());
    let mut codes = [(0_u16, 0_u8); 256];
    let mut code = 0_u32;
    let mut previous = 0_u8;
    for &(length, symbol) in &order {
        code <<= length.saturating_sub(previous);
        previous = length;
        if let Ok(value) = u8::try_from(symbol) {
            if let Some(count) = counts.get_mut(usize::from(length).saturating_sub(1)) {
                *count = count.saturating_add(1);
            }
            symbols.push(value);
            if let Some(slot) = codes.get_mut(usize::from(value)) {
                *slot = (u16::try_from(code).unwrap_or(u16::MAX), length);
            }
        }
        code = code.saturating_add(1);
    }
    Table { counts, symbols, codes }
}

/// Optimal code lengths of at most `max_bits` for `leaves`, sorted by weight
/// (at least two). The leaves chosen at each level are always the lightest,
/// so a leaf's length is the number of levels whose chosen prefix includes it.
#[allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "lists hold at most 2n items, n at most 257; weights are below 2^34"
)]
fn package_merge(leaves: &[(u64, u16)], max_bits: usize) -> Vec<u8> {
    let n = leaves.len();
    let mut lengths = vec![0_u8; n];
    let width = 2 * n;
    // Each level's list in weight order, as leaf (true) or package (false).
    let mut kinds = vec![false; max_bits * width];
    let mut lens = vec![0_usize; max_bits];
    kinds[..n].fill(true);
    lens[0] = n;
    let mut weights: Vec<u64> = leaves.iter().map(|&(w, _)| w).collect();
    let mut next = Vec::with_capacity(width);
    for level in 1..max_bits {
        next.clear();
        let row = &mut kinds[level * width..(level + 1) * width];
        let pairs = weights.len() / 2;
        let (mut i, mut j) = (0, 0);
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
        lens[level] = next.len();
        std::mem::swap(&mut weights, &mut next);
    }
    let mut chosen = (2 * n - 2).min(lens[max_bits - 1]);
    for level in (0..max_bits).rev() {
        let row = &kinds[level * width..level * width + chosen];
        let chosen_leaves = row.iter().filter(|&&leaf| leaf).count();
        for length in &mut lengths[..chosen_leaves] {
            *length += 1;
        }
        chosen = 2 * (chosen - chosen_leaves);
    }
    lengths
}

#[cfg(test)]
mod tests {
    use super::optimal;

    fn kraft(table: &super::Table) -> f64 {
        (1_i32..).zip(table.counts).map(|(l, c)| f64::from(c) * 0.5_f64.powi(l)).sum()
    }

    #[test]
    fn makes_prefix_codes_without_all_ones() {
        let mut freqs = [0_u32; 256];
        // Skewed frequencies that would need codes longer than 16 bits.
        let mut f = 1_u32;
        for (i, slot) in freqs.iter_mut().take(40).enumerate() {
            *slot = f;
            if i % 2 == 1 {
                f = f.saturating_mul(2);
            }
        }
        let table = optimal(&freqs);
        assert_eq!(table.symbols.len(), 40);
        assert!(kraft(&table) < 1.0, "a code point is left for the reserved code");
        for &symbol in &table.symbols {
            let (code, length) = table.codes[usize::from(symbol)];
            assert!((1..=16).contains(&length));
            assert_ne!(u32::from(code), (1 << length) - 1, "all-ones code for {symbol}");
        }
        // More frequent symbols never get longer codes.
        for a in 0..40 {
            for b in 0..40 {
                if freqs[a] > freqs[b] {
                    assert!(table.codes[a].1 <= table.codes[b].1);
                }
            }
        }
    }

    #[test]
    fn handles_one_or_no_symbol() {
        let mut freqs = [0_u32; 256];
        freqs[5] = 9;
        let table = optimal(&freqs);
        assert_eq!((table.symbols.clone(), table.codes[5]), (vec![5], (0, 1)));
        let empty = optimal(&[0; 256]);
        assert_eq!(empty.symbols, vec![0]);
    }
}
