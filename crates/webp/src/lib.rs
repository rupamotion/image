//! WebP encoder, lossless (VP8L) and lossy (VP8), with decoding through the
//! well-tested `image-webp` crate.
//!
//! Everything that decides output size and quality is written in-house: the
//! lossless transforms, match finding, color cache and prefix codes, and the
//! lossy encoder's prediction, quantization and entropy coding.
//!
//! WebP holds 8 bits per channel: images of 16 bits or floats are rounded
//! first. Every file is decoded again before it is returned. Lossless files
//! must give back every rounded pixel; lossy ones the size and the exact alpha
//! plane, while their colors, which differ by design, are not checked.

mod alloc;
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

use std::borrow::Cow;

use rupamotion_image_core::{
    Decoder, Effort, Encoder, Error, Format, Image, Limits, PixelFormat, Result, icc,
};

/// Settings for [`encode`] and [`optimize`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct Options {
    /// Lossy quality from 0 to 100, as cwebp counts it; `None` writes a
    /// lossless file that keeps every pixel. For [`optimize`], `None` keeps
    /// the pixels as they are, and a quality allows a lossy encoding where
    /// that is smaller.
    pub quality: Option<u8>,
    /// How hard to search for a small file.
    pub effort: Effort,
    /// Keep Exif and XMP when optimizing. The color profile and the
    /// orientation are always kept.
    pub keep_metadata: bool,
}

impl Options {
    /// Lossless at the given effort.
    #[must_use]
    pub const fn lossless(effort: Effort) -> Self {
        Self { quality: None, effort, keep_metadata: false }
    }
}

/// The image at the 8 bits per channel WebP holds.
fn to_rgba(image: &Image) -> Result<Cow<'_, Image>> {
    if image.pixel_format() == PixelFormat::Rgba8 {
        return Ok(Cow::Borrowed(image));
    }
    image.to_pixel_format(PixelFormat::Rgba8, &Limits::UNLIMITED).map(Cow::Owned)
}

/// Pixels as VP8L's ARGB words.
fn to_argb(image: &Image) -> Result<Vec<u32>> {
    let rgba = to_rgba(image)?;
    let pixels = rgba.data().as_chunks::<4>().0;
    alloc::collected(pixels.iter().map(|&[r, g, b, a]| u32::from_be_bytes([a, r, g, b])))
}

/// Whether `image`, as [`decode`] returns it, has exactly the pixels `argb`.
fn has_pixels(image: &Image, argb: &[u32]) -> bool {
    let data = image.data();
    if image.pixel_format().has_alpha() {
        let pixels = data.as_chunks::<4>().0.iter();
        pixels.map(|&[r, g, b, a]| u32::from_be_bytes([a, r, g, b])).eq(argb.iter().copied())
    } else {
        let pixels = data.as_chunks::<3>().0.iter();
        pixels.map(|&[r, g, b]| u32::from_be_bytes([255, r, g, b])).eq(argb.iter().copied())
    }
}

pub(crate) fn to_usize(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// Encodes an image as WebP: lossless without a quality, lossy with one. The
/// image's color profile is stored if it describes RGB samples, which WebP
/// always holds.
///
/// # Errors
///
/// [`Error::Unrepresentable`] when a side exceeds what WebP stores (16384
/// pixels lossless, 16383 lossy), [`Error::OutOfMemory`], or
/// [`Error::Internal`] if the self-check fails.
pub fn encode(image: &Image, options: &Options) -> Result<Vec<u8>> {
    check_sides(image, options)?;
    let profile = image.color_profile().map(|p| icc::matching(p, false)).transpose()?.flatten();
    let extras = riff::Extras { icc: profile.as_deref(), ..riff::Extras::default() };
    encode_parts(image, options, extras)
}

fn check_sides(image: &Image, options: &Options) -> Result<()> {
    let (most, reason) = match options.quality {
        None => (lossless::MAX_SIDE, "lossless WebP sides are at most 16384 pixels"),
        Some(_) => (lossy::MAX_SIDE, "lossy WebP sides are at most 16383 pixels"),
    };
    if image.width().max(image.height()) > most {
        return Err(Error::Unrepresentable { reason });
    }
    Ok(())
}

/// [`encode`] with the color profile and metadata to store; the image's own
/// profile is ignored.
pub(crate) fn encode_parts(
    image: &Image,
    options: &Options,
    extras: riff::Extras<'_>,
) -> Result<Vec<u8>> {
    // Before any work or copy of the pixels.
    check_sides(image, options)?;
    let (width, height) = (image.width(), image.height());
    let Some(quality) = options.quality else {
        let argb = to_argb(image)?;
        let vp8l = lossless::encode(&argb, width, height, options.effort)?;
        let file = riff::write(width, height, riff::Bitstream::Lossless(&vp8l), extras)?;
        drop(vp8l);
        let back = decode_own(&file)?;
        if (back.width(), back.height()) != (width, height) || !has_pixels(&back, &argb) {
            return Err(Error::Internal { reason: "lossless WebP changed pixels" });
        }
        return Ok(file);
    };
    // Everything is taken from the 8-bit pixels, so that alpha which rounds
    // to opaque counts as opaque throughout.
    let rgba = to_rgba(image)?;
    let plane = alpha::plane(&rgba)?;
    let rgba = match (rgba, &plane) {
        (rgba, None) => rgba,
        (rgba, Some(_)) => {
            let mut own = match rgba {
                Cow::Owned(own) => own,
                Cow::Borrowed(image) => {
                    image.to_pixel_format(PixelFormat::Rgba8, &Limits::UNLIMITED)?
                }
            };
            lossy::fill_transparent(&mut own);
            Cow::Owned(own)
        }
    };
    let vp8 = lossy::encode(&rgba, lossy::Settings { quality, effort: options.effort })?;
    drop(rgba);
    let alph =
        plane.as_deref().map(|p| alpha::encode(p, to_usize(width), options.effort)).transpose()?;
    let bitstream = riff::Bitstream::Lossy { vp8: &vp8, alpha: alph.as_deref() };
    let file = riff::write(width, height, bitstream, extras)?;
    let back = decode_own(&file)?;
    if (back.width(), back.height()) != (width, height) || alpha::plane(&back)? != plane {
        return Err(Error::Internal { reason: "lossy WebP changed size or alpha" });
    }
    Ok(file)
}

/// Decodes a file made here, whose errors are thus our own.
fn decode_own(file: &[u8]) -> Result<Image> {
    decode(file, &Limits::UNLIMITED).map_err(|error| match error {
        Error::OutOfMemory => error,
        _ => Error::Internal { reason: "encoded WebP does not decode" },
    })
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
pub(crate) mod tests {
    use super::{Options, decode, encode};
    use rupamotion_image_core::{Effort, Error, Image, Limits, PixelFormat};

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

    /// `len` random numbers.
    pub(crate) fn noise(len: u32, seed: u32) -> impl Iterator<Item = u32> {
        let mut state = u64::from(seed) << 32 | 0x9e37_79b9;
        (0..len).map(move |_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u32
        })
    }

    /// Bytes with the header of an ICC profile for samples of `space`.
    pub(crate) fn profile(space: [u8; 4]) -> Vec<u8> {
        let mut bytes = vec![0; 200];
        bytes[16..20].copy_from_slice(&space);
        bytes[36..40].copy_from_slice(b"acsp");
        bytes
    }

    #[test]
    fn stores_an_rgb_profile_only() {
        for quality in [None, Some(70)] {
            let options = Options { quality, ..Options::default() };
            let mut original = photo(20, 20);
            original.set_color_profile(Some(profile(*b"RGB ")));
            let back = decode(&encode(&original, &options).unwrap(), &Limits::default()).unwrap();
            assert_eq!(back.color_profile(), original.color_profile());
            original.set_color_profile(Some(profile(*b"GRAY")));
            let back = decode(&encode(&original, &options).unwrap(), &Limits::default()).unwrap();
            assert_eq!(back.color_profile(), None);
        }
    }

    #[test]
    fn reports_sides_too_long() {
        let line = |width| image(PixelFormat::Gray8, width, 1, |_, _, _| 9);
        let lossy = Options { quality: Some(50), ..Options::lossless(Effort::Fast) };
        let lossless = Options::lossless(Effort::Fast);
        for (width, options, fits) in [
            (16_383, &lossy, true),
            (16_384, &lossy, false),
            (16_384, &lossless, true),
            (16_385, &lossless, false),
        ] {
            let result = encode(&line(width), options);
            assert_eq!(result.is_ok(), fits, "{width} {options:?}");
            assert!(fits || matches!(result, Err(Error::Unrepresentable { .. })));
        }
    }

    #[test]
    fn alpha_that_rounds_to_opaque_is_opaque() {
        let sixteen = |alpha: u16| {
            let pixels = (0..256_u16).flat_map(|i| [i * 200, 9000, i * 77, alpha]);
            let data = pixels.flat_map(u16::to_ne_bytes).collect();
            Image::from_raw(16, 16, PixelFormat::Rgba16, data, &Limits::default()).unwrap()
        };
        let floats = (0..256_u16).flat_map(|i| [f32::from(i) / 256.0, 0.5, 0.2, 0.9999]);
        let data = floats.flat_map(f32::to_ne_bytes).collect();
        let float =
            Image::from_raw(16, 16, PixelFormat::RgbaF32, data, &Limits::default()).unwrap();
        for quality in [None, Some(80)] {
            let options = Options { quality, ..Options::default() };
            for (original, opaque) in [(sixteen(65_534), true), (sixteen(65_000), false)] {
                let file = encode(&original, &options).unwrap();
                let back = decode(&file, &Limits::default()).unwrap();
                assert_eq!(back.has_transparency(), !opaque, "{quality:?}");
            }
            let back = decode(&encode(&float, &options).unwrap(), &Limits::default()).unwrap();
            assert_eq!(back.pixel_format(), PixelFormat::Rgb8);
        }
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
    use rupamotion_image_core::{Limits, PixelFormat};
    use rupamotion_image_metrics::psnr;

    #[test]
    fn lossy_round_trips_at_every_size() {
        for (w, h) in [(1, 1), (7, 3), (16, 16), (17, 33), (64, 48), (100, 75)] {
            let original = photo(w, h);
            for quality in [10, 50, 75, 95] {
                let options = Options { quality: Some(quality), ..Options::default() };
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
        let options = Options { quality: Some(80), ..Options::default() };
        let file = encode(&original, &options).unwrap();
        let back = decode(&file, &Limits::default()).unwrap();
        let alpha =
            |i: &rupamotion_image_core::Image| i.data().chunks(4).map(|p| p[3]).collect::<Vec<_>>();
        assert_eq!(alpha(&back), alpha(&original));
    }
}
