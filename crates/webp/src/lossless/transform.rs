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

use rupamotion_image_core::Result;

use super::codes::nlog2n;
use crate::alloc;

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
pub(crate) fn choose_predictors(
    argb: &[u32],
    width: usize,
    bits: u8,
    modes: &[u8],
) -> Result<Vec<u8>> {
    let height = argb.len() / width;
    let tile = 1_usize << bits;
    let (tiles_w, tiles_h) = (width.div_ceil(tile), height.div_ceil(tile));
    let mut acc = [[0_u32; 256]; 4];
    let mut acc_total = 0_u32;
    let mut chosen = alloc::with_capacity(tiles_w * tiles_h)?;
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
    Ok(chosen)
}

/// Replaces `argb` with its residuals under the chosen modes.
pub(crate) fn apply_predictors(argb: &mut [u32], width: usize, bits: u8, modes: &[u8]) {
    let height = argb.len() / width;
    let tiles_w = width.div_ceil(1 << bits);
    // Last to first, since a prediction reads only pixels before its own.
    for y in (0..height).rev() {
        for x in (0..width).rev() {
            let i = y * width + x;
            let mode = modes[(y >> bits) * tiles_w + (x >> bits)];
            argb[i] = sub_pixels(argb[i], prediction(argb, width, i, x, y, mode));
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
pub(crate) fn choose_multipliers(argb: &[u32], width: usize, bits: u8) -> Result<Vec<Multipliers>> {
    let height = argb.len() / width;
    let tile = 1_usize << bits;
    let (tiles_w, tiles_h) = (width.div_ceil(tile), height.div_ceil(tile));
    let mut acc_red = [0_u32; 256];
    let mut acc_blue = [0_u32; 256];
    let mut acc_total = 0_u32;
    let mut out = alloc::with_capacity(tiles_w * tiles_h)?;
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
    Ok(out)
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

/// The colors of an image that has at most 256, and its pixels as indexes.
pub(crate) struct Palette {
    /// The distinct colors, sorted.
    pub(crate) colors: Vec<u32>,
    /// Each pixel's index in `colors`.
    indexes: Vec<u8>,
}

impl Palette {
    /// The palette of `argb`, or `None` when it has over 256 colors.
    pub(crate) fn of(argb: &[u32]) -> Result<Option<Self>> {
        let mut colors: Vec<u32> = Vec::with_capacity(257);
        let mut last = None;
        for &p in argb {
            if last == Some(p) {
                continue;
            }
            last = Some(p);
            if let Err(at) = colors.binary_search(&p) {
                if colors.len() == 256 {
                    return Ok(None);
                }
                colors.insert(at, p);
            }
        }
        let mut last = (0, 0);
        let indexes = alloc::collected(argb.iter().map(|&p| {
            if last.0 != p || colors[last.1] != p {
                last = (p, colors.binary_search(&p).unwrap_or(0));
            }
            last.1 as u8
        }))?;
        Ok(Some(Self { colors, indexes }))
    }

    /// The order of `colors` as it is.
    pub(crate) fn sorted_order(&self) -> Vec<usize> {
        (0..self.colors.len()).collect()
    }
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

impl Palette {
    /// The image of indexes into the colors in `order`, packed
    /// `1 << bundle_bits` to a pixel, and its width.
    pub(crate) fn index_image(&self, width: usize, order: &[usize]) -> Result<(Vec<u32>, usize)> {
        let mut place = [0_u32; 256];
        for (at, &k) in (0..).zip(order) {
            place[k] = at;
        }
        let height = self.indexes.len() / width;
        let bits = bundle_bits(order.len());
        let per = 1_usize << bits;
        let bits_per_index = 8 >> bits;
        let packed_w = width.div_ceil(per);
        let mut out = alloc::with_capacity(packed_w * height)?;
        for row in self.indexes.chunks(width) {
            out.extend(row.chunks(per).map(|bundle| {
                let indexes = bundle.iter().zip(0..);
                indexes.fold(0xff00_0000, |pixel, (&index, x)| {
                    pixel | (place[usize::from(index)] << (8 + x * bits_per_index))
                })
            }));
        }
        Ok((out, packed_w))
    }
    /// The colors ordered so that those which touch in the image (left or top
    /// neighbors) get nearby indexes, which makes the indexes predictable from
    /// their neighbors (Zeng's method, as modified by libwebp: the next color
    /// is the one touching the placed ones most, put at the end it touches more).
    pub(crate) fn touch_order(&self, width: usize) -> Vec<usize> {
        touch_order(&self.colors, &self.indexes, width)
    }
}

fn touch_order(colors: &[u32], indexes: &[u8], width: usize) -> Vec<usize> {
    let n = colors.len();
    if n < 3 {
        return (0..n).collect();
    }
    let mut touch = vec![0_u64; n * n];
    for (i, &c) in indexes.iter().enumerate() {
        let c = c as usize;
        let mut count = |o: u8| {
            let o = usize::from(o);
            if o != c {
                touch[c * n + o] += 1;
                touch[o * n + c] += 1;
            }
        };
        if i % width != 0 {
            count(indexes[i - 1]);
        }
        if i >= width {
            count(indexes[i - width]);
        }
    }
    let (mut a, mut b, mut most) = (0, 1, 0);
    for i in 0..n {
        for j in i + 1..n {
            if touch[i * n + j] > most {
                (a, b, most) = (i, j, touch[i * n + j]);
            }
        }
    }
    let mut order = std::collections::VecDeque::from([a, b]);
    let mut placed = vec![false; n];
    placed[a] = true;
    placed[b] = true;
    let mut sums: Vec<u64> = (0..n).map(|k| touch[k * n + a] + touch[k * n + b]).collect();
    for _ in 2..n {
        let Some(next) = (0..n).filter(|&k| !placed[k]).max_by_key(|&k| (sums[k], usize::MAX - k))
        else {
            break;
        };
        // Weigh the touches by closeness to each end.
        let len = order.len() as u64;
        let (mut front, mut back) = (0, 0);
        for (pos, &k) in (0_u64..).zip(order.iter()) {
            let t = touch[next * n + k];
            front += t * (len - pos);
            back += t * (pos + 1);
        }
        if front > back {
            order.push_front(next);
        } else {
            order.push_back(next);
        }
        placed[next] = true;
        for (k, sum) in sums.iter_mut().enumerate() {
            *sum += touch[k * n + next];
        }
    }
    let mut order: Vec<usize> = order.into();
    move_colors(&mut order, &touch, n);
    // Also from colors ordered by brightness.
    let mut keyed: Vec<(u32, u32)> = (0..)
        .zip(colors)
        .map(|(k, &c)| (299 * channel(c, 16) + 587 * channel(c, 8) + 114 * channel(c, 0), k))
        .collect();
    keyed.sort_unstable();
    let mut bright: Vec<usize> = keyed.iter().map(|&(_, k)| k as usize).collect();
    move_colors(&mut bright, &touch, n);
    let (a, b) = (spread(&order, &touch, n), spread(&bright, &touch, n));
    if b < a {
        order = bright;
    }
    order
}

/// Moves single colors to the place where they lower [`spread`] most, while
/// any does.
fn move_colors(order: &mut Vec<usize>, touch: &[u64], n: usize) {
    let t = |a: usize, b: usize| touch[a * n + b] as i64;
    let row: Vec<i64> = (0..n).map(|a| (0..n).map(|b| t(a, b)).sum()).collect();
    // cut[b]: touches between order[..b] and order[b..].
    let cuts = |order: &[usize]| {
        let mut cut = vec![0_i64; order.len() + 1];
        for (b, &k) in order.iter().enumerate() {
            let left: i64 = order[..b].iter().map(|&j| t(j, k)).sum();
            cut[b + 1] = cut[b] + row[k] - 2 * left;
        }
        cut
    };
    let mut cut = cuts(order);
    for _ in 0..20 {
        let mut improved = false;
        for u in 0..n {
            let Some(from) = order.iter().position(|&k| k == u) else {
                continue;
            };
            let rest: Vec<usize> = order.iter().copied().filter(|&k| k != u).collect();
            // Cost of u at each slot b of `rest`: its own pairs, plus the
            // cut between rest[..b] and rest[b..] (whose pairs grow by one),
            // from the cuts of the whole order less u's own touches.
            let w: Vec<i64> = rest.iter().map(|&k| t(u, k)).collect();
            let mut own: i64 = w.iter().zip(1_i64..).map(|(&x, d)| x * d).sum();
            let (mut left_w, mut right_w) = (0_i64, w.iter().sum::<i64>());
            let mut best = (i64::MAX, 0);
            let mut current = 0;
            for b in 0..=rest.len() {
                let cut_rest = if b <= from { cut[b] - left_w } else { cut[b + 1] - right_w };
                let total = own + cut_rest;
                if b == from {
                    current = total;
                }
                if total < best.0 {
                    best = (total, b);
                }
                if b == rest.len() {
                    break;
                }
                own += left_w - (right_w - w[b]);
                left_w += w[b];
                right_w -= w[b];
            }
            if best.0 < current {
                let mut next = rest;
                next.insert(best.1, u);
                *order = next;
                cut = cuts(order);
                improved = true;
            }
        }
        if !improved {
            break;
        }
    }
}

/// The sum over touching pairs of touches times index distance.
fn spread(order: &[usize], touch: &[u64], n: usize) -> u64 {
    let mut pos = vec![0_u64; n];
    for (p, &k) in (0..).zip(order) {
        pos[k] = p;
    }
    let mut sum = 0;
    for u in 0..n {
        for v in u + 1..n {
            sum += touch[u * n + v] * pos[u].abs_diff(pos[v]);
        }
    }
    sum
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
    use super::{
        Multipliers, Palette, add_pixels, apply_predictors, delta, predict, prediction, spread,
        sub_pixels, subtract_green,
    };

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

    #[test]
    fn residuals_give_the_pixels_back() {
        let width = 9;
        let pixels: Vec<u32> = (0..width as u32 * 7).map(|i| i.wrapping_mul(0x0135_79bd)).collect();
        let modes = [11, 12, 13, 5, 3, 10];
        let mut residuals = pixels.clone();
        apply_predictors(&mut residuals, width, 2, &modes);
        // As a decoder does: first to last, from the pixels already back.
        for i in 0..residuals.len() {
            let (x, y) = (i % width, i / width);
            let p = prediction(&residuals, width, i, x, y, modes[y / 4 * 3 + x / 4]);
            residuals[i] = add_pixels(residuals[i], p);
        }
        assert_eq!(residuals, pixels);
    }

    #[test]
    fn index_images_bundle_small_palettes() {
        let palette = Palette::of(&[7, 7, 9, 7, 9, 9]).unwrap().unwrap();
        let (image, width) = palette.index_image(3, &palette.sorted_order()).unwrap();
        assert_eq!((image, width), (vec![0xff00_0400, 0xff00_0600], 1));
        // Colors in the other order: 9 is 0 and 7 is 1.
        let (image, _) = palette.index_image(3, &[1, 0]).unwrap();
        assert_eq!(image, [0xff00_0300, 0xff00_0100]);
        assert!(Palette::of(&(0..257).collect::<Vec<u32>>()).unwrap().is_none());
    }

    #[test]
    fn touch_order_keeps_every_color_and_brings_touching_ones_together() {
        // Stripes of colors 0, 5, 1, 4, 2, 3 (by value) side by side: the
        // order should follow the stripes.
        let colors: Vec<u32> = (0..6).map(|i| 0xff00_0000 | (i * 0x10)).collect();
        let stripes = [0, 5, 1, 4, 2, 3];
        let width = 24;
        let argb: Vec<u32> = (0..width * 8).map(|i| colors[stripes[i % width / 4]]).collect();
        let palette = Palette::of(&argb).unwrap().unwrap();
        assert_eq!(palette.colors, colors);
        let order = palette.touch_order(width);
        let ordered: Vec<u32> = order.iter().map(|&k| colors[k]).collect();
        let mut sorted = ordered.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, colors);
        let index = |c: u32| ordered.iter().position(|&o| o == c).unwrap();
        for pair in stripes.windows(2) {
            let (a, b) = (index(colors[pair[0]]), index(colors[pair[1]]));
            assert_eq!(a.abs_diff(b), 1, "{ordered:x?}");
        }
        let n = colors.len();
        let mut touch = vec![0; n * n];
        for pair in stripes.windows(2) {
            touch[pair[0] * n + pair[1]] = 1;
            touch[pair[1] * n + pair[0]] = 1;
        }
        assert_eq!(spread(&stripes, &touch, n), 5);
    }
}
