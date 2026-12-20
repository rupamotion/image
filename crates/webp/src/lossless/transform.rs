//! VP8L transforms: subtract green, spatial prediction, cross-color and color
//! indexing (palette), each with the choices an encoder makes for it.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "pixel channels are bytes and positions stay below the pixel count"
)]

use super::codes::nlog2n;

const fn channel(p: u32, shift: u32) -> u32 {
    (p >> shift) & 0xff
}

/// Per-channel sum or difference, each channel modulo 256.
#[cfg(test)]
pub(crate) fn add_pixels(a: u32, b: u32) -> u32 {
    let (a, b) = (a.to_le_bytes(), b.to_le_bytes());
    u32::from_le_bytes([
        a[0].wrapping_add(b[0]),
        a[1].wrapping_add(b[1]),
        a[2].wrapping_add(b[2]),
        a[3].wrapping_add(b[3]),
    ])
}

pub(crate) fn sub_pixels(a: u32, b: u32) -> u32 {
    let (a, b) = (a.to_le_bytes(), b.to_le_bytes());
    u32::from_le_bytes([
        a[0].wrapping_sub(b[0]),
        a[1].wrapping_sub(b[1]),
        a[2].wrapping_sub(b[2]),
        a[3].wrapping_sub(b[3]),
    ])
}

/// Subtracts green from red and blue.
pub(crate) fn subtract_green(argb: &mut [u32]) {
    for p in argb {
        let g = (*p >> 8) & 0xff;
        let rb = (*p & 0x00ff_00ff).wrapping_add(0x0100_0100).wrapping_sub((g << 16) | g);
        *p = (*p & 0xff00_ff00) | (rb & 0x00ff_00ff);
    }
}

const fn average2(a: u32, b: u32) -> u32 {
    (((a ^ b) & 0xfefe_fefe) >> 1) + (a & b)
}

fn select(l: u32, t: u32, tl: u32) -> u32 {
    let mut pl = 0_i32;
    let mut pt = 0_i32;
    for shift in [24, 16, 8, 0] {
        let (lc, tc, tlc) =
            (channel(l, shift) as i32, channel(t, shift) as i32, channel(tl, shift) as i32);
        pl += (tc - tlc).abs();
        pt += (lc - tlc).abs();
    }
    if pl < pt { l } else { t }
}

fn clamp_add_subtract_full(a: u32, b: u32, c: u32) -> u32 {
    let mut out = 0;
    for shift in [24, 16, 8, 0] {
        let v = channel(a, shift) as i32 + channel(b, shift) as i32 - channel(c, shift) as i32;
        out |= (v.clamp(0, 255) as u32) << shift;
    }
    out
}

fn clamp_add_subtract_half(a: u32, b: u32) -> u32 {
    let mut out = 0;
    for shift in [24, 16, 8, 0] {
        let (x, y) = (channel(a, shift) as i32, channel(b, shift) as i32);
        out |= ((x + (x - y) / 2).clamp(0, 255) as u32) << shift;
    }
    out
}

/// The 14 predictors, from the left, top, top-right and top-left pixels.
pub(crate) fn predict(mode: u8, l: u32, t: u32, tr: u32, tl: u32) -> u32 {
    match mode {
        0 => 0xff00_0000,
        1 => l,
        2 => t,
        3 => tr,
        4 => tl,
        5 => average2(average2(l, tr), t),
        6 => average2(l, tl),
        7 => average2(l, t),
        8 => average2(tl, t),
        9 => average2(t, tr),
        10 => average2(average2(l, tl), average2(t, tr)),
        11 => select(l, t, tl),
        12 => clamp_add_subtract_full(l, t, tl),
        _ => clamp_add_subtract_half(average2(l, t), tl),
    }
}

/// The prediction of pixel `i` (at `x`, `y`) of `argb` under `mode`,
/// following the rules for the first row and column.
fn prediction(argb: &[u32], width: usize, i: usize, x: usize, y: usize, mode: u8) -> u32 {
    if y == 0 {
        return if x == 0 { 0xff00_0000 } else { argb[i - 1] };
    }
    if x == 0 {
        return argb[i - width];
    }
    // The top-right of the last column is the first pixel of this row.
    predict(mode, argb[i - 1], argb[i - width], argb[i - width + 1], argb[i - width - 1])
}

/// Bits added to the total entropy of `acc` by adding `tile`.
fn added_bits(
    acc: &[[u32; 256]; 4],
    tile: &[[u32; 256]; 4],
    acc_total: u32,
    tile_total: u32,
) -> f64 {
    let mut bits = 0.0;
    for c in 0..4 {
        bits += nlog2n(acc_total + tile_total) - nlog2n(acc_total);
        for v in 0..256 {
            let t = tile[c][v];
            if t > 0 {
                let a = acc[c][v];
                bits -= nlog2n(a + t) - nlog2n(a);
            }
        }
    }
    bits
}

fn tile_histogram(residuals: impl Iterator<Item = u32>) -> ([[u32; 256]; 4], u32) {
    let mut h = [[0_u32; 256]; 4];
    let mut n = 0;
    for r in residuals {
        h[0][channel(r, 24) as usize] += 1;
        h[1][channel(r, 16) as usize] += 1;
        h[2][channel(r, 8) as usize] += 1;
        h[3][channel(r, 0) as usize] += 1;
        n += 1;
    }
    (h, n)
}

/// Chooses a predictor per tile of `1 << bits` pixels, each the one that adds
/// the fewest bits to the residuals chosen so far, and returns the modes.
/// (Choosing each tile again against all the others' residuals was tried: it
/// made photographs slightly larger.)
pub(crate) fn choose_predictors(argb: &[u32], width: usize, bits: u8, modes: &[u8]) -> Vec<u8> {
    let height = argb.len() / width;
    let tile = 1_usize << bits;
    let (tiles_w, tiles_h) = (width.div_ceil(tile), height.div_ceil(tile));
    let mut acc = [[0_u32; 256]; 4];
    let mut acc_total = 0_u32;
    let mut chosen = Vec::with_capacity(tiles_w * tiles_h);
    let mut residuals = Vec::with_capacity(tile * tile);
    for ty in 0..tiles_h {
        for tx in 0..tiles_w {
            let (x0, y0) = (tx * tile, ty * tile);
            let (x1, y1) = ((x0 + tile).min(width), (y0 + tile).min(height));
            let mut best = (f64::INFINITY, 0_u8, [[0_u32; 256]; 4], 0_u32);
            for &mode in modes {
                residuals.clear();
                for y in y0..y1 {
                    for x in x0..x1 {
                        let i = y * width + x;
                        residuals.push(sub_pixels(argb[i], prediction(argb, width, i, x, y, mode)));
                    }
                }
                let (h, n) = tile_histogram(residuals.iter().copied());
                let bits = added_bits(&acc, &h, acc_total, n);
                if bits < best.0 {
                    best = (bits, mode, h, n);
                }
            }
            for c in 0..4 {
                for v in 0..256 {
                    acc[c][v] += best.2[c][v];
                }
            }
            acc_total += best.3;
            chosen.push(best.1);
        }
    }
    chosen
}

/// Replaces `argb` with its residuals under the chosen modes.
pub(crate) fn apply_predictors(argb: &mut [u32], width: usize, bits: u8, modes: &[u8]) {
    let height = argb.len() / width;
    let tiles_w = width.div_ceil(1 << bits);
    let original = argb.to_vec();
    for y in 0..height {
        for x in 0..width {
            let i = y * width + x;
            let mode = modes[(y >> bits) * tiles_w + (x >> bits)];
            argb[i] = sub_pixels(original[i], prediction(&original, width, i, x, y, mode));
        }
    }
}

/// `(t · c) >> 5` with both as signed bytes.
const fn delta(t: i8, c: i8) -> i32 {
    (t as i32 * c as i32) >> 5
}

/// Multipliers of the cross-color transform for one tile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Multipliers {
    pub(crate) green_to_red: i8,
    pub(crate) green_to_blue: i8,
    pub(crate) red_to_blue: i8,
}

impl Multipliers {
    pub(crate) fn to_pixel(self) -> u32 {
        0xff00_0000
            | (u32::from(self.red_to_blue as u8) << 16)
            | (u32::from(self.green_to_blue as u8) << 8)
            | u32::from(self.green_to_red as u8)
    }

    fn apply(self, p: u32) -> u32 {
        let green = (p >> 8) as u8 as i8;
        let red = (p >> 16) as u8 as i8;
        let new_red = (i32::from(red as u8) - delta(self.green_to_red, green)) & 0xff;
        let new_blue =
            (i32::from(p as u8) - delta(self.green_to_blue, green) - delta(self.red_to_blue, red))
                & 0xff;
        (p & 0xff00_ff00) | ((new_red as u32) << 16) | new_blue as u32
    }
}

/// Entropy (in bits) of `values` combined with the accumulated `acc`, minus
/// that of `acc` alone.
fn channel_bits(acc: &[u32; 256], acc_total: u32, values: &[u32; 256], n: u32) -> f64 {
    let mut bits = nlog2n(acc_total + n) - nlog2n(acc_total);
    for v in 0..256 {
        let t = values[v];
        if t > 0 {
            bits -= nlog2n(acc[v] + t) - nlog2n(acc[v]);
        }
    }
    bits
}

/// Chooses cross-color multipliers per tile: green-to-red for the red
/// residuals, then green-to-blue and red-to-blue for the blue ones.
pub(crate) fn choose_multipliers(argb: &[u32], width: usize, bits: u8) -> Vec<Multipliers> {
    let height = argb.len() / width;
    let tile = 1_usize << bits;
    let (tiles_w, tiles_h) = (width.div_ceil(tile), height.div_ceil(tile));
    let mut acc_red = [0_u32; 256];
    let mut acc_blue = [0_u32; 256];
    let mut acc_total = 0_u32;
    let mut out = Vec::with_capacity(tiles_w * tiles_h);
    let mut pixels: Vec<(i8, i8, u8, u8)> = Vec::with_capacity(tile * tile);
    let mut prev = Multipliers::default();
    for ty in 0..tiles_h {
        for tx in 0..tiles_w {
            let (x0, y0) = (tx * tile, ty * tile);
            let (x1, y1) = ((x0 + tile).min(width), (y0 + tile).min(height));
            pixels.clear();
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = argb[y * width + x];
                    pixels.push((
                        (p >> 8) as u8 as i8,
                        (p >> 16) as u8 as i8,
                        (p >> 16) as u8,
                        p as u8,
                    ));
                }
            }
            let n = pixels.len() as u32;
            let red_cost = |g2r: i8| {
                let mut h = [0_u32; 256];
                for &(g, _, r, _) in &pixels {
                    h[((i32::from(r) - delta(g2r, g)) & 0xff) as usize] += 1;
                }
                channel_bits(&acc_red, acc_total, &h, n)
            };
            let blue_cost = |g2b: i8, r2b: i8| {
                let mut h = [0_u32; 256];
                for &(g, rs, _, b) in &pixels {
                    h[((i32::from(b) - delta(g2b, g) - delta(r2b, rs)) & 0xff) as usize] += 1;
                }
                channel_bits(&acc_blue, acc_total, &h, n)
            };
            // A coarse search, then finer steps around the best; the previous
            // tile's values and zero are tried as well.
            let refine = |cost: &dyn Fn(i8) -> f64, start: &[i8]| -> i8 {
                let mut best = (f64::INFINITY, 0_i8);
                for &v in start {
                    let c = cost(v);
                    if c < best.0 {
                        best = (c, v);
                    }
                }
                for v in (-128_i32..128).step_by(16) {
                    let c = cost(v as i8);
                    if c < best.0 {
                        best = (c, v as i8);
                    }
                }
                for step in [8_i32, 4, 2, 1] {
                    let center = i32::from(best.1);
                    for v in [center - step, center + step] {
                        if (-128..128).contains(&v) {
                            let c = cost(v as i8);
                            if c < best.0 {
                                best = (c, v as i8);
                            }
                        }
                    }
                }
                best.1
            };
            let g2r = refine(&red_cost, &[0, prev.green_to_red]);
            let mut g2b = refine(&|v| blue_cost(v, 0), &[0, prev.green_to_blue]);
            let r2b = refine(&|v| blue_cost(g2b, v), &[0, prev.red_to_blue]);
            g2b = refine(&|v| blue_cost(v, r2b), &[g2b]);
            let m = Multipliers { green_to_red: g2r, green_to_blue: g2b, red_to_blue: r2b };
            for &(g, rs, r, b) in &pixels {
                acc_red[((i32::from(r) - delta(m.green_to_red, g)) & 0xff) as usize] += 1;
                acc_blue[((i32::from(b) - delta(m.green_to_blue, g) - delta(m.red_to_blue, rs))
                    & 0xff) as usize] += 1;
            }
            acc_total += n;
            out.push(m);
            prev = m;
        }
    }
    out
}

/// Applies the cross-color transform with the chosen multipliers.
pub(crate) fn apply_multipliers(
    argb: &mut [u32],
    width: usize,
    bits: u8,
    multipliers: &[Multipliers],
) {
    let tiles_w = width.div_ceil(1 << bits);
    for (i, p) in argb.iter_mut().enumerate() {
        let (x, y) = (i % width, i / width);
        *p = multipliers[(y >> bits) * tiles_w + (x >> bits)].apply(*p);
    }
}

/// The distinct colors of `argb` if there are at most 256, sorted.
pub(crate) fn palette(argb: &[u32]) -> Option<Vec<u32>> {
    let mut colors: Vec<u32> = Vec::with_capacity(257);
    let mut last = None;
    for &p in argb {
        if last == Some(p) {
            continue;
        }
        last = Some(p);
        if let Err(at) = colors.binary_search(&p) {
            if colors.len() == 256 {
                return None;
            }
            colors.insert(at, p);
        }
    }
    Some(colors)
}

/// How many pixels share one byte for a palette of `len` colors, as a shift.
pub(crate) const fn bundle_bits(len: usize) -> u8 {
    match len {
        0..=2 => 3,
        3..=4 => 2,
        5..=16 => 1,
        _ => 0,
    }
}

/// The image of palette indexes, packed `1 << bundle_bits` to a pixel, and
/// its width. `colors` may be in any order.
pub(crate) fn index_image(argb: &[u32], width: usize, colors: &[u32]) -> (Vec<u32>, usize) {
    let mut lookup: Vec<(u32, u32)> = colors.iter().zip(0..).map(|(&c, i)| (c, i)).collect();
    lookup.sort_unstable();
    let height = argb.len() / width;
    let bits = bundle_bits(colors.len());
    let per = 1_usize << bits;
    let bits_per_index = 8 >> bits;
    let packed_w = width.div_ceil(per);
    let mut out = vec![0xff00_0000_u32; packed_w * height];
    let mut last: Option<(u32, u32)> = None;
    for y in 0..height {
        for x in 0..width {
            let p = argb[y * width + x];
            let index = match last {
                Some((color, index)) if color == p => index,
                _ => {
                    let found =
                        lookup.binary_search_by_key(&p, |&(c, _)| c).map_or(0, |at| lookup[at].1);
                    last = Some((p, found));
                    found
                }
            };
            out[y * packed_w + x / per] |= index << (8 + (x % per) * bits_per_index);
        }
    }
    (out, packed_w)
}

/// The palette as written: each entry minus the one before it.
pub(crate) fn palette_deltas(colors: &[u32]) -> Vec<u32> {
    let mut prev = 0;
    colors
        .iter()
        .map(|&c| {
            let d = sub_pixels(c, prev);
            prev = c;
            d
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Multipliers, add_pixels, delta, predict, sub_pixels, subtract_green};

    #[test]
    fn pixel_arithmetic_wraps_per_channel() {
        let (a, b) = (0x10ff_0080, 0x2001_ff81);
        assert_eq!(sub_pixels(a, b), 0xf0fe_01ff);
        assert_eq!(add_pixels(sub_pixels(a, b), b), a);
        let mut p = [0x8040_2010_u32];
        subtract_green(&mut p);
        assert_eq!(p[0], 0x8020_20f0);
    }

    #[test]
    fn predictors_follow_the_specification() {
        let (l, t, tr, tl) = (0x0a14_1e28, 0x3228_1e14, 0x0000_00ff, 0xff00_0000);
        assert_eq!(predict(7, l, t, tr, tl), 0x1e1e_1e1e);
        // Select: |T - TL| sums to 295, |L - TL| to 335, so L is taken.
        assert_eq!(predict(11, l, t, tr, tl), l);
        assert_eq!(predict(12, 0x0000_0080, 0x0000_0090, 0x0, 0x0000_0010), 0x0000_00ff);
    }

    #[test]
    fn cross_color_inverts() {
        let m = Multipliers { green_to_red: 37, green_to_blue: -90, red_to_blue: 12 };
        for p in [0xff12_3456_u32, 0x00ff_80ff, 0x7f00_ff00] {
            let t = m.apply(p);
            // The decoder's inverse.
            let green = (t >> 8) as u8 as i8;
            let red = ((i32::from((t >> 16) as u8) + delta(m.green_to_red, green)) & 0xff) as u32;
            let blue = ((i32::from(t as u8)
                + delta(m.green_to_blue, green)
                + delta(m.red_to_blue, red as u8 as i8))
                & 0xff) as u32;
            assert_eq!((t & 0xff00_ff00) | (red << 16) | blue, p);
        }
    }
}
