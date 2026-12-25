#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use rupamotion_image::{Format, decode, decode_as, detect_format, dimensions};

fuzz_target!(|data: &[u8]| {
    // Must never panic, on any format, and agree with the detected format's decoder.
    for format in common::FORMATS.into_iter().chain([Format::Jpeg]) {
        let _ = dimensions(data, format);
    }
    let limits = common::limits();
    let decoded = decode(data, &limits);
    match detect_format(data) {
        Some(format) => assert_eq!(decoded, decode_as(data, format, &limits)),
        None => assert!(decoded.is_err()),
    }
});
