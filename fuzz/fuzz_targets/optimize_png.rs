#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use rupamotion_image::{Format, OptimizeOptions, decode_as, detect_format, optimize};

fuzz_target!(|data: &[u8]| {
    let limits = common::limits();
    // `optimize` goes by the detected format, which decoders are less strict about.
    if detect_format(data) != Some(Format::Png) {
        return;
    }
    let Ok(original) = decode_as(data, Format::Png, &limits) else { return };
    // Not both on each input: optimizing is the slow part.
    let keep = data.len() % 2 == 1;
    // Accepted PNGs must optimize without error, never grow, and keep every pixel.
    let mut options =
        OptimizeOptions::default().with_keep_metadata(keep).with_effort(common::effort(&original));
    let optimized = optimize(data, &options, &limits).expect("optimizing a valid PNG");
    assert!(optimized.len() <= data.len());
    let decoded = decode_as(&optimized, Format::Png, &limits).expect("decoding the result");
    assert!(decoded.same_pixels(&original), "optimizing changed pixels");
    // Lossy mode never grows the file either and keeps the size of image.
    options.quality = Some(data.first().map_or(80, |b| b % 101));
    let lossy = optimize(data, &options, &limits).expect("lossy optimizing a valid PNG");
    assert!(lossy.len() <= data.len());
    let decoded = decode_as(&lossy, Format::Png, &limits).expect("decoding the lossy PNG");
    assert_eq!((decoded.width(), decoded.height()), (original.width(), original.height()));
});
