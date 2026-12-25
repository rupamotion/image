//! Decodes every fixture in `tests/fixtures` and compares the pixels with what
//! ffmpeg, an independent implementation, decodes from the same file.
//! Regenerate the fixtures with `tests/fixtures/generate.sh`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::fs;
use std::path::{Path, PathBuf};

use rupamotion_image::{Format, Limits, PixelFormat, decode_as, dimensions};

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures")
}

/// Our pixels as RGBA, in the byte layout of the ffmpeg reference.
fn our_pixels(path: &Path, wide: bool) -> Result<Vec<u8>, String> {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
    let format = Format::from_extension(extension).ok_or("unknown extension")?;
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let image = decode_as(&bytes, format, &Limits::default()).map_err(|e| e.to_string())?;
    let target = if wide { PixelFormat::Rgba16 } else { PixelFormat::Rgba8 };
    let rgba = image.to_pixel_format(target, &Limits::default()).map_err(|e| e.to_string())?;
    Ok(if wide {
        rgba.data()
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|sample| u16::from_ne_bytes(*sample).to_le_bytes())
            .collect()
    } else {
        rgba.into_raw()
    })
}

/// Largest per-sample difference accepted for a fixture. Everything must match
/// exactly except where ffmpeg itself deviates from the usual convention.
fn tolerance(name: &str) -> u8 {
    match name {
        // ffmpeg widens 4-bit channels by shifting (0xF -> 0xF0); we replicate
        // bits (0xF -> 0xFF) like stb_image and browsers. Only the low nibble differs.
        "bmp-rgb444.bmp" => 15,
        // Inverse DCTs, and CMYK to RGB, may round differently.
        "jpeg-444.jpg" | "jpeg-cmyk.jpg" => 2,
        // ffmpeg places subsampled chroma as MPEG video does, half a chroma
        // pixel left of where JFIF puts it (and libjpeg and browsers read it).
        // For lossy WebP it repeats chroma, where libwebp and browsers
        // interpolate ("fancy upsampling"), as our decoder does.
        "jpeg-420.jpg"
        | "jpeg-422.jpg"
        | "jpeg-progressive.jpg"
        | "jpeg-restart.jpg"
        | "webp-lossy.webp" => 12,
        // This fixture's colors change sharply under a noisy alpha plane, so
        // the two upsamplings disagree more; its alpha must still match exactly.
        "webp-lossy-alpha.webp" => 48,
        _ => 0,
    }
}

fn compare(ours: &[u8], reference: &[u8], tolerance: u8) -> Result<(), String> {
    if ours.len() != reference.len() {
        return Err(format!("length {} differs from reference {}", ours.len(), reference.len()));
    }
    let off = |(a, b): (&u8, &u8)| a.abs_diff(*b) > tolerance;
    let differing = ours.iter().zip(reference).filter(|&pair| off(pair)).count();
    match ours.iter().zip(reference).position(off) {
        None => Ok(()),
        Some(at) => Err(format!(
            "{differing} bytes differ; first at byte {at}: ours {} vs ffmpeg {}",
            ours[at], reference[at]
        )),
    }
}

#[test]
fn decodes_every_fixture_like_ffmpeg() {
    let mut checked = Vec::new();
    let mut failures = Vec::new();
    let mut entries: Vec<PathBuf> =
        fs::read_dir(fixtures_dir()).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
        if Format::from_extension(extension).is_none() {
            continue; // references, script, readme
        }
        let wide_reference = path.with_file_name(format!("{name}.rgba64"));
        let (reference, wide) = if wide_reference.exists() {
            (fs::read(wide_reference).unwrap(), true)
        } else {
            (
                fs::read(path.with_file_name(format!("{name}.rgba"))).expect("reference pixels"),
                false,
            )
        };
        let result =
            our_pixels(&path, wide).and_then(|ours| compare(&ours, &reference, tolerance(&name)));
        if let Err(error) = result {
            failures.push(format!("{name}: {error}"));
        }
        // Alpha is lossless in every format, lossy WebP included.
        if !wide {
            let ours = our_pixels(&path, false).unwrap_or_default();
            let alpha = |p: &[u8]| p.iter().skip(3).step_by(4).copied().collect::<Vec<u8>>();
            if alpha(&ours) != alpha(&reference) {
                failures.push(format!("{name}: alpha differs"));
            }
        }
        checked.push(name);
    }
    assert!(checked.len() >= 27, "only found {checked:?}");
    assert!(
        failures.is_empty(),
        "{} of {} fixtures differ:\n{}",
        failures.len(),
        checked.len(),
        failures.join("\n")
    );
}

#[test]
fn headers_give_the_decoded_dimensions() {
    let mut checked = 0;
    for entry in fs::read_dir(fixtures_dir()).unwrap() {
        let path = entry.unwrap().path();
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or_default();
        let Some(format) = Format::from_extension(extension) else { continue };
        let bytes = fs::read(&path).unwrap();
        let image = decode_as(&bytes, format, &Limits::default()).unwrap();
        let expected = Some((image.width(), image.height()));
        assert_eq!(dimensions(&bytes, format), expected, "{}", path.display());
        checked += 1;
    }
    assert!(checked > 30, "only {checked} fixtures found");
}
