//! JPEG decoding through the well-tested `zune-jpeg` crate, with the Exif
//! orientation applied, so that the pixels are upright as viewers show them.

use rupamotion_image_core::{Error, Image, LimitKind, Limits, PixelFormat, Result, icc};
use zune_jpeg::JpegDecoder;
use zune_jpeg::errors::DecodeErrors;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::markers::Layout;

/// A decoded JPEG with what encoding it again must know about the source.
pub(crate) struct Decoded {
    pub(crate) image: Image,
    /// The Exif orientation that was applied.
    pub(crate) orientation: u16,
    /// Whether the file stores four components, CMYK or YCCK.
    pub(crate) four_components: bool,
}

fn map_error(error: &DecodeErrors) -> Error {
    match error {
        DecodeErrors::ExhaustedData => Error::Truncated,
        DecodeErrors::LargeDimensions(_) => Error::LimitExceeded(LimitKind::Width),
        DecodeErrors::Unsupported(_) => Error::UnsupportedFeature { feature: "this JPEG variant" },
        _ => Error::Malformed { reason: "invalid JPEG data" },
    }
}

/// Decodes a JPEG into gray or RGB at 8 bits, upright: an Exif orientation
/// other than 1 turns or mirrors the pixels. The image carries the file's
/// color profile if it is valid and describes the decoded samples; CMYK
/// becomes RGB, so its profile is left out.
///
/// # Errors
///
/// Fails on invalid or truncated data, unsupported variants
/// (such as 12-bit samples), or dimensions beyond `limits`.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    read(bytes, limits).map(|decoded| decoded.image)
}

pub(crate) fn read(bytes: &[u8], limits: &Limits) -> Result<Decoded> {
    let layout = Layout::read_header(bytes);
    let max = |limit: u32| usize::try_from(limit).unwrap_or(usize::MAX);
    let mut options = DecoderOptions::default()
        .set_max_width(max(limits.max_width))
        .set_max_height(max(limits.max_height));
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(|e| map_error(&e))?;
    let info = decoder.info().ok_or(Error::Malformed { reason: "invalid JPEG headers" })?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    let gray = info.components == 1;
    let (colorspace, format) = if gray {
        (ColorSpace::Luma, PixelFormat::Gray8)
    } else {
        (ColorSpace::RGB, PixelFormat::Rgb8)
    };
    // Check the size before the decoder allocates the pixels.
    limits.buffer_len(width, height, format)?;
    options = options.jpeg_set_out_colorspace(colorspace);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let pixels = decoder.decode().map_err(|e| map_error(&e))?;
    let mut image = Image::from_raw(width, height, format, pixels, limits)?;
    let four_components = info.components == 4;
    if !four_components && let Some(profile) = layout.icc() {
        image.set_color_profile(icc::matching(&profile, gray)?);
    }
    let orientation = layout.orientation();
    let image = upright(image, orientation, limits)?;
    Ok(Decoded { image, orientation, four_components })
}

/// `image` turned and mirrored as Exif orientation `orientation` asks.
fn upright(image: Image, orientation: u16, limits: &Limits) -> Result<Image> {
    if !(2..=8).contains(&orientation) {
        return Ok(image);
    }
    let (width, height) = (image.width(), image.height());
    let transposed = orientation >= 5;
    let (out_width, out_height) = if transposed { (height, width) } else { (width, height) };
    let mut out = Image::new(out_width, out_height, image.pixel_format(), limits)?;
    let size = usize::from(image.pixel_format().bytes_per_pixel());
    let (w, h) = (to_usize(width), to_usize(height));
    let out_w = to_usize(out_width);
    let pixels = image.data().chunks_exact(size);
    let out_data = out.data_mut();
    for (i, pixel) in pixels.enumerate() {
        let (x, y) = (i % w, i / w);
        let (last_x, last_y) = (w.saturating_sub(1), h.saturating_sub(1));
        // Where the stored pixel (x, y) is shown, as (column, row).
        let (column, row) = match orientation {
            2 => (last_x - x, y),
            3 => (last_x - x, last_y - y),
            4 => (x, last_y - y),
            5 => (y, x),
            6 => (last_y - y, x),
            7 => (last_y - y, last_x - x),
            _ => (y, last_x - x),
        };
        let at = row.saturating_mul(out_w).saturating_add(column).saturating_mul(size);
        if let Some(dst) = out_data.get_mut(at..at.saturating_add(size)) {
            dst.copy_from_slice(pixel);
        }
    }
    out.set_color_profile(image.color_profile().map(<[u8]>::to_vec));
    Ok(out)
}

fn to_usize(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::upright;
    use rupamotion_image_core::{Image, Limits, PixelFormat};

    #[test]
    fn turns_pixels_for_every_orientation() {
        // 3×2 gray, values 0..6 row by row:  0 1 2 / 3 4 5
        let image = Image::from_raw(3, 2, PixelFormat::Gray8, (0..6).collect(), &Limits::default())
            .unwrap();
        let shown = |o| upright(image.clone(), o, &Limits::default()).unwrap();
        assert_eq!(shown(1).data(), &[0, 1, 2, 3, 4, 5]);
        assert_eq!(shown(2).data(), &[2, 1, 0, 5, 4, 3]);
        assert_eq!(shown(3).data(), &[5, 4, 3, 2, 1, 0]);
        assert_eq!(shown(4).data(), &[3, 4, 5, 0, 1, 2]);
        // Transposed orientations are 2 wide, 3 high.
        assert_eq!((shown(6).width(), shown(6).height()), (2, 3));
        assert_eq!(shown(5).data(), &[0, 3, 1, 4, 2, 5]);
        // 6: turned 90° clockwise to be upright.
        assert_eq!(shown(6).data(), &[3, 0, 4, 1, 5, 2]);
        assert_eq!(shown(7).data(), &[5, 2, 4, 1, 3, 0]);
        // 8: turned 90° counterclockwise.
        assert_eq!(shown(8).data(), &[2, 5, 1, 4, 0, 3]);
    }
}
