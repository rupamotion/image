//! Core types shared by every Rupamotion Image crate.
//!
//! This crate has no dependencies. It defines the in-memory image model, the
//! list of known formats, resource limits and the error type. Codecs live in
//! their own crates and build on these types.
//!
//! The API is unstable until 1.0.

#[doc(hidden)]
pub mod buffer;
mod codec;
mod convert;
mod effort;
mod error;
#[doc(hidden)]
pub mod exif;
mod format;
#[doc(hidden)]
pub mod icc;
mod image;
mod limits;
mod pixel;
mod reader;

pub use codec::{Decoder, Encoder};
pub use effort::Effort;
pub use error::{Error, LimitKind, Result};
pub use format::Format;
pub use image::Image;
pub use limits::Limits;
pub use pixel::PixelFormat;
#[doc(hidden)]
pub use reader::Reader;
