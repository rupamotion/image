#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use rupamotion_image::{Format, Limits, decode_as, encode};

fuzz_target!(|data: &[u8]| {
    // Must never panic; accepted images must round trip losslessly elsewhere
    // and encode as JPEG again at the same size.
    let Ok(image) = decode_as(data, Format::Jpeg, &common::limits()) else { return };
    common::assert_round_trips(&image);
    let jpeg = encode(&image, Format::Jpeg).expect("encoding an accepted image as JPEG");
    let again = decode_as(&jpeg, Format::Jpeg, &Limits::UNLIMITED).expect("decoding our own JPEG");
    assert_eq!((again.width(), again.height()), (image.width(), image.height()));
});
