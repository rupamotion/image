use crate::{Format, Image, Limits, Result};

/// Turns encoded bytes into an [`Image`].
///
/// Implementations must return an error for any malformed input and must check
/// [`Limits`] before allocating pixel memory.
pub trait Decoder {
    /// Format this decoder reads.
    fn format(&self) -> Format;

    /// Decodes `bytes` into an image.
    ///
    /// # Errors
    ///
    /// Returns an error if the input is malformed or breaks `limits`.
    fn decode(&self, bytes: &[u8], limits: &Limits) -> Result<Image>;
}

/// Turns an [`Image`] into encoded bytes.
pub trait Encoder {
    /// Format-specific settings, such as quality or effort.
    type Options;

    /// Format this encoder writes.
    fn format(&self) -> Format;

    /// Encodes `image`.
    ///
    /// # Errors
    ///
    /// Returns an error if the image cannot be represented in this format.
    fn encode(&self, image: &Image, options: &Self::Options) -> Result<Vec<u8>>;
}
