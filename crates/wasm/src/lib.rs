//! WebAssembly bindings for Rupamotion Image.
//!
//! Do not use this crate directly. The `@rupamotion/image` npm package wraps it
//! with a typed, promise-based API (`npm/image/`).
//!
//! The crate is built once per codec group (Cargo features `basic`, `png`, `jpeg`),
//! so a page loads only the codecs it uses. Every module has the same exports.
//! Converting between formats of two modules goes through raw pixels:
//! [`decode_raw`] in one, [`encode_raw`] in the other.

use rupamotion_image::{
    Effort, EncodeOptions, Format, Image, Limits, OptimizeOptions, PixelFormat, can_decode,
    can_encode, can_optimize, decode_as, default_quality, detect_format, encode_with,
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

fn js_error(error: &rupamotion_image::Error) -> JsError {
    JsError::new(&error.to_string())
}

/// Converts an encoded image to the format `to`. The source format is detected,
/// or taken from `from` when given (needed for TGA, which has no signature).
/// Converting a format to itself optimizes it where supported.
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
) -> Result<Vec<u8>, JsError> {
    let to = parse_format(to)?;
    let quality = check_quality(quality)?;
    if quality.is_some() && !matches!(to, Format::Png | Format::Jpeg) {
        return Err(JsError::new("lossy mode applies to PNG and JPEG output"));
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
    if from == to && can_optimize(to) {
        let mut options = OptimizeOptions::default();
        options.effort = effort;
        // JPEG to JPEG is encoded again, at the default quality if none is given.
        options.quality = quality.or(default_quality(to));
        return optimize_bytes(bytes, &options, &Limits::default()).map_err(|e| js_error(&e));
    }
    let image = decode_as(bytes, from, &Limits::default()).map_err(|e| js_error(&e))?;
    let mut options = EncodeOptions::default();
    options.effort = effort;
    options.quality = quality;
    encode_with(&image, to, &options).map_err(|e| js_error(&e))
}

/// Makes a file smaller: without changing a single pixel, or with `quality`
/// (0 to 100) in lossy mode, which reduces PNG to at most 256 colors when the
/// result stays that good. Returns the input unchanged when it cannot be made
/// smaller.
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
) -> Result<Vec<u8>, JsError> {
    let mut options = OptimizeOptions::default();
    options.effort = parse_effort(effort.as_deref())?;
    options.keep_metadata = keep_metadata.unwrap_or(false);
    options.quality = check_quality(quality)?;
    optimize_bytes(bytes, &options, &Limits::default()).map_err(|error| match error {
        rupamotion_image::Error::UnsupportedFormat => {
            let name = detect_format(bytes).map_or("this format", Format::name);
            JsError::new(&format!("optimizing {name} is not supported yet; PNG and JPEG are"))
        }
        other => js_error(&other),
    })
}

/// Raw pixels passed between modules: `RPX1`, width and height (u32, little
/// endian), a pixel format code, three zero bytes, then the pixels row by row.
const RAW_MAGIC: [u8; 4] = *b"RPX1";
const RAW_HEADER: usize = 16;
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

fn to_raw(image: &Image) -> Result<Vec<u8>, JsError> {
    let code = PIXEL_FORMATS
        .iter()
        .position(|&format| format == image.pixel_format())
        .and_then(|code| u8::try_from(code).ok())
        .ok_or_else(|| JsError::new("unsupported pixel format"))?;
    let mut raw = Vec::new();
    raw.try_reserve_exact(RAW_HEADER.saturating_add(image.data().len()))
        .map_err(|_| JsError::new("out of memory"))?;
    raw.extend_from_slice(&RAW_MAGIC);
    raw.extend_from_slice(&image.width().to_le_bytes());
    raw.extend_from_slice(&image.height().to_le_bytes());
    raw.extend_from_slice(&[code, 0, 0, 0]);
    raw.extend_from_slice(image.data());
    Ok(raw)
}

fn from_raw(raw: &[u8]) -> Result<Image, JsError> {
    let invalid = || JsError::new("invalid raw pixels");
    let (header, pixels) = raw.split_at_checked(RAW_HEADER).ok_or_else(invalid)?;
    let field =
        |at: usize| -> Option<[u8; 4]> { header.get(at..at.checked_add(4)?)?.try_into().ok() };
    if field(0) != Some(RAW_MAGIC) {
        return Err(invalid());
    }
    let width = field(4).map(u32::from_le_bytes).ok_or_else(invalid)?;
    let height = field(8).map(u32::from_le_bytes).ok_or_else(invalid)?;
    let format = header
        .get(12)
        .and_then(|&code| PIXEL_FORMATS.get(usize::from(code)))
        .copied()
        .ok_or_else(invalid)?;
    Image::from_raw(width, height, format, pixels.to_vec(), &Limits::default())
        .map_err(|e| js_error(&e))
}

/// Decodes an image of format `from` into raw pixels, for another module to encode.
///
/// # Errors
///
/// Throws when this module cannot read `from` or the image is damaged.
#[wasm_bindgen(js_name = decodeRaw)]
pub fn decode_raw(bytes: &[u8], from: &str) -> Result<Vec<u8>, JsError> {
    let from = parse_format(from)?;
    let image = decode_as(bytes, from, &Limits::default()).map_err(|e| js_error(&e))?;
    to_raw(&image)
}

/// Encodes raw pixels from [`decode_raw`] as format `to`.
///
/// # Errors
///
/// Throws when this module cannot write `to` or the pixels are not raw pixels.
#[wasm_bindgen(js_name = encodeRaw)]
#[allow(clippy::needless_pass_by_value, reason = "wasm-bindgen passes owned strings")]
pub fn encode_raw(
    raw: &[u8],
    to: &str,
    effort: Option<String>,
    quality: Option<u8>,
) -> Result<Vec<u8>, JsError> {
    let to = parse_format(to)?;
    let mut options = EncodeOptions::default();
    options.effort = parse_effort(effort.as_deref())?;
    options.quality = check_quality(quality)?;
    encode_with(&from_raw(raw)?, to, &options).map_err(|e| js_error(&e))
}

#[cfg(test)]
mod tests {
    use super::{PIXEL_FORMATS, from_raw, to_raw};
    use rupamotion_image::{Image, Limits};

    #[test]
    fn raw_pixels_round_trip_in_every_format() {
        for format in PIXEL_FORMATS {
            let len = usize::from(format.bytes_per_pixel()) * 6;
            let data: Vec<u8> = (0..len).map(|i| u8::try_from(i * 7 % 256).unwrap()).collect();
            let image = Image::from_raw(3, 2, format, data, &Limits::default()).unwrap();
            let raw = to_raw(&image).ok().unwrap();
            assert_eq!(from_raw(&raw).ok().unwrap(), image, "{format:?}");
        }
    }
}
