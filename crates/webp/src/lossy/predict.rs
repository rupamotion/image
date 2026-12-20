//! Intra prediction as the VP8 decoder performs it, from a work area that
//! holds the reconstructed border of a block: the row above (with four
//! pixels beyond it for 4×4 blocks), the column to the left and the corner.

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
    reason = "style lints relaxed for dense codec arithmetic; positions inside fixed work areas; sums of a few bytes"
)]

/// Stride of the luma work area: corner, 16 pixels, 4 to the above right.
pub(crate) const LS: usize = 21;
/// Stride of the chroma work area: corner and 8 pixels.
pub(crate) const CS: usize = 9;

/// Whole-block modes (16×16 luma and 8×8 chroma).
pub(crate) const DC: u8 = 0;
pub(crate) const V: u8 = 1;
pub(crate) const H: u8 = 2;
pub(crate) const TM: u8 = 3;
/// Luma coded as sixteen 4×4 blocks.
pub(crate) const B: u8 = 4;

/// 4×4 modes, numbered as the mode tree's leaves.
pub(crate) mod sub {
    pub(crate) const DC: u8 = 0;
    pub(crate) const TM: u8 = 1;
    pub(crate) const VE: u8 = 2;
    pub(crate) const HE: u8 = 3;
    pub(crate) const LD: u8 = 4;
    pub(crate) const RD: u8 = 5;
    pub(crate) const VR: u8 = 6;
    pub(crate) const VL: u8 = 7;
    pub(crate) const HD: u8 = 8;
    pub(crate) const HU: u8 = 9;
}

/// The 4×4 mode a whole-block mode stands for, as context for 4×4 modes.
pub(crate) const fn implied_sub_mode(mode: u8) -> u8 {
    match mode {
        V => sub::VE,
        H => sub::HE,
        TM => sub::TM,
        _ => sub::DC,
    }
}

fn avg3(a: u8, b: u8, c: u8) -> u8 {
    ((u16::from(a) + 2 * u16::from(b) + u16::from(c) + 2) >> 2) as u8
}

fn avg2(a: u8, b: u8) -> u8 {
    ((u16::from(a) + u16::from(b) + 1) >> 1) as u8
}

/// Prediction of a `size`×`size` block whose top-left pixel is at (1, 1) of
/// a work area of stride `stride`. DC uses only the sides that exist.
pub(crate) fn predict_block(
    ws: &[u8],
    stride: usize,
    size: usize,
    mode: u8,
    above: bool,
    left: bool,
    out: &mut [u8],
) {
    match mode {
        V => {
            for y in 0..size {
                out[y * size..(y + 1) * size].copy_from_slice(&ws[1..=size]);
            }
        }
        H => {
            for y in 0..size {
                out[y * size..(y + 1) * size].fill(ws[(y + 1) * stride]);
            }
        }
        TM => {
            let p = i32::from(ws[0]);
            for y in 0..size {
                let l = i32::from(ws[(y + 1) * stride]) - p;
                for x in 0..size {
                    out[y * size + x] = (l + i32::from(ws[1 + x])).clamp(0, 255) as u8;
                }
            }
        }
        _ => {
            let mut sum = 0_u32;
            let mut shift = if size == 8 { 2 } else { 3 };
            if left {
                sum += (0..size).map(|y| u32::from(ws[(y + 1) * stride])).sum::<u32>();
                shift += 1;
            }
            if above {
                sum += ws[1..=size].iter().map(|&v| u32::from(v)).sum::<u32>();
                shift += 1;
            }
            let dc = if left || above { (sum + (1 << (shift - 1))) >> shift } else { 128 };
            out[..size * size].fill(dc as u8);
        }
    }
}

/// Prediction of the 4×4 block at (`x0`, `y0`) of the luma work area.
pub(crate) fn predict_sub(ws: &[u8; LS * 17], x0: usize, y0: usize, mode: u8) -> [u8; 16] {
    let at = |x: usize, y: usize| ws[y * LS + x];
    let p = at(x0 - 1, y0 - 1);
    let a: [u8; 8] = std::array::from_fn(|i| at(x0 + i, y0 - 1));
    let l: [u8; 4] = std::array::from_fn(|i| at(x0 - 1, y0 + i));
    // The edge from the bottom left up to the top right: L3 L2 L1 L0 P A0..A3.
    let e = [l[3], l[2], l[1], l[0], p, a[0], a[1], a[2], a[3]];
    let mut o = [0_u8; 16];
    let mut set = |x: usize, y: usize, v: u8| o[y * 4 + x] = v;
    match mode {
        sub::TM => {
            for y in 0..4 {
                for x in 0..4 {
                    let v = i32::from(l[y]) - i32::from(p) + i32::from(a[x]);
                    set(x, y, v.clamp(0, 255) as u8);
                }
            }
        }
        sub::VE => {
            let row = [
                avg3(p, a[0], a[1]),
                avg3(a[0], a[1], a[2]),
                avg3(a[1], a[2], a[3]),
                avg3(a[2], a[3], a[4]),
            ];
            for y in 0..4 {
                for x in 0..4 {
                    set(x, y, row[x]);
                }
            }
        }
        sub::HE => {
            let col = [
                avg3(p, l[0], l[1]),
                avg3(l[0], l[1], l[2]),
                avg3(l[1], l[2], l[3]),
                avg3(l[2], l[3], l[3]),
            ];
            for y in 0..4 {
                for x in 0..4 {
                    set(x, y, col[y]);
                }
            }
        }
        sub::LD => {
            let v: [u8; 7] = std::array::from_fn(|i| avg3(a[i], a[i + 1], a[(i + 2).min(7)]));
            for y in 0..4 {
                for x in 0..4 {
                    set(x, y, v[x + y]);
                }
            }
        }
        sub::RD => {
            let v: [u8; 7] = std::array::from_fn(|i| avg3(e[i], e[i + 1], e[i + 2]));
            for y in 0..4 {
                for x in 0..4 {
                    set(x, y, v[3 - y + x]);
                }
            }
        }
        sub::VR => {
            set(0, 3, avg3(e[1], e[2], e[3]));
            set(0, 2, avg3(e[2], e[3], e[4]));
            set(1, 3, avg3(e[3], e[4], e[5]));
            set(0, 1, avg3(e[3], e[4], e[5]));
            set(1, 2, avg2(e[4], e[5]));
            set(0, 0, avg2(e[4], e[5]));
            set(2, 3, avg3(e[4], e[5], e[6]));
            set(1, 1, avg3(e[4], e[5], e[6]));
            set(2, 2, avg2(e[5], e[6]));
            set(1, 0, avg2(e[5], e[6]));
            set(3, 3, avg3(e[5], e[6], e[7]));
            set(2, 1, avg3(e[5], e[6], e[7]));
            set(3, 2, avg2(e[6], e[7]));
            set(2, 0, avg2(e[6], e[7]));
            set(3, 1, avg3(e[6], e[7], e[8]));
            set(3, 0, avg2(e[7], e[8]));
        }
        sub::VL => {
            set(0, 0, avg2(a[0], a[1]));
            set(0, 1, avg3(a[0], a[1], a[2]));
            set(0, 2, avg2(a[1], a[2]));
            set(1, 0, avg2(a[1], a[2]));
            set(1, 1, avg3(a[1], a[2], a[3]));
            set(0, 3, avg3(a[1], a[2], a[3]));
            set(1, 2, avg2(a[2], a[3]));
            set(2, 0, avg2(a[2], a[3]));
            set(1, 3, avg3(a[2], a[3], a[4]));
            set(2, 1, avg3(a[2], a[3], a[4]));
            set(2, 2, avg2(a[3], a[4]));
            set(3, 0, avg2(a[3], a[4]));
            set(2, 3, avg3(a[3], a[4], a[5]));
            set(3, 1, avg3(a[3], a[4], a[5]));
            set(3, 2, avg3(a[4], a[5], a[6]));
            set(3, 3, avg3(a[5], a[6], a[7]));
        }
        sub::HD => {
            set(0, 3, avg2(e[0], e[1]));
            set(1, 3, avg3(e[0], e[1], e[2]));
            set(0, 2, avg2(e[1], e[2]));
            set(2, 3, avg2(e[1], e[2]));
            set(1, 2, avg3(e[1], e[2], e[3]));
            set(3, 3, avg3(e[1], e[2], e[3]));
            set(2, 2, avg2(e[2], e[3]));
            set(0, 1, avg2(e[2], e[3]));
            set(3, 2, avg3(e[2], e[3], e[4]));
            set(1, 1, avg3(e[2], e[3], e[4]));
            set(2, 1, avg2(e[3], e[4]));
            set(0, 0, avg2(e[3], e[4]));
            set(3, 1, avg3(e[3], e[4], e[5]));
            set(1, 0, avg3(e[3], e[4], e[5]));
            set(2, 0, avg3(e[4], e[5], e[6]));
            set(3, 0, avg3(e[5], e[6], e[7]));
        }
        sub::HU => {
            set(0, 0, avg2(l[0], l[1]));
            set(1, 0, avg3(l[0], l[1], l[2]));
            set(2, 0, avg2(l[1], l[2]));
            set(0, 1, avg2(l[1], l[2]));
            set(3, 0, avg3(l[1], l[2], l[3]));
            set(1, 1, avg3(l[1], l[2], l[3]));
            set(2, 1, avg2(l[2], l[3]));
            set(0, 2, avg2(l[2], l[3]));
            set(3, 1, avg3(l[2], l[3], l[3]));
            set(1, 2, avg3(l[2], l[3], l[3]));
            for (x, y) in [(2, 2), (3, 2), (0, 3), (1, 3), (2, 3), (3, 3)] {
                set(x, y, l[3]);
            }
        }
        _ => {
            let sum: u32 = a[..4].iter().chain(&l).map(|&v| u32::from(v)).sum();
            o.fill(((sum + 4) >> 3) as u8);
        }
    }
    o
}
