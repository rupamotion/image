#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use rupamotion_image::{
    Effort, EncodeOptions, Format, Image, Limits, PixelFormat, decode_as, encode_with,
};

const PIXELS: [PixelFormat; 10] = [
    PixelFormat::Gray8,
    PixelFormat::GrayAlpha8,
    PixelFormat::Rgb8,
    PixelFormat::Rgba8,
    PixelFormat::Gray16,
    PixelFormat::GrayAlpha16,
    PixelFormat::Rgb16,
    PixelFormat::Rgba16,
    PixelFormat::RgbF32,
    PixelFormat::RgbaF32,
];

fuzz_target!(|input: (u8, u8, u8, u8, Option<u8>, &[u8])| {
    let (width, height, pixels, effort, quality, data) = input;
    let pixels = PIXELS[usize::from(pixels) % PIXELS.len()];
    let effort = [Effort::Fast, Effort::Default, Effort::Max][usize::from(effort) % 3];
    // The higher efforts are slow, so they get smaller images.
    let most = match effort {
        Effort::Fast => 255,
        Effort::Default => 47,
        _ => 15,
    };
    let side = |v: u8| u32::from(v.min(most)) + 1;
    let (width, height) = (side(width), side(height));
    // The given bytes over and over, so that short inputs make whole images.
    let len = (width * height) as usize * usize::from(pixels.bytes_per_pixel());
    let bytes = if data.is_empty() { &[0] } else { data };
    let buffer = bytes.iter().copied().cycle().take(len).collect();
    let image = Image::from_raw(width, height, pixels, buffer, &Limits::DEFAULT).unwrap();
    let mut options = EncodeOptions::default().with_effort(effort);
    options.quality = quality.map(|q| q % 101);
    for format in common::FORMATS.into_iter().chain([Format::Jpeg]) {
        let encoded = encode_with(&image, format, &options).expect("encoding any image");
        let decoded = decode_as(&encoded, format, &Limits::DEFAULT).expect("decoding our output");
        assert_eq!((decoded.width(), decoded.height()), (width, height), "{format:?}");
        let lossy = match format {
            Format::Jpeg => true,
            Format::Png | Format::WebP => options.quality.is_some(),
            _ => false,
        };
        if !lossy {
            let expected = image.to_pixel_format(decoded.pixel_format(), &Limits::DEFAULT).unwrap();
            assert!(decoded.same_pixels(&expected), "{format:?} round trip changed pixels");
        }
    }
});
