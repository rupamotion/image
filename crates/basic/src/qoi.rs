//! QOI, the "Quite OK Image" format.
//!
//! Lossless, 8-bit RGB or RGBA. Specification: <https://qoiformat.org/qoi-specification.pdf>.

use rupamotion_image_core::{
    Decoder, Encoder, Error, Format, Image, Limits, PixelFormat, Reader, Result, buffer,
};

use crate::util;

const MAGIC: [u8; 4] = *b"qoif";
const END_MARKER: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 1];
const OP_INDEX: u8 = 0x00;
const OP_DIFF: u8 = 0x40;
const OP_LUMA: u8 = 0x80;
const OP_RUN: u8 = 0xC0;
const OP_RGB: u8 = 0xFE;
const OP_RGBA: u8 = 0xFF;
const TAG_MASK: u8 = 0xC0;
const MAX_RUN: u8 = 62;

/// The QOI codec.
#[derive(Debug, Clone, Copy, Default)]
pub struct Qoi;

impl Decoder for Qoi {
    fn format(&self) -> Format {
        Format::Qoi
    }

    fn decode(&self, bytes: &[u8], limits: &Limits) -> Result<Image> {
        decode(bytes, limits)
    }
}

impl Encoder for Qoi {
    type Options = ();

    fn format(&self) -> Format {
        Format::Qoi
    }

    fn encode(&self, image: &Image, (): &()) -> Result<Vec<u8>> {
        encode(image)
    }
}

fn hash([r, g, b, a]: [u8; 4]) -> usize {
    let sum = r
        .wrapping_mul(3)
        .wrapping_add(g.wrapping_mul(5))
        .wrapping_add(b.wrapping_mul(7))
        .wrapping_add(a.wrapping_mul(11));
    // 64 divides 256, so wrapping in u8 keeps the result of `% 64`.
    usize::from(sum & 63)
}

/// Decodes a QOI file into RGB8 or RGBA8, following its channel count.
///
/// # Errors
///
/// Fails on a missing signature, an invalid header, truncated data, or
/// dimensions beyond `limits`.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let mut reader = Reader::new(bytes);
    if reader.array::<4>()? != MAGIC {
        return Err(Error::Malformed { reason: "missing QOI signature" });
    }
    let width = reader.u32_be()?;
    let height = reader.u32_be()?;
    let format = match reader.u8()? {
        3 => PixelFormat::Rgb8,
        4 => PixelFormat::Rgba8,
        _ => {
            return Err(Error::Malformed { reason: "QOI channel count must be 3 or 4" });
        }
    };
    // Colorspace (sRGB or linear) does not change how pixels are stored.
    reader.u8()?;

    let channels = usize::from(format.channels());
    let pixels = limits.buffer_len(width, height, format)?.checked_div(channels).unwrap_or(0);
    // One byte encodes at most 62 pixels: refuse before allocating for
    // a header that promises far more pixels than the data could hold.
    if pixels > reader.remaining().saturating_mul(usize::from(MAX_RUN)) {
        return Err(Error::Truncated);
    }

    let mut image = Image::new(width, height, format, limits)?;
    let mut index = [[0_u8; 4]; 64];
    let mut px = [0_u8, 0, 0, 255];
    let mut run = 0_u8;
    for dst in image.data_mut().chunks_exact_mut(channels) {
        if run > 0 {
            run = run.saturating_sub(1);
        } else {
            let op = reader.u8()?;
            let [r, g, b, a] = px;
            px = match op {
                OP_RGB => {
                    let [r, g, b] = reader.array()?;
                    [r, g, b, a]
                }
                OP_RGBA => reader.array()?,
                _ => match op & TAG_MASK {
                    OP_INDEX => index.get(usize::from(op)).copied().unwrap_or(px),
                    OP_DIFF => [
                        r.wrapping_add((op >> 4) & 3).wrapping_sub(2),
                        g.wrapping_add((op >> 2) & 3).wrapping_sub(2),
                        b.wrapping_add(op & 3).wrapping_sub(2),
                        a,
                    ],
                    OP_LUMA => {
                        let next = reader.u8()?;
                        let dg = (op & 0x3F).wrapping_sub(32);
                        [
                            r.wrapping_add(dg).wrapping_sub(8).wrapping_add(next >> 4),
                            g.wrapping_add(dg),
                            b.wrapping_add(dg).wrapping_sub(8).wrapping_add(next & 0x0F),
                            a,
                        ]
                    }
                    // OP_RUN: this pixel, then `run` more of the same.
                    _ => {
                        run = op & 0x3F;
                        px
                    }
                },
            };
            if let Some(slot) = index.get_mut(hash(px)) {
                *slot = px;
            }
        }
        for (d, s) in dst.iter_mut().zip(px) {
            *d = s;
        }
    }
    Ok(image)
}

/// Encodes an image as QOI: RGBA when any pixel is transparent, RGB otherwise.
/// 16-bit and float images are reduced to 8 bits.
///
/// # Errors
///
/// [`Error::OutOfMemory`] if the output cannot be allocated.
pub fn encode(image: &Image) -> Result<Vec<u8>> {
    let format = if image.has_transparency() { PixelFormat::Rgba8 } else { PixelFormat::Rgb8 };
    let image = util::as_format(image, format)?;
    let channels = usize::from(format.channels());
    let pixels = image.data().chunks_exact(channels);
    let count = pixels.len();

    // Worst case: a 5-byte OP_RGBA for every pixel, plus header and end marker.
    let mut out = buffer::try_with_capacity(util::add(util::mul(count, 5)?, 22)?)?;
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&image.width().to_be_bytes());
    out.extend_from_slice(&image.height().to_be_bytes());
    out.push(format.channels());
    out.push(0); // sRGB with linear alpha

    let mut index = [[0_u8; 4]; 64];
    let mut prev = [0_u8, 0, 0, 255];
    let mut run = 0_u8;
    let last = count.saturating_sub(1);
    for (i, pixel) in pixels.enumerate() {
        let px = match *pixel {
            [r, g, b] => [r, g, b, 255],
            [r, g, b, a] => [r, g, b, a],
            _ => prev,
        };
        if px == prev {
            run = run.saturating_add(1);
            if run == MAX_RUN || i == last {
                out.push(OP_RUN | run.saturating_sub(1));
                run = 0;
            }
            continue;
        }
        if run > 0 {
            out.push(OP_RUN | run.saturating_sub(1));
            run = 0;
        }

        let slot = hash(px);
        if index.get(slot) == Some(&px) {
            out.push(OP_INDEX | u8::try_from(slot).unwrap_or(0));
        } else {
            if let Some(entry) = index.get_mut(slot) {
                *entry = px;
            }
            push_color(&mut out, px, prev);
        }
        prev = px;
    }
    out.extend_from_slice(&END_MARKER);
    Ok(out)
}

/// Writes the shortest of `OP_DIFF`, `OP_LUMA`, `OP_RGB` and `OP_RGBA` for `px`.
fn push_color(out: &mut Vec<u8>, px: [u8; 4], prev: [u8; 4]) {
    let [r, g, b, a] = px;
    let [pr, pg, pb, pa] = prev;
    if a != pa {
        out.extend_from_slice(&[OP_RGBA, r, g, b, a]);
        return;
    }
    let dr = r.wrapping_sub(pr).cast_signed();
    let dg = g.wrapping_sub(pg).cast_signed();
    let db = b.wrapping_sub(pb).cast_signed();
    let red_vs_green = dr.wrapping_sub(dg);
    let blue_vs_green = db.wrapping_sub(dg);
    let small = -2..=1;
    if small.contains(&dr) && small.contains(&dg) && small.contains(&db) {
        out.push(OP_DIFF | bias(dr, 2) << 4 | bias(dg, 2) << 2 | bias(db, 2));
    } else if (-32..=31).contains(&dg)
        && (-8..=7).contains(&red_vs_green)
        && (-8..=7).contains(&blue_vs_green)
    {
        out.push(OP_LUMA | bias(dg, 32));
        out.push(bias(red_vs_green, 8) << 4 | bias(blue_vs_green, 8));
    } else {
        out.extend_from_slice(&[OP_RGB, r, g, b]);
    }
}

/// Shifts a small signed difference into the unsigned range QOI stores.
const fn bias(value: i8, by: i8) -> u8 {
    value.wrapping_add(by).cast_unsigned()
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::{decode, encode};
    use rupamotion_image_core::{Error, Image, Limits, PixelFormat};

    fn sample(format: PixelFormat, width: u32, height: u32) -> Image {
        let len = usize::try_from(width * height).unwrap() * usize::from(format.bytes_per_pixel());
        // Mix of runs, small steps and jumps, to exercise every opcode.
        let data = (0..len)
            .map(|i| match (i / 7) % 4 {
                0 => 10,
                1 => u8::try_from(i % 3).unwrap(),
                2 => u8::try_from((i * 37) % 256).unwrap(),
                _ => 200,
            })
            .collect();
        Image::from_raw(width, height, format, data, &Limits::default()).unwrap()
    }

    #[test]
    fn round_trips_rgb_and_rgba() {
        for format in [PixelFormat::Rgb8, PixelFormat::Rgba8] {
            for (w, h) in [(1, 1), (7, 5), (64, 3), (130, 2)] {
                let image = sample(format, w, h);
                let decoded = decode(&encode(&image).unwrap(), &Limits::default()).unwrap();
                let expected = if format == PixelFormat::Rgba8 && image.has_transparency() {
                    image
                } else {
                    image.to_pixel_format(PixelFormat::Rgb8, &Limits::default()).unwrap()
                };
                assert_eq!(decoded, expected, "{format:?} {w}x{h}");
            }
        }
    }

    #[test]
    fn long_runs_split_at_62() {
        let image = Image::new(200, 1, PixelFormat::Rgb8, &Limits::default()).unwrap();
        let encoded = encode(&image).unwrap();
        // Header, 4 run chunks (62 + 62 + 62 + 14), end marker.
        assert_eq!(encoded.len(), 14 + 4 + 8);
        assert_eq!(decode(&encoded, &Limits::default()).unwrap(), image);
    }

    #[test]
    fn decodes_reference_bytes() {
        // 2x1 RGBA: OP_RGBA red, then OP_RUN of 1.
        let bytes = b"qoif\0\0\0\x02\0\0\0\x01\x04\0\xff\xff\0\0\xff\xc0\0\0\0\0\0\0\0\x01";
        let image = decode(bytes, &Limits::default()).unwrap();
        assert_eq!(image.data(), &[255, 0, 0, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn rejects_bad_headers() {
        assert!(matches!(
            decode(b"qoig\0\0\0\x01\0\0\0\x01\x03\0", &Limits::default()),
            Err(Error::Malformed { .. })
        ));
        assert!(matches!(
            decode(b"qoif\0\0\0\x01\0\0\0\x01\x05\0", &Limits::default()),
            Err(Error::Malformed { .. })
        ));
        assert_eq!(decode(b"qoif\0\0\0\x01", &Limits::default()), Err(Error::Truncated));
    }

    #[test]
    fn refuses_bomb_before_allocating() {
        // Claims 60000 x 60000 pixels with 8 bytes of data.
        let bytes = b"qoif\0\0\xea\x60\0\0\xea\x60\x04\0\0\0\0\0\0\0\0\x01";
        assert_eq!(decode(bytes, &Limits::UNLIMITED), Err(Error::Truncated));
    }

    #[test]
    fn truncated_input_never_panics() {
        let encoded = encode(&sample(PixelFormat::Rgba8, 9, 4)).unwrap();
        for end in 0..encoded.len() {
            let _ = decode(&encoded[..end], &Limits::default());
        }
    }
}
