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
});
