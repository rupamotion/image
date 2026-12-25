#![allow(dead_code)] // each target uses only part of this module

//! Shared by the fuzz targets.

use rupamotion_image::{Effort, EncodeOptions, Format, Image, Limits, decode_as, encode_with};

/// Small limits keep fuzzed headers from allocating much, and each run fast:
/// every encoder sees every accepted image.
pub fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_pixels = 1 << 16;
    limits.max_alloc_bytes = 1 << 22;
    limits
}

pub const FORMATS: [Format; 6] =
    [Format::Bmp, Format::Qoi, Format::Pnm, Format::Tga, Format::Png, Format::WebP];

/// The default effort for small images. Larger ones would take seconds with
/// it, so they get the fast one.
pub fn effort(image: &Image) -> Effort {
    if image.width() * image.height() > 1 << 12 { Effort::Fast } else { Effort::Default }
}

/// Any image a decoder accepts must survive every encoder unchanged. The fast
/// effort leaves more runs for the decoder; `encode` tries the others.
pub fn assert_round_trips(image: &Image) {
    let options = EncodeOptions::default().with_effort(Effort::Fast);
    for format in FORMATS {
        let encoded = encode_with(image, format, &options).expect("encoding an accepted image");
        let decoded =
            decode_as(&encoded, format, &Limits::UNLIMITED).expect("decoding our own output");
        let expected = image.to_pixel_format(decoded.pixel_format(), &Limits::UNLIMITED).unwrap();
        // Not `==`: some formats cannot hold the color profile.
        assert!(decoded.same_pixels(&expected), "{format:?} round trip changed pixels");
    }
}
