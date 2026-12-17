//! WebAssembly bindings for Rupamotion Image.
//!
//! Do not use this crate directly. The `@rupamotion/image` npm package wraps it
//! with a typed, promise-based API (`npm/image/`).

use wasm_bindgen::prelude::wasm_bindgen;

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
pub fn detect_format(bytes: &[u8]) -> Option<String> {
    rupamotion_image::detect_format(bytes).map(|format| format.id().to_owned())
}
