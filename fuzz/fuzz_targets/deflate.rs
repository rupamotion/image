#![no_main]

use libfuzzer_sys::fuzz_target;
use rupamotion_image_png::deflate::{Level, deflate, zlib};

fuzz_target!(|input: (u8, &[u8])| {
    let (level, data) = input;
    let levels = [Level::Fast, Level::Default, Level::Max, Level::Best, Level::Exhaustive];
    let level = levels[usize::from(level) % levels.len()];
    // An independent decoder must get the exact input back.
    let raw = deflate(data, level).expect("deflate");
    assert_eq!(miniz_oxide::inflate::decompress_to_vec(&raw).expect("valid DEFLATE"), data);
    let wrapped = zlib(data, level).expect("zlib");
    assert_eq!(miniz_oxide::inflate::decompress_to_vec_zlib(&wrapped).expect("valid zlib"), data);
});
