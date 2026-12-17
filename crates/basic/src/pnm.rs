//! Netpbm: PBM, PGM and PPM (plain and raw) and PAM.
//!
//! Specification: <https://netpbm.sourceforge.net/doc/>. Only the first image of
//! a multi-image file is read. Samples above `maxval` are clamped.

use rupamotion_image_core::{
    Decoder, Encoder, Error, Format, Image, Limits, PixelFormat, Reader, Result, buffer,
};

use crate::util;

/// The Netpbm codec.
#[derive(Debug, Clone, Copy, Default)]
pub struct Pnm;

impl Decoder for Pnm {
    fn format(&self) -> Format {
        Format::Pnm
    }

    fn decode(&self, bytes: &[u8], limits: &Limits) -> Result<Image> {
        decode(bytes, limits)
    }
}

impl Encoder for Pnm {
    type Options = ();

    fn format(&self) -> Format {
        Format::Pnm
    }

    fn encode(&self, image: &Image, (): &()) -> Result<Vec<u8>> {
        encode(image)
    }
}

const fn malformed(reason: &'static str) -> Error {
    Error::Malformed { reason }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Raster {
    /// P1: `0` and `1` characters, 1 is black.
    PlainBits,
    /// P4: packed bits, 1 is black.
    PackedBits,
    /// P2, P3: decimal samples.
    Plain,
    /// P5, P6, P7: binary samples, 1 or 2 bytes big-endian.
    Binary,
}

struct Header {
    width: u32,
    height: u32,
    channels: u8,
    maxval: u16,
    raster: Raster,
}

const fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C)
}

/// Skips whitespace and `#` comments.
fn skip_space(reader: &mut Reader<'_>) -> Result<()> {
    while let Some(byte) = reader.peek() {
        if is_space(byte) {
            reader.skip(1)?;
        } else if byte == b'#' {
            skip_comment(reader)?;
        } else {
            break;
        }
    }
    Ok(())
}

/// Skips a comment through its line break.
fn skip_comment(reader: &mut Reader<'_>) -> Result<()> {
    while let Some(byte) = reader.peek() {
        reader.skip(1)?;
        if byte == b'\n' || byte == b'\r' {
            break;
        }
    }
    Ok(())
}

/// Reads an unsigned decimal number after optional whitespace and comments.
fn number(reader: &mut Reader<'_>) -> Result<u32> {
    skip_space(reader)?;
    let mut value: u32 = 0;
    let mut digits = 0_usize;
    while let Some(byte @ b'0'..=b'9') = reader.peek() {
        reader.skip(1)?;
        value = value
            .checked_mul(10)
            .and_then(|v| v.checked_add(u32::from(byte.wrapping_sub(b'0'))))
            .ok_or(malformed("number too large"))?;
        digits = digits.saturating_add(1);
    }
    if digits == 0 {
        return Err(if reader.remaining() == 0 {
            Error::Truncated
        } else {
            malformed("expected a number")
        });
    }
    Ok(value)
}

fn maxval(value: u32) -> Result<u16> {
    u16::try_from(value)
        .ok()
        .filter(|&m| m > 0)
        .ok_or(malformed("maxval must be between 1 and 65535"))
}

/// Header of P1 to P6.
fn classic_header(reader: &mut Reader<'_>, kind: u8) -> Result<Header> {
    let (channels, raster) = match kind {
        b'1' => (1, Raster::PlainBits),
        b'4' => (1, Raster::PackedBits),
        b'2' => (1, Raster::Plain),
        b'3' => (3, Raster::Plain),
        b'5' => (1, Raster::Binary),
        _ => (3, Raster::Binary),
    };
    let width = number(reader)?;
    let height = number(reader)?;
    let maxval = if matches!(raster, Raster::PlainBits | Raster::PackedBits) {
        1
    } else {
        maxval(number(reader)?)?
    };
    // Exactly one whitespace character separates the header from the raster.
    match reader.peek() {
        Some(b'#') => skip_comment(reader)?,
        Some(byte) if is_space(byte) => reader.skip(1)?,
        Some(_) => return Err(malformed("expected whitespace after the header")),
        None => return Err(Error::Truncated),
    }
    Ok(Header { width, height, channels, maxval, raster })
}

/// Header of P7 (PAM): `KEY value` lines up to `ENDHDR`.
fn pam_header(reader: &mut Reader<'_>) -> Result<Header> {
    let (mut width, mut height, mut depth, mut maxval_field) = (None, None, None, None);
    loop {
        let rest = reader.rest();
        let line_len = rest.iter().position(|&b| b == b'\n').ok_or(Error::Truncated)?;
        let line = reader.take(line_len)?;
        reader.skip(1)?;
        let line = std::str::from_utf8(line).map_err(|_| malformed("PAM header is not text"))?;
        let mut words = line.split_ascii_whitespace();
        let Some(key) = words.next() else { continue };
        if key.starts_with('#') {
            continue;
        }
        let parse = |words: &mut std::str::SplitAsciiWhitespace<'_>| -> Result<u32> {
            words
                .next()
                .and_then(|w| w.parse().ok())
                .ok_or(malformed("PAM header value is not a number"))
        };
        match key {
            "ENDHDR" => break,
            "WIDTH" => width = Some(parse(&mut words)?),
            "HEIGHT" => height = Some(parse(&mut words)?),
            "DEPTH" => depth = Some(parse(&mut words)?),
            "MAXVAL" => maxval_field = Some(parse(&mut words)?),
            // TUPLTYPE only names the layout; DEPTH decides how samples are read.
            _ => {}
        }
    }
    let missing = malformed("PAM header needs WIDTH, HEIGHT, DEPTH and MAXVAL");
    let channels = match depth.ok_or(missing.clone())? {
        d @ 1..=4 => u8::try_from(d).unwrap_or(4),
        _ => {
            return Err(Error::UnsupportedFeature { feature: "PAM depth above 4" });
        }
    };
    Ok(Header {
        width: width.ok_or(missing.clone())?,
        height: height.ok_or(missing.clone())?,
        channels,
        maxval: maxval(maxval_field.ok_or(missing)?)?,
        raster: Raster::Binary,
    })
}

fn pixel_format(channels: u8, wide: bool) -> PixelFormat {
    match (channels, wide) {
        (1, false) => PixelFormat::Gray8,
        (1, true) => PixelFormat::Gray16,
        (2, false) => PixelFormat::GrayAlpha8,
        (2, true) => PixelFormat::GrayAlpha16,
        (3, false) => PixelFormat::Rgb8,
        (3, true) => PixelFormat::Rgb16,
        (_, false) => PixelFormat::Rgba8,
        (_, true) => PixelFormat::Rgba16,
    }
}

/// Rescales `sample` from `0..=maxval` to `0..=target`, rounding to nearest.
#[allow(
    clippy::arithmetic_side_effects,
    reason = "operands are at most 65535, product fits in u64"
)]
fn scale(sample: u32, maxval: u16, target: u16) -> u16 {
    let maxval = u64::from(maxval);
    let sample = u64::from(sample).min(maxval);
    if maxval == u64::from(target) {
        return u16::try_from(sample).unwrap_or(target);
    }
    let scaled = (sample * u64::from(target) + maxval / 2) / maxval;
    u16::try_from(scaled).unwrap_or(target)
}

/// Decodes any Netpbm file. Bitmaps and graymaps become gray, pixmaps RGB, and
/// PAM follows its depth; `maxval` above 255 gives 16-bit samples.
///
/// # Errors
///
/// Fails on a malformed header, truncated raster, or dimensions beyond `limits`.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let mut reader = Reader::new(bytes);
    let header = match reader.array::<2>()? {
        [b'P', kind @ b'1'..=b'6'] => classic_header(&mut reader, kind)?,
        [b'P', b'7'] => pam_header(&mut reader)?,
        _ => return Err(malformed("missing Netpbm signature")),
    };
    let wide = header.maxval > 255;
    let format = pixel_format(header.channels, wide);
    let len = limits.buffer_len(header.width, header.height, format)?;

    // Refuse before allocating when the raster cannot be long enough.
    let samples = if wide { len / 2 } else { len };
    let width = util::usize_from(header.width)?;
    let height = util::usize_from(header.height)?;
    let needed = match header.raster {
        Raster::Binary => len,
        Raster::Plain | Raster::PlainBits => samples,
        Raster::PackedBits => util::mul(width.div_ceil(8), height)?,
    };
    if needed > reader.remaining() {
        return Err(Error::Truncated);
    }

    let mut image = Image::new(header.width, header.height, format, limits)?;
    match header.raster {
        Raster::PackedBits => {
            let row_bytes = width.div_ceil(8);
            for (dst, src) in
                image.data_mut().chunks_exact_mut(width).zip(reader.rest().chunks(row_bytes))
            {
                for (i, pixel) in dst.iter_mut().enumerate() {
                    let byte = src.get(i / 8).copied().unwrap_or(0);
                    let bit = (byte << (i % 8)) & 0x80;
                    *pixel = if bit == 0 { 255 } else { 0 };
                }
            }
        }
        Raster::PlainBits => {
            for pixel in image.data_mut() {
                skip_space(&mut reader)?;
                *pixel = match reader.u8()? {
                    b'0' => 255,
                    b'1' => 0,
                    _ => return Err(malformed("PBM pixels must be 0 or 1")),
                };
            }
        }
        Raster::Plain => fill(&mut image, header.maxval, || number(&mut reader))?,
        Raster::Binary if wide => {
            let mut samples = reader.rest().as_chunks::<2>().0.iter();
            fill(&mut image, header.maxval, || {
                samples.next().map(|s| u32::from(u16::from_be_bytes(*s))).ok_or(Error::Truncated)
            })?;
        }
        Raster::Binary => {
            let mut samples = reader.rest().iter();
            fill(&mut image, header.maxval, || {
                samples.next().map(|s| u32::from(*s)).ok_or(Error::Truncated)
            })?;
        }
    }
    Ok(image)
}

/// Writes every sample of `image`, pulling raw values from `next`.
fn fill(image: &mut Image, maxval: u16, mut next: impl FnMut() -> Result<u32>) -> Result<()> {
    if image.pixel_format().bytes_per_channel() == 2 {
        for dst in image.data_mut().as_chunks_mut::<2>().0 {
            *dst = scale(next()?, maxval, u16::MAX).to_ne_bytes();
        }
    } else {
        for dst in image.data_mut() {
            *dst = u8::try_from(scale(next()?, maxval, 255)).unwrap_or(u8::MAX);
        }
    }
    Ok(())
}

/// Encodes an image as raw Netpbm: PGM for gray, PPM for color, PAM when any
/// pixel is transparent. 16-bit samples are kept unless they all fit in 8 bits.
///
/// # Errors
///
/// [`Error::OutOfMemory`] if the output cannot be allocated.
pub fn encode(image: &Image) -> Result<Vec<u8>> {
    let alpha = image.has_transparency();
    let channels = match (image.is_grayscale(), alpha) {
        (true, false) => 1,
        (true, true) => 2,
        (false, false) => 3,
        (false, true) => 4,
    };
    let wide = match image.pixel_format().bytes_per_channel() {
        1 => false,
        // 16-bit samples that are exact multiples of 257 have equal bytes and fit in 8 bits.
        2 => !image.data().as_chunks::<2>().0.iter().all(|[hi, lo]| hi == lo),
        _ => true,
    };
    let format = pixel_format(channels, wide);
    let image = util::as_format(image, format)?;
    let maxval = if wide { u16::MAX } else { 255 };
    let (width, height) = (image.width(), image.height());

    let header = if alpha {
        let tuple_type = if channels == 2 { "GRAYSCALE_ALPHA" } else { "RGB_ALPHA" };
        format!(
            "P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH {channels}\nMAXVAL {maxval}\nTUPLTYPE {tuple_type}\nENDHDR\n"
        )
    } else {
        let kind = if channels == 1 { 5 } else { 6 };
        format!("P{kind}\n{width} {height}\n{maxval}\n")
    };
    let mut out = buffer::try_with_capacity(util::add(header.len(), image.data().len())?)?;
    out.extend_from_slice(header.as_bytes());
    if wide {
        for sample in image.data().as_chunks::<2>().0 {
            out.extend_from_slice(&u16::from_ne_bytes(*sample).to_be_bytes());
        }
    } else {
        out.extend_from_slice(image.data());
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects)]
mod tests {
    use super::{decode, encode};
    use rupamotion_image_core::{Error, Image, Limits, PixelFormat};

    fn decoded(bytes: &[u8]) -> Image {
        decode(bytes, &Limits::default()).unwrap()
    }

    #[test]
    fn decodes_bitmaps() {
        let plain = decoded(b"P1\n# comment\n3 2\n1 0 1\n010");
        assert_eq!(plain.pixel_format(), PixelFormat::Gray8);
        assert_eq!(plain.data(), &[0, 255, 0, 255, 0, 255]);
        // 10 pixels per row: 2 bytes, the last 6 bits are padding.
        let packed = decoded(b"P4 10 2\n\x80\x40\xff\xc0");
        assert_eq!(
            packed.data(),
            &[0, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn decodes_plain_and_raw_maps() {
        assert_eq!(decoded(b"P2 2 1 255 0 255").data(), &[0, 255]);
        assert_eq!(decoded(b"P3\n1 1\n255\n1 2 3\n").data(), &[1, 2, 3]);
        assert_eq!(decoded(b"P5 2 1 255\n\x07\x08").data(), &[7, 8]);
        assert_eq!(decoded(b"P6 1 1 255\n\x01\x02\x03").data(), &[1, 2, 3]);
    }

    #[test]
    fn scales_unusual_maxval_and_clamps() {
        // maxval 15: 15 -> 255, 7 -> 119 (7 * 255 / 15), 20 is clamped to 15.
        assert_eq!(decoded(b"P2 3 1 15 15 7 20").data(), &[255, 119, 255]);
    }

    #[test]
    fn decodes_sixteen_bit() {
        let image = decoded(b"P5 1 1 65535\n\x12\x34");
        assert_eq!(image.pixel_format(), PixelFormat::Gray16);
        assert_eq!(image.data(), &0x1234_u16.to_ne_bytes());
        // maxval 1023: 1023 -> 65535.
        let image = decoded(b"P5 1 1 1023\n\x03\xff");
        assert_eq!(image.data(), &u16::MAX.to_ne_bytes());
    }

    #[test]
    fn decodes_pam() {
        let bytes = b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n\x01\x02\x03\x04\x05\x06\x07\x08";
        let image = decoded(bytes);
        assert_eq!(image.pixel_format(), PixelFormat::Rgba8);
        assert_eq!(image.data(), &[1, 2, 3, 4, 5, 6, 7, 8]);
        let bw = decoded(
            b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 1\nMAXVAL 1\nTUPLTYPE BLACKANDWHITE\nENDHDR\n\x00\x01",
        );
        assert_eq!(bw.data(), &[0, 255]);
    }

    #[test]
    fn rejects_bad_input() {
        let limits = Limits::default();
        assert!(matches!(decode(b"P8 1 1 255\n\0", &limits), Err(Error::Malformed { .. })));
        assert!(matches!(decode(b"P5 1 1 0\n\0", &limits), Err(Error::Malformed { .. })));
        assert!(matches!(decode(b"P5 1 1 99999999999\n\0", &limits), Err(Error::Malformed { .. })));
        assert!(matches!(decode(b"P1 1 1\n2", &limits), Err(Error::Malformed { .. })));
        assert_eq!(decode(b"P6 2 2 255\n\0\0\0", &limits), Err(Error::Truncated));
        assert!(matches!(
            decode(b"P7\nWIDTH 1\nHEIGHT 1\nDEPTH 5\nMAXVAL 255\nENDHDR\n\0\0\0\0\0", &limits),
            Err(Error::UnsupportedFeature { .. })
        ));
    }

    #[test]
    fn refuses_bomb_before_allocating() {
        assert_eq!(
            decode(b"P6 60000 60000 255\n\0\0\0", &Limits::UNLIMITED),
            Err(Error::Truncated)
        );
    }

    fn round_trip(format: PixelFormat, data: Vec<u8>, width: u32) -> Image {
        let height =
            u32::try_from(data.len() / usize::from(format.bytes_per_pixel())).unwrap() / width;
        let image = Image::from_raw(width, height, format, data, &Limits::default()).unwrap();
        decoded(&encode(&image).unwrap())
    }

    #[test]
    fn round_trips_every_layout() {
        let rgba: Vec<u8> = (0..24).collect();
        assert_eq!(round_trip(PixelFormat::Rgba8, rgba.clone(), 3).data(), &rgba[..]);
        let rgb: Vec<u8> = (0..18).collect();
        assert_eq!(round_trip(PixelFormat::Rgb8, rgb.clone(), 2).data(), &rgb[..]);
        let gray: Vec<u8> = (0..6).collect();
        assert_eq!(round_trip(PixelFormat::Gray8, gray.clone(), 3).data(), &gray[..]);
        let gray_alpha = vec![1, 2, 3, 4];
        let image = round_trip(PixelFormat::GrayAlpha8, gray_alpha.clone(), 2);
        assert_eq!(image.pixel_format(), PixelFormat::GrayAlpha8);
        assert_eq!(image.data(), &gray_alpha[..]);
        let wide: Vec<u8> =
            [0x1234_u16, 0xFFFF, 0x0001].iter().flat_map(|v| v.to_ne_bytes()).collect();
        let image = round_trip(PixelFormat::Rgb16, wide.clone(), 1);
        assert_eq!(image.pixel_format(), PixelFormat::Rgb16);
        assert_eq!(image.data(), &wide[..]);
    }

    #[test]
    fn writes_the_smallest_layout() {
        // Gray RGB pixels become PGM; opaque alpha is dropped; 16-bit multiples of 257 become 8-bit.
        let rgba_gray = vec![9, 9, 9, 255, 4, 4, 4, 255];
        let image =
            Image::from_raw(2, 1, PixelFormat::Rgba8, rgba_gray, &Limits::default()).unwrap();
        assert!(encode(&image).unwrap().starts_with(b"P5\n2 1\n255\n"));
        let wide: Vec<u8> = [257_u16 * 3, 257 * 200].iter().flat_map(|v| v.to_ne_bytes()).collect();
        let image = Image::from_raw(2, 1, PixelFormat::Gray16, wide, &Limits::default()).unwrap();
        assert_eq!(encode(&image).unwrap(), b"P5\n2 1\n255\n\x03\xc8");
    }

    #[test]
    fn truncated_input_never_panics() {
        let rgba: Vec<u8> = (0..24).collect();
        let image = Image::from_raw(3, 2, PixelFormat::Rgba8, rgba, &Limits::default()).unwrap();
        let encoded = encode(&image).unwrap();
        for end in 0..encoded.len() {
            let _ = decode(&encoded[..end], &Limits::default());
        }
    }
}
