#![no_main]

use libfuzzer_sys::fuzz_target;
use rupamotion_image_core::{Limits, PixelFormat};

const FORMATS: [PixelFormat; 4] = [
    PixelFormat::Gray8,
    PixelFormat::Rgba8,
    PixelFormat::Rgba16,
    PixelFormat::RgbaF32,
];

fuzz_target!(|input: (u32, u32, u8)| {
    let (width, height, format) = input;
    let format = FORMATS[usize::from(format) % FORMATS.len()];
    // Must never panic or overflow; any accepted size must respect the limits.
    if let Ok(len) = Limits::DEFAULT.buffer_len(width, height, format) {
        assert!(len as u64 <= Limits::DEFAULT.max_alloc_bytes);
    }
});
