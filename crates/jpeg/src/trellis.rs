//! Trellis quantization: each block's AC coefficients are chosen for size as
//! well as error. Rounding each coefficient on its own is best for error
//! alone; lowering a value by one, or dropping a lone small coefficient,
//! often saves far more bits than it costs in quality. A shortest path over
//! the block's run-length symbols finds the choice that minimizes
//! `distortion + λ · bits`, where bits come from the Huffman statistics.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    reason = "indexes are zigzag positions below 64 and symbols below 256; values are clamped \
              to ±2047 and counts are estimates"
)]

use crate::dct::ZIGZAG;
use crate::entropy::category;

/// Estimated bits of each AC symbol of one table, from symbol counts.
pub(crate) struct Rates {
    bits: [f32; 256],
}

impl Rates {
    /// Bits from counts as `-log2(p)`, symbols never seen priced as if seen
    /// half a time, so that the search may still use them.
    pub(crate) fn from_counts(counts: &[u32; 256]) -> Self {
        let total: f32 = counts.iter().map(|&c| c as f32).sum::<f32>() + 128.0;
        let mut bits = [0.0; 256];
        for (b, &c) in bits.iter_mut().zip(counts) {
            let count = if c == 0 { 0.5 } else { c as f32 };
            *b = (total / count).log2().min(16.0);
        }
        Self { bits }
    }

    fn of(&self, symbol: u8) -> f32 {
        self.bits[usize::from(symbol)]
    }
}

/// Quantizes one block: `coefficients` in natural order as the DCT gives
/// them, `table` the quantization table in natural order. Writes the result
/// in zigzag order. The DC coefficient is rounded; AC coefficients are
/// chosen by the trellis with rate weight `lambda` (in units of squared
/// quantization steps per bit).
pub(crate) fn quantize(
    coefficients: &[f32; 64],
    table: &[u16; 64],
    rates: &Rates,
    lambda: f32,
    out: &mut [i16; 64],
) {
    out[0] = (coefficients[0] / f32::from(table[0])).round().clamp(-2047.0, 2047.0) as i16;

    // Per zigzag position: the cost of zeroing it, and for each size
    // category up to the rounded value's, the best value in that category
    // and its cost (distortion plus its extra bits).
    let mut zero = [0.0_f32; 64];
    let mut options = [[(0_i16, f32::INFINITY); 11]; 64];
    let mut largest = [0_u8; 64];
    for k in 1..64 {
        let natural = ZIGZAG[k];
        let q = f32::from(table[natural]);
        let x = coefficients[natural] / q;
        zero[k] = x * x;
        let rounded = x.abs().round().min(1023.0) as i32;
        let size = category(rounded);
        largest[k] = size;
        for s in 1..=size {
            let magnitude = rounded.min((1 << s) - 1);
            let error = x.abs() - magnitude as f32;
            let value = if x < 0.0 { -magnitude } else { magnitude } as i16;
            options[k][usize::from(s)] = (value, error * error + lambda * f32::from(s));
        }
    }
    // Prefix sums of zeroing costs: zeros[i] covers positions 1..i.
    let mut zeros = [0.0_f32; 64];
    for k in 1..64 {
        zeros[k] = zeros[k - 1] + zero[k];
    }

    // best[i]: the cheapest coding of positions 1..=i with i the last
    // nonzero coefficient so far (0: none yet), and how it was reached.
    let mut best = [f32::INFINITY; 64];
    let mut from = [(0_usize, 0_u8); 64];
    best[0] = 0.0;
    let zrl = rates.of(0xF0);
    for i in 1..64 {
        if largest[i] == 0 {
            continue;
        }
        for j in 0..i {
            if !best[j].is_finite() {
                continue;
            }
            let run = i - j - 1;
            let base = best[j] + (zeros[i - 1] - zeros[j]) + lambda * zrl * (run / 16) as f32;
            let r = u8::try_from(run % 16).unwrap_or(0) << 4;
            for s in 1..=largest[i] {
                let cost = base + options[i][usize::from(s)].1 + lambda * rates.of(r | s);
                if cost < best[i] {
                    best[i] = cost;
                    from[i] = (j, s);
                }
            }
        }
    }
    // The end of block: after the last nonzero coefficient, zeros and an EOB
    // (unless the last is position 63).
    let eob = rates.of(0x00);
    let mut end = (f32::INFINITY, 0_usize);
    for j in 0..64 {
        if !best[j].is_finite() {
            continue;
        }
        let tail = zeros[63] - zeros[j] + if j < 63 { lambda * eob } else { 0.0 };
        if best[j] + tail < end.0 {
            end = (best[j] + tail, j);
        }
    }
    for slot in &mut out[1..] {
        *slot = 0;
    }
    let mut i = end.1;
    while i > 0 {
        let (j, s) = from[i];
        out[i] = options[i][usize::from(s)].0;
        i = j;
    }
}

#[cfg(test)]
mod tests {
    use super::{Rates, quantize};
    use crate::dct::ZIGZAG;

    #[test]
    fn without_a_rate_weight_it_rounds() {
        let mut coefficients = [0.0_f32; 64];
        for (i, c) in coefficients.iter_mut().enumerate() {
            *c = ((i * 37) % 23) as f32 * 3.7 - 40.0;
        }
        let table = [4_u16; 64];
        let rates = Rates::from_counts(&[1; 256]);
        let mut out = [0; 64];
        quantize(&coefficients, &table, &rates, 0.0, &mut out);
        for (k, &natural) in ZIGZAG.iter().enumerate() {
            assert_eq!(out[k], (coefficients[natural] / 4.0).round() as i16, "position {k}");
        }
    }

    #[test]
    fn a_rate_weight_drops_lone_small_coefficients() {
        let mut coefficients = [0.0_f32; 64];
        coefficients[0] = 100.0;
        coefficients[ZIGZAG[1]] = 40.0;
        // A lone ±1 far down the block costs a long run symbol.
        coefficients[ZIGZAG[50]] = 5.0;
        let table = [4_u16; 64];
        let rates = Rates::from_counts(&[1; 256]);
        let (mut rounded, mut chosen) = ([0; 64], [0; 64]);
        quantize(&coefficients, &table, &rates, 0.0, &mut rounded);
        quantize(&coefficients, &table, &rates, 1.0, &mut chosen);
        assert_eq!(rounded[50], 1);
        assert_eq!(chosen[50], 0);
        assert_eq!((chosen[0], chosen[1]), (rounded[0], rounded[1]));
    }
}
