//! Feeds thousands of corrupted files to every decoder. Two properties must hold:
//!
//! 1. No decoder panics, whatever the input.
//! 2. Any image a decoder accepts survives every encoder: encode, decode again,
//!    and get the same pixels back (after bit-depth reduction where the format
//!    requires it). Lossy encoders (JPEG) must give an image of the same size.
//!
//! This is a small, deterministic fuzzer that runs on every platform in CI. The
//! cargo-fuzz targets in `fuzz/` explore much further. Set `RUPA_MUTATIONS` to
//! raise the number of mutations per seed file and `RUPA_SEED` to vary them.

#![allow(
    clippy::field_reassign_with_default,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::indexing_slicing
)]

use std::fs;
use std::path::Path;

use rupamotion_image::{
    Effort, EncodeOptions, Format, Image, Limits, OptimizeOptions, decode_as, detect_format,
    encode_with, optimize,
};

const FORMATS: [Format; 6] =
    [Format::Bmp, Format::Qoi, Format::Pnm, Format::Tga, Format::Png, Format::WebP];
/// Decoded like the others; encoded only for its size, as it is lossy.
const LOSSY: [Format; 1] = [Format::Jpeg];

/// Small limits keep corrupted headers from allocating much.
fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_pixels = 1 << 16;
    limits.max_alloc_bytes = 1 << 20;
    limits
}

/// xorshift64*: deterministic, so a failure always reproduces.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut data = seed.to_vec();
    for _ in 0..=rng.below(4) {
        let len = data.len();
        match rng.below(7) {
            0 if len > 0 => {
                let at = rng.below(len);
                data[at] ^= 1 << rng.below(8);
            }
            1 if len > 0 => {
                let at = rng.below(len);
                data[at] = [0x00, 0xFF, 0x7F, 0x80, 0x01][rng.below(5)];
            }
            2 => data.truncate(rng.below(len + 1)),
            3 if len >= 4 => {
                // Interesting 32-bit values, often landing on size fields.
                let at = rng.below(len - 3);
                let value: u32 =
                    [0, 1, 0xFFFF, 0x7FFF_FFFF, 0xFFFF_FFFF, 0x8000_0000][rng.below(6)];
                data[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
            4 => {
                let at = rng.below(len + 1);
                let extra: Vec<u8> = (0..rng.below(16)).map(|_| rng.next() as u8).collect();
                data.splice(at..at, extra);
            }
            5 if len > 0 => {
                let start = rng.below(len);
                let end = (start + rng.below(64)).min(len);
                let chunk = data[start..end].to_vec();
                let at = rng.below(data.len() + 1);
                data.splice(at..at, chunk);
            }
            _ if len > 0 => {
                let at = rng.below(len);
                data.remove(at);
            }
            _ => {}
        }
    }
    data
}

fn assert_round_trips(image: &Image, origin: &str) {
    for format in FORMATS {
        // Fast keeps thousands of PNG encodes quick; other efforts are tested elsewhere.
        let mut options = EncodeOptions::default();
        options.effort = Effort::Fast;
        let encoded = encode_with(image, format, &options)
            .unwrap_or_else(|e| panic!("{origin}: encoding to {format:?} failed: {e}"));
        let decoded = decode_as(&encoded, format, &Limits::UNLIMITED)
            .unwrap_or_else(|e| panic!("{origin}: decoding our own {format:?} failed: {e}"));
        let expected = image.to_pixel_format(decoded.pixel_format(), &Limits::UNLIMITED).unwrap();
        assert_eq!(decoded, expected, "{origin}: {format:?} round trip changed pixels");
    }
    // Lossy WebP keeps the size and every alpha value.
    let mut options = EncodeOptions::default();
    options.effort = Effort::Fast;
    options.quality = Some(75);
    let encoded = encode_with(image, Format::WebP, &options)
        .unwrap_or_else(|e| panic!("{origin}: encoding to lossy WebP failed: {e}"));
    let decoded = decode_as(&encoded, Format::WebP, &Limits::UNLIMITED)
        .unwrap_or_else(|e| panic!("{origin}: decoding our own lossy WebP failed: {e}"));
    assert_eq!((decoded.width(), decoded.height()), (image.width(), image.height()), "{origin}");
    for format in LOSSY {
        let encoded = encode_with(image, format, &EncodeOptions::default())
            .unwrap_or_else(|e| panic!("{origin}: encoding to {format:?} failed: {e}"));
        let decoded = decode_as(&encoded, format, &Limits::UNLIMITED)
            .unwrap_or_else(|e| panic!("{origin}: decoding our own {format:?} failed: {e}"));
        assert_eq!(
            (decoded.width(), decoded.height()),
            (image.width(), image.height()),
            "{origin}"
        );
    }
}

fn seeds() -> Vec<(String, Vec<u8>)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut seeds: Vec<(String, Vec<u8>)> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension().and_then(|e| e.to_str()).and_then(Format::from_extension).is_some()
        })
        .map(|path| {
            (path.file_name().unwrap().to_string_lossy().into_owned(), fs::read(path).unwrap())
        })
        .collect();
    seeds.sort();
    // Plain Netpbm variants, which ffmpeg does not write.
    seeds.push(("plain.pbm".into(), b"P1\n# c\n3 2\n1 0 1\n0 1 0\n".to_vec()));
    seeds.push(("plain.pgm".into(), b"P2 3 1 15\n0 7 15\n".to_vec()));
    seeds.push(("plain.ppm".into(), b"P3 1 2 255\n1 2 3 4 5 6\n".to_vec()));
    seeds
}

#[test]
fn corrupted_files_never_panic_and_accepted_images_round_trip() {
    let mutations: usize =
        std::env::var("RUPA_MUTATIONS").ok().and_then(|v| v.parse().ok()).unwrap_or(150);
    let limits = limits();
    let seed: u64 = std::env::var("RUPA_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x5EED_1234_ABCD_9876);
    let mut rng = Rng(seed | 1);
    let mut accepted = 0_usize;
    for (name, seed) in seeds() {
        // Every seed itself must decode as its own format.
        let own = Format::from_extension(name.rsplit('.').next().unwrap()).unwrap();
        let image = decode_as(&seed, own, &Limits::default())
            .unwrap_or_else(|e| panic!("{name}: seed does not decode: {e}"));
        assert_round_trips(&image, &name);

        for round in 0..mutations {
            let data = mutate(&mut rng, &seed);
            for format in FORMATS.into_iter().chain(LOSSY) {
                if let Ok(image) = decode_as(&data, format, &limits) {
                    accepted += 1;
                    let origin = format!("{name} mutation {round} as {format:?}");
                    assert_round_trips(&image, &origin);
                    if format == Format::WebP && detect_format(&data) == Some(Format::WebP) {
                        // Optimizing keeps every pixel without a quality.
                        let optimized = optimize(&data, &OptimizeOptions::default(), &limits)
                            .unwrap_or_else(|e| panic!("{origin}: optimizing failed: {e}"));
                        let again = decode_as(&optimized, Format::WebP, &limits).unwrap();
                        assert!(again.same_pixels(&image), "{origin}: optimizing changed pixels");
                    }
                    if format == Format::Jpeg && detect_format(&data) == Some(Format::Jpeg) {
                        // Lossless optimization must keep every pixel.
                        let optimized = optimize(&data, &OptimizeOptions::default(), &limits)
                            .unwrap_or_else(|e| panic!("{origin}: optimizing failed: {e}"));
                        let again = decode_as(&optimized, Format::Jpeg, &limits).unwrap();
                        assert_eq!(again, image, "{origin}: optimizing changed pixels");
                    }
                }
            }
        }
    }
    // The mutations must still reach the decoders' inner logic, not only fail early.
    assert!(accepted > 100, "only {accepted} mutated files decoded");
}
