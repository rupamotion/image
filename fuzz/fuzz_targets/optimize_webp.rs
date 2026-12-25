#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use rupamotion_image::{Format, OptimizeOptions, decode_as, detect_format, optimize};

fuzz_target!(|data: &[u8]| {
    let limits = common::limits();
    // `optimize` goes by the detected format, which decoders are less strict about.
    if detect_format(data) != Some(Format::WebP) {
        return;
    }
    let Ok(original) = decode_as(data, Format::WebP, &limits) else { return };
    // Not both on each input: optimizing is the slow part.
    let keep = data.len() % 2 == 1;
    // Without a quality, optimizing never grows the file and keeps every pixel.
    let mut options =
        OptimizeOptions::default().with_keep_metadata(keep).with_effort(common::effort(&original));
    let same = optimize(data, &options, &limits).expect("optimizing a valid WebP");
    assert!(same.len() <= data.len());
    let decoded = decode_as(&same, Format::WebP, &limits).expect("decoding the result");
    assert!(decoded.same_pixels(&original), "optimizing changed pixels");
    // With one, it never grows the file and keeps the size of image.
    options.quality = Some(data.last().map_or(80, |b| b % 101));
    let smaller = optimize(data, &options, &limits).expect("recompressing a valid WebP");
    assert!(smaller.len() <= data.len());
    let decoded = decode_as(&smaller, Format::WebP, &limits).expect("decoding the result");
    assert_eq!((decoded.width(), decoded.height()), (original.width(), original.height()));
});
