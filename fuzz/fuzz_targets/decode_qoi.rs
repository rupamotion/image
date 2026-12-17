#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use rupamotion_image::{Format, decode_as};

fuzz_target!(|data: &[u8]| {
    // Must never panic; accepted images must round trip.
    if let Ok(image) = decode_as(data, Format::Qoi, &common::limits()) {
        common::assert_round_trips(&image);
    }
});
