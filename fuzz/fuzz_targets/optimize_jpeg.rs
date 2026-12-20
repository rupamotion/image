#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use rupamotion_image::{Format, OptimizeOptions, decode_as, optimize};

fuzz_target!(|data: &[u8]| {
    let limits = common::limits();
    let Ok(original) = decode_as(data, Format::Jpeg, &limits) else { return };
    // Lossless optimization never grows the file and keeps every pixel.
    let lossless =
        optimize(data, &OptimizeOptions::default(), &limits).expect("optimizing a valid JPEG");
    assert!(lossless.len() <= data.len());
    let decoded = decode_as(&lossless, Format::Jpeg, &limits).expect("decoding the result");
    assert_eq!(decoded, original, "lossless optimization changed pixels");
    // Lossy mode at any quality never grows it and keeps the size of image
    // (upright, so turned ones may swap width and height).
    let mut options = OptimizeOptions::default();
    options.quality = Some(data.last().map_or(80, |b| b % 101));
    let smaller = optimize(data, &options, &limits).expect("recompressing a valid JPEG");
    assert!(smaller.len() <= data.len());
    let decoded = decode_as(&smaller, Format::Jpeg, &limits).expect("decoding the result");
    assert_eq!((decoded.width(), decoded.height()), (original.width(), original.height()));
});
