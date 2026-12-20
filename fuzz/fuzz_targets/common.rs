#![allow(dead_code)] // each target uses only part of this module

//! Shared by the fuzz targets.

use rupamotion_image::{Format, Image, Limits, decode_as, encode};

/// Small limits keep fuzzed headers from allocating much.
pub fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_pixels = 1 << 20;
    limits.max_alloc_bytes = 1 << 24;
    limits
}

pub const FORMATS: [Format; 6] =
    [Format::Bmp, Format::Qoi, Format::Pnm, Format::Tga, Format::Png, Format::WebP];

/// Any image a decoder accepts must survive every encoder unchanged.
pub fn assert_round_trips(image: &Image) {
    for format in FORMATS {
        let encoded = encode(image, format).expect("encoding an accepted image");
        let decoded =
            decode_as(&encoded, format, &Limits::UNLIMITED).expect("decoding our own output");
        let expected = image.to_pixel_format(decoded.pixel_format(), &Limits::UNLIMITED).unwrap();
        assert_eq!(decoded, expected, "{format:?} round trip changed pixels");
    }
}
