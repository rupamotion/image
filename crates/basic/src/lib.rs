//! Codecs for simple formats: BMP, QOI, TGA and Netpbm (PBM, PGM, PPM, PAM).
//!
//! Decoders and encoders are written in-house: the specifications are small
//! enough to implement completely and to fuzz thoroughly. Every decoder checks
//! [`Limits`](rupamotion_image_core::Limits) before allocating and returns an
//! error, never a panic, on malformed input.
//!
//! Each format has a module with `decode` and `encode` functions, and a unit
//! struct implementing the core `Decoder` and `Encoder` traits.

pub mod bmp;
pub mod pnm;
pub mod qoi;
pub mod tga;
mod util;

pub use bmp::Bmp;
pub use pnm::Pnm;
pub use qoi::Qoi;
pub use tga::Tga;
