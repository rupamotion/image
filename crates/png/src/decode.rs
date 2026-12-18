//! PNG decoding through the well-tested `png` crate.

use std::io::Cursor;

use rupamotion_image_core::{Error, Image, LimitKind, Limits, PixelFormat, Result, buffer};

/// A decoded PNG with the facts the optimizer needs about its source.
pub(crate) struct Decoded {
    pub(crate) image: Image,
    pub(crate) animated: bool,
    /// The file stores gray samples (gray or gray with alpha).
    pub(crate) gray_source: bool,
}

fn map_error(error: png::DecodingError) -> Error {
    match error {
        png::DecodingError::IoError(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {
            Error::Truncated
        }
        png::DecodingError::LimitsExceeded => Error::LimitExceeded(LimitKind::Memory),
        png::DecodingError::Parameter(_) => Error::Internal { reason: "PNG decoder misuse" },
        _ => Error::Malformed { reason: "invalid PNG data" },
    }
}

/// Decodes a PNG into gray, gray with alpha, RGB or RGBA at 8 or 16 bits.
/// Palettes and `tRNS` are expanded; bit depths below 8 are scaled to 8 bits.
/// For an animated PNG this is the default image.
///
/// # Errors
///
/// Fails on invalid or truncated data, or dimensions beyond `limits`.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    read(bytes, limits).map(|decoded| decoded.image)
}

pub(crate) fn read(bytes: &[u8], limits: &Limits) -> Result<Decoded> {
    let budget = usize::try_from(limits.max_alloc_bytes).unwrap_or(usize::MAX);
    let mut decoder =
        png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: budget });
    decoder.set_transformations(png::Transformations::EXPAND);
    decoder.set_ignore_text_chunk(true);
    let mut reader = decoder.read_info().map_err(map_error)?;
    let info = reader.info();
    let (width, height) = info.size();
    let animated = info.is_animated();
    let gray_source =
        matches!(info.color_type, png::ColorType::Grayscale | png::ColorType::GrayscaleAlpha);

    let format = match reader.output_color_type() {
        (png::ColorType::Grayscale, png::BitDepth::Sixteen) => PixelFormat::Gray16,
        (png::ColorType::Grayscale, _) => PixelFormat::Gray8,
        (png::ColorType::GrayscaleAlpha, png::BitDepth::Sixteen) => PixelFormat::GrayAlpha16,
        (png::ColorType::GrayscaleAlpha, _) => PixelFormat::GrayAlpha8,
        (png::ColorType::Rgb, png::BitDepth::Sixteen) => PixelFormat::Rgb16,
        (png::ColorType::Rgb, _) => PixelFormat::Rgb8,
        (png::ColorType::Rgba, png::BitDepth::Sixteen) => PixelFormat::Rgba16,
        _ => PixelFormat::Rgba8,
    };
    let len = limits.buffer_len(width, height, format)?;
    let size = reader.output_buffer_size().ok_or(Error::LimitExceeded(LimitKind::Memory))?;
    if size < len {
        return Err(Error::Internal { reason: "PNG output buffer smaller than the image" });
    }
    let mut data = buffer::try_zeroed(size)?;
    reader.next_frame(&mut data).map_err(map_error)?;
    data.truncate(len);
    if format.bytes_per_channel() == 2 {
        // PNG stores 16-bit samples big-endian; images use native order.
        for sample in data.as_chunks_mut::<2>().0 {
            *sample = u16::from_be_bytes(*sample).to_ne_bytes();
        }
    }
    let image = Image::from_raw(width, height, format, data, limits)?;
    Ok(Decoded { image, animated, gray_source })
}
