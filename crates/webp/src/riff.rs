//! The RIFF container: reading the chunks of a file and writing new ones.

use rupamotion_image_core::{Error, Result};

use crate::alloc;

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
    let (Some(riff), Some(size), Some(webp)) = (four(bytes, 0), four(bytes, 4), four(bytes, 8))
    else {
        return Err(Error::Malformed { reason: "invalid WebP container" });
    };
    if (&riff, &webp) != (b"RIFF", b"WEBP") {
        return Err(Error::Malformed { reason: "invalid WebP container" });
    }
    let riff_len = usize::try_from(u32::from_le_bytes(size)).unwrap_or(usize::MAX);
    let chunks = walk(bytes, riff_len.saturating_add(8));
    if frames(&chunks).next().is_none() {
        // A wrong RIFF size: decoders read an image past it all the same.
        return Ok(walk(bytes, usize::MAX));
    }
    Ok(chunks)
}

fn four(bytes: &[u8], at: usize) -> Option<[u8; 4]> {
    bytes.get(at..at.checked_add(4)?)?.try_into().ok()
}

/// The chunks that start before `end`.
fn walk(bytes: &[u8], end: usize) -> Vec<Chunk<'_>> {
    let mut at = 12_usize;
    let mut out = Vec::new();
    while at < end {
        let Some(rest) = bytes.get(at..) else { break };
        // Trailing bytes too short for a chunk header are ignored, as decoders do.
        let (Some(fourcc), Some(len)) = (four(rest, 0), four(rest, 4)) else {
            break;
        };
        let len = usize::try_from(u32::from_le_bytes(len)).unwrap_or(usize::MAX);
        // A chunk cut short keeps what is there, as decoders read it.
        let data =
            rest.get(8..8_usize.saturating_add(len)).or_else(|| rest.get(8..)).unwrap_or_default();
        out.push(Chunk { fourcc, data });
        at = at.saturating_add(8).saturating_add(len).saturating_add(len & 1);
    }
    out
}

/// The data of the first `fourcc` chunk, the one decoders read.
pub(crate) fn find<'a>(chunks: &[Chunk<'a>], fourcc: [u8; 4]) -> Option<&'a [u8]> {
    chunks.iter().find(|c| c.fourcc == fourcc).map(|c| c.data)
}

/// Whether the file has the extended format, the only one in which a color
/// profile and metadata count.
pub(crate) fn is_extended(chunks: &[Chunk<'_>]) -> bool {
    chunks.first().is_some_and(|c| &c.fourcc == b"VP8X")
}

/// The image data a decoder may read.
fn frames<'a>(chunks: &[Chunk<'a>]) -> impl Iterator<Item = Bitstream<'a>> {
    let vp8 = find(chunks, *b"VP8 ").map(|vp8| Bitstream::Lossy { vp8, alpha: None });
    vp8.into_iter().chain(find(chunks, *b"VP8L").map(Bitstream::Lossless))
}

/// Width and height in the headers of the image data a decoder may read.
pub(crate) fn frame_sizes(chunks: &[Chunk<'_>]) -> impl Iterator<Item = (u32, u32)> {
    frames(chunks).filter_map(|frame| match frame {
        Bitstream::Lossy { vp8, .. } => {
            let [w0, w1, h0, h1] = four(vp8, 6)?;
            let side = |low, high| u32::from(u16::from_le_bytes([low, high]) & 0x3fff);
            Some((side(w0, w1), side(h0, h1)))
        }
        Bitstream::Lossless(vp8l) => {
            let header = u32::from_le_bytes(four(vp8l, 1)?);
            let side = |bits: u32| (bits & 0x3fff).saturating_add(1);
            Some((side(header), side(header >> 14)))
        }
    })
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
    let (image, alpha) = match bitstream {
        Bitstream::Lossless(vp8l) => (vp8l, None),
        Bitstream::Lossy { vp8, alpha } => (vp8, alpha),
    };
    let extended =
        alpha.is_some() || extras.icc.is_some() || extras.exif.is_some() || extras.xmp.is_some();
    let parts = [Some(image), alpha, extras.icc, extras.exif, extras.xmp];
    // Beyond the parts and their headers: the file header and `VP8X`.
    let room = parts
        .iter()
        .flatten()
        .fold(30, |sum: usize, part| sum.saturating_add(part.len()).saturating_add(9));
    let mut out = alloc::with_capacity(room)?;
    // The size is filled in at the end.
    out.extend_from_slice(b"RIFF\0\0\0\0WEBP");
    if extended {
        let mut flags = 0_u8;
        if extras.icc.is_some() {
            flags |= 0x20;
        }
        // For lossless data, what its own header says.
        if alpha.is_some()
            || matches!(bitstream, Bitstream::Lossless(vp8l)
                if vp8l.get(4).is_some_and(|&b| b & 0x10 != 0))
        {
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
        push_chunk(&mut out, *b"VP8X", &vp8x)?;
        if let Some(icc) = extras.icc {
            push_chunk(&mut out, *b"ICCP", icc)?;
        }
    }
    match bitstream {
        Bitstream::Lossless(vp8l) => push_chunk(&mut out, *b"VP8L", vp8l)?,
        Bitstream::Lossy { vp8, alpha } => {
            if let Some(alpha) = alpha {
                push_chunk(&mut out, *b"ALPH", alpha)?;
            }
            push_chunk(&mut out, *b"VP8 ", vp8)?;
        }
    }
    if let Some(exif) = extras.exif {
        push_chunk(&mut out, *b"EXIF", exif)?;
    }
    if let Some(xmp) = extras.xmp {
        push_chunk(&mut out, *b"XMP ", xmp)?;
    }
    let len = u32::try_from(out.len().saturating_sub(8))
        .map_err(|_| Error::Unrepresentable { reason: "WebP files are limited to 4 GiB" })?;
    if let Some(size) = out.get_mut(4..8) {
        size.copy_from_slice(&len.to_le_bytes());
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
pub(crate) mod tests {
    use super::{Bitstream, Extras, chunks, write};

    /// A file of the given chunks, for what [`write`] never makes.
    pub(crate) fn container(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
        for &(fourcc, data) in chunks {
            super::push_chunk(&mut out, *fourcc, data).unwrap();
        }
        let len = u32::try_from(out.len() - 8).unwrap();
        out[4..8].copy_from_slice(&len.to_le_bytes());
        out
    }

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
        // A RIFF size of 0 hides the image from no decoder.
        assert_eq!(chunks(b"RIFF\0\0\0\0WEBPVP8L\x02\0\0\0ab").unwrap()[0].data, b"ab");
        assert!(chunks(b"RIFX\0\0\0\0WEBP").is_err());
    }
}
