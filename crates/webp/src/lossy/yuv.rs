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

/// Converts RGBA pixels (alpha ignored) of `width` × `height`.
pub(crate) fn from_rgba(rgba: &[u8], width: usize, height: usize) -> Planes {
    let (mbw, mbh) = (width.div_ceil(16), height.div_ceil(16));
    let (ys, cs) = (mbw * 16, mbw * 8);
    let mut y = vec![0_u8; ys * mbh * 16];
    let mut u = vec![0_u8; cs * mbh * 8];
    let mut v = vec![0_u8; cs * mbh * 8];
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
    Planes { y, u, v, mbw, mbh }
}
