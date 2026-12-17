//! Tiny, fast, private image compression and conversion.
//!
//! This is the crate to depend on. It re-exports the core types and enables one
//! codec per Cargo feature, so a build only carries the formats it needs:
//!
//! ```toml
//! rupamotion-image = { version = "0.0", default-features = false, features = ["basic"] }
//! ```
//!
//! ```
//! use rupamotion_image::{Format, Limits, convert};
//!
//! let netpbm = b"P6 1 1 255\n\xff\x80\x00";
//! let qoi = convert(netpbm, Format::Qoi, &Limits::default())?;
//! assert!(qoi.starts_with(b"qoif"));
//! # Ok::<(), rupamotion_image::Error>(())
//! ```
//!
//! Everything runs in memory. Nothing is written to disk or sent over the network.
//!
//! The API is unstable until 1.0. BMP, QOI, Netpbm and TGA can be read and
//! written; other formats are only detected so far.

pub use rupamotion_image_core::{
    Decoder, Encoder, Error, Format, Image, LimitKind, Limits, PixelFormat, Reader, Result,
};

// Codec crates are linked per feature; formats without a codec yet only link the stub.
#[cfg(feature = "basic")]
use rupamotion_image_basic as basic;
#[cfg(feature = "gif")]
use rupamotion_image_gif as _;
#[cfg(feature = "jpeg")]
use rupamotion_image_jpeg as _;
#[cfg(feature = "png")]
use rupamotion_image_png as _;
#[cfg(feature = "webp")]
use rupamotion_image_webp as _;

/// Version of this crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Detects the format of an encoded image from its first bytes.
///
/// ```
/// use rupamotion_image::{detect_format, Format};
///
/// assert_eq!(detect_format(b"\x89PNG\r\n\x1a\n"), Some(Format::Png));
/// assert_eq!(detect_format(b"not an image"), None);
/// ```
#[must_use]
pub fn detect_format(bytes: &[u8]) -> Option<Format> {
    Format::detect(bytes)
}

/// Whether this build can read `format`.
#[must_use]
pub const fn can_decode(format: Format) -> bool {
    matches!(format, Format::Bmp | Format::Qoi | Format::Pnm | Format::Tga)
        && cfg!(feature = "basic")
}

/// Whether this build can write `format`.
#[must_use]
pub const fn can_encode(format: Format) -> bool {
    matches!(format, Format::Bmp | Format::Qoi | Format::Pnm | Format::Tga)
        && cfg!(feature = "basic")
}

/// Decodes an image, detecting its format from the first bytes.
///
/// TGA has no signature and is never detected: use [`decode_as`] for it.
///
/// # Errors
///
/// [`Error::UnknownFormat`] if the format is not recognized,
/// [`Error::UnsupportedFormat`] if this build cannot read it, or any decoding error.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let format = detect_format(bytes).ok_or(Error::UnknownFormat)?;
    decode_as(bytes, format, limits)
}

/// Decodes an image of a known format.
///
/// # Errors
///
/// [`Error::UnsupportedFormat`] if this build cannot read `format`, or any
/// decoding error: malformed or truncated data, or dimensions beyond `limits`.
pub fn decode_as(bytes: &[u8], format: Format, limits: &Limits) -> Result<Image> {
    match format {
        #[cfg(feature = "basic")]
        Format::Bmp => basic::bmp::decode(bytes, limits),
        #[cfg(feature = "basic")]
        Format::Qoi => basic::qoi::decode(bytes, limits),
        #[cfg(feature = "basic")]
        Format::Pnm => basic::pnm::decode(bytes, limits),
        #[cfg(feature = "basic")]
        Format::Tga => basic::tga::decode(bytes, limits),
        _ => {
            let _ = (bytes, limits);
            Err(Error::UnsupportedFormat)
        }
    }
}

/// Encodes an image. Each encoder picks the smallest layout that keeps every
/// pixel: gray when all pixels are gray, alpha only when some pixel uses it.
///
/// # Errors
///
/// [`Error::UnsupportedFormat`] if this build cannot write `format`,
/// [`Error::Unrepresentable`] if the image does not fit the format, or
/// [`Error::OutOfMemory`].
pub fn encode(image: &Image, format: Format) -> Result<Vec<u8>> {
    match format {
        #[cfg(feature = "basic")]
        Format::Bmp => basic::bmp::encode(image),
        #[cfg(feature = "basic")]
        Format::Qoi => basic::qoi::encode(image),
        #[cfg(feature = "basic")]
        Format::Pnm => basic::pnm::encode(image),
        #[cfg(feature = "basic")]
        Format::Tga => basic::tga::encode(image),
        _ => {
            let _ = image;
            Err(Error::UnsupportedFormat)
        }
    }
}

/// Converts an encoded image to another format, detecting the source format.
///
/// # Errors
///
/// Any error from [`decode`] or [`encode`].
pub fn convert(bytes: &[u8], to: Format, limits: &Limits) -> Result<Vec<u8>> {
    encode(&decode(bytes, limits)?, to)
}

#[cfg(test)]
mod tests {
    use super::{
        Error, Format, Limits, can_decode, can_encode, convert, decode, decode_as, encode,
    };

    #[test]
    fn reports_capabilities() {
        for format in [Format::Bmp, Format::Qoi, Format::Pnm, Format::Tga] {
            assert!(can_decode(format) && can_encode(format), "{format:?}");
        }
        assert!(!can_decode(Format::Png) && !can_encode(Format::Jpeg));
    }

    #[test]
    fn converts_through_every_format() {
        let original = decode(b"P6 2 1 255\n\x01\x02\x03\xfa\xfb\xfc", &Limits::default()).unwrap();
        for format in [Format::Bmp, Format::Qoi, Format::Pnm, Format::Tga] {
            let encoded = encode(&original, format).unwrap();
            assert_eq!(
                decode_as(&encoded, format, &Limits::default()).unwrap(),
                original,
                "{format:?}"
            );
        }
    }

    #[test]
    fn reports_unknown_and_unsupported() {
        assert_eq!(convert(b"hello", Format::Qoi, &Limits::default()), Err(Error::UnknownFormat));
        assert_eq!(
            convert(b"\x89PNG\r\n\x1a\n", Format::Qoi, &Limits::default()),
            Err(Error::UnsupportedFormat)
        );
        let image = decode(b"P5 1 1 255\n\0", &Limits::default()).unwrap();
        assert_eq!(encode(&image, Format::Png), Err(Error::UnsupportedFormat));
    }
}
