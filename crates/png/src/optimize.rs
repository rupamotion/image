//! Lossless PNG optimization: re-encodes a PNG with the same pixels and the
//! chunks that affect how it looks, and returns the input if that is smaller.

use rupamotion_image_core::{Error, Limits, Result};

use crate::chunk::{Chunk, read_chunks};
use crate::encode::{Options, encode_with};
use crate::{decode, reduce::Allowed};

/// Whether a chunk survives optimization.
fn keep(chunk: &Chunk<'_>, keep_metadata: bool) -> bool {
    match &chunk.kind {
        // Change how the image looks or prints: always kept.
        b"iCCP" | b"sRGB" | b"gAMA" | b"cHRM" | b"cICP" | b"mDCV" | b"cLLI" | b"pHYs" => true,
        // Rewritten from the pixels, or describing the old color type or palette.
        b"IHDR" | b"PLTE" | b"tRNS" | b"IDAT" | b"IEND" | b"sBIT" | b"bKGD" | b"hIST" | b"sPLT" => {
            false
        }
        b"tEXt" | b"zTXt" | b"iTXt" | b"tIME" | b"eXIf" => keep_metadata,
        // Unknown chunks may only be copied if marked safe to copy.
        _ => keep_metadata && chunk.is_ancillary() && chunk.is_safe_to_copy(),
    }
}

/// Re-encodes a PNG losslessly as small as possible.
///
/// The pixels are kept exactly. Color profile, gamma, chromaticity, HDR and
/// resolution chunks are kept; text, time and Exif chunks only with
/// [`Options::keep_metadata`]. If the result is not smaller, the input is
/// returned unchanged.
///
/// # Errors
///
/// Fails on invalid PNG data, dimensions beyond `limits`, animated PNGs
/// ([`Error::UnsupportedFeature`]), or a failed self-check ([`Error::Internal`]).
pub fn optimize(bytes: &[u8], options: &Options, limits: &Limits) -> Result<Vec<u8>> {
    let decoded = decode::read(bytes, limits)?;
    if decoded.animated {
        return Err(Error::UnsupportedFeature { feature: "animated PNG (APNG)" });
    }
    let chunks = read_chunks(bytes)?;
    // An ICC profile describes either gray or RGB data, so the color class must stay.
    let has_profile = chunks.iter().any(|c| &c.kind == b"iCCP");
    let allowed = match (has_profile, decoded.gray_source) {
        (false, _) => Allowed::ANY,
        (true, true) => Allowed { gray: true, color: false },
        (true, false) => Allowed { gray: false, color: true },
    };
    let kept: Vec<Chunk<'_>> =
        chunks.into_iter().filter(|c| keep(c, options.keep_metadata)).collect();
    let optimized = encode_with(&decoded.image, *options, &kept, allowed)?;
    Ok(if optimized.len() < bytes.len() { optimized } else { bytes.to_vec() })
}

#[cfg(test)]
mod tests {
    use super::keep;
    use crate::chunk::Chunk;

    #[test]
    fn keeps_appearance_and_drops_metadata_by_default() {
        let chunk = |kind: &[u8; 4]| Chunk { kind: *kind, data: b"" };
        assert!(keep(&chunk(b"iCCP"), false) && keep(&chunk(b"pHYs"), false));
        assert!(!keep(&chunk(b"tEXt"), false) && keep(&chunk(b"tEXt"), true));
        assert!(!keep(&chunk(b"eXIf"), false) && keep(&chunk(b"eXIf"), true));
        assert!(!keep(&chunk(b"bKGD"), true) && !keep(&chunk(b"IDAT"), true));
        assert!(keep(&chunk(b"prVt"), true), "unknown, safe to copy");
        assert!(!keep(&chunk(b"prVT"), true), "unknown, unsafe to copy");
    }
}
