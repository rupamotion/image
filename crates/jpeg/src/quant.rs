//! Quantization tables of our own, scaled by quality the way the IJG library
//! scales its tables, so that quality numbers keep their usual direction.
//!
//! The example tables of ITU T.81 Annex K were made for the threshold of
//! visibility at one viewing distance, and quantize high frequencies very
//! coarsely. These follow `base · (1 + a · rᵖ)`, with `r` the frequency's
//! distance from DC (0 to 1) and the DC entry scaled on its own; `base`, `a`,
//! `p` and the DC factor were tuned on the Kodak photographs for the smallest
//! files at equal SSIM and PSNR (`tuning.rs`), on half of them, checked on the
//! other half and with VMAF and XPSNR. They are much flatter than Annex K.

/// Luminance table, row-major: base 15.74, a 1.394, p 1.318, DC × 1.2.
const LUMA: [u16; 64] = [
    19, 17, 18, 20, 22, 25, 27, 30, 17, 17, 19, 21, 23, 25, 27, 30, 18, 19, 20, 22, 23, 26, 28, 30,
    20, 21, 22, 23, 25, 27, 29, 31, 22, 23, 23, 25, 26, 28, 30, 32, 25, 25, 26, 27, 28, 30, 32, 34,
    27, 27, 28, 29, 30, 32, 34, 36, 30, 30, 30, 31, 32, 34, 36, 38,
];

/// Chrominance table, row-major: base 9.84, a 1.39, p 0.56, DC × 1.344. It
/// is finer than the luminance table: at half resolution each chroma error
/// spreads over four pixels and all three color channels.
const CHROMA: [u16; 64] = [
    13, 14, 15, 17, 18, 19, 20, 21, 14, 14, 16, 17, 18, 19, 20, 21, 15, 16, 17, 18, 19, 20, 20, 21,
    17, 17, 18, 18, 19, 20, 21, 22, 18, 18, 19, 19, 20, 21, 21, 22, 19, 19, 20, 20, 21, 21, 22, 22,
    20, 20, 20, 21, 21, 22, 22, 23, 21, 21, 21, 22, 22, 22, 23, 24,
];

/// Quality numbers mapped to the IJG quality applied to our tables, so that
/// each number gives about the mean SSIM that mozjpeg gives at the same
/// number on the Kodak photographs (measured by `tuning::calibrate`): our
/// files are then smaller at the same setting. Between points, linear.
const QUALITY_MAP: [(f32, f32); 18] = [
    (1.0, 1.0),
    (10.0, 9.75),
    (20.0, 17.84),
    (30.0, 24.79),
    (40.0, 30.99),
    (45.0, 33.82),
    (50.0, 36.52),
    (55.0, 40.05),
    (60.0, 43.17),
    (65.0, 48.15),
    (70.0, 53.45),
    (75.0, 59.27),
    (80.0, 66.22),
    (85.0, 72.63),
    (90.0, 80.0),
    (95.0, 88.28),
    (98.0, 94.0),
    (100.0, 100.0),
];

/// The luminance and chrominance tables for `quality` (1 to 100; values out
/// of range are clamped), row-major, each entry from 1 to 255 so that they
/// fit baseline JPEG.
pub(crate) fn tables(quality: u8) -> [[u16; 64]; 2] {
    let quality = f32::from(quality.clamp(1, 100));
    let internal = QUALITY_MAP
        .iter()
        .zip(QUALITY_MAP.iter().skip(1))
        .find(|&(low, high)| low.0 <= quality && quality <= high.0)
        .map_or(quality, |(low, high)| {
            let t = (quality - low.0) / (high.0 - low.0);
            low.1 + t * (high.1 - low.1)
        });
    scaled(internal)
}

/// The tables at IJG quality `quality` on our base tables, as integers.
#[cfg(test)]
pub(crate) fn raw_tables(quality: u8) -> [[u16; 64]; 2] {
    scaled(f32::from(quality.clamp(1, 100)))
}

/// Our base tables scaled as the IJG library scales at quality `quality`
/// (continuous, 1 to 100).
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 1..=255")]
fn scaled(quality: f32) -> [[u16; 64]; 2] {
    let scale = if quality < 50.0 { 5000.0 / quality } else { 200.0 - 2.0 * quality };
    [LUMA, CHROMA].map(|base| {
        base.map(|q| ((f32::from(q) * scale + 50.0) / 100.0).floor().clamp(1.0, 255.0) as u16)
    })
}

#[cfg(test)]
mod tests {
    use super::{LUMA, raw_tables, tables};

    #[test]
    fn scales_like_ijg() {
        assert_eq!(raw_tables(50)[0], LUMA);
        assert!(tables(100)[0].iter().all(|&q| q == 1));
        assert!(tables(1)[1].iter().all(|&q| q == 255));
        // Higher quality never quantizes more coarsely.
        for q in 1..100 {
            let (a, b) = (tables(q), tables(q + 1));
            assert!(a[0].iter().zip(&b[0]).all(|(x, y)| x >= y), "quality {q}");
        }
    }
}
