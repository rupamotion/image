//! The `ALPH` chunk of lossy files: the alpha plane, coded losslessly as the
//! green channel of a VP8L image stream.

use rupamotion_image_core::{Effort, Image, Limits, PixelFormat, Result};

use crate::lossless;

/// The alpha plane of `image`, or `None` when every pixel is opaque.
pub(crate) fn plane(image: &Image) -> Result<Option<Vec<u8>>> {
    if !image.has_transparency() {
        return Ok(None);
    }
    let rgba = image.to_pixel_format(PixelFormat::Rgba8, &Limits::UNLIMITED)?;
    Ok(Some(rgba.data().chunks_exact(4).map(|p| p.get(3).copied().unwrap_or(255)).collect()))
}

/// An `ALPH` payload for `alpha`: no filtering or preprocessing, lossless
/// compression.
pub(crate) fn encode(alpha: &[u8], width: usize, effort: Effort) -> Vec<u8> {
    let argb: Vec<u32> = alpha.iter().map(|&a| u32::from(a) << 8).collect();
    let stream = lossless::encode_stream(&argb, width, effort);
    let mut out = vec![0x01];
    out.extend(stream.finish());
    out
}
