//! WebP encoder, lossless (VP8L) and lossy (VP8), with decoding through the
//! well-tested `image-webp` crate.
//!
//! Everything that decides output size and quality is written in-house: the
//! lossless transforms, match finding, color cache and prefix codes, and the
//! lossy encoder's prediction, quantization and entropy coding. Every file
//! is decoded again and checked before it is returned.

mod alpha;
mod decode;
mod huffman;
mod lossless;
mod lossy;
mod optimize;
mod parallel;
mod riff;

pub use decode::decode;
pub use optimize::optimize;

use rupamotion_image_core::{
    Decoder, Effort, Encoder, Error, Format, Image, Limits, PixelFormat, Result,
};

/// Settings for [`encode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Options {
    /// Lossy quality from 0 to 100, as cwebp counts it; `None` writes a
    /// lossless file that keeps every pixel.
    pub quality: Option<u8>,
    /// How hard to search for a small file.
    pub effort: Effort,
}

impl Options {
    /// Lossless at the given effort.
    #[must_use]
    pub const fn lossless(effort: Effort) -> Self {
        Self { quality: None, effort }
    }
}

/// Pixels as VP8L's ARGB words.
fn to_argb(image: &Image) -> Result<Vec<u32>> {
    let rgba = image.to_pixel_format(PixelFormat::Rgba8, &Limits::UNLIMITED)?;
    let mut argb = Vec::new();
    argb.try_reserve_exact(rgba.data().len() / 4).map_err(|_| Error::OutOfMemory)?;
    argb.extend(
        rgba.data().as_chunks::<4>().0.iter().map(|&[r, g, b, a]| u32::from_be_bytes([a, r, g, b])),
    );
    Ok(argb)
}

/// The image as 8-bit RGB or RGBA, as a WebP decoder returns it.
fn as_decoded(image: &Image) -> Result<Image> {
    let format = if image.has_transparency() { PixelFormat::Rgba8 } else { PixelFormat::Rgb8 };
    image.to_pixel_format(format, &Limits::UNLIMITED)
}

pub(crate) fn to_usize(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// Encodes an image as WebP: lossless without a quality, lossy with one.
///
/// # Errors
///
/// [`Error::Unrepresentable`] when a side exceeds what WebP stores (16384
/// pixels), [`Error::OutOfMemory`], or [`Error::Internal`] if the self-check
/// fails.
pub fn encode(image: &Image, options: &Options) -> Result<Vec<u8>> {
    encode_parts(image, *options, riff::Extras::default())
}

/// [`encode`] with a color profile and metadata to store.
pub(crate) fn encode_parts(
    image: &Image,
    options: Options,
    extras: riff::Extras<'_>,
) -> Result<Vec<u8>> {
    let (width, height) = (image.width(), image.height());
    match options.quality {
        None => {
            let argb = to_argb(image)?;
            let vp8l = lossless::encode(&argb, width, height, options.effort)?;
            let file = riff::write(width, height, riff::Bitstream::Lossless(&vp8l), extras)?;
            let back = decode(&file, &Limits::UNLIMITED)
                .map_err(|_| Error::Internal { reason: "lossless WebP does not decode" })?;
            if !back.same_pixels(&as_decoded(image)?) {
                return Err(Error::Internal { reason: "lossless WebP changed pixels" });
            }
            Ok(file)
        }
        Some(quality) => {
            let rgba = lossy::rgba(image)?;
            let settings = lossy::Settings { quality, effort: options.effort };
            let vp8 = lossy::encode(&rgba, settings)?;
            let plane = alpha::plane(image)?;
            let alph = plane.as_deref().map(|p| alpha::encode(p, to_usize(width), options.effort));
            let bitstream = riff::Bitstream::Lossy { vp8: &vp8, alpha: alph.as_deref() };
            let file = riff::write(width, height, bitstream, extras)?;
            let back = decode(&file, &Limits::UNLIMITED)
                .map_err(|_| Error::Internal { reason: "lossy WebP does not decode" })?;
            if (back.width(), back.height()) != (width, height) || alpha::plane(&back)? != plane {
                return Err(Error::Internal { reason: "lossy WebP changed size or alpha" });
            }
            Ok(file)
        }
    }
}

/// The WebP codec.
#[derive(Debug, Clone, Copy, Default)]
pub struct WebP;

impl Decoder for WebP {
    fn format(&self) -> Format {
        Format::WebP
    }

    fn decode(&self, bytes: &[u8], limits: &Limits) -> Result<Image> {
        decode(bytes, limits)
    }
}

impl Encoder for WebP {
    type Options = Options;

    fn format(&self) -> Format {
        Format::WebP
    }

    fn encode(&self, image: &Image, options: &Options) -> Result<Vec<u8>> {
        encode(image, options)
    }
}

#[cfg(test)]
#[allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]
mod tests {
    use super::{Options, decode, encode};
    use rupamotion_image_core::{Effort, Image, Limits, PixelFormat};

    pub(crate) fn image(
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

    pub(crate) fn photo(width: u32, height: u32) -> Image {
        image(PixelFormat::Rgb8, width, height, move |x, y, c| {
            let grain = ((x * 7 + y * 13 + c as u32 * 5) % 9) as i32 - 4;
            let v = [x * 200 / width, y * 180 / height, (x + y) * 90 / (width + height) + 100][c]
                as i32;
            (v + grain).clamp(0, 255) as u8
        })
    }

    #[test]
    fn lossless_round_trips() {
        let cases = [
            photo(64, 48),
            image(PixelFormat::Rgba8, 33, 17, |x, y, c| (x * 7 + y * 3 + c as u32 * 50) as u8),
            image(PixelFormat::Rgb8, 20, 9, |x, y, c| ((x ^ y) * 9 + c as u32) as u8),
            image(PixelFormat::Gray8, 13, 5, |x, y, _| (x * y) as u8),
            image(PixelFormat::Gray8, 17, 3, |x, _, _| if x % 3 == 0 { 255 } else { 0 }),
            image(PixelFormat::Rgba8, 16, 16, |x, y, c| {
                [255, 0, (x / 4 * 60) as u8, if y < 4 { 0 } else { 255 }][c]
            }),
            image(PixelFormat::Rgba8, 1, 1, |_, _, _| 77),
            image(PixelFormat::Rgb8, 300, 2, |x, _, c| ((x / 7) as u8).wrapping_mul(c as u8 + 3)),
            image(PixelFormat::Rgb8, 1, 200, |_, y, c| ((y / 3) as u8).wrapping_mul(c as u8 + 1)),
            // 23 colors in a dither: palette with predicted indexes.
            image(PixelFormat::Rgb8, 40, 30, |x, y, c| {
                (((x * 13 + y * 7 + x * y) % 23) * 11 + c as u32 * 40) as u8
            }),
        ];
        for effort in [Effort::Fast, Effort::Default, Effort::Max] {
            for original in &cases {
                eprintln!(
                    "case {effort:?} {}x{} {:?}",
                    original.width(),
                    original.height(),
                    original.pixel_format()
                );
                let file = encode(original, &Options::lossless(effort)).unwrap();
                let back = decode(&file, &Limits::default()).unwrap();
                assert!(
                    back.same_pixels(original),
                    "{effort:?} {}×{}",
                    original.width(),
                    original.height()
                );
            }
        }
    }

    #[test]
    fn lossless_photo_is_smaller_than_raw() {
        let original = photo(256, 192);
        let file = encode(&original, &Options::lossless(Effort::Default)).unwrap();
        assert!(file.len() < 256 * 192 * 3 / 2, "{}", file.len());
    }
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)]
mod lossy_tests {
    use super::tests::{image, photo};
    use super::{Options, decode, encode};
    use rupamotion_image_core::{Effort, Limits, PixelFormat};
    use rupamotion_image_metrics::psnr;

    #[test]
    fn lossy_round_trips_at_every_size() {
        for (w, h) in [(1, 1), (7, 3), (16, 16), (17, 33), (64, 48), (100, 75)] {
            let original = photo(w, h);
            for quality in [10, 50, 75, 95] {
                let options = Options { quality: Some(quality), effort: Effort::Default };
                let file = encode(&original, &options).unwrap();
                let back = decode(&file, &Limits::default()).unwrap();
                assert_eq!((back.width(), back.height()), (w, h));
                let p = psnr(&original, &back).unwrap();
                eprintln!("{w}x{h} q{quality}: {} bytes, {p:.1} dB", file.len());
                if w * h >= 256 {
                    assert!(
                        p > if quality >= 75 { 33.0 } else { 25.0 },
                        "{w}×{h} q{quality}: {p:.1} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn lossy_keeps_alpha_exactly() {
        let original = image(PixelFormat::Rgba8, 40, 30, |x, y, c| {
            if c == 3 {
                ((x * 6) as u8).saturating_add((y * 2) as u8)
            } else {
                (x * 5 + y * 3 + c as u32 * 40) as u8
            }
        });
        let file =
            encode(&original, &Options { quality: Some(80), effort: Effort::Default }).unwrap();
        let back = decode(&file, &Limits::default()).unwrap();
        let alpha =
            |i: &rupamotion_image_core::Image| i.data().chunks(4).map(|p| p[3]).collect::<Vec<_>>();
        assert_eq!(alpha(&back), alpha(&original));
    }
}
