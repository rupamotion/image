//! JPEG encoder, with decoding through the well-tested `zune-jpeg` crate.
//!
//! Everything that decides output size and quality is written in-house: the
//! color transform and chroma subsampling, the DCT, quantization tables of
//! our own with trellis quantization, Huffman tables made for each image, and
//! progressive scans where they are smaller.

#![allow(
    clippy::arithmetic_side_effects,
    reason = "sample and coefficient arithmetic on values bounded by the image size and 8-bit samples"
)]

mod coefficients;
mod dct;
mod decode;
mod encode;
mod entropy;
mod frame;
mod huffman;
mod markers;
mod optimize;
mod progressive;
mod quant;
mod trellis;
#[cfg(test)]
mod tuning;

pub use decode::decode;
pub use encode::{DEFAULT_QUALITY, Options, encode};
pub use optimize::{optimize, optimize_lossless};

use rupamotion_image_core::{Decoder, Encoder, Format, Image, Limits, Result};

/// The JPEG codec.
#[derive(Debug, Clone, Copy, Default)]
pub struct Jpeg;

impl Decoder for Jpeg {
    fn format(&self) -> Format {
        Format::Jpeg
    }

    fn decode(&self, bytes: &[u8], limits: &Limits) -> Result<Image> {
        decode(bytes, limits)
    }
}

impl Encoder for Jpeg {
    type Options = Options;

    fn format(&self) -> Format {
        Format::Jpeg
    }

    fn encode(&self, image: &Image, options: &Options) -> Result<Vec<u8>> {
        encode(image, options)
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
mod tests {
    use super::{Options, decode, encode, optimize};
    use crate::markers::{read_metadata, write_exif, write_icc};
    use rupamotion_image_core::{Image, Limits, PixelFormat};

    /// A photograph-like test image: smooth gradients with an edge and grain.
    fn photo(width: u32, height: u32) -> Image {
        let mut data = Vec::new();
        let mut seed = 12_345_u32;
        for y in 0..height {
            for x in 0..width {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let grain = ((seed >> 24) % 9) as i32 - 4;
                let edge = if x * 3 > width { 60 } else { 0 };
                let r = (x * 200 / width) as i32 + edge + grain;
                let g = (y * 180 / height) as i32 + grain;
                let b = ((x + y) * 90 / (width + height)) as i32 + 100 - edge / 2 + grain;
                data.extend([r, g, b].map(|v| v.clamp(0, 255) as u8));
            }
        }
        Image::from_raw(width, height, PixelFormat::Rgb8, data, &Limits::default()).unwrap()
    }

    fn psnr(a: &Image, b: &Image) -> f64 {
        let [a, b] =
            [a, b].map(|i| i.to_pixel_format(PixelFormat::Rgb8, &Limits::default()).unwrap());
        let mse = a
            .data()
            .iter()
            .zip(b.data())
            .map(|(&x, &y)| (f64::from(x) - f64::from(y)).powi(2))
            .sum::<f64>()
            / a.data().len() as f64;
        10.0 * (255.0_f64 * 255.0 / mse.max(1e-9)).log10()
    }

    #[test]
    fn round_trips_color_at_odd_sizes() {
        for (w, h) in [(1, 1), (7, 3), (17, 16), (37, 23), (64, 48)] {
            let image = photo(w, h);
            let jpeg = encode(&image, &Options::with_quality(90)).unwrap();
            let back = decode(&jpeg, &Limits::default()).unwrap();
            assert_eq!((back.width(), back.height()), (w, h));
            // Half-resolution chroma blurs color edges, which weigh most in tiny images.
            let floor = if w * h < 100 { 24.0 } else { 34.0 };
            assert!(psnr(&image, &back) > floor, "{w}×{h}: {:.1} dB", psnr(&image, &back));
        }
    }

    #[test]
    fn higher_quality_is_larger_and_closer() {
        let image = photo(96, 64);
        let sizes: Vec<(usize, f64)> = [30, 60, 80, 95]
            .iter()
            .map(|&q| {
                let jpeg = encode(&image, &Options::with_quality(q)).unwrap();
                (jpeg.len(), psnr(&image, &decode(&jpeg, &Limits::default()).unwrap()))
            })
            .collect();
        for pair in sizes.windows(2) {
            assert!(pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1, "{sizes:?}");
        }
    }

    #[test]
    fn stores_gray_as_one_component_and_blends_alpha_over_white() {
        let gray: Vec<u8> = (0..40 * 30).map(|i| (i % 251) as u8).collect();
        let image = Image::from_raw(40, 30, PixelFormat::Gray8, gray, &Limits::default()).unwrap();
        let jpeg = encode(&image, &Options::default()).unwrap();
        let back = decode(&jpeg, &Limits::default()).unwrap();
        assert_eq!(back.pixel_format(), PixelFormat::Gray8);

        // Fully transparent black becomes white; 16-bit samples are read too.
        let rgba16: Vec<u8> =
            [0_u16, 0, 0, 0].iter().cycle().take(8 * 8 * 4).flat_map(|v| v.to_ne_bytes()).collect();
        let clear = Image::from_raw(8, 8, PixelFormat::Rgba16, rgba16, &Limits::default()).unwrap();
        let back =
            decode(&encode(&clear, &Options::default()).unwrap(), &Limits::default()).unwrap();
        assert!(back.data().iter().all(|&v| v >= 250), "{:?}", &back.data()[..8]);
    }

    #[test]
    fn optimizing_keeps_the_profile_turns_upright_and_never_grows() {
        let image = photo(48, 32);
        let jpeg = encode(&image, &Options::with_quality(95)).unwrap();
        // Add a profile and an orientation of 6 (turn clockwise to view).
        let mut file = vec![0xFF, 0xD8];
        let tiff = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
        write_exif(&mut file, &tiff).unwrap();
        write_icc(&mut file, b"not really a profile").unwrap();
        file.extend_from_slice(&jpeg[2..]);
        let smaller =
            optimize(&file, &Options::with_quality(60), false, &Limits::default()).unwrap();
        assert!(smaller.len() < file.len());
        let metadata = read_metadata(&smaller);
        assert_eq!(metadata.icc.as_deref(), Some(&b"not really a profile"[..]));
        assert_eq!(metadata.exif, None);
        let upright = decode(&smaller, &Limits::default()).unwrap();
        assert_eq!((upright.width(), upright.height()), (32, 48));
        // Keeping metadata keeps Exif, with the orientation reset.
        let kept = optimize(&file, &Options::with_quality(60), true, &Limits::default()).unwrap();
        assert_eq!(read_metadata(&kept).orientation(), 1);
        assert_eq!(decode(&kept, &Limits::default()).unwrap().width(), 32);
        // At a higher quality than the source, the source is returned.
        let small = encode(&image, &Options::with_quality(40)).unwrap();
        assert_eq!(
            optimize(&small, &Options::with_quality(95), false, &Limits::default()).unwrap(),
            small
        );
    }
}
