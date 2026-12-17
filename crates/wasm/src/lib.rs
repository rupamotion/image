//! WebAssembly bindings for Rupamotion Image.
//!
//! Do not use this crate directly. The `@rupamotion/image` npm package wraps it
//! with a typed, promise-based API (`npm/image/`).

use rupamotion_image::{Format, Limits, can_decode, can_encode, decode_as, detect_format, encode};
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
                "{{\"id\":\"{}\",\"name\":\"{}\",\"mime\":\"{}\",\"extensions\":[{}],\"decode\":{},\"encode\":{}}}",
                format.id(),
                format.name(),
                format.mime_type(),
                extensions.join(","),
                can_decode(format),
                can_encode(format),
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

/// Converts an encoded image to the format `to`. The source format is detected,
/// or taken from `from` when given (needed for TGA, which has no signature).
///
/// # Errors
///
/// Throws when a format is unknown or unsupported, or the image cannot be read or written.
#[wasm_bindgen]
pub fn convert(bytes: &[u8], to: &str, from: Option<String>) -> Result<Vec<u8>, JsError> {
    let to = parse_format(to)?;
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
    let image =
        decode_as(bytes, from, &Limits::default()).map_err(|e| JsError::new(&e.to_string()))?;
    encode(&image, to).map_err(|e| JsError::new(&e.to_string()))
}
