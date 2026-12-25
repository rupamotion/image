//! Making WebP files smaller: lossless files are encoded again without
//! changing a pixel; lossy files keep their VP8 data, or are encoded again at
//! a quality when one is given. Metadata goes unless kept, except for the
//! orientation; the color profile always stays.

use std::borrow::Cow;

use rupamotion_image_core::{Error, Image, Limits, Result, exif};

use crate::riff::{self, Bitstream, Extras, find};
use crate::{Options, alloc, alpha, decode, encode_parts, to_usize};

/// Makes a WebP file smaller. Lossless files are encoded again and must
/// decode to the same pixels; lossy ones keep their image data, though their
/// alpha plane may be coded again.
///
/// With `options.quality`, a lossy encoding at that quality is tried as well,
/// for lossless files too, and the smallest file wins: the result is lossy
/// only where that is smaller than what keeps the pixels.
///
/// The color profile stays as it is. Without `options.keep_metadata`, Exif,
/// XMP and unknown chunks go, but an orientation stays, as an Exif chunk with
/// nothing else, since the image would show turned without it.
///
/// The result is never larger than the input, and is the input itself when
/// nothing is smaller and there is nothing to remove.
///
/// # Errors
///
/// Fails on invalid files, animated files, or dimensions beyond `limits`.
pub fn optimize(bytes: &[u8], options: &Options, limits: &Limits) -> Result<Vec<u8>> {
    let chunks = riff::chunks(bytes)?;
    if chunks.iter().any(|c| &c.fourcc == b"ANIM" || &c.fourcc == b"ANMF") {
        return Err(Error::UnsupportedFeature { feature: "animated WebP" });
    }
    let image = decode(bytes, limits)?;
    // Outside the extended format, neither counts when the file is shown.
    let extended = riff::is_extended(&chunks);
    let exif = find(&chunks, *b"EXIF");
    let exif = if options.keep_metadata {
        exif.map(Cow::Borrowed)
    } else {
        exif.filter(|_| extended).and_then(orientation_alone)
    };
    let extras = Extras {
        icc: find(&chunks, *b"ICCP").filter(|_| extended),
        exif: exif.as_deref(),
        xmp: find(&chunks, *b"XMP ").filter(|_| options.keep_metadata),
    };
    let mut candidates: Vec<Vec<u8>> = Vec::new();
    if let Some(vp8) = find(&chunks, *b"VP8 ") {
        // Lossy: the same VP8 data in a leaner container, with the alpha
        // plane coded again losslessly where that is smaller.
        let plane = alpha::plane(&image)?;
        let coded = plane
            .as_deref()
            .map(|p| alpha::encode(p, to_usize(image.width()), options.effort))
            .transpose()?;
        // Without its flag in the header, an alpha chunk does not count.
        let old = find(&chunks, *b"ALPH").filter(|_| image.pixel_format().has_alpha());
        let new = match (old, coded.as_deref()) {
            (Some(old), Some(new)) if old.len() <= new.len() => Some(old),
            // An alpha plane that is opaque everywhere is dropped.
            (_, new) => new,
        };
        let rewrapped = rewrap(&image, Bitstream::Lossy { vp8, alpha: new }, extras)?;
        candidates.extend(match rewrapped {
            None => rewrap(&image, Bitstream::Lossy { vp8, alpha: old }, extras)?,
            some => some,
        });
    } else {
        // Lossless: the same data, which a lower effort may not reach again,
        // and the same pixels, coded again.
        if let Some(vp8l) = find(&chunks, *b"VP8L") {
            candidates.extend(rewrap(&image, Bitstream::Lossless(vp8l), extras)?);
        }
        candidates.push(encode_parts(&image, &Options::lossless(options.effort), extras)?);
    }
    if options.quality.is_some() {
        match encode_parts(&image, options, extras) {
            // A side of 16384 pixels fits only lossless files.
            Err(Error::Unrepresentable { .. }) => {}
            encoded => candidates.push(encoded?),
        }
    }
    // Whatever had to go makes the rewrapped file smaller than the input.
    let best = candidates.into_iter().min_by_key(Vec::len);
    Ok(match best {
        Some(file) if file.len() < bytes.len() => file,
        _ => alloc::copied(bytes)?,
    })
}

/// `bitstream` in a new container, or `None` if that does not show exactly
/// the pixels of `image`.
fn rewrap(image: &Image, bitstream: Bitstream<'_>, extras: Extras<'_>) -> Result<Option<Vec<u8>>> {
    let file = riff::write(image.width(), image.height(), bitstream, extras)?;
    let same = decode(&file, &Limits::UNLIMITED).is_ok_and(|back| back.same_pixels(image));
    Ok(same.then_some(file))
}

/// An Exif chunk with only the orientation of `exif`, or `None` when the
/// image is upright.
fn orientation_alone(exif: &[u8]) -> Option<Cow<'_, [u8]>> {
    // Some writers put JPEG's prefix before the TIFF structure.
    let tiff = exif.strip_prefix(b"Exif\0\0").unwrap_or(exif);
    let alone = exif::orientation_only(tiff)?;
    // One as short as that holds nothing else.
    Some(if exif.len() <= alone.len() { Cow::Borrowed(exif) } else { Cow::Owned(alone) })
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)]
mod tests {
    use super::optimize;
    use crate::riff::tests::container;
    use crate::riff::{chunks, find};
    use crate::tests::{image, photo, profile};
    use crate::{Options, decode, encode};
    use rupamotion_image_core::{Effort, Image, Limits, PixelFormat, exif};

    const SECRET: &[u8] = b"taken at home";

    /// A big-endian Exif structure with orientation 6 and more.
    fn exif_turned() -> Vec<u8> {
        let mut exif = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
        exif.extend_from_slice(SECRET);
        exif
    }

    /// `file`'s image data with `extra` chunks around it.
    fn with(file: &[u8], flags: u8, side: u8, extra: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let canvas = [flags, 0, 0, 0, side - 1, 0, 0, side - 1, 0, 0];
        let parsed = chunks(file).unwrap();
        let mut all: Vec<(&[u8; 4], &[u8])> = vec![(b"VP8X", &canvas)];
        all.extend(extra.iter().filter(|c| c.0 == b"ICCP"));
        all.extend(parsed.iter().filter(|c| &c.fourcc != b"VP8X").map(|c| (&c.fourcc, c.data)));
        all.extend(extra.iter().filter(|c| c.0 != b"ICCP"));
        container(&all)
    }

    fn holds(file: &[u8], needle: &[u8]) -> bool {
        file.windows(needle.len()).any(|w| w == needle)
    }

    fn opts(quality: Option<u8>, effort: Effort, keep_metadata: bool) -> Options {
        Options { quality, effort, keep_metadata }
    }

    fn encoded(image: &Image, quality: Option<u8>, effort: Effort) -> Vec<u8> {
        encode(image, &opts(quality, effort, false)).unwrap()
    }

    #[test]
    fn metadata_goes_even_when_encoding_again_is_not_smaller() {
        let original = photo(96, 96);
        for quality in [None, Some(60)] {
            let bare = encoded(&original, quality, Effort::Max);
            let extra: [(&[u8; 4], &[u8]); 3] =
                [(b"EXIF", SECRET), (b"XMP ", SECRET), (b"junk", SECRET)];
            let file = with(&bare, 0x0c, 96, &extra);
            let out = optimize(&file, &opts(None, Effort::Fast, false), &Limits::default());
            let out = out.unwrap();
            assert!(!holds(&out, SECRET), "{quality:?}");
            // The input's own data won.
            assert_eq!(out, bare);
            let kept = optimize(&file, &opts(None, Effort::Fast, true), &Limits::default());
            let kept = kept.unwrap();
            let parsed = chunks(&kept).unwrap();
            assert_eq!(find(&parsed, *b"EXIF"), Some(SECRET));
            assert_eq!(find(&parsed, *b"XMP "), Some(SECRET));
        }
    }

    #[test]
    fn trailing_data_goes() {
        let bare = encoded(&photo(40, 40), None, Effort::Max);
        let mut file = bare.clone();
        file.extend_from_slice(SECRET);
        let out = optimize(&file, &opts(None, Effort::Fast, false), &Limits::default()).unwrap();
        assert_eq!(out, bare);
    }

    #[test]
    fn returns_the_input_when_there_is_nothing_to_gain() {
        for quality in [None, Some(60)] {
            let bare = encoded(&photo(40, 40), quality, Effort::Max);
            let options = opts(None, Effort::Fast, false);
            assert_eq!(optimize(&bare, &options, &Limits::default()).unwrap(), bare);
            // Nor does a minimal Exif change again.
            let turned = with(&bare, 0x08, 40, &[(b"EXIF", &exif_turned())]);
            let once = optimize(&turned, &options, &Limits::default()).unwrap();
            assert_eq!(optimize(&once, &options, &Limits::default()).unwrap(), once);
        }
    }

    #[test]
    fn keeps_the_orientation_alone() {
        let bare = encoded(&photo(40, 40), Some(60), Effort::Fast);
        let mut prefixed = b"Exif\0\0".to_vec();
        prefixed.extend_from_slice(&exif_turned());
        for source in [exif_turned(), prefixed] {
            let file = with(&bare, 0x08, 40, &[(b"EXIF", &source)]);
            let options = opts(None, Effort::Fast, false);
            let out = optimize(&file, &options, &Limits::default()).unwrap();
            assert!(!holds(&out, SECRET));
            let parsed = chunks(&out).unwrap();
            let kept = find(&parsed, *b"EXIF").unwrap();
            assert_eq!(exif::orientation(kept), Some(6));
            assert_eq!(parsed[0].data[0], 0x08);
        }
        // An upright image needs none.
        let upright = exif::upright(&exif_turned());
        let file = with(&bare, 0x08, 40, &[(b"EXIF", &upright)]);
        let out = optimize(&file, &opts(None, Effort::Fast, false), &Limits::default());
        assert_eq!(out.unwrap(), bare);
    }

    #[test]
    fn keeps_the_color_profile_once() {
        // The source's own profile stays, whatever it is.
        for icc in [profile(*b"RGB "), profile(*b"GRAY"), b"broken".to_vec()] {
            for quality in [None, Some(60)] {
                let bare = encoded(&photo(40, 40), quality, Effort::Fast);
                let file = with(&bare, 0x20, 40, &[(b"ICCP", &icc)]);
                for ask in [None, Some(10)] {
                    let options = opts(ask, Effort::Default, false);
                    let out = optimize(&file, &options, &Limits::default()).unwrap();
                    let parsed = chunks(&out).unwrap();
                    let found: Vec<_> = parsed.iter().filter(|c| &c.fourcc == b"ICCP").collect();
                    assert_eq!(found.len(), 1);
                    assert_eq!(found[0].data, icc);
                }
            }
        }
    }

    #[test]
    fn an_alpha_chunk_without_its_flag_does_not_count() {
        let see_through = image(PixelFormat::Rgba8, 40, 40, |x, _, _| x as u8);
        let file = encoded(&see_through, Some(60), Effort::Fast);
        let unflagged = with(&file, 0, 40, &[(b"XMP ", SECRET)]);
        let shown = decode(&unflagged, &Limits::default()).unwrap();
        assert!(!shown.has_transparency());
        let options = opts(None, Effort::Fast, false);
        let out = optimize(&unflagged, &options, &Limits::default()).unwrap();
        assert!(!holds(&out, SECRET) && out.len() < unflagged.len());
        assert!(decode(&out, &Limits::default()).unwrap().same_pixels(&shown));
    }

    #[test]
    fn a_quality_beyond_lossy_limits_still_optimizes() {
        let wide = image(PixelFormat::Rgb8, 16_384, 1, |x, _, _| (x / 300) as u8);
        let mut file = encoded(&wide, None, Effort::Fast);
        file.extend_from_slice(SECRET);
        let options = opts(Some(50), Effort::Fast, false);
        let out = optimize(&file, &options, &Limits::default()).unwrap();
        assert!(decode(&out, &Limits::default()).unwrap().same_pixels(&wide));
    }
}
