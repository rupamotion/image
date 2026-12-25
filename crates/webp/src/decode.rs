//! WebP decoding through the well-tested `image-webp` crate.

use std::io::Cursor;

use image_webp::{DecodingError, WebPDecoder};
use rupamotion_image_core::{Error, Image, LimitKind, Limits, PixelFormat, Result, icc};

use crate::riff;

#[allow(clippy::needless_pass_by_value, reason = "used with map_err")]
fn map_error(error: DecodingError) -> Error {
    match error {
        DecodingError::IoError(_) | DecodingError::NotEnoughInitData => Error::Truncated,
        DecodingError::ImageTooLarge | DecodingError::MemoryLimitExceeded => {
            Error::LimitExceeded(LimitKind::Memory)
        }
        DecodingError::UnsupportedFeature(_) => {
            Error::UnsupportedFeature { feature: "this WebP variant" }
        }
        _ => Error::Malformed { reason: "invalid WebP data" },
    }
}

/// Decodes a still WebP, lossy or lossless, into RGB or RGBA at 8 bits, with
/// its color profile. A profile that is damaged or not for RGB is left out.
///
/// # Errors
///
/// Fails on invalid or truncated data, animated files, or dimensions beyond
/// `limits`.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let mut decoder = WebPDecoder::new(Cursor::new(bytes)).map_err(map_error)?;
    if decoder.is_animated() {
        return Err(Error::UnsupportedFeature { feature: "animated WebP" });
    }
    let (width, height) = decoder.dimensions();
    let format = if decoder.has_alpha() { PixelFormat::Rgba8 } else { PixelFormat::Rgb8 };
    // Check the size before the decoder allocates anything for the pixels.
    let len = limits.buffer_len(width, height, format)?;
    decoder.set_memory_limit(usize::try_from(limits.max_alloc_bytes).unwrap_or(usize::MAX));
    if decoder.output_buffer_size() != Some(len) {
        return Err(Error::Malformed { reason: "inconsistent WebP dimensions" });
    }
    let chunks = riff::chunks(bytes)?;
    // The decoder allocates what the frame's own header says, whatever the
    // canvas, so a small canvas must not hide a huge frame.
    if riff::frame_sizes(&chunks).any(|size| size != (width, height)) {
        return Err(Error::Malformed { reason: "WebP frame and canvas differ in size" });
    }
    let mut image = Image::new(width, height, format, limits)?;
    decoder.read_image(image.data_mut()).map_err(map_error)?;
    if riff::is_extended(&chunks)
        && let Some(profile) = riff::find(&chunks, *b"ICCP")
    {
        image.set_color_profile(icc::matching(profile, false)?);
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::decode;
    use crate::riff::tests::container;
    use crate::tests::{photo, profile};
    use crate::{Options, encode, riff};
    use rupamotion_image_core::{Effort, Error, Limits};

    /// A canvas of 2×2 pixels.
    const SMALL_CANVAS: [u8; 10] = [0, 0, 0, 0, 1, 0, 0, 1, 0, 0];

    fn payload(quality: Option<u8>, fourcc: [u8; 4]) -> Vec<u8> {
        let options = Options { quality, ..Options::lossless(Effort::Fast) };
        let file = encode(&photo(32, 32), &options).unwrap();
        riff::find(&riff::chunks(&file).unwrap(), fourcc).unwrap().to_vec()
    }

    #[test]
    fn a_small_canvas_does_not_hide_a_huge_frame() {
        let differ = Err(Error::Malformed { reason: "WebP frame and canvas differ in size" });
        let mut limits = Limits::default();
        limits.max_alloc_bytes = 1 << 16;
        // The size in the VP8 header set to 16383×16383: 384 MiB of planes.
        let mut vp8 = payload(Some(50), *b"VP8 ");
        vp8[6..10].copy_from_slice(&[0xff, 0x3f, 0xff, 0x3f]);
        let file = container(&[(b"VP8X", &SMALL_CANVAS), (b"VP8 ", &vp8)]);
        assert_eq!(decode(&file, &limits), differ);
        // A RIFF size that ends before the frame changes nothing: the
        // decoder reads chunks somewhat past it.
        let mut short = file;
        short[4..8].copy_from_slice(&22_u32.to_le_bytes());
        assert!(matches!(decode(&short, &limits), Err(Error::Malformed { .. })));

        let mut vp8l = payload(None, *b"VP8L");
        vp8l[1..4].copy_from_slice(&[0xff; 3]);
        let file = container(&[(b"VP8X", &SMALL_CANVAS), (b"VP8L", &vp8l)]);
        assert_eq!(decode(&file, &limits), differ);
    }

    #[test]
    fn reads_the_color_profile() {
        let vp8 = payload(Some(50), *b"VP8 ");
        let canvas = [0x20, 0, 0, 0, 31, 0, 0, 31, 0, 0];
        let with = |icc: &[u8]| {
            let file = container(&[(b"VP8X", &canvas), (b"ICCP", icc), (b"VP8 ", &vp8)]);
            decode(&file, &Limits::default()).unwrap().color_profile().map(<[u8]>::to_vec)
        };
        assert_eq!(with(&profile(*b"RGB ")), Some(profile(*b"RGB ")));
        assert_eq!(with(&profile(*b"GRAY")), None);
        assert_eq!(with(b"broken"), None);
    }
}
