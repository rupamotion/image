//! WebAssembly bindings for Rupamotion Image.
//!
//! Do not use this crate directly. The `@rupamotion/image` npm package wraps it
//! with a typed, promise-based API (`npm/image/`).
//!
//! The crate is built once per codec group (Cargo features `basic`, `png`, `jpeg`, `webp`),
//! so a page loads only the codecs it uses. Every module has the same exports.
//! Converting between formats of two modules goes through raw pixels:
//! [`decode_raw`] in one, [`encode_raw`] in the other.

use rupamotion_image::{
    ConvertOptions, Effort, EncodeOptions, Error, Format, Image, Limits, OptimizeOptions,
    PixelFormat, can_decode, can_encode, convert_with, decode_as, detect_format, encode_with,
    optimize as optimize_bytes,
};
use wasm_bindgen::prelude::{JsError, wasm_bindgen};

/// Version of the Rust core inside this WebAssembly module.
#[wasm_bindgen]
#[must_use]
pub fn version() -> String {
    rupamotion_image::VERSION.to_owned()
}

/// Detects the format of an encoded image. Returns its id, such as `"png"`, or
/// `undefined` when the bytes match no known format.
#[wasm_bindgen(js_name = detectFormat)]
#[must_use]
pub fn detect(bytes: &[u8]) -> Option<String> {
    detect_format(bytes).map(|format| format.id().to_owned())
}

fn parse_format(name: &str) -> Result<Format, JsError> {
    Format::from_id(name)
        .or_else(|| Format::from_extension(name))
        .ok_or_else(|| JsError::new(&format!("unknown format '{name}'")))
}

fn parse_effort(name: Option<&str>) -> Result<Effort, JsError> {
    name.map_or(Ok(Effort::Default), |name| {
        Effort::from_name(name).ok_or_else(|| {
            JsError::new(&format!("unknown effort '{name}'; use fast, default or max"))
        })
    })
}

fn check_quality(quality: Option<u8>) -> Result<Option<u8>, JsError> {
    match quality {
        Some(q) if q > 100 => Err(JsError::new("quality must be from 0 to 100")),
        other => Ok(other),
    }
}

/// Largest width × height read unless the caller sets another limit. Lower
/// than [`Limits::DEFAULT`]: a WebAssembly module has at most 4 GiB of memory,
/// and writing PNG or lossless WebP takes up to 50 bytes per pixel.
const MAX_PIXELS: u32 = 70_000_000;

fn limits(max_pixels: Option<u32>) -> Limits {
    let mut limits = Limits::default();
    limits.max_pixels = max_pixels.unwrap_or(MAX_PIXELS).into();
    limits
}

fn js_error(error: &Error) -> JsError {
    JsError::new(&error.to_string())
}

/// Converts an encoded image to the format `to`. The source format is detected,
/// or taken from `from` when given (needed for TGA, which has no signature).
/// Converting a format to itself optimizes it where supported. Images of more
/// than `max_pixels` pixels are refused.
///
/// # Errors
///
/// Throws when a format is unknown or unsupported, or the image cannot be read or written.
#[wasm_bindgen]
#[allow(clippy::needless_pass_by_value, reason = "wasm-bindgen passes owned strings")]
pub fn convert(
    bytes: &[u8],
    to: &str,
    from: Option<String>,
    effort: Option<String>,
    quality: Option<u8>,
    max_pixels: Option<u32>,
) -> Result<Vec<u8>, JsError> {
    let to = parse_format(to)?;
    let quality = check_quality(quality)?;
    if quality.is_some() && !matches!(to, Format::Png | Format::Jpeg | Format::WebP) {
        return Err(JsError::new("lossy mode applies to PNG, JPEG and WebP output"));
    }
    let effort = parse_effort(effort.as_deref())?;
    let from = match from {
        Some(name) => parse_format(&name)?,
        None => detect_format(bytes).ok_or_else(|| JsError::new("unknown image format"))?,
    };
    if !can_decode(from) {
        return Err(JsError::new(&format!("reading {} is not supported yet", from.name())));
    }
    if !can_encode(to) {
        return Err(JsError::new(&format!("writing {} is not supported yet", to.name())));
    }
    let mut options = ConvertOptions::default().with_from(from).with_effort(effort);
    options.quality = quality;
    convert_with(bytes, to, &options, &limits(max_pixels)).map_err(|e| js_error(&e))
}

/// Makes a file smaller: without changing a single pixel, or with `quality`
/// (0 to 100) in lossy mode, which reduces PNG to at most 256 colors when the
/// result stays that good, and encodes JPEG and WebP again. Returns the input
/// unchanged when it cannot be made smaller. Images of more than `max_pixels`
/// pixels are refused.
///
/// # Errors
///
/// Throws when the format cannot be optimized or the file is damaged.
#[wasm_bindgen]
#[allow(clippy::needless_pass_by_value, reason = "wasm-bindgen passes owned strings")]
pub fn optimize(
    bytes: &[u8],
    effort: Option<String>,
    keep_metadata: Option<bool>,
    quality: Option<u8>,
    max_pixels: Option<u32>,
) -> Result<Vec<u8>, JsError> {
    let mut options = OptimizeOptions::default()
        .with_effort(parse_effort(effort.as_deref())?)
        .with_keep_metadata(keep_metadata.unwrap_or(false));
    options.quality = check_quality(quality)?;
    optimize_bytes(bytes, &options, &limits(max_pixels)).map_err(|error| match error {
        Error::UnsupportedFormat => {
            let name = detect_format(bytes).map_or("this format", Format::name);
            JsError::new(&format!("optimizing {name} is not supported yet; PNG, JPEG and WebP are"))
        }
        other => js_error(&other),
    })
}

/// Raw pixels passed between modules: the pixels row by row, the ICC color
/// profile if there is one, then a trailer: `RPX2`, width, height and profile
/// length (u32, little endian), a pixel format code and three zero bytes. The
/// trailer comes last so that neither side has to copy the pixels to add or
/// remove it.
const RAW_MAGIC: [u8; 4] = *b"RPX2";
const RAW_TRAILER: usize = 20;
/// Longest color profile accepted, as in the decoders.
const MAX_PROFILE: usize = 16 << 20;
/// Pixel formats by their code in raw pixels.
const PIXEL_FORMATS: [PixelFormat; 10] = [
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

fn to_raw(image: Image) -> Result<Vec<u8>, JsError> {
    let out_of_memory = |_| js_error(&Error::OutOfMemory);
    let code = PIXEL_FORMATS
        .iter()
        .position(|&format| format == image.pixel_format())
        .and_then(|code| u8::try_from(code).ok())
        .ok_or_else(|| JsError::new("unsupported pixel format"))?;
    let (width, height) = (image.width(), image.height());

    let source = image.color_profile().filter(|p| p.len() <= MAX_PROFILE).unwrap_or_default();
    let mut tail = Vec::new();
    tail.try_reserve_exact(source.len().saturating_add(RAW_TRAILER)).map_err(out_of_memory)?;
    tail.extend_from_slice(source);
    let profile_len = u32::try_from(source.len()).unwrap_or_default();
    tail.extend_from_slice(&RAW_MAGIC);
    for field in [width, height, profile_len] {
        tail.extend_from_slice(&field.to_le_bytes());
    }
    tail.extend_from_slice(&[code, 0, 0, 0]);

    let mut raw = image.into_raw();
    raw.try_reserve_exact(tail.len()).map_err(out_of_memory)?;
    raw.append(&mut tail);
    Ok(raw)
}

/// The image in `raw`, or `None` when it is not what [`to_raw`] makes.
fn from_raw(mut raw: Vec<u8>) -> Option<Image> {
    let trailer: [u8; RAW_TRAILER] = *raw.last_chunk()?;
    let field = |at: usize| -> Option<u32> {
        trailer.get(at..)?.first_chunk().copied().map(u32::from_le_bytes)
    };
    if !trailer.starts_with(&RAW_MAGIC) {
        return None;
    }
    let (width, height) = (field(4)?, field(8)?);
    let profile_len = usize::try_from(field(12)?).ok().filter(|&len| len <= MAX_PROFILE)?;
    let format = PIXEL_FORMATS.get(usize::from(*trailer.get(16)?)).copied()?;

    raw.truncate(raw.len().checked_sub(RAW_TRAILER)?);
    let profile = raw.split_off(raw.len().checked_sub(profile_len)?);
    // The pixels exist already, so there is nothing left to limit. This also
    // checks that their length is right.
    let mut image = Image::from_raw(width, height, format, raw, &Limits::UNLIMITED).ok()?;
    image.set_color_profile(Some(profile).filter(|p| !p.is_empty()));
    Some(image)
}

/// Decodes an image of format `from` into raw pixels, for another module to
/// encode. Images of more than `max_pixels` pixels are refused.
///
/// # Errors
///
/// Throws when this module cannot read `from` or the image is damaged.
#[wasm_bindgen(js_name = decodeRaw)]
pub fn decode_raw(bytes: &[u8], from: &str, max_pixels: Option<u32>) -> Result<Vec<u8>, JsError> {
    let from = parse_format(from)?;
    let image = decode_as(bytes, from, &limits(max_pixels)).map_err(|e| js_error(&e))?;
    to_raw(image)
}

/// Encodes raw pixels from [`decode_raw`] as format `to`.
///
/// # Errors
///
/// Throws when this module cannot write `to` or the pixels are not raw pixels.
#[wasm_bindgen(js_name = encodeRaw)]
#[allow(clippy::needless_pass_by_value, reason = "wasm-bindgen passes owned strings")]
pub fn encode_raw(
    raw: Vec<u8>,
    to: &str,
    effort: Option<String>,
    quality: Option<u8>,
) -> Result<Vec<u8>, JsError> {
    let to = parse_format(to)?;
    let mut options = EncodeOptions::default().with_effort(parse_effort(effort.as_deref())?);
    options.quality = check_quality(quality)?;
    let image = from_raw(raw).ok_or_else(|| JsError::new("invalid raw pixels"))?;
    encode_with(&image, to, &options).map_err(|e| js_error(&e))
}

#[cfg(test)]
mod tests {
    use super::{PIXEL_FORMATS, from_raw, to_raw};
    use rupamotion_image::{Image, Limits, PixelFormat};

    #[test]
    fn raw_pixels_round_trip_in_every_format() {
        for format in PIXEL_FORMATS {
            let len = usize::from(format.bytes_per_pixel()) * 6;
            let data: Vec<u8> = (0..len).map(|i| u8::try_from(i * 7 % 256).unwrap()).collect();
            let image = Image::from_raw(3, 2, format, data, &Limits::default()).unwrap();
            let raw = to_raw(image.clone()).ok().unwrap();
            assert_eq!(from_raw(raw), Some(image), "{format:?}");
        }
    }

    #[test]
    fn raw_pixels_carry_the_color_profile_and_check_lengths() {
        let mut image =
            Image::from_raw(1, 2, PixelFormat::Rgb8, vec![7; 6], &Limits::default()).unwrap();
        image.set_color_profile(Some(vec![9; 300]));
        let raw = to_raw(image.clone()).ok().unwrap();
        assert_eq!(from_raw(raw.clone()), Some(image));

        let profile_len = raw.len() - 8;
        for wrong in [0, 299, 301, 306, 307, u32::MAX] {
            let mut raw = raw.clone();
            raw[profile_len..profile_len + 4].copy_from_slice(&wrong.to_le_bytes());
            assert_eq!(from_raw(raw), None, "{wrong}");
        }
        for len in 0..raw.len() {
            assert_eq!(from_raw(raw[..len].to_vec()), None, "cut to {len}");
        }
    }
}
