#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use rupamotion_image::{OptimizeOptions, decode, optimize};

fuzz_target!(|data: &[u8]| {
    let limits = common::limits();
    let Ok(original) = decode(data, &limits) else { return };
    // Accepted PNGs must optimize without error, never grow, and keep every pixel.
    let optimized =
        optimize(data, &OptimizeOptions::default(), &limits).expect("optimizing a valid PNG");
    assert!(optimized.len() <= data.len());
    let decoded = decode(&optimized, &limits).expect("decoding the optimized PNG");
    assert!(decoded.same_pixels(&original));

    // Lossy mode must stay valid and never exceed the lossless result's dimensions.
    let mut lossy_options = OptimizeOptions::default();
    lossy_options.quality = Some(data.first().map_or(80, |b| b % 101));
    let lossy = optimize(data, &lossy_options, &limits).expect("lossy optimizing a valid PNG");
    assert!(lossy.len() <= data.len());
    let decoded = decode(&lossy, &limits).expect("decoding the lossy PNG");
    assert_eq!((decoded.width(), decoded.height()), (original.width(), original.height()));
});
