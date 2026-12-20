//! Encodes images with every encoder, decodes the files with ffmpeg, and checks
//! that ffmpeg sees exactly our pixels. Needs ffmpeg on PATH, so it is ignored
//! by default: `cargo test -p rupamotion-image --test interop -- --ignored`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation
)]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

use rupamotion_image::{
    EncodeOptions, Format, Image, Limits, PixelFormat, decode, encode, encode_with,
};

fn image(format: PixelFormat, width: u32, height: u32) -> Image {
    let channels = usize::from(format.bytes_per_pixel());
    let data = (0..(width * height) as usize * channels)
        .map(|i| {
            let (pixel, channel) = (i / channels, i % channels);
            let (x, y) = (pixel % width as usize, pixel / width as usize);
            // Flat stretches (runs), gradients and an alpha ramp.
            match channel {
                3 if format == PixelFormat::Rgba8 => (255 - x * 7 - y * 3) as u8,
                1 if format == PixelFormat::GrayAlpha8 => (255 - x * 9) as u8,
                _ if x < width as usize / 3 => 40,
                _ => (x * 5 + y * 31 + channel * 60) as u8,
            }
        })
        .collect();
    Image::from_raw(width, height, format, data, &Limits::default()).unwrap()
}

/// The extension ffmpeg needs to pick the right demuxer for our output.
fn extension(format: Format, encoded: &[u8]) -> &'static str {
    match (format, encoded) {
        (Format::Pnm, [b'P', b'5', ..]) => "pgm",
        (Format::Pnm, [b'P', b'6', ..]) => "ppm",
        (Format::Pnm, _) => "pam",
        (Format::Bmp, _) => "bmp",
        (Format::Qoi, _) => "qoi",
        (Format::Png, _) => "png",
        (Format::WebP, _) => "webp",
        _ => "tga",
    }
}

fn ffmpeg_rgba(path: &PathBuf, wide: bool) -> Vec<u8> {
    let pix_fmt = if wide { "rgba64le" } else { "rgba" };
    let output = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", pix_fmt, "-"])
        .output()
        .expect("ffmpeg must be installed to run this test");
    assert!(output.status.success(), "ffmpeg failed: {}", String::from_utf8_lossy(&output.stderr));
    output.stdout
}

#[test]
#[ignore = "needs ffmpeg"]
fn ffmpeg_reads_our_files_exactly() {
    let dir = std::env::temp_dir().join(format!("rupa-image-interop-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let cases = [
        (PixelFormat::Rgba8, 7, 5),
        (PixelFormat::Rgb8, 300, 3),
        (PixelFormat::Gray8, 9, 4),
        (PixelFormat::GrayAlpha8, 6, 2),
    ];
    let mut failures = Vec::new();
    for (pixel_format, width, height) in cases {
        let source = image(pixel_format, width, height);
        let expected = source.to_pixel_format(PixelFormat::Rgba8, &Limits::default()).unwrap();
        for format in
            [Format::Bmp, Format::Qoi, Format::Pnm, Format::Tga, Format::Png, Format::WebP]
        {
            let encoded = encode(&source, format).unwrap();
            let path = dir
                .join(format!("{pixel_format:?}-{width}x{height}.{}", extension(format, &encoded)));
            fs::write(&path, &encoded).unwrap();
            if ffmpeg_rgba(&path, false) != expected.data() {
                failures.push(path.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
    }

    // 16-bit survives in Netpbm.
    let wide: Vec<u8> =
        (0..5 * 3 * 3).flat_map(|i: u32| ((i * 4099) as u16).to_ne_bytes()).collect();
    let source = Image::from_raw(5, 3, PixelFormat::Rgb16, wide, &Limits::default()).unwrap();
    let expected: Vec<u8> = source
        .to_pixel_format(PixelFormat::Rgba16, &Limits::default())
        .unwrap()
        .data()
        .as_chunks::<2>()
        .0
        .iter()
        .flat_map(|s| u16::from_ne_bytes(*s).to_le_bytes())
        .collect();
    for (name, format) in [("rgb16.ppm", Format::Pnm), ("rgb16.png", Format::Png)] {
        let path = dir.join(name);
        fs::write(&path, encode(&source, format).unwrap()).unwrap();
        if ffmpeg_rgba(&path, true) != expected {
            failures.push(String::from(name));
        }
    }

    // Lossy PNG: ffmpeg must see exactly the pixels we decode.
    let grain: Vec<u8> = (0_u32..96 * 64 * 4)
        .map(|i| {
            let (pixel, channel) = (i / 4, i % 4);
            let (x, y) = (pixel % 96, pixel / 96);
            let noise = (pixel.wrapping_mul(2_654_435_761) >> (24 + channel)) % 16;
            if channel == 3 { (255 - x) as u8 } else { (x * 2 + y * channel + noise) as u8 }
        })
        .collect();
    let source = Image::from_raw(96, 64, PixelFormat::Rgba8, grain, &Limits::default()).unwrap();
    let mut options = EncodeOptions::default();
    options.quality = Some(50);
    let lossy = encode_with(&source, Format::Png, &options).unwrap();
    let ours = decode(&lossy, &Limits::default())
        .unwrap()
        .to_pixel_format(PixelFormat::Rgba8, &Limits::default())
        .unwrap();
    let path = dir.join("lossy.png");
    fs::write(&path, &lossy).unwrap();
    if ffmpeg_rgba(&path, false) != ours.data() {
        failures.push(String::from("lossy.png"));
    }

    let _ = fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "ffmpeg decodes these differently: {failures:?}");
}

/// Smooth gradients, as in photographs: the content JPEG is made for.
fn smooth(format: PixelFormat, width: u32, height: u32) -> Image {
    let channels = usize::from(format.bytes_per_pixel());
    let data = (0..(width * height) as usize * channels)
        .map(|i| {
            let (pixel, channel) = (i / channels, i % channels);
            let (x, y) = (pixel % width as usize, pixel / width as usize);
            let (w, h) = (width as usize, height as usize);
            match channel {
                0 => (x * 200 / w + 20) as u8,
                1 => (y * 180 / h + 30) as u8,
                2 => ((x + y) * 120 / (w + h) + 60) as u8,
                _ => 255,
            }
        })
        .collect();
    Image::from_raw(width, height, format, data, &Limits::default()).unwrap()
}

/// Peak signal-to-noise ratio of two RGBA buffers, alpha ignored.
#[allow(clippy::cast_precision_loss)]
fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let squares: f64 = a
        .iter()
        .zip(b)
        .enumerate()
        .filter(|(i, _)| i % 4 != 3)
        .map(|(_, (&x, &y))| (f64::from(x) - f64::from(y)).powi(2))
        .sum();
    let mse = squares / (a.len() * 3 / 4).max(1) as f64;
    10.0 * (255.0 * 255.0 / mse.max(1e-9)).log10()
}

#[test]
#[ignore = "needs ffmpeg"]
fn ffmpeg_reads_our_jpegs() {
    let dir = std::env::temp_dir().join(format!("rupa-image-jpeg-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let mut failures = Vec::new();
    // Odd sizes, with enough rows that the gradients stay smooth.
    for (pixel_format, width, height) in [
        (PixelFormat::Rgb8, 301, 37),
        (PixelFormat::Rgba8, 23, 19),
        (PixelFormat::Gray8, 33, 17),
        (PixelFormat::Rgb8, 64, 48),
    ] {
        let source = smooth(pixel_format, width, height);
        let jpeg = encode(&source, Format::Jpeg).unwrap();
        let path = dir.join(format!("{pixel_format:?}-{width}x{height}.jpg"));
        fs::write(&path, &jpeg).unwrap();
        let ours = decode(&jpeg, &Limits::default())
            .unwrap()
            .to_pixel_format(PixelFormat::Rgba8, &Limits::default())
            .unwrap();
        let theirs = ffmpeg_rgba(&path, false);
        // ffmpeg places subsampled chroma half a chroma pixel off from JFIF,
        // so decodes of color images differ a little; gray ones should not.
        let floor = if pixel_format == PixelFormat::Gray8 { 50.0 } else { 35.0 };
        if theirs.len() != ours.data().len() || psnr(&theirs, ours.data()) < floor {
            failures.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    let _ = fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "ffmpeg decodes these differently: {failures:?}");
}

#[test]
#[ignore = "needs ffmpeg"]
fn ffmpeg_reads_our_lossy_webp() {
    let dir = std::env::temp_dir().join(format!("rupa-image-webp-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let mut failures = Vec::new();
    for (pixel_format, width, height) in [
        (PixelFormat::Rgb8, 301, 37),
        (PixelFormat::Rgba8, 23, 19),
        (PixelFormat::Gray8, 33, 17),
        (PixelFormat::Rgb8, 64, 48),
    ] {
        let source = smooth(pixel_format, width, height);
        let mut options = rupamotion_image::EncodeOptions::default();
        options.quality = Some(90);
        let webp = rupamotion_image::encode_with(&source, Format::WebP, &options).unwrap();
        let path = dir.join(format!("{pixel_format:?}-{width}x{height}.webp"));
        fs::write(&path, &webp).unwrap();
        let ours = decode(&webp, &Limits::default())
            .unwrap()
            .to_pixel_format(PixelFormat::Rgba8, &Limits::default())
            .unwrap();
        let theirs = ffmpeg_rgba(&path, false);
        // ffmpeg repeats chroma where WebP decoders interpolate it, so color
        // decodes differ a little.
        if theirs.len() != ours.data().len() || psnr(&theirs, ours.data()) < 35.0 {
            failures.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    let _ = fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "ffmpeg decodes these differently: {failures:?}");
}
