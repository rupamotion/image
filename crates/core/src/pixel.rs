/// Layout of one pixel in an [`Image`](crate::Image) buffer.
///
/// Channels are interleaved. Multi-byte samples are stored in native endianness.
/// Alpha is straight (not premultiplied).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PixelFormat {
    /// 8-bit grayscale.
    Gray8,
    /// 8-bit grayscale with alpha.
    GrayAlpha8,
    /// 8-bit RGB.
    Rgb8,
    /// 8-bit RGBA.
    Rgba8,
    /// 16-bit grayscale.
    Gray16,
    /// 16-bit grayscale with alpha.
    GrayAlpha16,
    /// 16-bit RGB.
    Rgb16,
    /// 16-bit RGBA.
    Rgba16,
    /// 32-bit float RGB, for HDR sources.
    RgbF32,
    /// 32-bit float RGBA, for HDR sources.
    RgbaF32,
}

impl PixelFormat {
    /// Number of channels per pixel.
    #[must_use]
    pub const fn channels(self) -> u8 {
        match self {
            Self::Gray8 | Self::Gray16 => 1,
            Self::GrayAlpha8 | Self::GrayAlpha16 => 2,
            Self::Rgb8 | Self::Rgb16 | Self::RgbF32 => 3,
            Self::Rgba8 | Self::Rgba16 | Self::RgbaF32 => 4,
        }
    }

    /// Bytes per channel sample.
    #[must_use]
    pub const fn bytes_per_channel(self) -> u8 {
        match self {
            Self::Gray8 | Self::GrayAlpha8 | Self::Rgb8 | Self::Rgba8 => 1,
            Self::Gray16 | Self::GrayAlpha16 | Self::Rgb16 | Self::Rgba16 => 2,
            Self::RgbF32 | Self::RgbaF32 => 4,
        }
    }

    /// Bytes per pixel. At most 16, so it never overflows.
    #[must_use]
    pub const fn bytes_per_pixel(self) -> u8 {
        match self {
            Self::Gray8 => 1,
            Self::GrayAlpha8 | Self::Gray16 => 2,
            Self::Rgb8 => 3,
            Self::Rgba8 | Self::GrayAlpha16 => 4,
            Self::Rgb16 => 6,
            Self::Rgba16 => 8,
            Self::RgbF32 => 12,
            Self::RgbaF32 => 16,
        }
    }

    /// Whether the format carries an alpha channel.
    #[must_use]
    pub const fn has_alpha(self) -> bool {
        matches!(
            self,
            Self::GrayAlpha8 | Self::Rgba8 | Self::GrayAlpha16 | Self::Rgba16 | Self::RgbaF32
        )
    }
}

#[cfg(test)]
mod tests {
    use super::PixelFormat;

    const ALL: [PixelFormat; 10] = [
        PixelFormat::Gray8,
        PixelFormat::GrayAlpha8,
        PixelFormat::Rgb8,
        PixelFormat::Rgba8,
        PixelFormat::Gray16,
        PixelFormat::GrayAlpha16,
        PixelFormat::Rgb16,
        PixelFormat::Rgba16,
        PixelFormat::RgbF32,
        PixelFormat::RgbaF32,
    ];

    #[test]
    fn bytes_per_pixel_is_channels_times_sample_size() {
        for format in ALL {
            assert_eq!(
                u32::from(format.bytes_per_pixel()),
                u32::from(format.channels()) * u32::from(format.bytes_per_channel()),
                "{format:?}"
            );
        }
    }

    #[test]
    fn alpha_formats_have_even_channel_count() {
        for format in ALL {
            assert_eq!(format.has_alpha(), format.channels() % 2 == 0, "{format:?}");
        }
    }
}
