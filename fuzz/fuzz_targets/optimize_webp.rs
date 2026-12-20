#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use rupamotion_image::{Format, OptimizeOptions, decode_as, optimize};

fuzz_target!(|data: &[u8]| {
    let limits = common::limits();
    let Ok(original) = decode_as(data, Format::WebP, &limits) else { return };
    // Without a quality, optimizing never grows the file and keeps every pixel.
    let same = optimize(data, &OptimizeOptions::default(), &limits).expect("optimizing a valid WebP");
    assert!(same.len() <= data.len());
    let decoded = decode_as(&same, Format::WebP, &limits).expect("decoding the result");
    assert!(decoded.same_pixels(&original), "optimizing changed pixels");
    // With one, it never grows the file and keeps the size of image.
    let mut options = OptimizeOptions::default();
    options.quality = Some(data.last().map_or(80, |b| b % 101));
    let smaller = optimize(data, &options, &limits).expect("recompressing a valid WebP");
    assert!(smaller.len() <= data.len());
    let decoded = decode_as(&smaller, Format::WebP, &limits).expect("decoding the result");
    assert_eq!((decoded.width(), decoded.height()), (original.width(), original.height()));
});
