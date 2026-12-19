//! WebAssembly bindings for Rupamotion Image.
//!
//! Do not use this crate directly. The `@rupamotion/image` npm package wraps it
//! with a typed, promise-based API (`npm/image/`).

use rupamotion_image::{
    Effort, EncodeOptions, Format, Limits, OptimizeOptions, can_decode, can_encode, can_optimize,
    decode_as, detect_format, encode_with, optimize as optimize_bytes,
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

/// Every known format with what this build can do with it, as JSON.
#[wasm_bindgen(js_name = formatsJson)]
#[must_use]
pub fn formats_json() -> String {
    let entries: Vec<String> = Format::ALL
        .into_iter()
        .map(|format| {
            let extensions: Vec<String> =
                format.extensions().iter().map(|e| format!("\"{e}\"")).collect();
            format!(
                "{{\"id\":\"{}\",\"name\":\"{}\",\"mime\":\"{}\",\"extensions\":[{}],\"decode\":{},\"encode\":{},\"optimize\":{}}}",
                format.id(),
                format.name(),
                format.mime_type(),
                extensions.join(","),
                can_decode(format),
                can_encode(format),
                can_optimize(format),
            )
        })
        .collect();
    format!("[{}]", entries.join(","))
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
    if quality.is_some() && to != Format::Png {
        return Err(JsError::new("lossy mode applies to PNG output"));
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
        options.quality = quality;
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
            JsError::new(&format!("optimizing {name} is not supported yet; PNG is"))
        }
        other => js_error(&other),
    })
}
