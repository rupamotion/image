use std::borrow::Cow;

use rupamotion_image_core::{Error, Image, Limits, PixelFormat, Result};

/// The image in `format`, converting only when needed. The source image was
/// already checked against the caller's limits, so the copy is not checked
/// again; allocation failure is still reported as an error.
pub(crate) fn as_format(image: &Image, format: PixelFormat) -> Result<Cow<'_, Image>> {
    if image.pixel_format() == format {
        Ok(Cow::Borrowed(image))
    } else {
        image.to_pixel_format(format, &Limits::UNLIMITED).map(Cow::Owned)
    }
}

/// The smallest 8-bit layout that keeps every pixel exactly (apart from bit
/// depth): gray when allowed and every pixel is gray, alpha only when used.
pub(crate) fn smallest_8bit(image: &Image, allow_gray: bool) -> PixelFormat {
    let alpha = image.has_transparency();
    if alpha {
        PixelFormat::Rgba8
    } else if allow_gray && image.is_grayscale() {
        PixelFormat::Gray8
    } else {
        PixelFormat::Rgb8
    }
}

/// Many writers fill an unused alpha byte with zeros. An alpha channel that is
/// zero everywhere almost always means "no alpha", so make it opaque instead of
/// returning an invisible image. Expects RGBA8 data.
pub(crate) fn opaque_if_alpha_all_zero(rgba: &mut [u8]) {
    let (pixels, _) = rgba.as_chunks_mut::<4>();
    if pixels.iter().all(|[_, _, _, a]| *a == 0) {
        for [_, _, _, a] in pixels {
            *a = u8::MAX;
        }
    }
}

/// `a × b`, or an error naming what overflowed.
pub(crate) fn mul(a: usize, b: usize) -> Result<usize> {
    a.checked_mul(b).ok_or(Error::Malformed { reason: "image size overflows" })
}

/// `a + b`, or an error naming what overflowed.
pub(crate) fn add(a: usize, b: usize) -> Result<usize> {
    a.checked_add(b).ok_or(Error::Malformed { reason: "image size overflows" })
}

/// Converts a `u32` to `usize`; on 16-bit targets this can fail.
pub(crate) fn usize_from(value: u32) -> Result<usize> {
    usize::try_from(value).map_err(|_| Error::Malformed { reason: "image size overflows" })
}

/// Reverses the row order of `data` in place (bottom-up storage to top-down).
pub(crate) fn flip_vertical(data: &mut [u8], row_len: usize) {
    if row_len == 0 {
        return;
    }
    let rows = data.len().checked_div(row_len).unwrap_or(0);
    let half = (rows / 2).saturating_mul(row_len);
    if let Some((top, bottom)) = data.split_at_mut_checked(half) {
        for (upper, lower) in top.chunks_exact_mut(row_len).zip(bottom.rchunks_exact_mut(row_len)) {
            upper.swap_with_slice(lower);
        }
    }
}

/// Reverses the pixel order of every row in place (right-to-left storage).
pub(crate) fn flip_horizontal(data: &mut [u8], row_len: usize, pixel_len: usize) {
    if row_len == 0 || pixel_len == 0 {
        return;
    }
    for row in data.chunks_exact_mut(row_len) {
        row.reverse();
        for pixel in row.chunks_exact_mut(pixel_len) {
            pixel.reverse();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{flip_horizontal, flip_vertical, opaque_if_alpha_all_zero};

    #[test]
    fn flips_rows_and_pixels() {
        let mut odd = vec![1, 1, 2, 2, 3, 3];
        flip_vertical(&mut odd, 2);
        assert_eq!(odd, [3, 3, 2, 2, 1, 1]);
        let mut even = vec![1, 2, 3, 4];
        flip_vertical(&mut even, 1);
        assert_eq!(even, [4, 3, 2, 1]);
        let mut row = vec![1, 2, 3, 4, 5, 6];
        flip_horizontal(&mut row, 6, 3);
        assert_eq!(row, [4, 5, 6, 1, 2, 3]);
    }

    #[test]
    fn makes_all_zero_alpha_opaque_only() {
        let mut zero = vec![1, 2, 3, 0, 4, 5, 6, 0];
        opaque_if_alpha_all_zero(&mut zero);
        assert_eq!(zero, [1, 2, 3, 255, 4, 5, 6, 255]);
        let mut mixed = vec![1, 2, 3, 0, 4, 5, 6, 9];
        opaque_if_alpha_all_zero(&mut mixed);
        assert_eq!(mixed, [1, 2, 3, 0, 4, 5, 6, 9]);
    }
}
