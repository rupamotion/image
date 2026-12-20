#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use rupamotion_image::{EncodeOptions, Format, Limits, decode_as, encode_with};

fuzz_target!(|data: &[u8]| {
    // Must never panic; accepted images must round trip losslessly elsewhere
    // (lossless WebP among them) and encode as lossy WebP at the same size,
    // with every alpha value kept.
    let Ok(image) = decode_as(data, Format::WebP, &common::limits()) else { return };
    common::assert_round_trips(&image);
    let mut options = EncodeOptions::default();
    options.quality = Some(data.last().map_or(75, |b| b % 101));
    let webp = encode_with(&image, Format::WebP, &options).expect("encoding lossy WebP");
    let again = decode_as(&webp, Format::WebP, &Limits::UNLIMITED).expect("decoding our own WebP");
    assert_eq!((again.width(), again.height()), (image.width(), image.height()));
    let alpha = |i: &rupamotion_image::Image| {
        let rgba = i.to_pixel_format(rupamotion_image::PixelFormat::Rgba8, &Limits::UNLIMITED).unwrap();
        rgba.data().iter().skip(3).step_by(4).copied().collect::<Vec<u8>>()
    };
    assert_eq!(alpha(&again), alpha(&image), "lossy WebP changed alpha");
});
