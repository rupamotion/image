//! Making WebP files smaller: lossless files are encoded again without
//! changing a pixel; lossy files keep their VP8 data, or are encoded again at
//! a quality when one is given. Metadata goes unless kept; the color profile
//! always stays.

use rupamotion_image_core::{Error, Limits, Result};

use crate::riff::{self, Bitstream, Chunk, Extras};
use crate::{Options, alpha, decode, encode_parts, to_usize};

fn find<'a>(chunks: &[Chunk<'a>], fourcc: [u8; 4]) -> Option<&'a [u8]> {
    chunks.iter().find(|c| c.fourcc == fourcc).map(|c| c.data)
}

/// Makes a WebP file smaller. Lossless files are encoded again and must
/// decode to the same pixels; lossy ones keep their image data unless
/// `options.quality` asks for a new encoding. Returns the input unchanged
/// when nothing is smaller.
///
/// # Errors
///
/// Fails on invalid files, animated files, or dimensions beyond `limits`.
pub fn optimize(
    bytes: &[u8],
    options: &Options,
    keep_metadata: bool,
    limits: &Limits,
) -> Result<Vec<u8>> {
    let chunks = riff::chunks(bytes)?;
    if chunks.iter().any(|c| &c.fourcc == b"ANIM" || &c.fourcc == b"ANMF") {
        return Err(Error::UnsupportedFeature { feature: "animated WebP" });
    }
    let image = decode(bytes, limits)?;
    let extras = Extras {
        icc: find(&chunks, *b"ICCP"),
        exif: find(&chunks, *b"EXIF").filter(|_| keep_metadata),
        xmp: find(&chunks, *b"XMP ").filter(|_| keep_metadata),
    };
    let (width, height) = (image.width(), image.height());
    let mut candidates: Vec<Vec<u8>> = Vec::new();
    let has = |fourcc| find(&chunks, fourcc).is_some();
    if has(*b"VP8L") || !has(*b"VP8 ") {
        // Lossless, or a container too damaged to tell (the decoder still read
        // it): the same pixels, coded again.
        let lossless = Options { quality: None, effort: options.effort };
        candidates.push(encode_parts(&image, lossless, extras)?);
    } else if let Some(vp8) = find(&chunks, *b"VP8 ") {
        // Lossy: the same VP8 data in a leaner container, with the alpha
        // plane coded again losslessly where that is smaller.
        // An alpha plane that is opaque everywhere is dropped.
        let plane = alpha::plane(&image)?;
        let new_alpha = plane.as_deref().map(|p| alpha::encode(p, to_usize(width), options.effort));
        let alpha = match (find(&chunks, *b"ALPH"), new_alpha.as_deref()) {
            (Some(old), Some(new)) if old.len() <= new.len() => Some(old),
            (_, new) => new,
        };
        let rewrapped = riff::write(width, height, Bitstream::Lossy { vp8, alpha }, extras)?;
        // The rewritten file must show exactly the pixels of the input.
        if decode(&rewrapped, &Limits::UNLIMITED).is_ok_and(|back| back.same_pixels(&image)) {
            candidates.push(rewrapped);
        }
    }
    if options.quality.is_some() {
        candidates.push(encode_parts(&image, *options, extras)?);
    }
    let best = candidates.into_iter().min_by_key(Vec::len);
    Ok(match best {
        Some(file) if file.len() < bytes.len() => file,
        _ => bytes.to_vec(),
    })
}
