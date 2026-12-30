//! Tiny, fast, private image compression and conversion.
//!
//! This is the crate to depend on. It re-exports the core types and enables one
//! codec per Cargo feature, so a build only carries the formats it needs:
//!
//! ```toml
//! rupamotion-image = { version = "0.1", default-features = false, features = ["png"] }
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

#![doc(
    html_logo_url = "https://raw.githubusercontent.com/rupamotion/image/main/docs/brand/app-icon.svg",
    html_favicon_url = "https://raw.githubusercontent.com/rupamotion/image/main/docs/brand/app-icon.svg"
)]

mod dimensions;

pub use dimensions::dimensions;
pub use rupamotion_image_core::{
    Effort, Error, Format, Image, LimitKind, Limits, PixelFormat, Result,
};

// Codec crates are linked per feature.
#[cfg(feature = "basic")]
use rupamotion_image_basic as basic;
#[cfg(feature = "jpeg")]
use rupamotion_image_jpeg as jpeg;
#[cfg(feature = "png")]
use rupamotion_image_png as png;
#[cfg(feature = "webp")]
use rupamotion_image_webp as webp;

/// Version of this crate.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Settings for [`encode_with`].
///
/// ```
/// use rupamotion_image::{Effort, EncodeOptions};
///
/// let options = EncodeOptions::default().with_quality(80).with_effort(Effort::Max);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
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

impl EncodeOptions {
    /// Sets [`effort`](Self::effort).
    #[must_use]
    pub const fn with_effort(mut self, effort: Effort) -> Self {
        self.effort = effort;
        self
    }

    /// Turns on lossy mode at this [`quality`](Self::quality).
    #[must_use]
    pub const fn with_quality(mut self, quality: u8) -> Self {
        self.quality = Some(quality);
        self
    }
}

/// Settings for [`convert_with`].
///
/// ```
/// use rupamotion_image::{ConvertOptions, Format};
///
/// let options = ConvertOptions::default().with_from(Format::Tga).with_quality(80);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct ConvertOptions {
    /// Source format; `None` detects it. TGA has no signature, so it cannot
    /// be detected.
    pub from: Option<Format>,
    /// How hard to search for a small file. Formats without choices ignore it.
    pub effort: Effort,
    /// Lossy mode, as in [`EncodeOptions::quality`]. Without it, converting
    /// JPEG to JPEG keeps every pixel.
    pub quality: Option<u8>,
}

impl ConvertOptions {
    /// Sets the source format, [`from`](Self::from).
    #[must_use]
    pub const fn with_from(mut self, from: Format) -> Self {
        self.from = Some(from);
        self
    }

    /// Sets [`effort`](Self::effort).
    #[must_use]
    pub const fn with_effort(mut self, effort: Effort) -> Self {
        self.effort = effort;
        self
    }

    /// Turns on lossy mode at this [`quality`](Self::quality).
    #[must_use]
    pub const fn with_quality(mut self, quality: u8) -> Self {
        self.quality = Some(quality);
        self
    }
}

/// Settings for [`optimize`].
///
/// ```
/// use rupamotion_image::OptimizeOptions;
///
/// let options = OptimizeOptions::default().with_quality(80).with_keep_metadata(true);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct OptimizeOptions {
    /// How hard to search for a small file.
    pub effort: Effort,
    /// Keep text, time and Exif metadata, and what some cameras store after
    /// the image in a JPEG, such as Motion Photo video and HDR gain maps.
    /// What changes how the image looks, such as the color profile and the
    /// orientation, is always kept.
    pub keep_metadata: bool,
    /// Lossy mode, with the lowest acceptable quality from 0 to 100 (80 is a
    /// good default); `None` keeps every pixel. PNG reduces the image to a
    /// palette of at most 256 colors with dithering, and stays lossless when
    /// no palette reaches the quality. JPEG and WebP are encoded again at this
    /// quality (or optimized losslessly, if that is smaller).
    pub quality: Option<u8>,
}

impl OptimizeOptions {
    /// Sets [`effort`](Self::effort).
    #[must_use]
    pub const fn with_effort(mut self, effort: Effort) -> Self {
        self.effort = effort;
        self
    }

    /// Sets [`keep_metadata`](Self::keep_metadata).
    #[must_use]
    pub const fn with_keep_metadata(mut self, keep: bool) -> Self {
        self.keep_metadata = keep;
        self
    }

    /// Turns on lossy mode at this [`quality`](Self::quality).
    #[must_use]
    pub const fn with_quality(mut self, quality: u8) -> Self {
        self.quality = Some(quality);
        self
    }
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
/// PNG, JPEG and WebP files keep the image's color profile. The other formats
/// cannot store one, so it is dropped and the pixels stay as they are.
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
        Format::Jpeg => {
            let mut jpeg_options =
                jpeg::Options::with_quality(options.quality.unwrap_or(jpeg::DEFAULT_QUALITY));
            jpeg_options.effort = options.effort;
            jpeg_options.keep_metadata = options.keep_metadata;
            if options.quality.is_some() {
                jpeg::optimize(bytes, &jpeg_options, limits)
            } else {
                jpeg::optimize_lossless(bytes, &jpeg_options, limits)
            }
        }
        #[cfg(feature = "webp")]
        Format::WebP => {
            let mut webp_options = webp::Options::lossless(options.effort);
            webp_options.quality = options.quality;
            webp_options.keep_metadata = options.keep_metadata;
            webp::optimize(bytes, &webp_options, limits)
        }
        _ => {
            let _ = (options, limits);
            Err(Error::UnsupportedFormat)
        }
    }
}

/// Converts an encoded image to another format with default settings,
/// detecting the source format. See [`convert_with`].
///
/// # Errors
///
/// As [`convert_with`].
pub fn convert(bytes: &[u8], to: Format, limits: &Limits) -> Result<Vec<u8>> {
    convert_with(bytes, to, &ConvertOptions::default(), limits)
}

/// Converts an encoded image to another format.
///
/// Converting a format to itself optimizes it where supported: losslessly, or
/// at [`ConvertOptions::quality`]. The color profile is kept between PNG, JPEG
/// and WebP; other metadata is not.
///
/// # Errors
///
/// [`Error::UnknownFormat`] if the source format is neither given nor
/// detected, or any error from [`decode_as`], [`encode_with`] or [`optimize`].
pub fn convert_with(
    bytes: &[u8],
    to: Format,
    options: &ConvertOptions,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let detected = detect_format(bytes);
    let from = options.from.or(detected).ok_or(Error::UnknownFormat)?;
    // `optimize` goes by the detected format, which `from` may contradict:
    // the result must be `to`, never the format the file really has.
    if from == to && detected == Some(to) && can_optimize(to) {
        let mut optimize_options = OptimizeOptions::default().with_effort(options.effort);
        optimize_options.quality = options.quality;
        return optimize(bytes, &optimize_options, limits);
    }
    let image = decode_as(bytes, from, limits)?;
    let mut encode_options = EncodeOptions::default().with_effort(options.effort);
    encode_options.quality = options.quality;
    encode_with(&image, to, &encode_options)
}

#[cfg(test)]
mod tests {
    use super::{
        ConvertOptions, Error, Format, Limits, OptimizeOptions, can_decode, can_encode,
        can_optimize, convert, convert_with, decode, decode_as, detect_format, encode, optimize,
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
    fn a_wrong_source_format_never_writes_the_real_one() {
        let limits = Limits::default();
        let image = decode(b"P6 2 1 255\n\x01\x02\x03\xfa\xfb\xfc", &limits).unwrap();
        for real in [Format::Png, Format::Jpeg, Format::WebP] {
            let bytes = encode(&image, real).unwrap();
            for claimed in [Format::Png, Format::Jpeg, Format::WebP] {
                let options = ConvertOptions::default().with_from(claimed);
                let result = convert_with(&bytes, claimed, &options, &limits);
                if claimed == real {
                    assert_eq!(detect_format(&result.unwrap()), Some(real));
                } else {
                    assert!(result.is_err(), "{real:?} read as {claimed:?}");
                }
            }
        }
    }

    #[test]
    fn color_profiles_survive_between_formats_that_store_them() {
        let limits = Limits::default();
        let mut profile = vec![0; 200];
        profile[..4].copy_from_slice(&200_u32.to_be_bytes());
        profile[16..20].copy_from_slice(b"RGB ");
        profile[36..40].copy_from_slice(b"acsp");
        let mut image = decode(b"P6 2 1 255\n\x01\x02\x03\xfa\xfb\xfc", &limits).unwrap();
        image.set_color_profile(Some(profile.clone()));
        let png = encode(&image, Format::Png).unwrap();
        for format in [Format::Jpeg, Format::WebP, Format::Png] {
            let there = convert(&png, format, &limits).unwrap();
            assert_eq!(
                decode(&there, &limits).unwrap().color_profile(),
                Some(&profile[..]),
                "{format:?}"
            );
            let back = convert(&there, Format::Png, &limits).unwrap();
            assert_eq!(decode(&back, &limits).unwrap().color_profile(), Some(&profile[..]));
        }
        for format in [Format::Bmp, Format::Qoi, Format::Pnm, Format::Tga] {
            let there = convert(&png, format, &limits).unwrap();
            assert_eq!(decode_as(&there, format, &limits).unwrap().color_profile(), None);
        }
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
