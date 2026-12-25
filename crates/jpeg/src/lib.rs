//! JPEG encoder, with decoding through the well-tested `zune-jpeg` crate.
//!
//! Everything that decides output size and quality is written in-house: the
//! color transform and chroma subsampling, the DCT, quantization tables of
//! our own with trellis quantization, Huffman tables made for each image, and
//! progressive scans where they are smaller.

#![allow(
    clippy::arithmetic_side_effects,
    reason = "sample and coefficient arithmetic on values bounded by the image size and 8-bit samples"
)]

mod coefficients;
mod dct;
mod decode;
mod encode;
mod entropy;
mod frame;
mod huffman;
mod markers;
mod optimize;
mod progressive;
mod quant;
mod trellis;
#[cfg(test)]
mod tuning;

pub use decode::decode;
pub use encode::{DEFAULT_QUALITY, Options, encode};
pub use optimize::{optimize, optimize_lossless};

use rupamotion_image_core::{Decoder, Encoder, Format, Image, Limits, Result};

/// The JPEG codec.
#[derive(Debug, Clone, Copy, Default)]
pub struct Jpeg;

impl Decoder for Jpeg {
    fn format(&self) -> Format {
        Format::Jpeg
    }

    fn decode(&self, bytes: &[u8], limits: &Limits) -> Result<Image> {
        decode(bytes, limits)
    }
}

impl Encoder for Jpeg {
    type Options = Options;

    fn format(&self) -> Format {
        Format::Jpeg
    }

    fn encode(&self, image: &Image, options: &Options) -> Result<Vec<u8>> {
        encode(image, options)
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]
mod tests {
    use super::{Options, decode, encode, optimize, optimize_lossless};
    use crate::markers::{Layout, write_exif, write_icc, write_segment};
    use rupamotion_image_core::{Effort, Error, Image, Limits, PixelFormat};

    /// A photograph-like test image: smooth gradients with an edge and grain.
    fn photo(width: u32, height: u32) -> Image {
        let mut data = Vec::new();
        let mut seed = 12_345_u32;
        for y in 0..height {
            for x in 0..width {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let grain = ((seed >> 24) % 9) as i32 - 4;
                let edge = if x * 3 > width { 60 } else { 0 };
                let r = (x * 200 / width) as i32 + edge + grain;
                let g = (y * 180 / height) as i32 + grain;
                let b = ((x + y) * 90 / (width + height)) as i32 + 100 - edge / 2 + grain;
                data.extend([r, g, b].map(|v| v.clamp(0, 255) as u8));
            }
        }
        Image::from_raw(width, height, PixelFormat::Rgb8, data, &Limits::default()).unwrap()
    }

    fn psnr(a: &Image, b: &Image) -> f64 {
        let [a, b] =
            [a, b].map(|i| i.to_pixel_format(PixelFormat::Rgb8, &Limits::default()).unwrap());
        let mse = a
            .data()
            .iter()
            .zip(b.data())
            .map(|(&x, &y)| (f64::from(x) - f64::from(y)).powi(2))
            .sum::<f64>()
            / a.data().len() as f64;
        10.0 * (255.0_f64 * 255.0 / mse.max(1e-9)).log10()
    }

    #[test]
    fn round_trips_color_at_odd_sizes() {
        for (w, h) in [(1, 1), (7, 3), (17, 16), (37, 23), (64, 48)] {
            let image = photo(w, h);
            let jpeg = encode(&image, &Options::with_quality(90)).unwrap();
            let back = decode(&jpeg, &Limits::default()).unwrap();
            assert_eq!((back.width(), back.height()), (w, h));
            // Half-resolution chroma blurs color edges, which weigh most in tiny images.
            let floor = if w * h < 100 { 24.0 } else { 34.0 };
            assert!(psnr(&image, &back) > floor, "{w}×{h}: {:.1} dB", psnr(&image, &back));
        }
    }

    #[test]
    fn higher_quality_is_larger_and_closer() {
        let image = photo(96, 64);
        let sizes: Vec<(usize, f64)> = [30, 60, 80, 95]
            .iter()
            .map(|&q| {
                let jpeg = encode(&image, &Options::with_quality(q)).unwrap();
                (jpeg.len(), psnr(&image, &decode(&jpeg, &Limits::default()).unwrap()))
            })
            .collect();
        for pair in sizes.windows(2) {
            assert!(pair[0].0 < pair[1].0 && pair[0].1 < pair[1].1, "{sizes:?}");
        }
    }

    #[test]
    fn stores_gray_as_one_component_and_blends_alpha_over_white() {
        let gray: Vec<u8> = (0..40 * 30).map(|i| (i % 251) as u8).collect();
        let image = Image::from_raw(40, 30, PixelFormat::Gray8, gray, &Limits::default()).unwrap();
        let jpeg = encode(&image, &Options::default()).unwrap();
        let back = decode(&jpeg, &Limits::default()).unwrap();
        assert_eq!(back.pixel_format(), PixelFormat::Gray8);

        // Fully transparent black becomes white; 16-bit samples are read too.
        let rgba16: Vec<u8> =
            [0_u16, 0, 0, 0].iter().cycle().take(8 * 8 * 4).flat_map(|v| v.to_ne_bytes()).collect();
        let clear = Image::from_raw(8, 8, PixelFormat::Rgba16, rgba16, &Limits::default()).unwrap();
        let back =
            decode(&encode(&clear, &Options::default()).unwrap(), &Limits::default()).unwrap();
        assert!(back.data().iter().all(|&v| v >= 250), "{:?}", &back.data()[..8]);
    }

    /// A little-endian TIFF structure with only orientation `orientation`,
    /// and `extra` bytes after it.
    fn tiff(orientation: u8, extra: usize) -> Vec<u8> {
        let mut t = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
        t.extend([orientation, 0, 0, 0, 0, 0, 0, 0]);
        t.extend(std::iter::repeat_n(b'G', extra));
        t
    }

    /// A stand-in for an ICC profile of the given color space.
    fn profile(space: [u8; 4]) -> Vec<u8> {
        let mut icc: Vec<u8> = (0..400_u32).map(|i| (i % 253) as u8).collect();
        icc[16..20].copy_from_slice(&space);
        icc[36..40].copy_from_slice(b"acsp");
        icc
    }

    /// `jpeg` with `write` adding segments right after SOI.
    fn with_segments(jpeg: &[u8], write: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
        let mut file = jpeg[..2].to_vec();
        write(&mut file);
        file.extend_from_slice(&jpeg[2..]);
        file
    }

    fn fixture(name: &str) -> Vec<u8> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/");
        std::fs::read(format!("{dir}{name}")).unwrap()
    }

    fn contains(file: &[u8], needle: &[u8]) -> bool {
        file.windows(needle.len()).any(|w| w == needle)
    }

    fn keeping(quality: u8) -> Options {
        Options { keep_metadata: true, ..Options::with_quality(quality) }
    }

    /// A quantization table of ones, a frame header, and Huffman tables whose
    /// only code, "0", means a DC difference of zero or an end of block.
    fn trivial_header(sof: u8, side: u16, components: &[(u8, u8)]) -> Vec<u8> {
        let mut f = vec![0xFF, 0xD8];
        write_segment(&mut f, 0xDB, &[&[0][..], &[1; 64]].concat()).unwrap();
        let [hi, lo] = side.to_be_bytes();
        let mut frame = vec![8, hi, lo, hi, lo, components.len() as u8];
        frame.extend(components.iter().flat_map(|&(id, factors)| [id, factors, 0]));
        write_segment(&mut f, sof, &frame).unwrap();
        for class in [0, 0x10] {
            let mut table = vec![class, 1];
            table.extend([0; 16]);
            write_segment(&mut f, 0xC4, &table).unwrap();
        }
        f
    }

    fn sos(f: &mut Vec<u8>, id: u8, start: u8, end: u8) {
        write_segment(f, 0xDA, &[1, id, 0, start, end, 0]).unwrap();
    }

    /// The component count of each scan of `file`.
    fn scans(file: &[u8]) -> Vec<u8> {
        file.windows(5).filter(|w| w[..3] == [0xFF, 0xDA, 0]).map(|w| w[4]).collect()
    }

    #[test]
    fn optimizing_keeps_the_profile_turns_upright_and_never_grows() {
        let image = photo(48, 32);
        let jpeg = encode(&image, &Options::with_quality(95)).unwrap();
        // Add a profile and an orientation of 6 (turn clockwise to view).
        let icc = profile(*b"RGB ");
        let file = with_segments(&jpeg, |f| {
            write_exif(f, &tiff(6, 0)).unwrap();
            write_icc(f, &icc).unwrap();
        });
        let smaller = optimize(&file, &Options::with_quality(60), &Limits::default()).unwrap();
        assert!(smaller.len() < file.len());
        let layout = Layout::read(&smaller);
        assert_eq!(layout.icc().as_deref(), Some(&icc[..]));
        assert_eq!(layout.metadata(true).exif, None);
        let upright = decode(&smaller, &Limits::default()).unwrap();
        assert_eq!((upright.width(), upright.height()), (32, 48));
        assert_eq!(upright.color_profile(), Some(&icc[..]));
        // Keeping metadata keeps Exif, with the orientation reset.
        let kept = optimize(&file, &keeping(60), &Limits::default()).unwrap();
        assert!(Layout::read(&kept).metadata(true).exif.is_some());
        assert_eq!(Layout::read(&kept).orientation(), 1);
        assert_eq!(decode(&kept, &Limits::default()).unwrap().width(), 32);
        // At a higher quality than the source, the source is returned.
        let small = encode(&image, &Options::with_quality(40)).unwrap();
        assert_eq!(
            optimize(&small, &Options::with_quality(95), &Limits::default()).unwrap(),
            small
        );
    }

    #[test]
    fn refuses_a_flood_of_empty_scans() {
        let mut bomb = trivial_header(0xC2, 256, &[(1, 0x11)]);
        for _ in 0..200 {
            sos(&mut bomb, 1, 1, 63);
        }
        bomb.extend([0xFF, 0xD9]);
        let read = |f: &[u8]| crate::coefficients::read(f, &Limits::default()).map(|_| ());
        assert_eq!(read(&bomb), Err(Error::Malformed { reason: "JPEG scan without data" }));
        // With data, the number of scans is what stops it.
        let mut many = trivial_header(0xC2, 8, &[(1, 0x11)]);
        for _ in 0..101 {
            sos(&mut many, 1, 1, 63);
            many.push(0x7F);
        }
        many.extend([0xFF, 0xD9]);
        assert_eq!(read(&many), Err(Error::Malformed { reason: "JPEG has too many scans" }));
        // One scan may not run far past its data either.
        let mut short = trivial_header(0xC0, 256, &[(1, 0x11)]);
        sos(&mut short, 1, 0, 63);
        short.extend([0, 0xFF, 0xD9]);
        assert_eq!(read(&short), Err(Error::Truncated));
    }

    #[test]
    fn bounds_the_work_of_scans_with_long_runs() {
        // An AC code for a run of 16 384 blocks: a few bytes cover the image.
        let mut file = trivial_header(0xC2, 2048, &[(1, 0x11)]);
        let mut table = vec![0x10, 1];
        table.extend([0; 15]);
        table.push(0xE0);
        write_segment(&mut file, 0xC4, &table).unwrap();
        for _ in 0..90 {
            sos(&mut file, 1, 1, 63);
            // Four runs of code 0 and 14 zero bits, then padding.
            file.extend([0; 8]);
        }
        file.extend([0xFF, 0xD9]);
        assert_eq!(
            crate::coefficients::read(&file, &Limits::default()).map(|_| ()),
            Err(Error::Malformed { reason: "JPEG has too many scans" })
        );
    }

    #[test]
    fn strips_metadata_even_when_the_image_cannot_shrink() {
        let limits = Limits::default();
        let options = Options::default();
        let best = optimize_lossless(&encode(&photo(64, 48), &options).unwrap(), &options, &limits)
            .unwrap();
        // A DC value beyond 8 bits keeps the coefficients from being coded again.
        let mut odd = trivial_header(0xC0, 8, &[(1, 0x11)]);
        let mut table = vec![0, 1];
        table.extend([0; 15]);
        table.push(11);
        write_segment(&mut odd, 0xC4, &table).unwrap();
        sos(&mut odd, 1, 0, 63);
        // Code 0, eleven bits for +1500, code 0: 0 10111011100 0, then padding.
        odd.extend([0b0101_1101, 0b1100_0111, 0xFF, 0xD9]);
        for (name, jpeg) in [("already small", best), ("out of range", odd)] {
            assert_eq!(optimize_lossless(&jpeg, &options, &limits).unwrap(), jpeg, "{name}");
            let icc = if name == "out of range" { profile(*b"GRAY") } else { profile(*b"RGB ") };
            let file = with_segments(&jpeg, |f| {
                write_exif(f, &tiff(6, 300)).unwrap();
                write_icc(f, &icc).unwrap();
                write_segment(f, 0xE1, b"http://ns.adobe.com/xap/1.0/\0<secret/>").unwrap();
                write_segment(f, 0xED, b"Photoshop secret").unwrap();
                write_segment(f, 0xFE, b"secret").unwrap();
            });
            // A second comment right before the scan, and one at the end.
            let mut file = file;
            let at = file.windows(3).position(|w| w == [0xFF, 0xDA, 0]).unwrap();
            file.splice(at..at, *b"\xFF\xFE\0\x08secret");
            let end = file.len() - 2;
            file.splice(end..end, *b"\xFF\xFE\0\x08secret");
            for out in [
                optimize_lossless(&file, &options, &limits).unwrap(),
                optimize(&file, &Options::with_quality(100), &limits).unwrap(),
            ] {
                assert!(!contains(&out, b"secret") && !contains(&out, b"GGGG"), "{name}");
                assert!(out.len() < file.len());
                assert_eq!(Layout::read(&out).icc().as_deref(), Some(&icc[..]), "{name}");
            }
            let out = optimize_lossless(&file, &options, &limits).unwrap();
            assert_eq!(Layout::read(&out).orientation(), 6);
            assert_eq!(decode(&out, &limits).unwrap(), decode(&file, &limits).unwrap());
            assert_eq!(out.len(), jpeg.len() + 36 + 18 + icc.len(), "{name}: only what must stay");
            // Kept metadata is all there.
            assert_eq!(optimize_lossless(&file, &keeping(80), &limits).unwrap(), file, "{name}");
        }
    }

    #[test]
    fn never_grows_a_file_to_keep_its_orientation() {
        let limits = Limits::default();
        let options = Options::default();
        let jpeg = encode(&photo(64, 48), &options).unwrap();
        let mut short = tiff(6, 0);
        short.truncate(22);
        let file = with_segments(&jpeg, |f| write_exif(f, &short).unwrap());
        let out = optimize_lossless(&file, &options, &limits).unwrap();
        assert!(out.len() <= file.len());
        assert_eq!(Layout::read(&out).orientation(), 6);
    }

    #[test]
    fn keeps_or_drops_data_after_the_image() {
        let limits = Limits::default();
        let mut file = fixture("jpeg-restart.jpg");
        let video = b"ftypmp42 the video of a motion photo \xFF\xD8\xFF\xD9";
        file.extend_from_slice(video);
        for quality in [None, Some(50)] {
            let run = |file: &[u8], options: Options| match quality {
                None => optimize_lossless(file, &options, &limits).unwrap(),
                Some(quality) => optimize(file, &Options { quality, ..options }, &limits).unwrap(),
            };
            let kept = run(&file, keeping(80));
            assert!(kept.ends_with(video));
            assert!(kept.len() < file.len(), "{quality:?}: {} of {}", kept.len(), file.len());
            let dropped = run(&file, Options::default());
            assert!(dropped.ends_with(&[0xFF, 0xD9]) && !contains(&dropped, b"video"));
            // The index of a Multi-Picture file points into it.
            let indexed = with_segments(&file, |f| {
                write_segment(f, 0xE2, b"MPF\0II*\0\x08\0\0\0").unwrap();
            });
            assert_eq!(run(&indexed, keeping(80)), indexed);
            assert_eq!(run(&indexed, Options::default()), dropped);
        }
    }

    #[test]
    fn recompressing_never_mixes_color_spaces() {
        let limits = Limits::default();
        // CMYK: only losslessly, so the profile still fits the four components.
        let cmyk = fixture("jpeg-cmyk.jpg");
        let icc = profile(*b"CMYK");
        let file = with_segments(&cmyk, |f| write_icc(f, &icc).unwrap());
        let out = optimize(&file, &Options::with_quality(10), &limits).unwrap();
        let frame = crate::coefficients::read(&out, &limits).unwrap();
        assert_eq!(frame.components.len(), 4);
        assert_eq!(Layout::read(&out).icc(), Some(icc));
        assert_eq!(decode(&file, &limits).unwrap().color_profile(), None);
    }

    #[test]
    fn stores_gray_pixels_in_the_color_space_of_their_profile() {
        let limits = Limits::default();
        let data: Vec<u8> = (0..40 * 30).flat_map(|i| [(i % 251) as u8; 3]).collect();
        let mut image = Image::from_raw(40, 30, PixelFormat::Rgb8, data, &limits).unwrap();
        for (space, components, kept) in
            [(b"RGB ", 3, true), (b"GRAY", 1, true), (b"CMYK", 1, false)]
        {
            let icc = profile(*space);
            image.set_color_profile(Some(icc.clone()));
            let jpeg = encode(&image, &Options::with_quality(95)).unwrap();
            let count = |f: &[u8]| crate::coefficients::read(f, &limits).unwrap().components.len();
            assert_eq!(count(&jpeg), components);
            let expected = kept.then_some(&icc[..]);
            assert_eq!(decode(&jpeg, &limits).unwrap().color_profile(), expected);
            let again = optimize(&jpeg, &Options::with_quality(30), &limits).unwrap();
            assert!(again.len() < jpeg.len());
            assert_eq!(count(&again), components);
            assert_eq!(Layout::read(&again).icc().as_deref(), expected);
            let copies = again.windows(12).filter(|w| w == b"ICC_PROFILE\0").count();
            assert_eq!(copies, usize::from(kept), "written once");
        }
        // Colors with a gray profile lose the profile, not the colors.
        let mut color = photo(16, 16);
        color.set_color_profile(Some(profile(*b"GRAY")));
        let back = decode(&encode(&color, &Options::default()).unwrap(), &limits).unwrap();
        assert_eq!((back.pixel_format(), back.color_profile()), (PixelFormat::Rgb8, None));
    }

    #[test]
    fn reads_a_profile_between_the_frame_and_the_scan() {
        let limits = Limits::default();
        let icc = profile(*b"RGB ");
        let mut segment = Vec::new();
        write_icc(&mut segment, &icc).unwrap();
        let mut file = fixture("jpeg-restart.jpg");
        let at = file.windows(3).position(|w| w == [0xFF, 0xDA, 0]).unwrap();
        file.splice(at..at, segment);
        assert_eq!(decode(&file, &limits).unwrap().color_profile(), Some(&icc[..]));
        let out = optimize_lossless(&file, &Options::default(), &limits).unwrap();
        assert!(out.len() < file.len());
        assert_eq!(decode(&out, &limits).unwrap().color_profile(), Some(&icc[..]));
    }

    #[test]
    fn metadata_that_does_not_fit_falls_back_to_the_lossless_result() {
        let limits = Limits::default();
        // The longest chunks hold a profile that needs one more when split again.
        let fast = Options { effort: Effort::Fast, ..Options::with_quality(95) };
        let mut image = photo(64, 48);
        let mut icc = profile(*b"RGB ");
        icc.resize(65_519 * 255 + 1, 0);
        image.set_color_profile(Some(icc));
        assert!(matches!(encode(&image, &fast), Err(Error::Unrepresentable { .. })));
        // No file can hold such a profile, so a full one stands in for it.
        let mut icc = image.color_profile().unwrap().to_vec();
        icc.pop();
        image.set_color_profile(Some(icc.clone()));
        let file = encode(&image, &fast).unwrap();
        let out = optimize(&file, &Options::with_quality(30), &limits).unwrap();
        assert_eq!(Layout::read(&out).icc(), Some(icc));
    }

    #[test]
    fn splits_a_sequential_scan_of_more_than_ten_blocks() {
        // Three components of 2×2 blocks each, in three scans: valid, but
        // one scan of all would have 12 blocks in an MCU.
        let mut file = trivial_header(0xC0, 16, &[(1, 0x22), (2, 0x22), (3, 0x22)]);
        write_segment(&mut file, 0xFE, &[b'x'; 200]).unwrap();
        for id in 1..=3 {
            sos(&mut file, id, 0, 63);
            file.push(0);
        }
        file.extend([0xFF, 0xD9]);
        let limits = Limits::default();
        let fast = Options { effort: Effort::Fast, ..Options::default() };
        let frame = crate::coefficients::read(&file, &limits).unwrap();
        let sequential = frame.sequential(&[0xFF, 0xD8]).unwrap();
        assert_eq!(scans(&sequential), [1, 1, 1]);
        assert_eq!(decode(&sequential, &limits).unwrap(), decode(&file, &limits).unwrap());
        for options in [fast, Options::default()] {
            let out = optimize_lossless(&file, &options, &limits).unwrap();
            assert!(out.len() < file.len());
            crate::coefficients::read(&out, &limits).expect("a file the standard allows");
        }
    }

    #[test]
    fn keeps_the_pixel_density() {
        let limits = Limits::default();
        let mut jpeg = encode(&photo(48, 32), &Options::with_quality(95)).unwrap();
        // JFIF fields from 13 on: unit, horizontal and vertical density.
        assert_eq!(jpeg[13..18], [0, 0, 1, 0, 1]);
        jpeg[13..18].copy_from_slice(&[1, 1, 44, 0, 150]);
        let out = optimize(&jpeg, &Options::with_quality(50), &limits).unwrap();
        assert_eq!(out[13..18], [1, 1, 44, 0, 150]);
        let turned = with_segments(&jpeg, |f| write_exif(f, &tiff(6, 0)).unwrap());
        let out = optimize(&turned, &Options::with_quality(50), &limits).unwrap();
        assert_eq!(out[13..18], [1, 0, 150, 1, 44]);
    }
}
