//! VP8's 4×4 transforms. The inverse ones reproduce the decoder exactly, since
//! the encoder predicts from what the decoder will see; the forward ones are
//! the usual integer approximations that go with them.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation,
    reason = "fixed 4×4 blocks of coefficients well within i32"
)]

/// Forward DCT of a 4×4 block of differences, rows first.
pub(crate) fn fdct(input: &[i32; 16]) -> [i32; 16] {
    let mut tmp = [0_i32; 16];
    for i in 0..4 {
        let ip = &input[i * 4..i * 4 + 4];
        let a1 = (ip[0] + ip[3]) * 8;
        let b1 = (ip[1] + ip[2]) * 8;
        let c1 = (ip[1] - ip[2]) * 8;
        let d1 = (ip[0] - ip[3]) * 8;
        tmp[i * 4] = a1 + b1;
        tmp[i * 4 + 2] = a1 - b1;
        tmp[i * 4 + 1] = (c1 * 2217 + d1 * 5352 + 14500) >> 12;
        tmp[i * 4 + 3] = (d1 * 2217 - c1 * 5352 + 7500) >> 12;
    }
    let mut out = [0_i32; 16];
    for i in 0..4 {
        let a1 = tmp[i] + tmp[12 + i];
        let b1 = tmp[4 + i] + tmp[8 + i];
        let c1 = tmp[4 + i] - tmp[8 + i];
        let d1 = tmp[i] - tmp[12 + i];
        out[i] = (a1 + b1 + 7) >> 4;
        out[8 + i] = (a1 - b1 + 7) >> 4;
        out[4 + i] = ((c1 * 2217 + d1 * 5352 + 12000) >> 16) + i32::from(d1 != 0);
        out[12 + i] = (d1 * 2217 - c1 * 5352 + 51000) >> 16;
    }
    out
}

/// Forward Walsh-Hadamard transform of the 16 DC values of a macroblock.
pub(crate) fn fwht(input: &[i32; 16]) -> [i32; 16] {
    let mut tmp = [0_i32; 16];
    for i in 0..4 {
        let ip = &input[i * 4..i * 4 + 4];
        let a1 = (ip[0] + ip[2]) * 4;
        let d1 = (ip[1] + ip[3]) * 4;
        let c1 = (ip[1] - ip[3]) * 4;
        let b1 = (ip[0] - ip[2]) * 4;
        tmp[i * 4] = a1 + d1 + i32::from(a1 != 0);
        tmp[i * 4 + 1] = b1 + c1;
        tmp[i * 4 + 2] = b1 - c1;
        tmp[i * 4 + 3] = a1 - d1;
    }
    let mut out = [0_i32; 16];
    for i in 0..4 {
        let a1 = tmp[i] + tmp[8 + i];
        let d1 = tmp[4 + i] + tmp[12 + i];
        let c1 = tmp[4 + i] - tmp[12 + i];
        let b1 = tmp[i] - tmp[8 + i];
        let fix = |v: i32| v + i32::from(v < 0);
        out[i] = (fix(a1 + d1) + 3) >> 3;
        out[4 + i] = (fix(b1 + c1) + 3) >> 3;
        out[8 + i] = (fix(b1 - c1) + 3) >> 3;
        out[12 + i] = (fix(a1 - d1) + 3) >> 3;
    }
    out
}

const CONST1: i64 = 20091;
const CONST2: i64 = 35468;

/// Inverse DCT, exactly as the decoder computes it.
pub(crate) fn idct(block: &mut [i32; 16]) {
    let f = |b: &[i32; 16], i: usize| i64::from(b[i]);
    for i in 0..4 {
        let a1 = f(block, i) + f(block, 8 + i);
        let b1 = f(block, i) - f(block, 8 + i);
        let t1 = (f(block, 4 + i) * CONST2) >> 16;
        let t2 = f(block, 12 + i) + ((f(block, 12 + i) * CONST1) >> 16);
        let c1 = t1 - t2;
        let t1 = f(block, 4 + i) + ((f(block, 4 + i) * CONST1) >> 16);
        let t2 = (f(block, 12 + i) * CONST2) >> 16;
        let d1 = t1 + t2;
        block[i] = (a1 + d1) as i32;
        block[4 + i] = (b1 + c1) as i32;
        block[12 + i] = (a1 - d1) as i32;
        block[8 + i] = (b1 - c1) as i32;
    }
    for i in 0..4 {
        let a1 = f(block, 4 * i) + f(block, 4 * i + 2);
        let b1 = f(block, 4 * i) - f(block, 4 * i + 2);
        let t1 = (f(block, 4 * i + 1) * CONST2) >> 16;
        let t2 = f(block, 4 * i + 3) + ((f(block, 4 * i + 3) * CONST1) >> 16);
        let c1 = t1 - t2;
        let t1 = f(block, 4 * i + 1) + ((f(block, 4 * i + 1) * CONST1) >> 16);
        let t2 = (f(block, 4 * i + 3) * CONST2) >> 16;
        let d1 = t1 + t2;
        block[4 * i] = ((a1 + d1 + 4) >> 3) as i32;
        block[4 * i + 3] = ((a1 - d1 + 4) >> 3) as i32;
        block[4 * i + 1] = ((b1 + c1 + 4) >> 3) as i32;
        block[4 * i + 2] = ((b1 - c1 + 4) >> 3) as i32;
    }
}

/// Inverse Walsh-Hadamard transform, exactly as the decoder computes it.
pub(crate) fn iwht(block: &mut [i32; 16]) {
    for i in 0..4 {
        let a1 = block[i] + block[12 + i];
        let b1 = block[4 + i] + block[8 + i];
        let c1 = block[4 + i] - block[8 + i];
        let d1 = block[i] - block[12 + i];
        block[i] = a1 + b1;
        block[4 + i] = c1 + d1;
        block[8 + i] = a1 - b1;
        block[12 + i] = d1 - c1;
    }
    for row in block.as_chunks_mut::<4>().0 {
        let a1 = row[0] + row[3];
        let b1 = row[1] + row[2];
        let c1 = row[1] - row[2];
        let d1 = row[0] - row[3];
        row[0] = (a1 + b1 + 3) >> 3;
        row[1] = (c1 + d1 + 3) >> 3;
        row[2] = (a1 - b1 + 3) >> 3;
        row[3] = (d1 - c1 + 3) >> 3;
    }
}

#[cfg(test)]
mod tests {
    use super::{fdct, fwht, idct, iwht};

    #[test]
    fn transforms_nearly_invert() {
        let mut seed = 5_u32;
        for _ in 0..500 {
            let mut block = [0_i32; 16];
            for v in &mut block {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                *v = ((seed >> 16) % 511) as i32 - 255;
            }
            let mut back = fdct(&block);
            idct(&mut back);
            for (a, b) in block.iter().zip(&back) {
                assert!((a - b).abs() <= 1, "{block:?} {back:?}");
            }
            let dc: [i32; 16] = block.map(|v| v * 8);
            let mut back = fwht(&dc);
            iwht(&mut back);
            for (a, b) in dc.iter().zip(&back) {
                assert!((a - b).abs() <= 1, "{dc:?} {back:?}");
            }
        }
    }
}
