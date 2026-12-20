//! Coefficient tokens: writing a block's quantized coefficients through the
//! token tree, counting the branches taken, or pricing them.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::type_complexity,
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    reason = "style lints relaxed for dense codec arithmetic; token tree nodes, bands and contexts are small fixed indexes"
)]

use super::bool::{BoolWriter, bit_cost};
use super::tables::{COEFF_BANDS, COEFF_UPDATE_PROBS, DCT_CAT_BASE, PROB_DCT_CAT, TokenProbs};

/// Largest coefficient level a token can carry.
pub(crate) const MAX_LEVEL: i32 = 2047;

/// Where the branches of the token tree go.
pub(crate) trait Sink {
    /// A branch of the tree at `node` for block type `t`, band `b`, context `c`.
    fn node(&mut self, t: usize, b: usize, c: usize, node: usize, bit: bool);
    /// A bit at a fixed probability: extra bits and signs.
    fn raw(&mut self, prob: u8, bit: bool);
}

/// Writes tokens with the frame's probabilities.
pub(crate) struct Writer<'a> {
    pub(crate) out: &'a mut BoolWriter,
    pub(crate) probs: &'a TokenProbs,
}

impl Sink for Writer<'_> {
    fn node(&mut self, t: usize, b: usize, c: usize, node: usize, bit: bool) {
        self.out.put(self.probs[t][b][c][node], bit);
    }

    fn raw(&mut self, prob: u8, bit: bool) {
        self.out.put(prob, bit);
    }
}

/// Counts the branches taken at every node.
pub(crate) struct Stats {
    pub(crate) counts: Box<[[[[[u32; 2]; 11]; 3]; 8]; 4]>,
}

impl Default for Stats {
    fn default() -> Self {
        Self { counts: Box::new([[[[[0; 2]; 11]; 3]; 8]; 4]) }
    }
}

impl Sink for Stats {
    fn node(&mut self, t: usize, b: usize, c: usize, node: usize, bit: bool) {
        self.counts[t][b][c][node][usize::from(bit)] += 1;
    }

    fn raw(&mut self, _: u8, _: bool) {}
}

/// Adds up the cost, in 1/256 bit.
pub(crate) struct Cost<'a> {
    pub(crate) probs: &'a TokenProbs,
    pub(crate) total: u32,
}

impl Sink for Cost<'_> {
    fn node(&mut self, t: usize, b: usize, c: usize, node: usize, bit: bool) {
        self.total += bit_cost(self.probs[t][b][c][node], bit);
    }

    fn raw(&mut self, prob: u8, bit: bool) {
        self.total += bit_cost(prob, bit);
    }
}

/// Writes one coefficient's token below the end-of-block branch: zero, or
/// its magnitude, extra bits and sign.
pub(crate) fn write_value<S: Sink>(s: &mut S, t: usize, b: usize, ctx: usize, v: i32) {
    let a = v.abs().min(MAX_LEVEL);
    if a == 0 {
        s.node(t, b, ctx, 1, false);
        return;
    }
    s.node(t, b, ctx, 1, true);
    if a == 1 {
        s.node(t, b, ctx, 2, false);
    } else {
        s.node(t, b, ctx, 2, true);
        if a <= 4 {
            s.node(t, b, ctx, 3, false);
            if a == 2 {
                s.node(t, b, ctx, 4, false);
            } else {
                s.node(t, b, ctx, 4, true);
                s.node(t, b, ctx, 5, a == 4);
            }
        } else {
            s.node(t, b, ctx, 3, true);
            let cat = match a {
                5..=6 => 0,
                7..=10 => 1,
                11..=18 => 2,
                19..=34 => 3,
                35..=66 => 4,
                _ => 5,
            };
            if cat < 2 {
                s.node(t, b, ctx, 6, false);
                s.node(t, b, ctx, 7, cat == 1);
            } else {
                s.node(t, b, ctx, 6, true);
                if cat < 4 {
                    s.node(t, b, ctx, 8, false);
                    s.node(t, b, ctx, 9, cat == 3);
                } else {
                    s.node(t, b, ctx, 8, true);
                    s.node(t, b, ctx, 10, cat == 5);
                }
            }
            let probs = &PROB_DCT_CAT[cat];
            let bits = probs.iter().take_while(|&&p| p != 0).count();
            let extra = a - i32::from(DCT_CAT_BASE[cat]);
            for (j, &p) in probs[..bits].iter().enumerate() {
                s.raw(p, (extra >> (bits - 1 - j)) & 1 != 0);
            }
        }
    }
    s.raw(128, v < 0);
}

/// Writes the levels of one block, in scan order, from position `first` (1
/// for luma blocks whose DC goes in the Y2 block). `ctx` counts the
/// neighbors above and to the left that have coefficients. Returns whether
/// this block has any.
pub(crate) fn write_block<S: Sink>(
    s: &mut S,
    t: usize,
    ctx: usize,
    levels: &[i16; 16],
    first: usize,
) -> bool {
    let Some(last) = (first..16).rev().find(|&i| levels[i] != 0) else {
        s.node(t, usize::from(COEFF_BANDS[first]), ctx, 0, false);
        return false;
    };
    let mut ctx = ctx;
    let mut after_zero = false;
    for i in first..=last {
        let b = usize::from(COEFF_BANDS[i]);
        if !after_zero {
            s.node(t, b, ctx, 0, true);
        }
        let v = i32::from(levels[i]);
        let a = v.abs().min(MAX_LEVEL);
        write_value(s, t, b, ctx, v);
        if a == 0 {
            ctx = 0;
            after_zero = true;
            continue;
        }
        ctx = if a == 1 { 1 } else { 2 };
        after_zero = false;
    }
    if last < 15 {
        s.node(t, usize::from(COEFF_BANDS[last + 1]), ctx, 0, false);
    }
    true
}

/// Probabilities fitted to `stats`, each updated from `base` only where the
/// update pays for itself. Returns the probabilities and which were updated.
pub(crate) fn fit(
    stats: &Stats,
    base: &TokenProbs,
) -> (TokenProbs, Box<[[[[bool; 11]; 3]; 8]; 4]>) {
    let mut probs = *base;
    let mut updated = Box::new([[[[false; 11]; 3]; 8]; 4]);
    for t in 0..4 {
        for b in 0..8 {
            for c in 0..3 {
                for n in 0..11 {
                    let [zeros, ones] = stats.counts[t][b][c][n];
                    let upd = COEFF_UPDATE_PROBS[t][b][c][n];
                    let old = base[t][b][c][n];
                    let total = zeros + ones;
                    if total == 0 {
                        continue;
                    }
                    let new = ((u64::from(zeros) * 256 + u64::from(total) / 2) / u64::from(total))
                        .clamp(1, 255) as u8;
                    let cost = |p: u8| {
                        u64::from(zeros) * u64::from(bit_cost(p, false))
                            + u64::from(ones) * u64::from(bit_cost(p, true))
                    };
                    let keep = cost(old) + u64::from(bit_cost(upd, false));
                    let change = cost(new) + u64::from(bit_cost(upd, true)) + 8 * 256;
                    if change < keep {
                        probs[t][b][c][n] = new;
                        updated[t][b][c][n] = true;
                    }
                }
            }
        }
    }
    (probs, updated)
}
