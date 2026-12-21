//! The VP8 lossy encoder: one key frame, intra coded.
//!
//! Every macroblock picks its prediction (a 16×16 mode, or a mode for each
//! of its sixteen 4×4 blocks; one of four modes for chroma) by rate and
//! distortion: the squared error of the reconstruction plus the bits its
//! tokens cost, weighted by a factor tied to the quantizer. Token
//! probabilities are then fitted to the frame, and the loop filter level is
//! chosen by decoding the frame at a few levels and keeping the one that
//! looks closest to the original.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names,
    clippy::similar_names,
    clippy::too_many_lines,
    clippy::type_complexity,
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    reason = "style lints relaxed for dense codec arithmetic; macroblock positions and 8-bit samples in fixed-size blocks"
)]

pub(crate) mod bool;
mod dct;
mod predict;
mod tables;
mod tokens;
mod yuv;

use rupamotion_image_core::{Effort, Error, Image, Limits, PixelFormat, Result};

use bool::{BoolWriter, bit_cost};
use dct::{fdct, fwht, idct, iwht};
use predict::{B, CS, DC, H, LS, TM, V, implied_sub_mode, predict_block, predict_sub};
use tables::{
    AC_QUANT, COEFF_PROBS, COEFF_UPDATE_PROBS, DC_QUANT, KEYFRAME_BPRED_MODE_PROBS,
    KEYFRAME_UV_MODE_PROBS, KEYFRAME_YMODE_PROBS, TokenProbs, ZIGZAG,
};
use tokens::{Sink, Stats, write_block};
use yuv::Planes;

/// Largest width or height VP8 stores.
pub(crate) const MAX_SIDE: u32 = 16_383;

// Mode trees: a positive entry is the index of the next node, any other is
// the negated leaf.
const YMODE_TREE: [i8; 8] = [-4, 2, 4, 6, 0, -1, -2, -3];
const UVMODE_TREE: [i8; 6] = [0, 2, -1, 4, -2, -3];
const BMODE_TREE: [i8; 18] = [0, 2, -1, 4, -2, 6, 8, 12, -3, 10, -5, -6, -4, 14, -7, 16, -8, -9];
const SEGMENT_TREE: [i8; 6] = [2, 4, 0, -1, -2, -3];

/// The branches (probability index, bit) from the root of `tree` to `leaf`.
fn tree_path(tree: &[i8], leaf: u8) -> Vec<(usize, bool)> {
    fn walk(tree: &[i8], node: usize, leaf: u8, path: &mut Vec<(usize, bool)>) -> bool {
        for bit in [false, true] {
            let child = tree[node + usize::from(bit)];
            path.push((node / 2, bit));
            let found = if child > 0 {
                walk(tree, child as usize, leaf, path)
            } else {
                (-child) as u8 == leaf
            };
            if found {
                return true;
            }
            path.pop();
        }
        false
    }
    let mut path = Vec::new();
    walk(tree, 0, leaf, &mut path);
    path
}

fn put_tree(w: &mut BoolWriter, tree: &[i8], probs: &[u8], leaf: u8) {
    for (node, bit) in tree_path(tree, leaf) {
        w.put(probs[node], bit);
    }
}

fn tree_cost(tree: &[i8], probs: &[u8], leaf: u8) -> u32 {
    tree_path(tree, leaf).iter().map(|&(node, bit)| bit_cost(probs[node], bit)).sum()
}

/// Mode costs in 1/256 bit, computed once.
struct ModeCosts {
    y: [u32; 5],
    uv: [u32; 4],
    /// By the modes above and to the left, then the mode.
    b: Box<[[[u32; 10]; 10]; 10]>,
}

impl ModeCosts {
    fn new() -> Self {
        let mut b = Box::new([[[0_u32; 10]; 10]; 10]);
        for (above, row) in b.iter_mut().enumerate() {
            for (left, costs) in row.iter_mut().enumerate() {
                for (mode, cost) in costs.iter_mut().enumerate() {
                    *cost =
                        tree_cost(&BMODE_TREE, &KEYFRAME_BPRED_MODE_PROBS[above][left], mode as u8);
                }
            }
        }
        Self {
            y: std::array::from_fn(|m| tree_cost(&YMODE_TREE, &KEYFRAME_YMODE_PROBS, m as u8)),
            uv: std::array::from_fn(|m| tree_cost(&UVMODE_TREE, &KEYFRAME_UV_MODE_PROBS, m as u8)),
            b,
        }
    }
}

/// Quantizer steps of one segment, as the decoder derives them.
#[derive(Debug, Clone, Copy)]
struct Quant {
    index: i32,
    y1: [i32; 2],
    y2: [i32; 2],
    uv: [i32; 2],
    /// Weight of one bit against squared error.
    lambda: f32,
}

impl Quant {
    fn new(index: i32, uv_dc_delta: i32, uv_ac_delta: i32, lambda_scale: f32) -> Self {
        let dc = |i: i32| i32::from(DC_QUANT[i.clamp(0, 127) as usize]);
        let ac = |i: i32| i32::from(AC_QUANT[i.clamp(0, 127) as usize]);
        let y1 = [dc(index), ac(index)];
        let y2 = [dc(index) * 2, (ac(index) * 155 / 100).max(8)];
        let uv = [dc(index + uv_dc_delta).min(132), ac(index + uv_ac_delta)];
        let lambda = lambda_scale * (y1[1] * y1[1]) as f32;
        Self { index, y1, y2, uv, lambda }
    }
}

/// The coded data of one macroblock.
#[derive(Debug, Clone)]
struct Mb {
    ymode: u8,
    bmodes: [u8; 16],
    uvmode: u8,
    segment: u8,
    skip: bool,
    /// Levels in scan order: Y blocks 0..16, U 16..20, V 20..24, Y2 24.
    levels: [[i16; 16]; 25],
}

/// Rounding biases (out of 256) of the quantizer, by DC and AC.
const BIAS_Y1: [i32; 2] = [96, 110];
const BIAS_Y2: [i32; 2] = [96, 108];
const BIAS_UV: [i32; 2] = [110, 115];

/// Quantizes the coefficients of one block (raster order) from scan
/// position `first`, returning levels in scan order and the dequantized
/// coefficients in raster order.
fn quantize(
    coefs: &[i32; 16],
    steps: [i32; 2],
    bias: [i32; 2],
    first: usize,
) -> ([i16; 16], [i32; 16]) {
    let mut levels = [0_i16; 16];
    let mut deq = [0_i32; 16];
    for i in first..16 {
        let pos = usize::from(ZIGZAG[i]);
        let k = usize::from(pos != 0);
        let (step, b) = (steps[k], bias[k]);
        let c = coefs[pos];
        let level = ((c.abs() * 256 + b * step) / (256 * step)).min(tokens::MAX_LEVEL);
        let level = if c < 0 { -level } else { level };
        levels[i] = level as i16;
        deq[pos] = level * step;
    }
    (levels, deq)
}

/// Sum of squared differences of two blocks.
fn sse(a: &[u8], b: &[u8]) -> u32 {
    a.iter().zip(b).map(|(&x, &y)| (i32::from(x) - i32::from(y)).pow(2) as u32).sum()
}

/// The reconstruction of `pred` plus the inverse transform of `deq`.
fn reconstruct(pred: &[u8; 16], deq: &[i32; 16]) -> [u8; 16] {
    let mut res = *deq;
    if res.iter().any(|&v| v != 0) {
        idct(&mut res);
    }
    std::array::from_fn(|i| (i32::from(pred[i]) + res[i]).clamp(0, 255) as u8)
}

/// Token cost of a block in 1/256 bit, and whether it has coefficients.
fn block_cost(
    probs: &TokenProbs,
    t: usize,
    ctx: usize,
    levels: &[i16; 16],
    first: usize,
) -> (u32, bool) {
    let mut cost = tokens::Cost { probs, total: 0 };
    let nz = write_block(&mut cost, t, ctx, levels, first);
    (cost.total, nz)
}

/// Takes no notice of anything written: for updating contexts.
struct Null;

impl Sink for Null {
    fn node(&mut self, _: usize, _: usize, _: usize, _: usize, _: bool) {}
    fn raw(&mut self, _: u8, _: bool) {}
}

/// Writes a macroblock's tokens, keeping the neighbor contexts as the
/// decoder does: Y2, four luma columns (rows for `left`), two U, two V.
fn write_mb_tokens<S: Sink>(s: &mut S, mb: &Mb, top: &mut [u8; 9], left: &mut [u8; 9]) {
    if mb.skip {
        if mb.ymode != B {
            top[0] = 0;
            left[0] = 0;
        }
        top[1..].fill(0);
        left[1..].fill(0);
        return;
    }
    let (t, first) = if mb.ymode == B {
        (3, 0)
    } else {
        let ctx = usize::from(top[0] + left[0]);
        let nz = u8::from(write_block(s, 1, ctx, &mb.levels[24], 0));
        top[0] = nz;
        left[0] = nz;
        (0, 1)
    };
    for y in 0..4 {
        for x in 0..4 {
            let ctx = usize::from(top[1 + x] + left[1 + y]);
            let nz = u8::from(write_block(s, t, ctx, &mb.levels[y * 4 + x], first));
            top[1 + x] = nz;
            left[1 + y] = nz;
        }
    }
    for (j, base) in [(5, 16), (7, 20)] {
        for y in 0..2 {
            for x in 0..2 {
                let ctx = usize::from(top[j + x] + left[j + y]);
                let nz = u8::from(write_block(s, 2, ctx, &mb.levels[base + y * 2 + x], 0));
                top[j + x] = nz;
                left[j + y] = nz;
            }
        }
    }
}

/// Everything the macroblock loop keeps between macroblocks.
struct State<'a> {
    planes: &'a Planes,
    recon_y: Vec<u8>,
    recon_u: Vec<u8>,
    recon_v: Vec<u8>,
    probs: TokenProbs,
    costs: &'a ModeCosts,
    top_nz: Vec<[u8; 9]>,
    left_nz: [u8; 9],
    top_b: Vec<[u8; 4]>,
    left_b: [u8; 4],
    /// Try all ten 4×4 modes (else the six most common).
    full_search: bool,
}

impl State<'_> {
    /// Quantizes a block, rounding with a dead zone. (A trellis search for
    /// the levels was tried: it lowered the squared error per byte but lost
    /// on SSIM, which smooth areas stripped of small coefficients hurt.)
    #[allow(
        clippy::unused_self,
        clippy::too_many_arguments,
        reason = "one signature for every block"
    )]
    fn quant(
        &self,
        coefs: &[i32; 16],
        steps: [i32; 2],
        bias: [i32; 2],
        first: usize,
        _t: usize,
        _ctx: usize,
        _lambda: f32,
    ) -> ([i16; 16], [i32; 16]) {
        quantize(coefs, steps, bias, first)
    }

    /// The luma work area of a macroblock, as the decoder builds it.
    fn luma_ws(&self, mbx: usize, mby: usize) -> [u8; LS * 17] {
        let mut ws = [0_u8; LS * 17];
        let stride = self.planes.y_stride();
        let r = &self.recon_y;
        if mby == 0 {
            ws[..LS].fill(127);
        } else {
            let above = (mby * 16 - 1) * stride + mbx * 16;
            ws[1..17].copy_from_slice(&r[above..above + 16]);
            if mbx + 1 == self.planes.mbw {
                ws[17..21].fill(r[above + 15]);
            } else {
                ws[17..21].copy_from_slice(&r[above + 16..above + 20]);
            }
            ws[0] = if mbx == 0 { 129 } else { r[above - 1] };
        }
        for y in [4, 8, 12] {
            let (head, tail) = ws.split_at_mut(y * LS);
            tail[17..21].copy_from_slice(&head[17..21]);
        }
        for y in 0..16 {
            ws[(y + 1) * LS] =
                if mbx == 0 { 129 } else { r[(mby * 16 + y) * stride + mbx * 16 - 1] };
        }
        ws
    }

    fn chroma_ws(&self, plane: &[u8], mbx: usize, mby: usize) -> [u8; CS * 9] {
        let mut ws = [0_u8; CS * 9];
        let stride = self.planes.uv_stride();
        if mby == 0 {
            ws[..CS].fill(127);
        } else {
            let above = (mby * 8 - 1) * stride + mbx * 8;
            ws[1..9].copy_from_slice(&plane[above..above + 8]);
            ws[0] = if mbx == 0 { 129 } else { plane[above - 1] };
        }
        for y in 0..8 {
            ws[(y + 1) * CS] =
                if mbx == 0 { 129 } else { plane[(mby * 8 + y) * stride + mbx * 8 - 1] };
        }
        ws
    }

    fn encode_mb(&mut self, mbx: usize, mby: usize, segment: u8, q: &Quant) -> Mb {
        let stride = self.planes.y_stride();
        let mut src = [0_u8; 256];
        for y in 0..16 {
            let at = (mby * 16 + y) * stride + mbx * 16;
            src[y * 16..y * 16 + 16].copy_from_slice(&self.planes.y[at..at + 16]);
        }
        let ws = self.luma_ws(mbx, mby);
        let lambda = q.lambda;
        let top = self.top_nz[mbx];
        let left = self.left_nz;

        // 16×16 modes.
        let mut best16: Option<(f32, u8, [[i16; 16]; 17], [u8; 256])> = None;
        for mode in [DC, V, H, TM] {
            let mut pred = [0_u8; 256];
            predict_block(&ws, LS, 16, mode, mby > 0, mbx > 0, &mut pred);
            let mut coefs = [[0_i32; 16]; 16];
            let mut dcs = [0_i32; 16];
            for b in 0..16 {
                let (bx, by) = (b % 4 * 4, b / 4 * 4);
                let mut diff = [0_i32; 16];
                for y in 0..4 {
                    for x in 0..4 {
                        let i = (by + y) * 16 + bx + x;
                        diff[y * 4 + x] = i32::from(src[i]) - i32::from(pred[i]);
                    }
                }
                coefs[b] = fdct(&diff);
                dcs[b] = coefs[b][0];
            }
            let y2_ctx = usize::from(top[0] + left[0]);
            let (y2_levels, y2_deq) = self.quant(&fwht(&dcs), q.y2, BIAS_Y2, 0, 1, y2_ctx, lambda);
            let mut dc_back = y2_deq;
            iwht(&mut dc_back);
            let mut levels = [[0_i16; 16]; 17];
            levels[16] = y2_levels;
            let mut recon = [0_u8; 256];
            let mut rate = self.costs.y[usize::from(mode)];
            let (mut tnz, mut lnz) = (top, left);
            let (c, nz) = block_cost(&self.probs, 1, usize::from(tnz[0] + lnz[0]), &y2_levels, 0);
            rate += c;
            tnz[0] = u8::from(nz);
            lnz[0] = u8::from(nz);
            for b in 0..16 {
                let (bx, by) = (b % 4, b / 4);
                let ctx = usize::from(tnz[1 + bx] + lnz[1 + by]);
                let (lv, mut deq) = self.quant(&coefs[b], q.y1, BIAS_Y1, 1, 0, ctx, lambda);
                deq[0] = dc_back[b];
                let mut p = [0_u8; 16];
                for y in 0..4 {
                    for x in 0..4 {
                        p[y * 4 + x] = pred[(by * 4 + y) * 16 + bx * 4 + x];
                    }
                }
                let rec = reconstruct(&p, &deq);
                for y in 0..4 {
                    recon[(by * 4 + y) * 16 + bx * 4..][..4]
                        .copy_from_slice(&rec[y * 4..y * 4 + 4]);
                }
                let (c, nz) =
                    block_cost(&self.probs, 0, usize::from(tnz[1 + bx] + lnz[1 + by]), &lv, 1);
                rate += c;
                tnz[1 + bx] = u8::from(nz);
                lnz[1 + by] = u8::from(nz);
                levels[b] = lv;
            }
            let score = sse(&src, &recon) as f32 + lambda * rate as f32 / 256.0;
            if best16.as_ref().is_none_or(|b| score < b.0) {
                best16 = Some((score, mode, levels, recon));
            }
        }

        // 4×4 modes, block by block.
        let mut ws4 = ws;
        let mut b_levels = [[0_i16; 16]; 16];
        let mut bmodes = [0_u8; 16];
        let mut score4 = lambda * self.costs.y[usize::from(B)] as f32 / 256.0;
        let (mut tnz, mut lnz) = (top, left);
        let candidates: &[u8] =
            if self.full_search { &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9] } else { &[0, 1, 2, 3, 4, 5] };
        let best16_score = best16.as_ref().map_or(f32::INFINITY, |b| b.0);
        for i in 0..16 {
            let (bx, by) = (i % 4, i / 4);
            let (x0, y0) = (1 + bx * 4, 1 + by * 4);
            let above = if by == 0 { self.top_b[mbx][bx] } else { bmodes[i - 4] };
            let left_mode = if bx == 0 { self.left_b[by] } else { bmodes[i - 1] };
            let mut s = [0_u8; 16];
            for y in 0..4 {
                for x in 0..4 {
                    s[y * 4 + x] = src[(by * 4 + y) * 16 + bx * 4 + x];
                }
            }
            let ctx = usize::from(tnz[1 + bx] + lnz[1 + by]);
            let mut best: Option<(f32, u8, [i16; 16], [u8; 16], bool)> = None;
            for &mode in candidates {
                let pred = predict_sub(&ws4, x0, y0, mode);
                let diff: [i32; 16] = std::array::from_fn(|k| i32::from(s[k]) - i32::from(pred[k]));
                let (lv, deq) = self.quant(&fdct(&diff), q.y1, BIAS_Y1, 0, 3, ctx, lambda);
                let rec = reconstruct(&pred, &deq);
                let (c, nz) = block_cost(&self.probs, 3, ctx, &lv, 0);
                let rate =
                    c + self.costs.b[usize::from(above)][usize::from(left_mode)][usize::from(mode)];
                let score = sse(&s, &rec) as f32 + lambda * rate as f32 / 256.0;
                if best.as_ref().is_none_or(|b| score < b.0) {
                    best = Some((score, mode, lv, rec, nz));
                }
            }
            let Some((score, mode, lv, rec, nz)) = best else { break };
            score4 += score;
            bmodes[i] = mode;
            b_levels[i] = lv;
            tnz[1 + bx] = u8::from(nz);
            lnz[1 + by] = u8::from(nz);
            for y in 0..4 {
                ws4[(y0 + y) * LS + x0..][..4].copy_from_slice(&rec[y * 4..y * 4 + 4]);
            }
            if score4 > best16_score {
                break;
            }
        }

        let mut mb = Mb {
            ymode: DC,
            bmodes: [0; 16],
            uvmode: DC,
            segment,
            skip: false,
            levels: [[0; 16]; 25],
        };
        let use_b = score4 < best16_score;
        let recon: [u8; 256] = if use_b {
            mb.ymode = B;
            mb.bmodes = bmodes;
            mb.levels[..16].copy_from_slice(&b_levels);
            std::array::from_fn(|k| ws4[(k / 16 + 1) * LS + 1 + k % 16])
        } else if let Some((_, mode, levels, recon)) = best16 {
            mb.ymode = mode;
            mb.levels[..16].copy_from_slice(&levels[..16]);
            mb.levels[24] = levels[16];
            recon
        } else {
            return mb;
        };
        for y in 0..16 {
            let at = (mby * 16 + y) * stride + mbx * 16;
            self.recon_y[at..at + 16].copy_from_slice(&recon[y * 16..y * 16 + 16]);
        }

        // Chroma.
        let cstride = self.planes.uv_stride();
        let mut src_uv = [[0_u8; 64]; 2];
        for (p, plane) in [&self.planes.u, &self.planes.v].into_iter().enumerate() {
            for y in 0..8 {
                let at = (mby * 8 + y) * cstride + mbx * 8;
                src_uv[p][y * 8..y * 8 + 8].copy_from_slice(&plane[at..at + 8]);
            }
        }
        let ws_uv =
            [self.chroma_ws(&self.recon_u, mbx, mby), self.chroma_ws(&self.recon_v, mbx, mby)];
        let mut best_uv: Option<(f32, u8, [[i16; 16]; 8], [[u8; 64]; 2])> = None;
        for mode in [DC, V, H, TM] {
            let mut rate = self.costs.uv[usize::from(mode)];
            let mut dist = 0;
            let mut levels = [[0_i16; 16]; 8];
            let mut recon = [[0_u8; 64]; 2];
            let (mut tnz, mut lnz) = (top, left);
            for p in 0..2 {
                let mut pred = [0_u8; 64];
                predict_block(&ws_uv[p], CS, 8, mode, mby > 0, mbx > 0, &mut pred);
                let j = 5 + 2 * p;
                for b in 0..4 {
                    let (bx, by) = (b % 2, b / 2);
                    let mut pb = [0_u8; 16];
                    let mut diff = [0_i32; 16];
                    for y in 0..4 {
                        for x in 0..4 {
                            let i = (by * 4 + y) * 8 + bx * 4 + x;
                            pb[y * 4 + x] = pred[i];
                            diff[y * 4 + x] = i32::from(src_uv[p][i]) - i32::from(pred[i]);
                        }
                    }
                    let ctx = usize::from(tnz[j + bx] + lnz[j + by]);
                    let (lv, deq) = self.quant(&fdct(&diff), q.uv, BIAS_UV, 0, 2, ctx, lambda);
                    let rec = reconstruct(&pb, &deq);
                    for y in 0..4 {
                        recon[p][(by * 4 + y) * 8 + bx * 4..][..4]
                            .copy_from_slice(&rec[y * 4..y * 4 + 4]);
                    }
                    let (c, nz) =
                        block_cost(&self.probs, 2, usize::from(tnz[j + bx] + lnz[j + by]), &lv, 0);
                    rate += c;
                    tnz[j + bx] = u8::from(nz);
                    lnz[j + by] = u8::from(nz);
                    levels[p * 4 + b] = lv;
                }
                dist += sse(&src_uv[p], &recon[p]);
            }
            let score = dist as f32 + lambda * rate as f32 / 256.0;
            if best_uv.as_ref().is_none_or(|b| score < b.0) {
                best_uv = Some((score, mode, levels, recon));
            }
        }
        if let Some((_, mode, levels, recon)) = best_uv {
            mb.uvmode = mode;
            mb.levels[16..24].copy_from_slice(&levels);
            for (p, plane) in [&mut self.recon_u, &mut self.recon_v].into_iter().enumerate() {
                for y in 0..8 {
                    let at = (mby * 8 + y) * cstride + mbx * 8;
                    plane[at..at + 8].copy_from_slice(&recon[p][y * 8..y * 8 + 8]);
                }
            }
        }
        mb.skip = mb.levels.iter().all(|b| b.iter().all(|&v| v == 0));

        // Contexts for the next macroblocks, as the decoder keeps them.
        let mut top_nz = self.top_nz[mbx];
        write_mb_tokens(&mut Null, &mb, &mut top_nz, &mut self.left_nz);
        self.top_nz[mbx] = top_nz;
        if mb.ymode == B {
            self.top_b[mbx] = [mb.bmodes[12], mb.bmodes[13], mb.bmodes[14], mb.bmodes[15]];
            self.left_b = [mb.bmodes[3], mb.bmodes[7], mb.bmodes[11], mb.bmodes[15]];
        } else {
            let implied = implied_sub_mode(mb.ymode);
            self.top_b[mbx] = [implied; 4];
            self.left_b = [implied; 4];
        }
        mb
    }
}

/// The quantizer index cwebp uses for `quality` (0..=100).
fn quality_to_index(quality: u8) -> i32 {
    let c = f64::from(quality.min(100)) / 100.0;
    let linear = if c < 0.75 { c * (2.0 / 3.0) } else { 2.0 * c - 1.0 };
    let compression = linear.cbrt();
    // Truncated, as cwebp does.
    (127.0 * (1.0 - compression)).clamp(0.0, 127.0) as i32
}

/// The coded frame, with everything but the loop filter settings fixed.
struct Frame {
    width: u32,
    height: u32,
    mbs: Vec<Mb>,
    mbw: usize,
    quants: Vec<Quant>,
    probs: TokenProbs,
    updated: Box<[[[[bool; 11]; 3]; 8]; 4]>,
    skip_prob: Option<u8>,
    tokens: Vec<u8>,
}

impl Frame {
    /// The `VP8 ` payload with loop filter `levels` (one per segment).
    fn write(&self, levels: &[u8]) -> Result<Vec<u8>> {
        let mut w = BoolWriter::default();
        w.literal(0, 1);
        w.literal(0, 1);
        let segments = self.quants.len();
        if segments > 1 {
            w.put(128, true);
            w.put(128, true);
            w.put(128, true);
            w.put(128, true);
            for s in 0..4 {
                w.signed(self.quants.get(s).map_or(0, |q| q.index), 7);
            }
            for s in 0..4 {
                w.signed(i32::from(levels.get(s).copied().unwrap_or(0)), 6);
            }
            let probs = segment_probs(&self.mbs);
            for p in probs {
                w.put(128, true);
                w.literal(u32::from(p), 8);
            }
        } else {
            w.put(128, false);
        }
        let frame_level = levels.iter().copied().max().unwrap_or(0);
        w.put(128, false);
        w.literal(u32::from(frame_level), 6);
        w.literal(0, 3);
        w.put(128, false);
        w.literal(0, 2);
        w.literal(self.quants.first().map_or(0, |q| q.index) as u32, 7);
        for _ in 0..5 {
            w.signed(0, 4);
        }
        w.literal(0, 1);
        for t in 0..4 {
            for b in 0..8 {
                for c in 0..3 {
                    for n in 0..11 {
                        let updated = self.updated[t][b][c][n];
                        w.put(COEFF_UPDATE_PROBS[t][b][c][n], updated);
                        if updated {
                            w.literal(u32::from(self.probs[t][b][c][n]), 8);
                        }
                    }
                }
            }
        }
        match self.skip_prob {
            Some(p) => {
                w.literal(1, 1);
                w.literal(u32::from(p), 8);
            }
            None => w.literal(0, 1),
        }
        let seg_probs = segment_probs(&self.mbs);
        let mut top_b = vec![[0_u8; 4]; self.mbw];
        let mut left_b = [0_u8; 4];
        for (i, mb) in self.mbs.iter().enumerate() {
            let mbx = i % self.mbw;
            if mbx == 0 {
                left_b = [0; 4];
            }
            if segments > 1 {
                put_tree(&mut w, &SEGMENT_TREE, &seg_probs, mb.segment);
            }
            if let Some(p) = self.skip_prob {
                w.put(p, mb.skip);
            }
            put_tree(&mut w, &YMODE_TREE, &KEYFRAME_YMODE_PROBS, mb.ymode);
            if mb.ymode == B {
                for (k, &mode) in mb.bmodes.iter().enumerate() {
                    let above = if k < 4 { top_b[mbx][k] } else { mb.bmodes[k - 4] };
                    let left = if k % 4 == 0 { left_b[k / 4] } else { mb.bmodes[k - 1] };
                    put_tree(
                        &mut w,
                        &BMODE_TREE,
                        &KEYFRAME_BPRED_MODE_PROBS[usize::from(above)][usize::from(left)],
                        mode,
                    );
                }
                top_b[mbx] = [mb.bmodes[12], mb.bmodes[13], mb.bmodes[14], mb.bmodes[15]];
                left_b = [mb.bmodes[3], mb.bmodes[7], mb.bmodes[11], mb.bmodes[15]];
            } else {
                let implied = implied_sub_mode(mb.ymode);
                top_b[mbx] = [implied; 4];
                left_b = [implied; 4];
            }
            put_tree(&mut w, &UVMODE_TREE, &KEYFRAME_UV_MODE_PROBS, mb.uvmode);
        }
        let first = w.finish();
        let size = u32::try_from(first.len()).ok().filter(|&s| s < 1 << 19).ok_or(
            Error::Unrepresentable { reason: "too many macroblocks for one VP8 header partition" },
        )?;
        let mut out = Vec::with_capacity(10 + first.len() + self.tokens.len());
        let tag = (1 << 4) | (size << 5);
        out.extend_from_slice(&tag.to_le_bytes()[..3]);
        out.extend_from_slice(&[0x9d, 0x01, 0x2a]);
        out.extend_from_slice(&(self.width as u16).to_le_bytes());
        out.extend_from_slice(&(self.height as u16).to_le_bytes());
        out.extend_from_slice(&first);
        out.extend_from_slice(&self.tokens);
        Ok(out)
    }
}

/// Probabilities of the segment tree for the segments the macroblocks use.
fn segment_probs(mbs: &[Mb]) -> [u8; 3] {
    let mut counts = [0_u64; 4];
    for mb in mbs {
        counts[usize::from(mb.segment & 3)] += 1;
    }
    let prob = |zeros: u64, ones: u64| {
        let total = zeros + ones;
        (zeros * 255 + total / 2).checked_div(total).map_or(255, |p| p.clamp(1, 255) as u8)
    };
    [
        prob(counts[0] + counts[1], counts[2] + counts[3]),
        prob(counts[0], counts[1]),
        prob(counts[2], counts[3]),
    ]
}

/// Settings of the lossy encoder.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Settings {
    pub(crate) quality: u8,
    pub(crate) effort: Effort,
}

/// Encodes 8-bit RGBA pixels (alpha ignored) as a `VP8 ` payload.
///
/// # Errors
///
/// [`Error::Unrepresentable`] when a side exceeds 16383 pixels.
pub(crate) fn encode(rgba: &Image, settings: Settings) -> Result<Vec<u8>> {
    let (width, height) = (rgba.width(), rgba.height());
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(Error::Unrepresentable { reason: "lossy WebP sides are at most 16383 pixels" });
    }
    let sharp = !matches!(settings.effort, Effort::Fast)
        && yuv::photographic(rgba.data(), width as usize, height as usize);
    let planes = yuv::from_rgba(rgba.data(), width as usize, height as usize, sharp);
    let index = quality_to_index(settings.quality);
    let (segments, quants) = segment(&planes, index, settings.effort);
    let costs = ModeCosts::new();
    let full_search = !matches!(settings.effort, Effort::Fast);
    let mut mbs = run_pass(&planes, &segments, &quants, &COEFF_PROBS, &costs, full_search);
    if !matches!(settings.effort, Effort::Fast) {
        // Again, pricing tokens with probabilities fitted to the first pass.
        let (probs, _) = tokens::fit(&token_stats(&mbs, planes.mbw), &COEFF_PROBS);
        mbs = run_pass(&planes, &segments, &quants, &probs, &costs, full_search);
    }
    // Probabilities fitted to the frame.
    let (probs, updated) = tokens::fit(&token_stats(&mbs, planes.mbw), &COEFF_PROBS);
    let skipped = mbs.iter().filter(|mb| mb.skip).count() as u64;
    let total = mbs.len() as u64;
    let skip_prob =
        (skipped > 0).then(|| (((total - skipped) * 256 + total / 2) / total).clamp(1, 255) as u8);
    let mut tw = BoolWriter::default();
    let mut top = vec![[0_u8; 9]; planes.mbw];
    let mut left = [0_u8; 9];
    for (i, mb) in mbs.iter().enumerate() {
        if i % planes.mbw == 0 {
            left = [0; 9];
        }
        let mut sink = tokens::Writer { out: &mut tw, probs: &probs };
        write_mb_tokens(&mut sink, mb, &mut top[i % planes.mbw], &mut left);
    }
    let frame = Frame {
        width,
        height,
        mbs,
        mbw: planes.mbw,
        quants,
        probs,
        updated,
        skip_prob,
        tokens: tw.finish(),
    };
    best_filter(&frame, rgba, settings.effort)
}

/// Weight of a bit against squared error, per squared AC step (tuned on the
/// Kodak photographs for the smallest files at equal SSIM and PSNR).
const LAMBDA_SCALE: f32 = 0.02;

/// How strongly the quantizer step follows each segment's activity: the step
/// is multiplied by `2^(SNS_STRENGTH · (activity − mean))`.
const SNS_STRENGTH: f32 = 0.25;

/// Branch counts of every token in the frame.
fn token_stats(mbs: &[Mb], mbw: usize) -> Stats {
    let mut stats = Stats::default();
    let mut top = vec![[0_u8; 9]; mbw];
    let mut left = [0_u8; 9];
    for (i, mb) in mbs.iter().enumerate() {
        if i % mbw == 0 {
            left = [0; 9];
        }
        write_mb_tokens(&mut stats, mb, &mut top[i % mbw], &mut left);
    }
    stats
}

/// Codes every macroblock in order, pricing tokens with `probs`.
fn run_pass(
    planes: &Planes,
    segments: &[u8],
    quants: &[Quant],
    probs: &TokenProbs,
    costs: &ModeCosts,
    full_search: bool,
) -> Vec<Mb> {
    let mut state = State {
        planes,
        recon_y: vec![0; planes.y.len()],
        recon_u: vec![0; planes.u.len()],
        recon_v: vec![0; planes.v.len()],
        probs: *probs,
        costs,
        top_nz: vec![[0; 9]; planes.mbw],
        left_nz: [0; 9],
        top_b: vec![[0; 4]; planes.mbw],
        left_b: [0; 4],
        full_search,
    };
    let mut mbs = Vec::with_capacity(planes.mbw * planes.mbh);
    for mby in 0..planes.mbh {
        state.left_nz = [0; 9];
        state.left_b = [0; 4];
        for mbx in 0..planes.mbw {
            let s = segments.get(mby * planes.mbw + mbx).copied().unwrap_or(0);
            let q = quants
                .get(usize::from(s))
                .or(quants.first())
                .copied()
                .unwrap_or(Quant::new(0, 0, 0, 0.0));
            mbs.push(state.encode_mb(mbx, mby, s, &q));
        }
    }
    mbs
}

/// Activity of each macroblock: the log of the mean magnitude of its luma
/// AC coefficients.
fn activity(planes: &Planes) -> Vec<f32> {
    let stride = planes.y_stride();
    let mut out = Vec::with_capacity(planes.mbw * planes.mbh);
    for mby in 0..planes.mbh {
        for mbx in 0..planes.mbw {
            let mut sum = 0_u64;
            for b in 0..16 {
                let (bx, by) = (mbx * 16 + b % 4 * 4, mby * 16 + b / 4 * 4);
                let diff: [i32; 16] = std::array::from_fn(|k| {
                    i32::from(planes.y[(by + k / 4) * stride + bx + k % 4])
                });
                let c = fdct(&diff);
                sum += c[1..].iter().map(|v| u64::from(v.unsigned_abs())).sum::<u64>();
            }
            out.push(((sum as f32) / 256.0 + 1.0).log2());
        }
    }
    out
}

/// Splits the macroblocks into up to four segments by activity, each with a
/// quantizer that follows it: coarser where texture hides the loss, finer
/// in smooth areas, where it shows.
fn segment(planes: &Planes, index: i32, effort: Effort) -> (Vec<u8>, Vec<Quant>) {
    let lambda = LAMBDA_SCALE;
    let strength = SNS_STRENGTH;
    let single = (vec![0; planes.mbw * planes.mbh], vec![Quant::new(index, 0, 0, lambda)]);
    if matches!(effort, Effort::Fast) || strength <= 0.0 || planes.mbw * planes.mbh < 4 {
        return single;
    }
    let acts = activity(planes);
    let mut sorted = acts.clone();
    sorted.sort_by(f32::total_cmp);
    let at = |f: f32| sorted[((sorted.len() - 1) as f32 * f) as usize];
    let mut centers = [at(0.1), at(0.37), at(0.63), at(0.9)];
    let mut assign = vec![0_u8; acts.len()];
    for _ in 0..12 {
        let mut sums = [(0.0_f64, 0_u32); 4];
        for (a, s) in acts.iter().zip(assign.iter_mut()) {
            let best = (0..4)
                .min_by(|&i, &j| (a - centers[i]).abs().total_cmp(&(a - centers[j]).abs()))
                .unwrap_or(0);
            *s = best as u8;
            sums[best].0 += f64::from(*a);
            sums[best].1 += 1;
        }
        for (c, (sum, n)) in centers.iter_mut().zip(sums) {
            if n > 0 {
                *c = (sum / f64::from(n)) as f32;
            }
        }
    }
    let mean = acts.iter().sum::<f32>() / acts.len() as f32;
    let base_step = f32::from(AC_QUANT[index.clamp(0, 127) as usize]);
    let indexes: Vec<i32> = centers
        .iter()
        .map(|&c| {
            let target = base_step * (strength * (c - mean)).exp2();
            (0..128)
                .min_by(|&i, &j| {
                    (f32::from(AC_QUANT[i]) - target)
                        .abs()
                        .total_cmp(&(f32::from(AC_QUANT[j]) - target).abs())
                })
                .unwrap_or(index as usize) as i32
        })
        .collect();
    let quants = indexes.iter().map(|&i| Quant::new(i, 0, 0, lambda)).collect();
    (assign, quants)
}

/// The frame with the loop filter level whose decoded result is closest to
/// the original (by SSIM).
fn best_filter(frame: &Frame, original: &Image, effort: Effort) -> Result<Vec<u8>> {
    // Stronger filtering suits coarser quantizers: each segment's level is
    // its quantizer index times a factor (in tenths), searched here.
    let factors: &[i32] = match effort {
        Effort::Fast => &[4],
        Effort::Max => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 12],
        _ => &[0, 2, 4, 6, 8],
    };
    let levels_for = |f: i32| -> Vec<u8> {
        frame.quants.iter().map(|q| ((q.index * f + 5) / 10).clamp(0, 63) as u8).collect()
    };
    if let [only] = factors {
        return frame.write(&levels_for(*only));
    }
    let mut best: Option<(f64, Vec<u8>)> = None;
    let mut tried: Vec<Vec<u8>> = Vec::new();
    for &f in factors {
        let levels = levels_for(f);
        if tried.contains(&levels) {
            continue;
        }
        let data = frame.write(&levels)?;
        tried.push(levels);
        let file = crate::riff::write(
            frame.width,
            frame.height,
            crate::riff::Bitstream::Lossy { vp8: &data, alpha: None },
            crate::riff::Extras::default(),
        )?;
        let decoded = crate::decode(&file, &Limits::UNLIMITED)?;
        let score = rupamotion_image_metrics::ssim(original, &decoded)?;
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, data));
        }
    }
    best.map(|b| b.1).ok_or(Error::Internal { reason: "no loop filter level tried" })
}

/// Pixels as 8-bit RGBA, as the encoder reads them. The color of fully
/// transparent pixels never shows, so each takes the mean color of the
/// visible pixels of its 8×8 block (or of the block before, when none is
/// visible): flat areas that cost almost nothing to code.
pub(crate) fn rgba(image: &Image) -> Result<Image> {
    let mut rgba = image.to_pixel_format(PixelFormat::Rgba8, &Limits::UNLIMITED)?;
    if !image.has_transparency() {
        return Ok(rgba);
    }
    let (width, height) = (rgba.width() as usize, rgba.height() as usize);
    let data = rgba.data_mut();
    let mut fill = [128_u8; 3];
    for by in (0..height).step_by(8) {
        for bx in (0..width).step_by(8) {
            let pixels = || {
                (by..(by + 8).min(height))
                    .flat_map(move |y| (bx..(bx + 8).min(width)).map(move |x| (y * width + x) * 4))
            };
            let (mut sum, mut count) = ([0_u32; 3], 0_u32);
            for at in pixels() {
                if data[at + 3] > 0 {
                    for c in 0..3 {
                        sum[c] += u32::from(data[at + c]);
                    }
                    count += 1;
                }
            }
            if count > 0 {
                fill = sum.map(|v| ((v + count / 2) / count) as u8);
            }
            for at in pixels() {
                if data[at + 3] == 0 {
                    data[at..at + 3].copy_from_slice(&fill);
                }
            }
        }
    }
    Ok(rgba)
}
