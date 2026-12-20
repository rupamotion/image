//! The RIFF container: reading the chunks of a file and writing new ones.

use rupamotion_image_core::{Error, Result};

/// One chunk of a WebP file: its four-character code and its payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Chunk<'a> {
    pub(crate) fourcc: [u8; 4],
    pub(crate) data: &'a [u8],
}

/// The chunks of a WebP file, in file order.
///
/// # Errors
///
/// Fails when the RIFF header is missing. A chunk whose data runs past the
/// end keeps the data that is there; a chunk header cut short is ignored.
pub(crate) fn chunks(bytes: &[u8]) -> Result<Vec<Chunk<'_>>> {
    let four =
        |b: &[u8], at: usize| -> Option<[u8; 4]> { b.get(at..at.checked_add(4)?)?.try_into().ok() };
    let (Some(riff), Some(size), Some(webp)) = (four(bytes, 0), four(bytes, 4), four(bytes, 8))
    else {
        return Err(Error::Malformed { reason: "invalid WebP container" });
    };
    if (&riff, &webp) != (b"RIFF", b"WEBP") {
        return Err(Error::Malformed { reason: "invalid WebP container" });
    }
    let riff_len = u32::from_le_bytes(size);
    let end = usize::try_from(riff_len).unwrap_or(usize::MAX).saturating_add(8).min(bytes.len());
    let mut rest = bytes.get(12..end.max(12)).unwrap_or_default();
    let mut out = Vec::new();
    while !rest.is_empty() {
        // Trailing bytes too short for a chunk header are ignored, as decoders do.
        let (Some(fourcc), Some(len)) = (four(rest, 0), four(rest, 4)) else {
            break;
        };
        let len = usize::try_from(u32::from_le_bytes(len)).unwrap_or(usize::MAX);
        // A chunk cut short keeps what is there, as decoders read it.
        let data =
            rest.get(8..8_usize.saturating_add(len)).or_else(|| rest.get(8..)).unwrap_or_default();
        out.push(Chunk { fourcc, data });
        let padded = 8_usize.saturating_add(len).saturating_add(len & 1);
        rest = rest.get(padded..).unwrap_or_default();
    }
    Ok(out)
}

/// Appends one chunk, padded to an even length.
fn push_chunk(out: &mut Vec<u8>, fourcc: [u8; 4], data: &[u8]) -> Result<()> {
    let len = u32::try_from(data.len())
        .map_err(|_| Error::Unrepresentable { reason: "WebP chunks are limited to 4 GiB" })?;
    out.extend_from_slice(&fourcc);
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(data);
    if !data.len().is_multiple_of(2) {
        out.push(0);
    }
    Ok(())
}

/// What goes into a WebP file besides the image data.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Extras<'a> {
    pub(crate) icc: Option<&'a [u8]>,
    pub(crate) exif: Option<&'a [u8]>,
    pub(crate) xmp: Option<&'a [u8]>,
}

/// The image data of a still WebP.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Bitstream<'a> {
    /// A `VP8L` stream, with its own header.
    Lossless(&'a [u8]),
    /// A `VP8 ` key frame, with an optional `ALPH` chunk payload.
    Lossy { vp8: &'a [u8], alpha: Option<&'a [u8]> },
}

/// Writes a complete file: the simple format when nothing but the bitstream
/// is stored, the extended format (`VP8X`) otherwise.
///
/// # Errors
///
/// Fails when the file would exceed RIFF's 4 GiB.
pub(crate) fn write(
    width: u32,
    height: u32,
    bitstream: Bitstream<'_>,
    extras: Extras<'_>,
) -> Result<Vec<u8>> {
    let alpha = matches!(bitstream, Bitstream::Lossy { alpha: Some(_), .. });
    let extended = alpha || extras.icc.is_some() || extras.exif.is_some() || extras.xmp.is_some();
    let mut body = Vec::new();
    body.extend_from_slice(b"WEBP");
    if extended {
        let mut flags = 0_u8;
        if extras.icc.is_some() {
            flags |= 0x20;
        }
        if alpha || matches!(bitstream, Bitstream::Lossless(_)) && has_alpha_hint(bitstream) {
            flags |= 0x10;
        }
        if extras.exif.is_some() {
            flags |= 0x08;
        }
        if extras.xmp.is_some() {
            flags |= 0x04;
        }
        let mut vp8x = [0_u8; 10];
        vp8x[0] = flags;
        let [w0, w1, w2, _] = width.saturating_sub(1).to_le_bytes();
        let [h0, h1, h2, _] = height.saturating_sub(1).to_le_bytes();
        vp8x[4..].copy_from_slice(&[w0, w1, w2, h0, h1, h2]);
        push_chunk(&mut body, *b"VP8X", &vp8x)?;
        if let Some(icc) = extras.icc {
            push_chunk(&mut body, *b"ICCP", icc)?;
        }
    }
    match bitstream {
        Bitstream::Lossless(vp8l) => push_chunk(&mut body, *b"VP8L", vp8l)?,
        Bitstream::Lossy { vp8, alpha } => {
            if let Some(alpha) = alpha {
                push_chunk(&mut body, *b"ALPH", alpha)?;
            }
            push_chunk(&mut body, *b"VP8 ", vp8)?;
        }
    }
    if extended {
        if let Some(exif) = extras.exif {
            push_chunk(&mut body, *b"EXIF", exif)?;
        }
        if let Some(xmp) = extras.xmp {
            push_chunk(&mut body, *b"XMP ", xmp)?;
        }
    }
    let len = u32::try_from(body.len())
        .map_err(|_| Error::Unrepresentable { reason: "WebP files are limited to 4 GiB" })?;
    let mut out = Vec::with_capacity(body.len().saturating_add(8));
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

/// Whether a `VP8L` stream's header says alpha is used.
fn has_alpha_hint(bitstream: Bitstream<'_>) -> bool {
    match bitstream {
        Bitstream::Lossless(vp8l) => vp8l.get(4).is_some_and(|&b| b & 0x10 != 0),
        Bitstream::Lossy { alpha, .. } => alpha.is_some(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Bitstream, Extras, chunks, write};

    #[test]
    fn writes_simple_and_extended_files() {
        let simple = write(3, 2, Bitstream::Lossless(&[0x2f, 1, 2]), Extras::default()).unwrap();
        assert_eq!(&simple[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(simple[4..8].try_into().unwrap()) as usize, simple.len() - 8);
        let parsed = chunks(&simple).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(&parsed[0].fourcc, b"VP8L");
        assert_eq!(parsed[0].data, &[0x2f, 1, 2]);

        let icc = b"icc";
        let extras = Extras { icc: Some(icc), exif: Some(b"ex"), xmp: None };
        let file =
            write(300, 200, Bitstream::Lossy { vp8: &[9; 5], alpha: Some(&[1]) }, extras).unwrap();
        let parsed = chunks(&file).unwrap();
        let codes: Vec<_> = parsed.iter().map(|c| &c.fourcc).collect();
        assert_eq!(codes, [b"VP8X", b"ICCP", b"ALPH", b"VP8 ", b"EXIF"]);
        let vp8x = parsed[0].data;
        assert_eq!(vp8x[0], 0x20 | 0x10 | 0x08);
        assert_eq!(&vp8x[4..], &[43, 1, 0, 199, 0, 0]);
    }

    #[test]
    fn rejects_damaged_containers() {
        assert!(chunks(b"RIFF").is_err());
        assert_eq!(chunks(b"RIFF\x10\0\0\0WEBPVP8"), Ok(vec![]));
        let cut = chunks(b"RIFF\x10\0\0\0WEBPVP8L\xff\0\0\0ab").unwrap();
        assert_eq!(cut[0].data, b"ab");
        assert!(chunks(b"RIFX\0\0\0\0WEBP").is_err());
    }
}
