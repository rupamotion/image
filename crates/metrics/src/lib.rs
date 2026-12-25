//! Image quality metrics: how close a compressed image is to its original.
//!
//! [`ssim`] is the structural similarity index over the windows x264 and
//! ffmpeg use (8×8 pixels, every 4 pixels), on each of R, G and B. Its
//! constants are those of the original paper. x264 and ffmpeg use a smaller
//! first constant (theirs lacks a factor of 64), so the numbers of
//! `ffmpeg -lavfi ssim` differ slightly, most in dark areas. [`psnr`] is the peak
//! signal-to-noise ratio over the same planes. Perceptual metrics
//! (SSIMULACRA2, Butteraugli) are to come.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_precision_loss,
    reason = "sums of 8-bit samples over images bounded by the limits; f64 is exact enough"
)]

use rupamotion_image_core::{Error, Image, Limits, PixelFormat, Result};

/// Both images as RGB8 planes, checking that they have the same size.
fn rgb(a: &Image, b: &Image) -> Result<(Image, Image)> {
    if (a.width(), a.height()) != (b.width(), b.height()) {
        return Err(Error::Unrepresentable { reason: "images of different sizes" });
    }
    Ok((
        a.to_pixel_format(PixelFormat::Rgb8, &Limits::UNLIMITED)?,
        b.to_pixel_format(PixelFormat::Rgb8, &Limits::UNLIMITED)?,
    ))
}

/// Structural similarity of `b` to `a`, from 0 to 1 (identical), averaged
/// over R, G and B. Images smaller than 8×8 give 1 if identical, else 0.
///
/// # Errors
///
/// [`Error::Unrepresentable`] if the images differ in size, or
/// [`Error::OutOfMemory`].
pub fn ssim(a: &Image, b: &Image) -> Result<f64> {
    let (a, b) = rgb(a, b)?;
    let width = usize::try_from(a.width()).unwrap_or(0);
    let height = usize::try_from(a.height()).unwrap_or(0);
    if width < 8 || height < 8 {
        return Ok(if a.data() == b.data() { 1.0 } else { 0.0 });
    }
    let planes: Vec<f64> =
        (0..3).map(|c| plane_ssim(a.data(), b.data(), width, height, c)).collect();
    Ok(planes.iter().sum::<f64>() / 3.0)
}

/// SSIM of one channel of interleaved RGB data.
fn plane_ssim(a: &[u8], b: &[u8], width: usize, height: usize, channel: usize) -> f64 {
    // Sums over 4×4 cells; each 8×8 window adds four neighbors.
    let (cells_x, cells_y) = (width / 4, height / 4);
    let mut cells = vec![[0_u64; 4]; cells_x * cells_y];
    for (cy, row) in cells.chunks_mut(cells_x.max(1)).enumerate() {
        for (cx, cell) in row.iter_mut().enumerate() {
            for y in cy * 4..cy * 4 + 4 {
                for x in cx * 4..cx * 4 + 4 {
                    let at = (y * width + x) * 3 + channel;
                    let (p, q) = (
                        u64::from(a.get(at).copied().unwrap_or(0)),
                        u64::from(b.get(at).copied().unwrap_or(0)),
                    );
                    cell[0] += p;
                    cell[1] += q;
                    cell[2] += p * p + q * q;
                    cell[3] += p * q;
                }
            }
        }
    }
    // (0.01 · 255)² and (0.03 · 255)², scaled as the sums below are.
    let c1 = 0.01 * 0.01 * 255.0 * 255.0 * 64.0 * 64.0;
    let c2 = 0.03 * 0.03 * 255.0 * 255.0 * 64.0 * 63.0;
    let (mut total, mut windows) = (0.0, 0_u64);
    for cy in 0..cells_y.saturating_sub(1) {
        for cx in 0..cells_x.saturating_sub(1) {
            let mut s = [0_u64; 4];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                if let Some(cell) = cells.get((cy + dy) * cells_x + cx + dx) {
                    for (sum, value) in s.iter_mut().zip(cell) {
                        *sum += value;
                    }
                }
            }
            let [s1, s2, ss, s12] = s.map(|v| v as f64);
            let variances = ss * 64.0 - s1 * s1 - s2 * s2;
            let covariance = s12 * 64.0 - s1 * s2;
            total += (2.0 * s1 * s2 + c1) * (2.0 * covariance + c2)
                / ((s1 * s1 + s2 * s2 + c1) * (variances + c2));
            windows += 1;
        }
    }
    if windows == 0 { 1.0 } else { total / windows as f64 }
}

/// Peak signal-to-noise ratio of `b` to `a` in dB over R, G and B; infinite
/// for identical images.
///
/// # Errors
///
/// [`Error::Unrepresentable`] if the images differ in size, or
/// [`Error::OutOfMemory`].
pub fn psnr(a: &Image, b: &Image) -> Result<f64> {
    let (a, b) = rgb(a, b)?;
    let squares: u64 =
        a.data().iter().zip(b.data()).map(|(&p, &q)| u64::from(p.abs_diff(q)).pow(2)).sum();
    if squares == 0 {
        return Ok(f64::INFINITY);
    }
    let mse = squares as f64 / a.data().len() as f64;
    Ok(10.0 * (255.0 * 255.0 / mse).log10())
}

#[cfg(test)]
mod tests {
    use super::{psnr, ssim};
    use rupamotion_image_core::{Image, Limits, PixelFormat};

    fn image(f: impl Fn(u32, u32, u32) -> u8) -> Image {
        let data = (0..32 * 24 * 3).map(|i| f(i / 3 % 32, i / 3 / 32, i % 3)).collect();
        Image::from_raw(32, 24, PixelFormat::Rgb8, data, &Limits::default()).unwrap()
    }

    #[test]
    fn identical_images_score_perfectly_and_noise_lowers_the_score() {
        let a = image(|x, y, c| u8::try_from((x * 7 + y * 5 + c * 40) % 256).unwrap());
        assert!((ssim(&a, &a).unwrap() - 1.0).abs() < 1e-12);
        assert!(psnr(&a, &a).unwrap().is_infinite());
        let noisy = image(|x, y, c| {
            let v = (x * 7 + y * 5 + c * 40) % 256;
            u8::try_from(if (x + y) % 2 == 0 { v.saturating_sub(6) } else { (v + 6).min(255) })
                .unwrap()
        });
        let worse = image(|x, y, c| {
            let v = (x * 7 + y * 5 + c * 40) % 256;
            u8::try_from(if (x + y) % 2 == 0 { v.saturating_sub(30) } else { (v + 30).min(255) })
                .unwrap()
        });
        let (s1, s2) = (ssim(&a, &noisy).unwrap(), ssim(&a, &worse).unwrap());
        assert!(1.0 > s1 && s1 > s2, "{s1} {s2}");
        assert!(psnr(&a, &noisy).unwrap() > psnr(&a, &worse).unwrap());
    }
}
