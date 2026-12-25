//! PNG encoder and lossless optimizer.
//!
//! Everything that decides output size is written in-house: color type and bit
//! depth reduction, palette ordering, filter selection and the DEFLATE encoder.
//! Decoding uses the well-tested `png` crate. Every encoded file is decoded
//! again and compared with the input before it is returned.

mod chunk;
mod decode;
#[doc(hidden)]
pub mod deflate;
mod encode;
mod filter;
mod huffman;
mod lossy;
mod memory;
mod optimize;
mod parallel;
mod reduce;
mod reindex;

pub use decode::decode;
pub use encode::{Options, encode};
pub use optimize::optimize;

use rupamotion_image_core::{Decoder, Encoder, Format, Image, Limits, Result};

/// The PNG codec.
#[derive(Debug, Clone, Copy, Default)]
pub struct Png;

impl Decoder for Png {
    fn format(&self) -> Format {
        Format::Png
    }

    fn decode(&self, bytes: &[u8], limits: &Limits) -> Result<Image> {
        decode(bytes, limits)
    }
}

impl Encoder for Png {
    type Options = Options;

    fn format(&self) -> Format {
        Format::Png
    }

    fn encode(&self, image: &Image, options: &Options) -> Result<Vec<u8>> {
        encode(image, options)
    }
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation)]
mod tests {
    use super::{Options, decode, encode, optimize};
    use rupamotion_image_core::{Effort, Error, Image, Limits, PixelFormat};

    fn image(
        format: PixelFormat,
        width: u32,
        height: u32,
        f: impl Fn(u32, u32, usize) -> u8,
    ) -> Image {
        let channels = usize::from(format.bytes_per_pixel());
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                for c in 0..channels {
                    data.push(f(x, y, c));
                }
            }
        }
        Image::from_raw(width, height, format, data, &Limits::default()).unwrap()
    }

    #[test]
    fn round_trips_every_kind_of_image() {
        let cases = [
            image(PixelFormat::Rgba8, 33, 17, |x, y, c| (x * 7 + y * 3 + c as u32 * 50) as u8),
            image(PixelFormat::Rgb8, 20, 9, |x, y, c| ((x ^ y) * 9 + c as u32) as u8),
            image(PixelFormat::Gray8, 13, 5, |x, y, _| (x * y) as u8),
            image(PixelFormat::Gray8, 17, 3, |x, _, _| if x % 3 == 0 { 255 } else { 0 }),
            image(PixelFormat::GrayAlpha8, 9, 4, |x, y, c| {
                if c == 1 { (x * 20) as u8 } else { (y * 50) as u8 }
            }),
            image(PixelFormat::Rgba8, 16, 16, |x, y, c| {
                [255, 0, (x / 4 * 60) as u8, if y < 4 { 0 } else { 255 }][c]
            }),
            image(PixelFormat::Rgb16, 6, 4, |x, y, c| (x * 41 + y * 13 + c as u32 * 7) as u8),
            image(PixelFormat::Rgba8, 1, 1, |_, _, _| 77),
        ];
        for effort in [Effort::Fast, Effort::Default, Effort::Max] {
            for source in &cases {
                let png = encode(source, &Options::with_effort(effort)).unwrap();
                let decoded = decode(&png, &Limits::default()).unwrap();
                assert!(decoded.same_pixels(source), "{:?} at {effort:?}", source.pixel_format());
            }
        }
    }

    #[test]
    fn reduces_to_tiny_files() {
        let flat = image(PixelFormat::Rgba8, 256, 256, |_, _, c| if c == 3 { 255 } else { 40 });
        let png = encode(&flat, &Options::default()).unwrap();
        assert!(png.len() < 120, "flat 256x256 image took {} bytes", png.len());
    }

    #[test]
    fn optimize_never_grows_and_keeps_pixels() {
        let source = image(PixelFormat::Rgb8, 40, 30, |x, y, c| ((x + y) * 3 + c as u32) as u8);
        let first = encode(&source, &Options::with_effort(Effort::Fast)).unwrap();
        let optimized =
            optimize(&first, &Options::with_effort(Effort::Max), &Limits::default()).unwrap();
        assert!(optimized.len() <= first.len());
        assert!(decode(&optimized, &Limits::default()).unwrap().same_pixels(&source));
        // Optimizing again changes nothing.
        let again =
            optimize(&optimized, &Options::with_effort(Effort::Max), &Limits::default()).unwrap();
        assert_eq!(again, optimized);
    }

    #[test]
    fn same_input_gives_the_same_bytes() {
        // A scattered 200-color palette: plan ordering must not follow hash order.
        let palette = image(PixelFormat::Rgb8, 64, 48, |x, y, c| {
            let i = (x * 7 + y * 13 + (x * y) % 11) % 200;
            (i * [37, 91, 53][c] % 251) as u8
        });
        // A grainy gradient, which lossy mode reduces to a palette.
        let grainy = image(PixelFormat::Rgb8, 96, 64, |x, y, c| {
            let noise = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) >> 29;
            (x * 2 + y + c as u32 * 30 + noise) as u8
        });
        let lossy = Options { quality: Some(80), ..Options::default() };
        for (source, options) in [(&palette, Options::default()), (&grainy, lossy)] {
            let first = encode(source, &options).unwrap();
            for _ in 0..4 {
                assert_eq!(encode(source, &options).unwrap(), first);
            }
        }
    }

    #[test]
    fn lossy_is_not_larger_than_lossless() {
        // Dithering spoils a smooth pattern; the quick lossless pass alone is
        // larger than the lossy file, the full one smaller.
        let smooth =
            image(PixelFormat::Rgb8, 145, 112, |x, y, c| ((x + y * 2) / (c as u32 + 1)) as u8);
        let lossless = encode(&smooth, &Options::default()).unwrap();
        let lossy = encode(&smooth, &Options { quality: Some(80), ..Options::default() }).unwrap();
        assert!(lossy.len() <= lossless.len(), "{} against {}", lossy.len(), lossless.len());
    }

    fn profile(space: [u8; 4], len: usize) -> Vec<u8> {
        let mut profile = vec![0; len];
        profile[16..20].copy_from_slice(&space);
        profile[36..40].copy_from_slice(b"acsp");
        profile
    }

    #[test]
    fn color_profiles_survive_with_a_matching_color_type() {
        let gray8 = image(PixelFormat::Gray8, 20, 20, |x, y, _| (x * y) as u8);
        let gray = gray8.to_pixel_format(PixelFormat::Rgba8, &Limits::default()).unwrap();
        let color = image(PixelFormat::Rgb8, 20, 20, |x, y, c| (x * 9 + y + c as u32) as u8);
        // The color type byte: gray types are 0 and 4.
        let is_gray = |png: &[u8]| matches!(png[25], 0 | 4);
        for (source, space, kept, stored_gray) in [
            (&gray8, b"GRAY", true, true),
            (&gray, b"GRAY", true, true),
            (&gray8, b"RGB ", true, false),
            (&color, b"RGB ", true, false),
            (&color, b"GRAY", false, false),
            (&gray, b"CMYK", false, true),
        ] {
            let mut source = source.clone();
            let profile = profile(*space, 600);
            source.set_color_profile(Some(profile.clone()));
            for quality in [None, Some(0)] {
                let options = Options { quality, ..Options::default() };
                let png = encode(&source, &options).unwrap();
                let decoded = decode(&png, &Limits::default()).unwrap();
                assert_eq!(decoded.color_profile(), kept.then_some(&profile[..]));
                assert_eq!(is_gray(&png), stored_gray);
                assert!(quality.is_some() || decoded.same_pixels(&source));
            }
        }
    }

    #[test]
    fn unusable_profiles_do_not_fail_the_decode() {
        use super::chunk::{read_chunks, write_chunk};
        let source = image(PixelFormat::Rgb8, 8, 8, |x, y, c| (x * 9 + y + c as u32) as u8);
        let plain = encode(&source, &Options::default()).unwrap();
        let zlib = |data: &[u8]| super::deflate::zlib(data, super::deflate::Level::Fast).unwrap();
        let named = |data: Vec<u8>| [b"i\0\0".to_vec(), data].concat();
        // Small limits: the profile must not count against the image.
        let mut limits = Limits::default();
        limits.max_alloc_bytes = 4096;
        for (iccp, kept) in [
            (named(zlib(&profile(*b"RGB ", 5000))), true),
            (named(zlib(&profile(*b"GRAY", 500))), false),
            // Expands past the cap.
            (named(zlib(&profile(*b"RGB ", (16 << 20) + 1))), false),
            (named(b"not zlib".to_vec()), false),
            (Vec::new(), false),
        ] {
            let mut png = super::chunk::SIGNATURE.to_vec();
            for chunk in read_chunks(&plain).unwrap() {
                write_chunk(&mut png, chunk.kind, chunk.data).unwrap();
                if &chunk.kind == b"IHDR" {
                    write_chunk(&mut png, *b"iCCP", &iccp).unwrap();
                }
            }
            let decoded = decode(&png, &limits).unwrap();
            assert!(decoded.same_pixels(&source));
            assert_eq!(decoded.color_profile().is_some(), kept);
        }
    }

    #[test]
    fn rejects_invalid_png() {
        assert!(matches!(
            decode(b"\x89PNG\r\n\x1a\nnope", &Limits::default()),
            Err(Error::Truncated | Error::Malformed { .. })
        ));
        assert!(optimize(b"not a png", &Options::default(), &Limits::default()).is_err());
    }
}
