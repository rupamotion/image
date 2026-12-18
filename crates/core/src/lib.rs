//! Core types shared by every Rupamotion Image crate.
//!
//! This crate has no dependencies. It defines the in-memory image model, the
//! list of known formats, resource limits and the error type. Codecs live in
//! their own crates and build on these types.
//!
//! The API is unstable until 1.0.

pub mod buffer;
mod codec;
mod convert;
mod effort;
mod error;
mod format;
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
pub use reader::Reader;
