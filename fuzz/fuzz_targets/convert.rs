#![no_main]

mod common;

use libfuzzer_sys::fuzz_target;
use rupamotion_image::{ConvertOptions, Format, Limits, convert_with, decode, decode_as};

fuzz_target!(|input: (u8, Option<u8>, &[u8])| {
    let (to, quality, data) = input;
    const TARGETS: [Format; 7] = [
        Format::Bmp,
        Format::Qoi,
        Format::Pnm,
        Format::Tga,
        Format::Png,
        Format::Jpeg,
        Format::WebP,
    ];
    let to = TARGETS[usize::from(to) % TARGETS.len()];
    let limits = common::limits();
    let mut options = ConvertOptions::default();
    options.quality = quality.map(|q| q % 101);
    // What decodes also converts, to the format asked for and the same size of
    // image; nothing else does.
    let Ok(original) = decode(data, &limits) else {
        assert!(convert_with(data, to, &options, &limits).is_err());
        return;
    };
    options.effort = common::effort(&original);
    let converted =
        convert_with(data, to, &options, &limits).expect("converting an accepted image");
    let decoded = decode_as(&converted, to, &Limits::UNLIMITED).expect("decoding the result");
    assert_eq!((decoded.width(), decoded.height()), (original.width(), original.height()));
});
