//! RGB to the YUV 4:2:0 planes VP8 codes, padded to whole macroblocks.
//!
//! The matrix is the BT.601 one libwebp uses, the inverse of what WebP
//! decoders apply. Chroma averages each 2×2 block, which the decoders' fancy
//! upsampling places at the block's center.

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
    reason = "style lints relaxed for dense codec arithmetic; 8-bit samples in fixed point; positions clamped to the image"
)]

use rupamotion_image_core::Result;

use crate::alloc;

const FIX: i32 = 16;

fn y_of(r: i32, g: i32, b: i32) -> u8 {
    ((16839 * r + 33059 * g + 6420 * b + (1 << (FIX - 1)) + (16 << FIX)) >> FIX).clamp(0, 255) as u8
}

/// U and V of the sum of four pixels' channels.
fn uv_of(r: i32, g: i32, b: i32) -> (u8, u8) {
    let half = 1 << (FIX + 1);
    let u = (-9719 * r - 19081 * g + 28800 * b + (128 << (FIX + 2)) + half) >> (FIX + 2);
    let v = (28800 * r - 24116 * g - 4684 * b + (128 << (FIX + 2)) + half) >> (FIX + 2);
    (u.clamp(0, 255) as u8, v.clamp(0, 255) as u8)
}

/// The three planes of an image, each padded to whole macroblocks by
/// repeating the last row and column.
pub(crate) struct Planes {
    pub(crate) y: Vec<u8>,
    pub(crate) u: Vec<u8>,
    pub(crate) v: Vec<u8>,
    /// Macroblocks across and down.
    pub(crate) mbw: usize,
    pub(crate) mbh: usize,
}

impl Planes {
    pub(crate) fn y_stride(&self) -> usize {
        self.mbw * 16
    }

    pub(crate) fn uv_stride(&self) -> usize {
        self.mbw * 8
    }
}

/// Converts RGBA pixels (alpha ignored) of `width` × `height`: with `sharp`,
/// chroma and luma refined so that what decoders show comes closer to the
/// pixels (see [`sharpen`]).
pub(crate) fn from_rgba(rgba: &[u8], width: usize, height: usize, sharp: bool) -> Result<Planes> {
    let (mbw, mbh) = (width.div_ceil(16), height.div_ceil(16));
    let (ys, cs) = (mbw * 16, mbw * 8);
    let mut y = alloc::filled(0_u8, ys * mbh * 16)?;
    let mut u = alloc::filled(0_u8, cs * mbh * 8)?;
    let mut v = alloc::filled(0_u8, cs * mbh * 8)?;
    let px = |x: usize, yy: usize| {
        let i = (yy.min(height - 1) * width + x.min(width - 1)) * 4;
        (i32::from(rgba[i]), i32::from(rgba[i + 1]), i32::from(rgba[i + 2]))
    };
    for row in 0..mbh * 16 {
        for col in 0..ys {
            let (r, g, b) = px(col, row);
            y[row * ys + col] = y_of(r, g, b);
        }
    }
    let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
    for row in 0..mbh * 8 {
        for col in 0..cs {
            let (cx, cy) = (col.min(cw - 1) * 2, row.min(ch - 1) * 2);
            let mut sum = (0, 0, 0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (r, g, b) = px(cx + dx, cy + dy);
                sum = (sum.0 + r, sum.1 + g, sum.2 + b);
            }
            let (uu, vv) = uv_of(sum.0, sum.1, sum.2);
            u[row * cs + col] = uu;
            v[row * cs + col] = vv;
        }
    }
    let mut planes = Planes { y, u, v, mbw, mbh };
    if sharp && width > 1 && height > 1 {
        sharpen(&mut planes, rgba, width, height)?;
    }
    Ok(planes)
}

/// Rounds of refinement in [`sharpen`] (two did better than four on our
/// photographs).
const SHARP_ROUNDS: usize = 2;

/// Whether `rgba` looks like a photograph: under a quarter of its 4×4
/// blocks of one color (photographs have almost none; screenshots and flat
/// graphics most).
/// Sharp YUV pays there by every measure; on flat graphics and screenshots
/// it gains PSNR but loses SSIM, so they keep the plain conversion, as
/// libwebp's default does.
pub(crate) fn photographic(rgba: &[u8], width: usize, height: usize) -> bool {
    let (bw, bh) = (width / 4, height / 4);
    if bw == 0 || bh == 0 {
        return false;
    }
    let mut flat = 0;
    for by in 0..bh {
        for bx in 0..bw {
            let at = |x: usize, y: usize| {
                let i = ((by * 4 + y) * width + bx * 4 + x) * 4;
                &rgba[i..i + 3]
            };
            let first = at(0, 0);
            if (0..4).all(|y| (0..4).all(|x| at(x, y) == first)) {
                flat += 1;
            }
        }
    }
    flat * 4 < bw * bh
}

/// Row `y` of the decoders' "fancy" upsampling of one chroma plane of `cw` ×
/// `ch`: each pixel weighs the nearest sample 9, the next across and down 3
/// each, the diagonal 1.
fn upsample_row(c: &[f32], cw: usize, ch: usize, y: usize, out: &mut [f32]) {
    // Nearest and next sample along one axis for position p.
    let pair = |p: usize, n: usize| {
        let near = (p / 2).min(n - 1);
        let far = if p.is_multiple_of(2) { near.saturating_sub(1) } else { (near + 1).min(n - 1) };
        (near, far)
    };
    let (ny, fy) = pair(y, ch);
    for (x, out) in out.iter_mut().enumerate() {
        let (nx, fx) = pair(x, cw);
        *out = (9.0 * c[ny * cw + nx]
            + 3.0 * c[ny * cw + fx]
            + 3.0 * c[fy * cw + nx]
            + c[fy * cw + fx])
            / 16.0;
    }
}

/// Refines the planes as libwebp's "sharp YUV" does: averaging chroma over
/// 2×2 pixels blurs colors across edges once decoders upsample it, so each
/// round upsamples the chroma as they do, sets each luma to the one that
/// best gives back its pixel, and moves each chroma sample by the color
/// error left in its 2×2 pixels. Upsampled rows are made as they are needed:
/// whole planes of floats would take several times the image's memory.
fn sharpen(planes: &mut Planes, rgba: &[u8], width: usize, height: usize) -> Result<()> {
    let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
    let (ys, cs) = (planes.y_stride(), planes.uv_stride());
    let target = |i: usize| -> [f32; 3] { std::array::from_fn(|k| f32::from(rgba[i * 4 + k])) };
    let floats = |plane: &[u8]| {
        alloc::collected((0..cw * ch).map(|i| f32::from(plane[i / cw * cs + i % cw]) - 128.0))
    };
    let (mut u, mut v) = (floats(&planes.u)?, floats(&planes.v)?);
    let (mut uu, mut vu) = (vec![0.0_f32; width], vec![0.0_f32; width]);
    // The decoders' matrix, from (Y - 16, U - 128, V - 128).
    let chroma = |u: f32, v: f32| [1.596 * v, -0.392 * u - 0.813 * v, 2.017 * u];
    // The luma whose pixel is closest to the target in R, G and B, less 16.
    let luma = |t: [f32; 3], c: [f32; 3]| (t[0] - c[0] + t[1] - c[1] + t[2] - c[2]) / (3.0 * 1.164);
    let mut err = alloc::filled([0.0_f32; 3], cw * ch)?;
    for _ in 0..SHARP_ROUNDS {
        err.fill([0.0; 3]);
        for row in 0..height {
            upsample_row(&u, cw, ch, row, &mut uu);
            upsample_row(&v, cw, ch, row, &mut vu);
            for col in 0..width {
                let c = chroma(uu[col], vu[col]);
                let t = target(row * width + col);
                let luma = luma(t, c).clamp(-16.0, 239.0);
                let e = &mut err[row / 2 * cw + col / 2];
                for k in 0..3 {
                    let shown = (1.164 * luma + c[k]).clamp(0.0, 255.0);
                    e[k] += t[k] - shown;
                }
            }
        }
        for (k, e) in err.iter().enumerate() {
            // The block's mean error as chroma (the luma part goes to luma
            // next round).
            let (r, g, b) = (e[0] / 4.0, e[1] / 4.0, e[2] / 4.0);
            u[k] = (u[k] - 0.1483 * r - 0.2911 * g + 0.4395 * b).clamp(-128.0, 127.0);
            v[k] = (v[k] + 0.4395 * r - 0.3680 * g - 0.0715 * b).clamp(-128.0, 127.0);
        }
    }
    let byte = |x: f32| x.round().clamp(0.0, 255.0) as u8;
    // Luma for the chroma as it ends.
    for row in 0..planes.mbh * 16 {
        let from = row.min(height - 1);
        if row == from {
            upsample_row(&u, cw, ch, row, &mut uu);
            upsample_row(&v, cw, ch, row, &mut vu);
        }
        for col in 0..ys {
            let x = col.min(width - 1);
            let y = luma(target(from * width + x), chroma(uu[x], vu[x])) + 16.0;
            planes.y[row * ys + col] = byte(y.clamp(0.0, 255.0));
        }
    }
    for row in 0..planes.mbh * 8 {
        for col in 0..cs {
            let k = row.min(ch - 1) * cw + col.min(cw - 1);
            planes.u[row * cs + col] = byte(u[k] + 128.0);
            planes.v[row * cs + col] = byte(v[k] + 128.0);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{from_rgba, photographic, upsample_row};

    fn upsample(c: &[f32], cw: usize, ch: usize, width: usize, height: usize) -> Vec<f32> {
        let mut out = vec![0.0; width * height];
        for (y, row) in out.chunks_mut(width).enumerate() {
            upsample_row(c, cw, ch, y, row);
        }
        out
    }

    /// What decoders show for the planes, as R, G, B per pixel.
    fn shown(rgba: &[u8], width: usize, height: usize, sharp: bool) -> Vec<f32> {
        let p = from_rgba(rgba, width, height, sharp).unwrap();
        let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
        let plane = |c: &[u8]| -> Vec<f32> {
            (0..cw * ch).map(|i| f32::from(c[i / cw * p.uv_stride() + i % cw]) - 128.0).collect()
        };
        let (u, v) = (
            upsample(&plane(&p.u), cw, ch, width, height),
            upsample(&plane(&p.v), cw, ch, width, height),
        );
        (0..width * height)
            .flat_map(|i| {
                let y = 1.164 * (f32::from(p.y[i / width * p.y_stride() + i % width]) - 16.0);
                [y + 1.596 * v[i], y - 0.392 * u[i] - 0.813 * v[i], y + 2.017 * u[i]]
                    .map(|c| c.clamp(0.0, 255.0))
            })
            .collect()
    }

    #[test]
    fn sharp_conversion_keeps_colored_edges_closer() {
        // Red strokes one pixel wide on white, at odd columns.
        let (width, height) = (17, 9);
        let rgba: Vec<u8> = (0..width * height)
            .flat_map(|i| if (i % width) % 4 == 1 { [200, 20, 30, 255] } else { [255; 4] })
            .collect();
        let error = |sharp| -> f32 {
            let s = shown(&rgba, width, height, sharp);
            rgba.as_chunks::<4>()
                .0
                .iter()
                .zip(s.as_chunks::<3>().0)
                .map(|(t, s)| (0..3).map(|k| (f32::from(t[k]) - s[k]).powi(2)).sum::<f32>())
                .sum()
        };
        assert!(error(true) < error(false) * 0.8, "{} vs {}", error(true), error(false));
    }

    #[test]
    fn flat_images_are_not_photographic() {
        let white = vec![255_u8; 16 * 16 * 4];
        assert!(!photographic(&white, 16, 16));
        let mut seed = 1_u32;
        let noise: Vec<u8> = (0..16 * 16 * 4)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (seed >> 24) as u8
            })
            .collect();
        assert!(photographic(&noise, 16, 16));
    }
}
