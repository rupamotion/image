//! WebP decoding through the well-tested `image-webp` crate.

use std::io::Cursor;

use image_webp::{DecodingError, WebPDecoder};
use rupamotion_image_core::{Error, Image, LimitKind, Limits, PixelFormat, Result};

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

/// Decodes a still WebP, lossy or lossless, into RGB or RGBA at 8 bits.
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
    let mut image = Image::new(width, height, format, limits)?;
    decoder.read_image(image.data_mut()).map_err(map_error)?;
    Ok(image)
}
