use crate::{Error, LimitKind, PixelFormat, Result};

/// Resource limits, checked before any pixel memory is allocated.
///
/// They protect against decompression bombs: small files that declare huge
/// dimensions. Fields are public so a caller can adjust them:
///
/// ```
/// let mut limits = rupamotion_image_core::Limits::default();
/// limits.max_pixels = 50_000_000;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Limits {
    /// Largest accepted width in pixels.
    pub max_width: u32,
    /// Largest accepted height in pixels.
    pub max_height: u32,
    /// Largest accepted width × height.
    pub max_pixels: u64,
    /// Largest accepted pixel buffer in bytes.
    pub max_alloc_bytes: u64,
}

impl Limits {
    /// Default limits: 65 535 px per side, 256 megapixels, 1 GiB per buffer.
    pub const DEFAULT: Self = Self {
        max_width: 65_535,
        max_height: 65_535,
        max_pixels: 1 << 28,
        max_alloc_bytes: 1 << 30,
    };

    /// No limits beyond what the address space can hold. Only for trusted input.
    pub const UNLIMITED: Self = Self {
        max_width: u32::MAX,
        max_height: u32::MAX,
        max_pixels: u64::MAX,
        max_alloc_bytes: u64::MAX,
    };

    /// Checks the dimensions and returns the buffer length in bytes they need.
    ///
    /// # Errors
    ///
    /// [`Error::EmptyImage`] when a side is zero, [`Error::LimitExceeded`] when a
    /// limit is exceeded or the length does not fit in `usize` on this platform.
    pub fn buffer_len(&self, width: u32, height: u32, pixel_format: PixelFormat) -> Result<usize> {
        if width == 0 || height == 0 {
            return Err(Error::EmptyImage);
        }
        if width > self.max_width {
            return Err(Error::LimitExceeded(LimitKind::Width));
        }
        if height > self.max_height {
            return Err(Error::LimitExceeded(LimitKind::Height));
        }
        // u32 × u32 always fits in u64.
        let pixels = u64::from(width)
            .checked_mul(u64::from(height))
            .ok_or(Error::LimitExceeded(LimitKind::Pixels))?;
        if pixels > self.max_pixels {
            return Err(Error::LimitExceeded(LimitKind::Pixels));
        }
        let bytes = pixels
            .checked_mul(u64::from(pixel_format.bytes_per_pixel()))
            .ok_or(Error::LimitExceeded(LimitKind::Memory))?;
        if bytes > self.max_alloc_bytes {
            return Err(Error::LimitExceeded(LimitKind::Memory));
        }
        usize::try_from(bytes).map_err(|_| Error::LimitExceeded(LimitKind::Memory))
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::Limits;
    use crate::{Error, LimitKind, PixelFormat};

    #[test]
    fn computes_buffer_len() {
        let len = Limits::default().buffer_len(4, 3, PixelFormat::Rgba8);
        assert_eq!(len, Ok(48));
    }

    #[test]
    fn rejects_zero_sides() {
        let limits = Limits::default();
        assert_eq!(
            limits.buffer_len(0, 1, PixelFormat::Rgb8),
            Err(Error::EmptyImage)
        );
        assert_eq!(
            limits.buffer_len(1, 0, PixelFormat::Rgb8),
            Err(Error::EmptyImage)
        );
    }

    #[test]
    fn rejects_decompression_bomb() {
        // A PNG header can declare 65535 × 65535 in a few bytes.
        let result = Limits::default().buffer_len(65_535, 65_535, PixelFormat::Rgba16);
        assert_eq!(result, Err(Error::LimitExceeded(LimitKind::Pixels)));
    }

    #[test]
    fn rejects_each_limit() {
        let limits = Limits {
            max_width: 10,
            max_height: 10,
            max_pixels: 50,
            max_alloc_bytes: 100,
        };
        let rgba = PixelFormat::Rgba8;
        assert_eq!(
            limits.buffer_len(11, 1, rgba),
            Err(Error::LimitExceeded(LimitKind::Width))
        );
        assert_eq!(
            limits.buffer_len(1, 11, rgba),
            Err(Error::LimitExceeded(LimitKind::Height))
        );
        assert_eq!(
            limits.buffer_len(10, 6, rgba),
            Err(Error::LimitExceeded(LimitKind::Pixels))
        );
        assert_eq!(
            limits.buffer_len(5, 6, rgba),
            Err(Error::LimitExceeded(LimitKind::Memory))
        );
        assert_eq!(limits.buffer_len(5, 5, rgba), Ok(100));
    }

    #[test]
    fn unlimited_never_overflows() {
        let result = Limits::UNLIMITED.buffer_len(u32::MAX, u32::MAX, PixelFormat::RgbaF32);
        assert_eq!(result, Err(Error::LimitExceeded(LimitKind::Memory)));
    }
}
