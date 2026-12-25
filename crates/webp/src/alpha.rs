//! The `ALPH` chunk of lossy files: the alpha plane, coded losslessly as the
//! green channel of a VP8L image stream.

use rupamotion_image_core::{Effort, Image, Limits, PixelFormat, Result};

use crate::{alloc, lossless};

/// The alpha plane of `image` at 8 bits, or `None` when every pixel is opaque
/// at that depth.
pub(crate) fn plane(image: &Image) -> Result<Option<Vec<u8>>> {
    if !image.pixel_format().has_alpha() {
        return Ok(None);
    }
    if image.pixel_format() != PixelFormat::Rgba8 {
        return plane(&image.to_pixel_format(PixelFormat::Rgba8, &Limits::UNLIMITED)?);
    }
    let pixels = image.data().as_chunks::<4>().0;
    if pixels.iter().all(|&[_, _, _, a]| a == u8::MAX) {
        return Ok(None);
    }
    alloc::collected(pixels.iter().map(|&[_, _, _, a]| a)).map(Some)
}

/// An `ALPH` payload for `alpha`: no filtering or preprocessing, lossless
/// compression.
pub(crate) fn encode(alpha: &[u8], width: usize, effort: Effort) -> Result<Vec<u8>> {
    let argb = alloc::collected(alpha.iter().map(|&a| u32::from(a) << 8))?;
    lossless::encode_stream(&argb, width, effort, &[0x01])
}
