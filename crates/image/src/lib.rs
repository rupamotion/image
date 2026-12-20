//! Tiny, fast, private image compression and conversion.
//!
//! This is the crate to depend on. It re-exports the core types and enables one
//! codec per Cargo feature, so a build only carries the formats it needs:
//!
//! ```toml
//! rupamotion-image = { version = "0.0", default-features = false, features = ["png"] }
//! ```
//!
//! ```
//! use rupamotion_image::{Format, Limits, convert};
//!
//! let netpbm = b"P6 1 1 255\n\xff\x80\x00";
//! let png = convert(netpbm, Format::Png, &Limits::default())?;
//! assert!(png.starts_with(b"\x89PNG"));
//! # Ok::<(), rupamotion_image::Error>(())
//! ```
//!
//! Everything runs in memory. Nothing is written to disk or sent over the network.
//!
//! The API is unstable until 1.0. PNG, JPEG, WebP, BMP, QOI, Netpbm and TGA
//! can be read and written; PNG, JPEG and WebP can be optimized losslessly or
//! lossily. Other formats are only detected so far.

pub use rupamotion_image_core::{
    Decoder, Effort, Encoder, Error, Format, Image, LimitKind, Limits, PixelFormat, Reader, Result,
};

// Codec crates are linked per feature; formats without a codec yet only link the stub.
#[cfg(feature = "basic")]
use rupamotion_image_basic as basic;
#[cfg(feature = "gif")]
use rupamotion_image_gif as _;
#[cfg(feature = "jpeg")]
use rupamotion_image_jpeg as jpeg;
#[cfg(feature = "png")]
use rupamotion_image_png as png;
#[cfg(feature = "webp")]
use rupamotion_image_webp as webp;

/// Version of this crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Settings for [`encode_with`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct EncodeOptions {
    /// How hard to search for a small file. Formats without choices ignore it.
    pub effort: Effort,
    /// Lossy mode, with the lowest acceptable quality from 0 to 100 (80 is a
    /// good default); `None` keeps every pixel. PNG reduces the image to a
    /// palette of at most 256 colors with dithering, and stays lossless when
    /// no palette reaches the quality. JPEG, always lossy, uses it as the
    /// usual JPEG quality, 80 when `None`. WebP is lossy with it (about the
    /// quality cwebp gives at the same number) and lossless without it.
    /// Lossless formats ignore it.
    pub quality: Option<u8>,
}

/// Settings for [`optimize`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct OptimizeOptions {
    /// How hard to search for a small file.
    pub effort: Effort,
    /// Keep text, time and Exif metadata. Chunks that change how the image
    /// looks, such as color profiles, are always kept.
    pub keep_metadata: bool,
    /// Lossy mode, with the lowest acceptable quality from 0 to 100 (80 is a
    /// good default); `None` keeps every pixel. PNG reduces the image to a
    /// palette of at most 256 colors with dithering, and stays lossless when
    /// no palette reaches the quality. JPEG and WebP are encoded again at this
    /// quality (or optimized losslessly, if that is smaller).
    pub quality: Option<u8>,
}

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

const fn basic_format(format: Format) -> bool {
    matches!(format, Format::Bmp | Format::Qoi | Format::Pnm | Format::Tga)
        && cfg!(feature = "basic")
}

const fn png_format(format: Format) -> bool {
    matches!(format, Format::Png) && cfg!(feature = "png")
}

const fn jpeg_format(format: Format) -> bool {
    matches!(format, Format::Jpeg) && cfg!(feature = "jpeg")
}

const fn webp_format(format: Format) -> bool {
    matches!(format, Format::WebP) && cfg!(feature = "webp")
}

/// Whether this build can read `format`.
#[must_use]
pub const fn can_decode(format: Format) -> bool {
    basic_format(format) || png_format(format) || jpeg_format(format) || webp_format(format)
}

/// Whether this build can write `format`.
#[must_use]
pub const fn can_encode(format: Format) -> bool {
    basic_format(format) || png_format(format) || jpeg_format(format) || webp_format(format)
}

/// Whether [`optimize`] can make files of `format` smaller, losslessly or in
/// lossy mode: PNG, JPEG and WebP.
#[must_use]
pub const fn can_optimize(format: Format) -> bool {
    png_format(format) || jpeg_format(format) || webp_format(format)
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
        #[cfg(feature = "png")]
        Format::Png => png::decode(bytes, limits),
        #[cfg(feature = "jpeg")]
        Format::Jpeg => jpeg::decode(bytes, limits),
        #[cfg(feature = "webp")]
        Format::WebP => webp::decode(bytes, limits),
        _ => {
            let _ = (bytes, limits);
            Err(Error::UnsupportedFormat)
        }
    }
}

/// Encodes an image with default settings. See [`encode_with`].
///
/// # Errors
///
/// As [`encode_with`].
pub fn encode(image: &Image, format: Format) -> Result<Vec<u8>> {
    encode_with(image, format, &EncodeOptions::default())
}

/// Encodes an image. Each encoder picks the smallest layout that keeps every
/// pixel: gray when all pixels are gray, alpha only when some pixel uses it,
/// and for PNG also palettes and lower bit depths.
///
/// # Errors
///
/// [`Error::UnsupportedFormat`] if this build cannot write `format`,
/// [`Error::Unrepresentable`] if the image does not fit the format, or
/// [`Error::OutOfMemory`].
pub fn encode_with(image: &Image, format: Format, options: &EncodeOptions) -> Result<Vec<u8>> {
    match format {
        #[cfg(feature = "basic")]
        Format::Bmp => basic::bmp::encode(image),
        #[cfg(feature = "basic")]
        Format::Qoi => basic::qoi::encode(image),
        #[cfg(feature = "basic")]
        Format::Pnm => basic::pnm::encode(image),
        #[cfg(feature = "basic")]
        Format::Tga => basic::tga::encode(image),
        #[cfg(feature = "png")]
        Format::Png => {
            let mut png_options = png::Options::with_effort(options.effort);
            png_options.quality = options.quality;
            png::encode(image, &png_options)
        }
        #[cfg(feature = "jpeg")]
        Format::Jpeg => {
            let mut jpeg_options =
                jpeg::Options::with_quality(options.quality.unwrap_or(jpeg::DEFAULT_QUALITY));
            jpeg_options.effort = options.effort;
            jpeg::encode(image, &jpeg_options)
        }
        #[cfg(feature = "webp")]
        Format::WebP => {
            let mut webp_options = webp::Options::lossless(options.effort);
            webp_options.quality = options.quality;
            webp::encode(image, &webp_options)
        }
        _ => {
            let _ = (image, options);
            Err(Error::UnsupportedFormat)
        }
    }
}

/// Makes a file smaller, detecting its format: without changing a single
/// pixel, or in lossy mode with [`OptimizeOptions::quality`]. PNG and lossless
/// WebP are encoded again; JPEG keeps its coefficients and gets new Huffman
/// tables and progressive scans; lossy WebP keeps its image data and loses
/// metadata. Returns the input unchanged when it cannot be made
/// smaller.
///
/// # Errors
///
/// [`Error::UnknownFormat`], [`Error::UnsupportedFormat`] if this build cannot
/// optimize the format, or any decoding or encoding error.
pub fn optimize(bytes: &[u8], options: &OptimizeOptions, limits: &Limits) -> Result<Vec<u8>> {
    match detect_format(bytes).ok_or(Error::UnknownFormat)? {
        #[cfg(feature = "png")]
        Format::Png => {
            let mut png_options = png::Options::with_effort(options.effort);
            png_options.keep_metadata = options.keep_metadata;
            png_options.quality = options.quality;
            png::optimize(bytes, &png_options, limits)
        }
        #[cfg(feature = "jpeg")]
        Format::Jpeg => match options.quality {
            Some(quality) => {
                let mut jpeg_options = jpeg::Options::with_quality(quality);
                jpeg_options.effort = options.effort;
                jpeg::optimize(bytes, &jpeg_options, options.keep_metadata, limits)
            }
            None => jpeg::optimize_lossless(bytes, options.effort, options.keep_metadata, limits),
        },
        #[cfg(feature = "webp")]
        Format::WebP => {
            let mut webp_options = webp::Options::lossless(options.effort);
            webp_options.quality = options.quality;
            webp::optimize(bytes, &webp_options, options.keep_metadata, limits)
        }
        _ => {
            let _ = (options, limits);
            Err(Error::UnsupportedFormat)
        }
    }
}

/// Converts an encoded image to another format, detecting the source format.
/// Converting a format to itself optimizes it where supported, without
/// changing a pixel.
///
/// # Errors
///
/// Any error from [`decode`] or [`encode`].
pub fn convert(bytes: &[u8], to: Format, limits: &Limits) -> Result<Vec<u8>> {
    if detect_format(bytes) == Some(to) && can_optimize(to) {
        return optimize(bytes, &OptimizeOptions::default(), limits);
    }
    encode(&decode(bytes, limits)?, to)
}

#[cfg(test)]
mod tests {
    use super::{
        Error, Format, Limits, OptimizeOptions, can_decode, can_encode, can_optimize, convert,
        decode, decode_as, detect_format, encode, optimize,
    };

    #[test]
    fn reports_capabilities() {
        for format in
            [Format::Bmp, Format::Qoi, Format::Pnm, Format::Tga, Format::Png, Format::Jpeg]
        {
            assert!(can_decode(format) && can_encode(format), "{format:?}");
        }
        assert!(can_optimize(Format::Png) && !can_optimize(Format::Bmp));
        assert!(can_decode(Format::Jpeg) && can_encode(Format::Jpeg) && can_optimize(Format::Jpeg));
        assert!(can_decode(Format::WebP) && can_encode(Format::WebP) && can_optimize(Format::WebP));
        assert!(!can_decode(Format::Gif) && !can_encode(Format::Gif));
    }

    #[test]
    fn converts_through_every_format() {
        let original = decode(b"P6 2 1 255\n\x01\x02\x03\xfa\xfb\xfc", &Limits::default()).unwrap();
        for format in
            [Format::Bmp, Format::Qoi, Format::Pnm, Format::Tga, Format::Png, Format::WebP]
        {
            let encoded = encode(&original, format).unwrap();
            let decoded = decode_as(&encoded, format, &Limits::default()).unwrap();
            assert!(decoded.same_pixels(&original), "{format:?}");
        }
    }

    #[test]
    fn converting_png_to_png_optimizes() {
        let image = decode(b"P6 2 1 255\n\x01\x02\x03\xfa\xfb\xfc", &Limits::default()).unwrap();
        let png = encode(&image, Format::Png).unwrap();
        let again = convert(&png, Format::Png, &Limits::default()).unwrap();
        assert!(again.len() <= png.len());
        assert!(decode(&again, &Limits::default()).unwrap().same_pixels(&image));
    }

    #[test]
    fn writes_reads_and_recompresses_jpeg() {
        let image = decode(b"P6 2 1 255\n\x01\x02\x03\xfa\xfb\xfc", &Limits::default()).unwrap();
        let jpeg = encode(&image, Format::Jpeg).unwrap();
        assert_eq!(detect_format(&jpeg), Some(Format::Jpeg));
        let back = decode(&jpeg, &Limits::default()).unwrap();
        assert_eq!((back.width(), back.height()), (2, 1));
        // Lossless optimization keeps every pixel.
        let lossless = optimize(&jpeg, &OptimizeOptions::default(), &Limits::default()).unwrap();
        assert!(lossless.len() <= jpeg.len());
        assert_eq!(decode(&lossless, &Limits::default()).unwrap(), back);
        assert!(convert(&jpeg, Format::Jpeg, &Limits::default()).unwrap().len() <= jpeg.len());
    }

    #[test]
    fn reports_unknown_and_unsupported() {
        assert_eq!(convert(b"hello", Format::Qoi, &Limits::default()), Err(Error::UnknownFormat));
        let gif = b"GIF89a\x01\0\x01\0\0\0\0";
        assert_eq!(convert(gif, Format::Qoi, &Limits::default()), Err(Error::UnsupportedFormat));
        let image = decode(b"P5 1 1 255\n\0", &Limits::default()).unwrap();
        assert_eq!(encode(&image, Format::Gif), Err(Error::UnsupportedFormat));
        let bmp = encode(&image, Format::Bmp).unwrap();
        let options = OptimizeOptions::default();
        assert_eq!(optimize(&bmp, &options, &Limits::default()), Err(Error::UnsupportedFormat));
    }
}
