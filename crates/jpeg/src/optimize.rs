//! Making JPEG files smaller by encoding them again at a given quality.

use rupamotion_image_core::{Limits, Result};

use crate::decode::read;
use crate::encode::{Options, encode_with};
use crate::markers::Metadata;

/// Encodes a JPEG again at `options.quality`, turned upright. The color
/// profile is kept; Exif (with its orientation reset, since the pixels are
/// upright), XMP and comments only with `keep_metadata`. If the result is not
/// smaller, the input is returned unchanged.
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
    Ok(if encoded.len() < bytes.len() { encoded } else { bytes.to_vec() })
}
