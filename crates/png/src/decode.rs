//! PNG decoding through the well-tested `png` crate.

use std::io::Cursor;

use rupamotion_image_core::{Error, Image, LimitKind, Limits, PixelFormat, Result, buffer, icc};

use crate::chunk::{SIGNATURE, find_profile, write_chunk};
use crate::memory::try_filled;
use crate::reduce::{Source, unpack};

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
/// For an animated PNG this is the default image. An embedded ICC profile
/// that fits the samples is kept as the image's color profile.
///
/// # Errors
///
/// Fails on invalid or truncated data, or dimensions beyond `limits`.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let Decoded { mut image, gray_source, .. } = read(bytes, limits)?;
    if let Some(profile) = find_profile(bytes).and_then(inflate_profile) {
        image.set_color_profile(icc::matching(&profile, gray_source)?);
    }
    Ok(image)
}

/// The profile in an `iCCP` chunk, or `None` if it is damaged or larger than
/// any profile worth keeping. The `png` crate reads it from an image of one
/// pixel made for it: with the real image, a profile that expands without end
/// could use up the memory limit the pixels need.
fn inflate_profile(iccp: &[u8]) -> Option<Vec<u8>> {
    let mut probe = SIGNATURE.to_vec();
    write_chunk(&mut probe, *b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 0, 0, 0, 0]).ok()?;
    write_chunk(&mut probe, *b"iCCP", iccp).ok()?;
    write_chunk(&mut probe, *b"IDAT", &[]).ok()?;
    let budget = icc::MAX_LEN.saturating_add(iccp.len()).saturating_add(1 << 16);
    let decoder = png::Decoder::new_with_limits(Cursor::new(&probe), png::Limits { bytes: budget });
    let reader = decoder.read_info().ok()?;
    reader.info().icc_profile.as_deref().map(<[u8]>::to_vec)
}

fn open(bytes: &[u8], budget: usize) -> Result<png::Reader<Cursor<&[u8]>>> {
    let mut decoder =
        png::Decoder::new_with_limits(Cursor::new(bytes), png::Limits { bytes: budget });
    decoder.set_transformations(png::Transformations::EXPAND);
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.read_info().map_err(map_error)
}

/// Whether a PNG this crate wrote decodes to exactly the pixels of `source`,
/// checked row by row to need no memory for a second image.
pub(crate) fn matches(bytes: &[u8], source: &Source<'_>) -> Result<bool> {
    let mut reader = open(bytes, usize::MAX)?;
    let (width, height) = reader.info().size();
    let (color, depth) = reader.output_color_type();
    let wide = depth == png::BitDepth::Sixteen;
    let same_size = usize::try_from(width).is_ok_and(|w| w == source.width())
        && usize::try_from(height).is_ok_and(|h| h == source.height());
    if !same_size || wide != source.wide {
        return Ok(false);
    }
    let channels = match color {
        png::ColorType::Grayscale => 1,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Rgb => 3,
        _ => 4,
    };
    let mut expected = try_filled([0; 4], source.width())?;
    let mut decoded = try_filled([0; 4], source.width())?;
    for r in 0..source.height() {
        let Some(row) = reader.next_row().map_err(map_error)? else { return Ok(false) };
        if wide {
            unpack(row.data(), channels, u16::MAX, u16::from_be_bytes, &mut decoded);
        } else {
            unpack(row.data(), channels, 255, |[v]| u16::from(v), &mut decoded);
        }
        source.row(r, &mut expected);
        if decoded != expected {
            return Ok(false);
        }
    }
    // Reads the image data to its end.
    Ok(reader.next_row().map_err(map_error)?.is_none())
}

pub(crate) fn read(bytes: &[u8], limits: &Limits) -> Result<Decoded> {
    let budget = usize::try_from(limits.max_alloc_bytes).unwrap_or(usize::MAX);
    let mut reader = open(bytes, budget)?;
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
