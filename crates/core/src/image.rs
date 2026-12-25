use crate::{Error, Limits, PixelFormat, Result};

/// A decoded image held in memory.
///
/// The buffer length always matches `width × height × bytes_per_pixel`; the
/// constructors enforce it, so code that reads pixels can rely on it.
///
/// An image may carry the ICC color profile its samples are meant for.
/// Equality compares it too; [`Image::same_pixels`] compares only pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    pixel_format: PixelFormat,
    data: Vec<u8>,
    color_profile: Option<Vec<u8>>,
}

impl Image {
    /// Creates an image filled with zeros.
    ///
    /// # Errors
    ///
    /// Fails if the dimensions break `limits` or memory cannot be allocated.
    /// Allocation failure is reported as [`Error::OutOfMemory`] instead of aborting.
    pub fn new(
        width: u32,
        height: u32,
        pixel_format: PixelFormat,
        limits: &Limits,
    ) -> Result<Self> {
        let len = limits.buffer_len(width, height, pixel_format)?;
        let data = crate::buffer::try_zeroed(len)?;
        Ok(Self { width, height, pixel_format, data, color_profile: None })
    }

    /// Wraps an existing pixel buffer.
    ///
    /// # Errors
    ///
    /// Fails if the dimensions break `limits` or `data` has the wrong length.
    pub fn from_raw(
        width: u32,
        height: u32,
        pixel_format: PixelFormat,
        data: Vec<u8>,
        limits: &Limits,
    ) -> Result<Self> {
        let expected = limits.buffer_len(width, height, pixel_format)?;
        if data.len() != expected {
            return Err(Error::BufferSizeMismatch { expected, actual: data.len() });
        }
        Ok(Self { width, height, pixel_format, data, color_profile: None })
    }

    /// Width in pixels. Never zero.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels. Never zero.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Layout of each pixel.
    #[must_use]
    pub const fn pixel_format(&self) -> PixelFormat {
        self.pixel_format
    }

    /// Pixel bytes, row by row with no padding.
    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Mutable pixel bytes. The length cannot change.
    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    /// The ICC profile the samples are meant for, if any. Without one, viewers
    /// assume sRGB.
    #[must_use]
    pub fn color_profile(&self) -> Option<&[u8]> {
        self.color_profile.as_deref()
    }

    /// Sets or removes the ICC profile. The pixels do not change.
    pub fn set_color_profile(&mut self, profile: Option<Vec<u8>>) {
        self.color_profile = profile;
    }

    /// Color space of the profile, when there is one that says so.
    #[doc(hidden)]
    #[must_use]
    pub fn profile_space(&self) -> Option<crate::icc::ProfileSpace> {
        self.color_profile().and_then(crate::icc::space)
    }

    /// Returns the pixel buffer.
    #[must_use]
    pub fn into_raw(self) -> Vec<u8> {
        self.data
    }
}

#[cfg(test)]
mod tests {
    use super::Image;
    use crate::{Error, Limits, PixelFormat};

    #[test]
    fn new_allocates_zeroed_buffer() {
        let image = Image::new(2, 2, PixelFormat::Rgb8, &Limits::default()).unwrap();
        assert_eq!(image.data(), &[0; 12]);
        assert_eq!((image.width(), image.height()), (2, 2));
    }

    #[test]
    fn from_raw_rejects_wrong_length() {
        let result = Image::from_raw(2, 2, PixelFormat::Rgb8, vec![0; 11], &Limits::default());
        assert_eq!(result, Err(Error::BufferSizeMismatch { expected: 12, actual: 11 }));
    }

    #[test]
    fn carries_a_color_profile() {
        let mut image = Image::new(1, 1, PixelFormat::Rgb8, &Limits::default()).unwrap();
        assert_eq!(image.color_profile(), None);
        image.set_color_profile(Some(vec![1, 2, 3]));
        let gray = image.to_pixel_format(PixelFormat::Rgba16, &Limits::default()).unwrap();
        assert_eq!(gray.color_profile(), Some(&[1, 2, 3][..]));
        assert_ne!(gray, image);
        assert!(gray.same_pixels(&image));
    }

    #[test]
    fn from_raw_keeps_data() {
        let data = vec![1, 2, 3, 4];
        let image =
            Image::from_raw(1, 1, PixelFormat::Rgba8, data.clone(), &Limits::default()).unwrap();
        assert_eq!(image.into_raw(), data);
    }
}
