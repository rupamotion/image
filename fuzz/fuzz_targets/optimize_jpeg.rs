#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use rupamotion_image::{Format, OptimizeOptions, decode_as, detect_format, optimize};

fuzz_target!(|data: &[u8]| {
    let limits = common::limits();
    // `optimize` goes by the detected format, which decoders are less strict about.
    if detect_format(data) != Some(Format::Jpeg) {
        return;
    }
    let Ok(original) = decode_as(data, Format::Jpeg, &limits) else { return };
    // Not both on each input: optimizing is the slow part.
    let keep = data.len() % 2 == 1;
    // Lossless optimization never grows the file and keeps every pixel.
    let mut options =
        OptimizeOptions::default().with_keep_metadata(keep).with_effort(common::effort(&original));
    let lossless = optimize(data, &options, &limits).expect("optimizing a valid JPEG");
    assert!(lossless.len() <= data.len());
    let decoded = decode_as(&lossless, Format::Jpeg, &limits).expect("decoding the result");
    assert_eq!(decoded, original, "lossless optimization changed the image");
    // Lossy mode at any quality never grows it and keeps the size of image
    // (upright, so turned ones may swap width and height).
    options.quality = Some(data.last().map_or(80, |b| b % 101));
    let smaller = optimize(data, &options, &limits).expect("recompressing a valid JPEG");
    assert!(smaller.len() <= data.len());
    let decoded = decode_as(&smaller, Format::Jpeg, &limits).expect("decoding the result");
    assert_eq!((decoded.width(), decoded.height()), (original.width(), original.height()));
});
