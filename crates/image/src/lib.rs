//! Tiny, fast, private image compression and conversion.
//!
//! This is the crate to depend on. It re-exports the core types and enables one
//! codec per Cargo feature, so a build only carries the formats it needs:
//!
//! ```toml
//! rupamotion-image = { version = "0.0", default-features = false, features = ["png"] }
//! ```
//!
//! Everything runs in memory. Nothing is written to disk or sent over the network.
//!
//! The API is unstable until 1.0. Compression and conversion are not implemented yet.

pub use rupamotion_image_core::{
    Decoder, Encoder, Error, Format, Image, LimitKind, Limits, PixelFormat, Result,
};

// Codec crates are linked per feature. They join a codec registry once implemented.
#[cfg(feature = "basic")]
use rupamotion_image_basic as _;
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
