//! Making JPEG files smaller: losslessly, by coding the same coefficients
//! with Huffman tables made for them and progressive scans (as jpegtran
//! does), or in lossy mode by encoding the image again at a quality.

use rupamotion_image_core::{Effort, Limits, Result};

use crate::coefficients;
use crate::decode::{decode, read};
use crate::encode::{Options, encode_with, smallest};
use crate::markers::{Metadata, exif_orientation, orientation_exif, write_exif, write_segment};

/// Makes a JPEG smaller without changing a single pixel: the quantized
/// coefficients are kept, and coded again with optimal Huffman tables and,
/// above `Fast` effort, progressive scans. The color profile, the Adobe
/// color-transform marker and the JFIF header are kept; Exif, XMP, comments
/// and other application data only with `keep_metadata`, except that an
/// orientation other than upright is kept on its own. Every result is decoded
/// and compared with the original's pixels; the input is returned unchanged
/// if the result is not smaller, or if the file uses a variant this cannot
/// rewrite (arithmetic coding, 12-bit samples).
///
/// # Errors
///
/// Fails when the input is not a JPEG that can be decoded, or on `limits`.
pub fn optimize_lossless(
    bytes: &[u8],
    effort: Effort,
    keep_metadata: bool,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let original = decode(bytes, limits)?;
    let Ok(coefficients) = coefficients::read(bytes, limits) else {
        return Ok(bytes.to_vec());
    };
    // 8-bit JPEG has AC coefficients of at most ±1023.
    let in_range = coefficients
        .frame
        .components
        .iter()
        .all(|c| c.blocks.iter().all(|b| b.iter().skip(1).all(|v| v.unsigned_abs() <= 1023)));
    if !in_range {
        return Ok(bytes.to_vec());
    }
    let header = header(&coefficients.segments, keep_metadata)?;
    let candidate = smallest(&coefficients.frame, &header, effort)?;
    if candidate.len() >= bytes.len() {
        return Ok(bytes.to_vec());
    }
    // Never return different pixels.
    Ok(if decode(&candidate, limits).is_ok_and(|image| image == original) {
        candidate
    } else {
        bytes.to_vec()
    })
}

/// SOI and the segments that survive optimization, in their order.
fn header(segments: &[(u8, Vec<u8>)], keep_metadata: bool) -> Result<Vec<u8>> {
    let mut out = vec![0xFF, 0xD8];
    let mut orientation = None;
    for (marker, payload) in segments {
        let kept = match marker {
            // JFIF, color profile and the Adobe color transform: how it looks.
            0xE0 => payload.starts_with(b"JFIF\0"),
            0xE2 => payload.starts_with(b"ICC_PROFILE\0"),
            0xEE => payload.starts_with(b"Adobe"),
            0xE1 if payload.starts_with(b"Exif\0\0") => {
                orientation = payload.get(6..).and_then(exif_orientation);
                keep_metadata
            }
            _ => keep_metadata,
        };
        if kept {
            write_segment(&mut out, *marker, payload)?;
        }
    }
    // Pixels stay as stored, so their orientation must stay too.
    if !keep_metadata && let Some(orientation) = orientation.filter(|&o| (2..=8).contains(&o)) {
        write_exif(&mut out, &orientation_exif(orientation))?;
    }
    Ok(out)
}

/// Encodes a JPEG again at `options.quality`, turned upright, or optimizes
/// it losslessly if that is smaller. The color profile is kept; Exif (with
/// its orientation reset, since the pixels are upright), XMP and comments
/// only with `keep_metadata`. If no result is smaller, the input is returned
/// unchanged.
///
/// # Errors
///
/// Fails on invalid JPEG data or dimensions beyond `limits`.
pub fn optimize(
    bytes: &[u8],
    options: &Options,
    keep_metadata: bool,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let decoded = read(bytes, limits)?;
    let mut metadata = Metadata { icc: decoded.metadata.icc, ..Metadata::default() };
    if keep_metadata {
        metadata.exif = decoded.metadata.exif;
        metadata.other = decoded.metadata.other;
    }
    let encoded = encode_with(&decoded.image, *options, &metadata)?;
    let lossless = optimize_lossless(bytes, options.effort, keep_metadata, limits)?;
    Ok(if encoded.len() < lossless.len() { encoded } else { lossless })
}
