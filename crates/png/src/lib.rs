//! PNG encoder and lossless optimizer.
//!
//! Everything that decides output size is written in-house: color type and bit
//! depth reduction, palette ordering, filter selection and the DEFLATE encoder.
//! Decoding uses the well-tested `png` crate. Every encoded file is decoded
//! again and compared with the input before it is returned.

mod chunk;
mod decode;
pub mod deflate;
mod encode;
mod filter;
mod huffman;
mod lossy;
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
    fn rejects_invalid_png() {
        assert!(matches!(
            decode(b"\x89PNG\r\n\x1a\nnope", &Limits::default()),
            Err(Error::Truncated | Error::Malformed { .. })
        ));
        assert!(optimize(b"not a png", &Options::default(), &Limits::default()).is_err());
    }
}
