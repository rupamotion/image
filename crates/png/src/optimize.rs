//! PNG optimization: re-encodes a PNG with the chunks that affect how it
//! looks, and falls back to the original image data if that is smaller.

use rupamotion_image_core::{Error, Limits, Result, buffer, exif};

use crate::chunk::{Chunk, SIGNATURE, read_chunks, write_chunk};
use crate::encode::{Options, encode_with};
use crate::{decode, reduce::Allowed};

/// What an ancillary chunk may be copied along with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImageData {
    /// Image data written anew, perhaps with another color type or palette.
    New,
    /// The original, byte for byte.
    Original,
}

/// Whether an ancillary chunk survives optimization.
fn keep(chunk: &Chunk<'_>, keep_metadata: bool, data: ImageData) -> bool {
    match &chunk.kind {
        // Change how the image looks or prints: always kept. After the image
        // data they are misplaced, and decoders ignore them.
        b"iCCP" | b"sRGB" | b"gAMA" | b"cHRM" | b"cICP" | b"mDCV" | b"cLLI" | b"pHYs" => {
            !chunk.after_idat
        }
        // Written with the image data.
        b"IHDR" | b"PLTE" | b"tRNS" | b"IDAT" | b"IEND" => false,
        // Describe the original color type or palette.
        b"sBIT" | b"bKGD" | b"hIST" | b"sPLT" => keep_metadata && data == ImageData::Original,
        b"tEXt" | b"zTXt" | b"iTXt" | b"tIME" | b"eXIf" => keep_metadata,
        // Unknown chunks may only be copied along with other image data if
        // marked safe to copy.
        _ => {
            keep_metadata
                && chunk.is_ancillary()
                && (chunk.is_safe_to_copy() || data == ImageData::Original)
        }
    }
}

/// Exif data with only the orientation, if the file has one that turns the
/// image, no larger than the Exif data it is taken from.
fn orientation(chunks: &[Chunk<'_>]) -> Option<Vec<u8>> {
    let original = chunks.iter().find(|c| &c.kind == b"eXIf")?.data;
    let minimal = exif::orientation_only(original)?;
    // Data this short (cut off early) has no room for anything else.
    Some(if minimal.len() <= original.len() { minimal } else { original.to_vec() })
}

/// The chunks to copy along with `data`. Without metadata, the first `eXIf`
/// chunk is replaced by `orientation`.
fn kept<'a>(
    chunks: &[Chunk<'a>],
    keep_metadata: bool,
    mut orientation: Option<&'a [u8]>,
    data: ImageData,
) -> Vec<Chunk<'a>> {
    chunks
        .iter()
        .filter_map(|&chunk| {
            if &chunk.kind == b"eXIf" && !keep_metadata {
                return orientation.take().map(|data| Chunk { data, ..chunk });
            }
            keep(&chunk, keep_metadata, data).then_some(chunk)
        })
        .collect()
}

/// The file with its original image data, as one `IDAT` chunk, and only the
/// ancillary chunks in `extra`, which are in file order.
fn strip(chunks: &[Chunk<'_>], extra: &[Chunk<'_>], len: usize) -> Result<Vec<u8>> {
    let is_data = |c: &&Chunk<'_>| &c.kind == b"IDAT" && !c.after_idat;
    let mut idat = buffer::try_with_capacity(
        chunks.iter().filter(is_data).fold(0, |sum, c| c.data.len().saturating_add(sum)),
    )?;
    for chunk in chunks.iter().filter(is_data) {
        idat.extend_from_slice(chunk.data);
    }
    let mut out = buffer::try_with_capacity(len.saturating_add(16))?;
    out.extend_from_slice(&SIGNATURE);
    let mut extra = extra.iter().peekable();
    let mut wrote_idat = false;
    for chunk in chunks {
        match &chunk.kind {
            b"IDAT" if wrote_idat || chunk.after_idat => {}
            b"IDAT" => {
                for part in idat.chunks(0x7FFF_FFFF) {
                    write_chunk(&mut out, *b"IDAT", part)?;
                }
                wrote_idat = true;
            }
            b"IHDR" | b"PLTE" | b"tRNS" if !chunk.after_idat => {
                write_chunk(&mut out, chunk.kind, chunk.data)?;
            }
            kind => {
                if let Some(next) = extra.next_if(|e| &e.kind == kind) {
                    write_chunk(&mut out, next.kind, next.data)?;
                }
            }
        }
    }
    write_chunk(&mut out, *b"IEND", &[])?;
    Ok(out)
}

/// Re-encodes a PNG as small as possible: with the same pixels, or in lossy
/// mode ([`Options::quality`]) with fewer colors.
///
/// Color profile, gamma, chromaticity, HDR and resolution chunks are kept,
/// and so is the orientation from Exif data. Text, time and all other Exif
/// data stay only with [`Options::keep_metadata`]. The result is never larger
/// than the input: if encoding again does not help, the original image data is
/// returned, without the chunks that may not stay.
///
/// Files that [`decode`](crate::decode) accepts although they are damaged
/// after the image data are repaired, as long as that does not make them larger.
///
/// # Errors
///
/// Fails on invalid PNG data, dimensions beyond `limits`, animated PNGs
/// ([`Error::UnsupportedFeature`]), or a failed self-check ([`Error::Internal`]).
pub fn optimize(bytes: &[u8], options: &Options, limits: &Limits) -> Result<Vec<u8>> {
    let decoded = decode::read(bytes, limits)?;
    if decoded.animated {
        return Err(Error::UnsupportedFeature { feature: "animated PNG (APNG)" });
    }
    let chunks = read_chunks(bytes)?;
    let orientation = orientation(&chunks);
    let extra = |data| kept(&chunks, options.keep_metadata, orientation.as_deref(), data);

    let mut stripped = strip(&chunks, &extra(ImageData::Original), bytes.len())?;
    // Only a file cut off within its last bytes can get longer, by the end it
    // lacks. If nothing else makes room for that, it stays as cut off as it was.
    let cut_off = stripped.len() > bytes.len();
    stripped.truncate(bytes.len());
    let extra = extra(ImageData::New);
    // An ICC profile describes either gray or RGB data, so the color class must stay.
    let has_profile = extra.iter().any(|c| &c.kind == b"iCCP");
    let allowed = match (has_profile, decoded.gray_source) {
        (false, _) => Allowed::ANY,
        (true, true) => Allowed::GRAY,
        (true, false) => Allowed::COLOR,
    };
    let optimized = encode_with(&decoded.image, options, &extra, allowed)?;
    if optimized.len() < stripped.len() || (cut_off && optimized.len() == stripped.len()) {
        return Ok(optimized);
    }
    if stripped != bytes && !decode::read(&stripped, limits)?.image.same_pixels(&decoded.image) {
        return Err(Error::Internal { reason: "stripped PNG does not match the input pixels" });
    }
    Ok(stripped)
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation, clippy::arithmetic_side_effects)]
mod tests {
    use super::{ImageData, keep, optimize};
    use crate::chunk::{Chunk, SIGNATURE, read_chunks, write_chunk};
    use crate::{Options, decode, encode};
    use rupamotion_image_core::{Effort, Image, Limits, PixelFormat, exif};

    /// Exif data that turns the image, with a maker name after it.
    const TURNED: &[u8] = b"MM\0*\0\0\0\x08\0\x02\x01\x0F\0\x02\0\0\0\x09\0\0\0\x26\
        \x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0Someone's";

    /// A PNG that `Effort::Fast` cannot match, with IDAT split in two and
    /// extra chunks before and after it.
    fn png(before: &[(&[u8; 4], &[u8])], after: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let mut data = Vec::new();
        for y in 0..64_u32 {
            for x in 0..64_u32 {
                let i = (x * 7 + y * 13 + (x * y) % 11) % 200;
                data.extend([37, 91, 53].map(|m| (i * m % 251) as u8));
            }
        }
        let image = Image::from_raw(64, 64, PixelFormat::Rgb8, data, &Limits::default()).unwrap();
        let small = encode(&image, &Options::with_effort(Effort::Max)).unwrap();
        let fast = encode(&image, &Options::with_effort(Effort::Fast)).unwrap();
        assert!(small.len() + 300 < fast.len(), "{} against {}", small.len(), fast.len());
        let mut out = SIGNATURE.to_vec();
        for chunk in read_chunks(&small).unwrap() {
            if &chunk.kind != b"IDAT" {
                write_chunk(&mut out, chunk.kind, chunk.data).unwrap();
                continue;
            }
            for (kind, data) in before {
                write_chunk(&mut out, **kind, data).unwrap();
            }
            let (a, b) = chunk.data.split_at(chunk.data.len() / 2);
            write_chunk(&mut out, *b"IDAT", a).unwrap();
            write_chunk(&mut out, *b"IDAT", b).unwrap();
            for (kind, data) in after {
                write_chunk(&mut out, **kind, data).unwrap();
            }
        }
        out
    }

    /// Optimizes with both kinds of image data: `Fast` keeps the original
    /// here, `Max` writes at least as small a one.
    fn optimized(png: &[u8], keep_metadata: bool) -> [Vec<u8>; 2] {
        [Effort::Fast, Effort::Max].map(|effort| {
            let options = Options { keep_metadata, ..Options::with_effort(effort) };
            let out = optimize(png, &options, &Limits::default()).unwrap();
            assert!(out.len() <= png.len());
            let limits = Limits::default();
            assert!(decode(&out, &limits).unwrap().same_pixels(&decode(png, &limits).unwrap()));
            out
        })
    }

    fn find(png: &[u8], kind: impl AsRef<[u8]>) -> Option<Chunk<'_>> {
        read_chunks(png).unwrap().into_iter().find(|c| c.kind == kind.as_ref())
    }

    #[test]
    fn keeps_appearance_and_drops_metadata_by_default() {
        use ImageData::{New, Original};
        let chunk = |kind: &[u8; 4]| Chunk { kind: *kind, data: b"", after_idat: false };
        for data in [New, Original] {
            let keep = |kind, metadata| keep(&chunk(kind), metadata, data);
            assert!(keep(b"iCCP", false) && keep(b"pHYs", false));
            assert!(!keep(b"tEXt", false) && keep(b"tEXt", true));
            assert!(!keep(b"eXIf", false) && keep(b"eXIf", true));
            assert!(!keep(b"bKGD", false) && !keep(b"IDAT", true));
            assert!(!keep(b"prVt", false) && keep(b"prVt", true), "unknown, safe to copy");
        }
        for kind in [b"bKGD", b"prVT"] {
            assert!(!keep(&chunk(kind), true, New), "may not fit new image data");
            assert!(keep(&chunk(kind), true, Original));
        }
        let misplaced = Chunk { kind: *b"gAMA", data: b"", after_idat: true };
        assert!(!keep(&misplaced, true, New));
    }

    #[test]
    fn strips_metadata_even_when_encoding_again_does_not_help() {
        let source = png(
            &[(b"pHYs", &[0, 0, 11, 19, 0, 0, 11, 19, 1]), (b"tEXt", b"Author\0Someone")],
            &[(b"tIME", &[7, 234, 12, 25, 0, 0, 0]), (b"eXIf", b"MM\0*\0\0\0\x08\0\0")],
        );
        for out in optimized(&source, false) {
            for kind in [b"tEXt", b"tIME", b"eXIf"] {
                assert!(find(&out, kind).is_none(), "{:?}", str::from_utf8(kind));
            }
            assert!(find(&out, b"pHYs").is_some());
        }
        for out in optimized(&source, true) {
            for kind in [b"tEXt", b"tIME", b"eXIf", b"pHYs"] {
                assert!(find(&out, kind).is_some(), "{:?}", str::from_utf8(kind));
            }
        }
    }

    #[test]
    fn returns_a_clean_input_unchanged() {
        let clean = optimized(&png(&[], &[]), false)[1].clone();
        assert_eq!(optimized(&clean, false)[0], clean);
        // Bytes after the end are not part of the image.
        let mut trailing = clean.clone();
        trailing.extend_from_slice(b"hidden");
        assert_eq!(optimized(&trailing, false)[0], clean);
    }

    #[test]
    fn keeps_the_orientation_and_no_other_exif() {
        let source = png(&[(b"eXIf", TURNED)], &[]);
        for out in optimized(&source, false) {
            let exif = find(&out, b"eXIf").expect("orientation kept").data;
            assert_eq!(exif::orientation(exif), Some(6));
            assert!(exif.len() < TURNED.len() && !exif.ends_with(b"Someone's"));
        }
        for out in optimized(&source, true) {
            assert_eq!(find(&out, b"eXIf").unwrap().data, TURNED);
        }
        // Cut off after the orientation, it is shorter than ours would be.
        let short = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06";
        for out in optimized(&png(&[(b"eXIf", short)], &[]), false) {
            assert_eq!(find(&out, b"eXIf").unwrap().data, short);
        }
    }

    #[test]
    fn drops_damaged_chunks() {
        let mut source = png(&[(b"gAMA", &[0, 0, 177, 143]), (b"tEXt", b"Title\0x")], &[]);
        let at = source.windows(4).position(|w| w == b"gAMA").unwrap();
        source[at + 4] ^= 0xFF; // no longer what the CRC says
        for keep_metadata in [false, true] {
            for out in optimized(&source, keep_metadata) {
                assert!(find(&out, b"gAMA").is_none());
                assert_eq!(find(&out, b"tEXt").is_some(), keep_metadata);
            }
        }
    }

    #[test]
    fn keeps_unknown_chunks_on_their_side_of_the_image_data() {
        let source = png(&[(b"prVt", b"first")], &[(b"quXt", b"second"), (b"tEXt", b"k\0v")]);
        for out in optimized(&source, true) {
            assert!(!find(&out, b"prVt").unwrap().after_idat);
            assert!(find(&out, b"quXt").unwrap().after_idat);
            assert!(find(&out, b"tEXt").unwrap().after_idat);
        }
    }

    #[test]
    fn accepts_a_damaged_end_like_the_decoder() {
        let limits = Limits::default();
        let clean = optimized(&png(&[], &[]), false)[1].clone();
        let whole = png(&[(b"tEXt", b"k\0v")], &[(b"tEXt", b"after\0v")]);
        let mut accepted = 0;
        for source in [&whole, &clean] {
            for len in source.len() - 40..source.len() {
                let cut = &source[..len];
                let Ok(image) = decode(cut, &limits) else { continue };
                accepted += 1;
                for keep_metadata in [false, true] {
                    let options = Options { keep_metadata, ..Options::with_effort(Effort::Fast) };
                    let out = optimize(cut, &options, &limits).unwrap();
                    assert!(out.len() <= len);
                    assert!(decode(&out, &limits).unwrap().same_pixels(&image));
                    assert!(keep_metadata || !out.windows(4).any(|w| w == b"tEXt"));
                    // Only a file without spare bytes stays cut off.
                    assert!(find(&out, b"IEND").is_some() || source == &clean, "{len}");
                }
            }
        }
        assert!(accepted > 10, "{accepted}");
    }

    #[test]
    fn repairs_a_damaged_last_chunk() {
        let whole = png(&[(b"tEXt", b"k\0v")], &[]);
        let start = whole.len() - 12;
        // A wrong type, a length past the end of the file, a wrong CRC, and
        // image data after another chunk, which decoders do not read.
        let mut wrong_type = whole.clone();
        wrong_type[start + 6] = b'M';
        let mut too_long = whole.clone();
        too_long[start + 3] = 44;
        let mut wrong_crc = whole.clone();
        wrong_crc[start + 9] ^= 1;
        let mut second_data = whole[..start].to_vec();
        for (kind, data) in [(b"tIME", &b""[..]), (b"IDAT", b"junk"), (b"IEND", b"")] {
            write_chunk(&mut second_data, *kind, data).unwrap();
        }
        for source in [wrong_type, too_long, wrong_crc, second_data] {
            for out in optimized(&source, false) {
                assert!(out.ends_with(b"\0\0\0\0IEND\xAE\x42\x60\x82"));
                assert!(find(&out, b"tEXt").is_none());
            }
        }
    }

    #[test]
    fn copies_a_profile_once() {
        let mut profile = vec![0; 400];
        profile[16..20].copy_from_slice(b"RGB ");
        profile[36..40].copy_from_slice(b"acsp");
        let mut image = decode(&png(&[], &[]), &Limits::default()).unwrap();
        image.set_color_profile(Some(profile.clone()));
        let source = encode(&image, &Options::default()).unwrap();
        for quality in [None, Some(50)] {
            let options = Options { quality, ..Options::with_effort(Effort::Max) };
            let out = optimize(&source, &options, &Limits::default()).unwrap();
            let count = read_chunks(&out).unwrap().iter().filter(|c| &c.kind == b"iCCP").count();
            assert_eq!(count, 1);
            let decoded = decode(&out, &Limits::default()).unwrap();
            assert_eq!(decoded.color_profile(), Some(&profile[..]));
        }
    }
}
