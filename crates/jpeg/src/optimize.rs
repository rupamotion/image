//! Making JPEG files smaller: losslessly, by coding the same coefficients
//! with Huffman tables made for them and progressive scans (as jpegtran
//! does), or in lossy mode by encoding the image again at a quality.

use rupamotion_image_core::{Error, Image, Limits, Result, buffer};

use crate::coefficients;
use crate::decode::{decode, read};
use crate::encode::{Options, encode_with, smallest};
use crate::frame::Frame;
use crate::markers::Layout;

/// Makes a JPEG smaller without changing a single pixel: the quantized
/// coefficients are kept, and coded again with optimal Huffman tables and,
/// above `Fast` effort, progressive scans. Every result is decoded and
/// compared with the original's pixels, and none is larger than the input.
///
/// The color profile, the Adobe color-transform marker and the JFIF header
/// always stay. Without [`Options::keep_metadata`], everything else goes:
/// Exif (an orientation other than upright stays on its own), XMP, comments,
/// other application data, thumbnails, and any data after the image, such as
/// the video of a Motion Photo or an HDR gain map. That also holds for files
/// whose image data cannot be made smaller, or uses a variant this cannot
/// code again (such as arithmetic coding): it is then copied as it is.
///
/// With [`Options::keep_metadata`], all of that stays, and data after the
/// image is appended unchanged. A file with a Multi-Picture (MPF) index is
/// returned unchanged, as the index holds offsets that would no longer fit.
///
/// The input is returned unchanged when there is nothing to gain or remove,
/// and for damaged files that decode to other pixels when touched.
///
/// # Errors
///
/// Fails when the input is not a JPEG that can be decoded, or on `limits`.
pub fn optimize_lossless(bytes: &[u8], options: &Options, limits: &Limits) -> Result<Vec<u8>> {
    let original = decode(bytes, limits)?;
    lossless(bytes, &Layout::read(bytes), &original, options, limits)
}

/// [`optimize_lossless`] for a file already taken apart and decoded.
fn lossless(
    bytes: &[u8],
    layout: &Layout<'_>,
    original: &Image,
    options: &Options,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let mut candidates = Vec::new();
    if options.keep_metadata && layout.is_fixed() {
        return copy(bytes);
    }
    if let Ok(recoded) = recode(bytes, layout, options, limits)
        && recoded.len() < bytes.len()
    {
        candidates.push(recoded);
    }
    if !options.keep_metadata {
        let stripped = layout.stripped()?;
        if stripped.len() <= bytes.len() && stripped != bytes {
            candidates.push(stripped);
        }
    }
    candidates.sort_by_key(Vec::len);
    // Never return different pixels.
    for candidate in candidates {
        if decode(&candidate, limits).is_ok_and(|image| image == *original) {
            return Ok(candidate);
        }
    }
    copy(bytes)
}

/// The file with its coefficients coded again.
fn recode(
    bytes: &[u8],
    layout: &Layout<'_>,
    options: &Options,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let frame = coefficients::read(bytes, limits)?;
    if !in_range(&frame) {
        return Err(Error::Malformed { reason: "JPEG coefficient out of range" });
    }
    let mut out = smallest(&frame, &layout.header(options.keep_metadata)?, options.effort)?;
    append_trailer(&mut out, layout, options)?;
    Ok(out)
}

/// Whether every coefficient is one that 8-bit samples can give, and that
/// Huffman coding for them can hold: AC values of at most 10 bits, and DC
/// values whose differences fit 11 bits.
fn in_range(frame: &Frame) -> bool {
    frame.components.iter().flat_map(|c| &c.blocks).all(|block| {
        let [dc, ac @ ..] = block;
        (-1024..=1023).contains(dc) && ac.iter().all(|v| v.unsigned_abs() <= 1023)
    })
}

/// Appends the data after the image, if it stays.
fn append_trailer(out: &mut Vec<u8>, layout: &Layout<'_>, options: &Options) -> Result<()> {
    if options.keep_metadata {
        out.try_reserve_exact(layout.trailer.len()).map_err(|_| Error::OutOfMemory)?;
        out.extend_from_slice(layout.trailer);
    }
    Ok(())
}

fn copy(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut out = buffer::try_with_capacity(bytes.len())?;
    out.extend_from_slice(bytes);
    Ok(out)
}

/// Encodes a JPEG again at `options.quality`, turned upright, or optimizes
/// it losslessly as [`optimize_lossless`] does if that is smaller. The color
/// profile and the pixel density are kept; the rest of the metadata, with the
/// Exif orientation reset since the pixels are upright, and data after the
/// image only with [`Options::keep_metadata`].
///
/// CMYK files are only optimized losslessly: their colors cannot be converted
/// well without applying their profile.
///
/// # Errors
///
/// Fails on invalid JPEG data or dimensions beyond `limits`.
pub fn optimize(bytes: &[u8], options: &Options, limits: &Limits) -> Result<Vec<u8>> {
    let source = read(bytes, limits)?;
    let layout = Layout::read(bytes);
    let lossless = lossless(bytes, &layout, &source.image, options, limits)?;
    if source.four_components || (options.keep_metadata && layout.is_fixed()) {
        return Ok(lossless);
    }
    let mut metadata = layout.metadata(options.keep_metadata);
    if source.orientation >= 5 {
        // Turned by a quarter, the density turns too.
        metadata.density = metadata.density.map(|(unit, x, y)| (unit, y, x));
    }
    // The lossless result stands if encoding fails, such as for lack of memory.
    let encoded = encode_with(&source.image, options, &metadata).and_then(|mut out| {
        append_trailer(&mut out, &layout, options)?;
        Ok(out)
    });
    Ok(encoded.ok().filter(|encoded| encoded.len() < lossless.len()).unwrap_or(lossless))
}
