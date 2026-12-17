//! Truevision TGA: true-color, grayscale and color-mapped, uncompressed or RLE.
//!
//! Specification: Truevision TGA File Format Specification, version 2.0.
//! TGA has no signature, so it is chosen by file extension, never detected.

use rupamotion_image_core::{
    Decoder, Encoder, Error, Format, Image, Limits, PixelFormat, Reader, Result, buffer,
};

use crate::util;

/// The TGA codec.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tga;

impl Decoder for Tga {
    fn format(&self) -> Format {
        Format::Tga
    }

    fn decode(&self, bytes: &[u8], limits: &Limits) -> Result<Image> {
        decode(bytes, limits)
    }
}

impl Encoder for Tga {
    type Options = ();

    fn format(&self) -> Format {
        Format::Tga
    }

    fn encode(&self, image: &Image, (): &()) -> Result<Vec<u8>> {
        encode(image)
    }
}

const fn malformed(reason: &'static str) -> Error {
    Error::Malformed { reason }
}

const DESCRIPTOR_RIGHT_TO_LEFT: u8 = 0x10;
const DESCRIPTOR_TOP_TO_BOTTOM: u8 = 0x20;
const FOOTER: &[u8; 26] = b"\0\0\0\0\0\0\0\0TRUEVISION-XFILE.\0";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    ColorMapped,
    TrueColor,
    Gray,
}

/// Expands a 5-bit channel to 8 bits.
fn expand5(value: u16) -> u8 {
    let v = u8::try_from(value & 0x1F).unwrap_or(0);
    (v << 3) | (v >> 2)
}

/// Converts a raw little-endian BGR(A) or 15/16-bit value to RGBA.
fn color(raw: &[u8], bits: u8) -> [u8; 4] {
    match (bits, raw) {
        (15 | 16, &[lo, hi]) => {
            let v = u16::from_le_bytes([lo, hi]);
            let alpha = if bits == 16 && v & 0x8000 == 0 { 0 } else { 255 };
            [expand5(v >> 10), expand5(v >> 5), expand5(v), alpha]
        }
        (24, &[b, g, r]) => [r, g, b, 255],
        (32, &[b, g, r, a]) => [r, g, b, a],
        _ => [0, 0, 0, 255],
    }
}

/// Reads uncompressed or run-length encoded raw pixels in file order.
struct Pixels<'r, 'a> {
    reader: &'r mut Reader<'a>,
    len: usize,
    rle: bool,
    repeat: u8,
    literal: u8,
    value: &'a [u8],
}

impl<'a> Pixels<'_, 'a> {
    fn next(&mut self) -> Result<&'a [u8]> {
        if !self.rle {
            return self.reader.take(self.len);
        }
        if self.repeat > 0 {
            self.repeat = self.repeat.saturating_sub(1);
            return Ok(self.value);
        }
        if self.literal > 0 {
            self.literal = self.literal.saturating_sub(1);
            return self.reader.take(self.len);
        }
        let packet = self.reader.u8()?;
        let count = packet & 0x7F;
        if packet & 0x80 == 0 {
            self.literal = count;
            self.reader.take(self.len)
        } else {
            self.value = self.reader.take(self.len)?;
            self.repeat = count;
            Ok(self.value)
        }
    }
}

struct Header {
    width: u16,
    height: u16,
    depth: u8,
    descriptor: u8,
    kind: Kind,
    rle: bool,
    map_first: u16,
    map_bits: u8,
}

/// Reads the header, skips the image ID, and reads the color map if present.
fn read_header(reader: &mut Reader<'_>) -> Result<(Header, Vec<[u8; 4]>)> {
    let id_len = reader.u8()?;
    let map_type = reader.u8()?;
    let image_type = reader.u8()?;
    let map_first = reader.u16_le()?;
    let map_len = reader.u16_le()?;
    let map_bits = reader.u8()?;
    reader.skip(4)?; // x and y origin
    let width = reader.u16_le()?;
    let height = reader.u16_le()?;
    let depth = reader.u8()?;
    let descriptor = reader.u8()?;
    reader.skip(usize::from(id_len))?;

    let (kind, rle) = match image_type {
        1 => (Kind::ColorMapped, false),
        2 => (Kind::TrueColor, false),
        3 => (Kind::Gray, false),
        9 => (Kind::ColorMapped, true),
        10 => (Kind::TrueColor, true),
        11 => (Kind::Gray, true),
        0 => return Err(malformed("TGA file has no image data")),
        _ => return Err(Error::UnsupportedFeature { feature: "TGA image type" }),
    };

    // The color map is present (and must be skipped) whenever map_type is 1.
    let palette = match map_type {
        0 => Vec::new(),
        1 => {
            if !matches!(map_bits, 15 | 16 | 24 | 32) {
                return Err(Error::UnsupportedFeature { feature: "TGA color map entry size" });
            }
            let entry_len = usize::from(map_bits.div_ceil(8));
            let raw = reader.take(util::mul(usize::from(map_len), entry_len)?)?;
            raw.chunks_exact(entry_len).map(|entry| color(entry, map_bits)).collect()
        }
        _ => return Err(malformed("invalid TGA color map type")),
    };
    let header = Header { width, height, depth, descriptor, kind, rle, map_first, map_bits };
    Ok((header, palette))
}

fn pixel_format(header: &Header, has_palette: bool) -> Result<PixelFormat> {
    Ok(match (header.kind, header.depth) {
        (Kind::Gray, 8) => PixelFormat::Gray8,
        (Kind::Gray, 16) => PixelFormat::GrayAlpha8,
        (Kind::TrueColor, 24) => PixelFormat::Rgb8,
        (Kind::ColorMapped, _) if !has_palette => {
            return Err(malformed("color-mapped TGA without a color map"));
        }
        (Kind::ColorMapped, 8 | 16) if header.map_bits == 24 => PixelFormat::Rgb8,
        (Kind::TrueColor, 15 | 16 | 32) | (Kind::ColorMapped, 8 | 16) => PixelFormat::Rgba8,
        _ => return Err(Error::UnsupportedFeature { feature: "TGA pixel depth" }),
    })
}

/// One raw pixel as RGBA; for gray formats only the first one or two bytes matter.
fn to_rgba(header: &Header, palette: &[[u8; 4]], raw: &[u8]) -> [u8; 4] {
    match header.kind {
        Kind::Gray => match *raw {
            [g] => [g, 0, 0, 0],
            [g, a] => [g, a, 0, 0],
            _ => [0, 0, 0, 255],
        },
        Kind::TrueColor => color(raw, header.depth),
        Kind::ColorMapped => {
            let index = match *raw {
                [i] => u16::from(i),
                [lo, hi] => u16::from_le_bytes([lo, hi]),
                _ => 0,
            };
            index
                .checked_sub(header.map_first)
                .and_then(|i| palette.get(usize::from(i)))
                .copied()
                .unwrap_or([0, 0, 0, 255])
        }
    }
}

/// Decodes a TGA file: gray, gray with alpha, RGB or RGBA depending on its type.
///
/// # Errors
///
/// Fails on an invalid header, truncated data, or dimensions beyond `limits`.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let mut reader = Reader::new(bytes);
    let (header, palette) = read_header(&mut reader)?;
    let format = pixel_format(&header, !palette.is_empty())?;
    let Header { width, height, depth, descriptor, rle, .. } = header;

    let raw_pixel_len = usize::from(depth.div_ceil(8));
    limits.buffer_len(u32::from(width), u32::from(height), format)?;
    let pixels = util::mul(usize::from(width), usize::from(height))?;
    // Refuse before allocating when the data cannot hold that many pixels:
    // an RLE packet of 1 + raw_len bytes holds at most 128 pixels.
    let max_pixels = if rle {
        reader.remaining().saturating_mul(128)
    } else {
        reader.remaining().checked_div(raw_pixel_len).unwrap_or(0)
    };
    if pixels > max_pixels {
        return Err(Error::Truncated);
    }

    let mut image = Image::new(u32::from(width), u32::from(height), format, limits)?;
    let out_len = usize::from(format.bytes_per_pixel());
    let mut source =
        Pixels { reader: &mut reader, len: raw_pixel_len, rle, repeat: 0, literal: 0, value: &[] };
    for dst in image.data_mut().chunks_exact_mut(out_len) {
        let rgba = to_rgba(&header, &palette, source.next()?);
        for (d, s) in dst.iter_mut().zip(rgba) {
            *d = s;
        }
    }

    let row_len = util::mul(usize::from(width), out_len)?;
    let data = image.data_mut();
    // The descriptor's low bits count alpha bits. Without them the alpha byte is
    // officially unused, yet often holds real alpha: keep it unless all zero.
    let alpha_bits = descriptor & 0x0F;
    if format == PixelFormat::Rgba8 && alpha_bits == 0 {
        util::opaque_if_alpha_all_zero(data);
    }
    if descriptor & DESCRIPTOR_TOP_TO_BOTTOM == 0 {
        util::flip_vertical(data, row_len);
    }
    if descriptor & DESCRIPTOR_RIGHT_TO_LEFT != 0 {
        util::flip_horizontal(data, row_len, out_len);
    }
    Ok(image)
}

/// Encodes an image as run-length encoded TGA: gray, 24-bit or 32-bit,
/// whichever is smallest without losing pixels. 16-bit images are reduced to 8 bits.
///
/// # Errors
///
/// [`Error::Unrepresentable`] if a side is longer than 65 535 pixels, or
/// [`Error::OutOfMemory`] if the output cannot be allocated.
pub fn encode(image: &Image) -> Result<Vec<u8>> {
    let too_large = Error::Unrepresentable { reason: "TGA sides are at most 65535 pixels" };
    let width = u16::try_from(image.width()).map_err(|_| too_large.clone())?;
    let height = u16::try_from(image.height()).map_err(|_| too_large)?;
    let format = util::smallest_8bit(image, true);
    let image = util::as_format(image, format)?;
    let (image_type, depth, descriptor) = match format {
        PixelFormat::Gray8 => (11, 8, DESCRIPTOR_TOP_TO_BOTTOM),
        PixelFormat::Rgb8 => (10, 24, DESCRIPTOR_TOP_TO_BOTTOM),
        _ => (10, 32, DESCRIPTOR_TOP_TO_BOTTOM | 8),
    };
    let pixel_len = usize::from(format.bytes_per_pixel());
    // Worst case: one packet header per pixel.
    let pixels = image.data().len().checked_div(pixel_len).unwrap_or(0);
    // 18-byte header and 26-byte footer.
    let capacity = util::add(util::mul(pixels, util::add(pixel_len, 1)?)?, 44)?;
    let mut out = buffer::try_with_capacity(capacity)?;
    out.extend_from_slice(&[0, 0, image_type, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&[depth, descriptor]);

    let row_len = util::mul(usize::from(width), pixel_len)?;
    for row in image.data().chunks_exact(row_len) {
        match format {
            PixelFormat::Gray8 => rle_row(&mut out, row.as_chunks::<1>().0),
            PixelFormat::Rgb8 => rle_row(&mut out, row.as_chunks::<3>().0),
            _ => rle_row(&mut out, row.as_chunks::<4>().0),
        }
    }
    out.extend_from_slice(FOOTER);
    Ok(out)
}

/// Run-length encodes one row. Packets never cross rows, as TGA 2.0 recommends.
fn rle_row<const N: usize>(out: &mut Vec<u8>, row: &[[u8; N]]) {
    let mut rest = row;
    while let Some(first) = rest.first() {
        let run = rest.iter().take(128).take_while(|p| *p == first).count();
        if run >= 2 {
            out.push(0x80 | packet_count(run));
            push_bgra(out, first);
            rest = rest.get(run..).unwrap_or_default();
        } else {
            // Literal packet up to the next run of two equal pixels.
            let literal = rest
                .windows(2)
                .take(128)
                .position(|pair| pair.first() == pair.get(1))
                .unwrap_or_else(|| rest.len().min(128))
                .max(1);
            out.push(packet_count(literal));
            for pixel in rest.iter().take(literal) {
                push_bgra(out, pixel);
            }
            rest = rest.get(literal..).unwrap_or_default();
        }
    }
}

/// The count byte of a packet holding `pixels` (1..=128) pixels.
fn packet_count(pixels: usize) -> u8 {
    u8::try_from(pixels.saturating_sub(1)).unwrap_or(127)
}

/// Writes a pixel in TGA's byte order: BGR(A) for color, as-is for gray.
fn push_bgra<const N: usize>(out: &mut Vec<u8>, pixel: &[u8; N]) {
    let mut bytes = *pixel;
    if N >= 3 {
        bytes.swap(0, 2);
    }
    out.extend_from_slice(&bytes);
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)]
mod tests {
    use super::{decode, encode};
    use rupamotion_image_core::{Error, Image, Limits, PixelFormat};

    fn header(image_type: u8, width: u16, height: u16, depth: u8, descriptor: u8) -> Vec<u8> {
        let mut bytes = vec![0, 0, image_type, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        bytes.extend_from_slice(&width.to_le_bytes());
        bytes.extend_from_slice(&height.to_le_bytes());
        bytes.extend_from_slice(&[depth, descriptor]);
        bytes
    }

    #[test]
    fn decodes_uncompressed_bottom_up() {
        let mut bytes = header(2, 1, 2, 24, 0);
        bytes.extend_from_slice(&[1, 2, 3, 4, 5, 6]); // bottom row first, BGR
        let image = decode(&bytes, &Limits::default()).unwrap();
        assert_eq!(image.data(), &[6, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn decodes_rle_across_rows_and_right_to_left() {
        // 2x2 gray, top-down, right-to-left: one run of 3, one literal.
        let mut bytes = header(11, 2, 2, 8, 0x30);
        bytes.extend_from_slice(&[0x82, 7, 0x00, 9]);
        let image = decode(&bytes, &Limits::default()).unwrap();
        assert_eq!(image.data(), &[7, 7, 9, 7]);
    }

    #[test]
    fn decodes_color_map_and_16_bit() {
        let mut bytes = vec![0, 1, 1, 0, 0, 2, 0, 24, 0, 0, 0, 0, 2, 0, 1, 0, 8, 0x20];
        bytes.extend_from_slice(&[10, 20, 30, 40, 50, 60, 1, 0]); // two BGR entries, indexes 1 and 0
        let image = decode(&bytes, &Limits::default()).unwrap();
        assert_eq!(image.data(), &[60, 50, 40, 30, 20, 10]);

        let mut bytes = header(2, 1, 1, 16, 0x21);
        bytes.extend_from_slice(&0xFC00_u16.to_le_bytes()); // alpha bit set, pure red
        let image = decode(&bytes, &Limits::default()).unwrap();
        assert_eq!(image.data(), &[255, 0, 0, 255]);
    }

    #[test]
    fn keeps_fully_transparent_images() {
        let data = vec![10, 20, 30, 0, 40, 50, 60, 0];
        let image = Image::from_raw(2, 1, PixelFormat::Rgba8, data, &Limits::default()).unwrap();
        assert_eq!(decode(&encode(&image).unwrap(), &Limits::default()).unwrap(), image);
    }

    #[test]
    fn zero_alpha_everywhere_means_opaque() {
        let mut bytes = header(2, 1, 1, 32, 0x20);
        bytes.extend_from_slice(&[1, 2, 3, 0]);
        assert_eq!(decode(&bytes, &Limits::default()).unwrap().data(), &[3, 2, 1, 255]);
    }

    #[test]
    fn rejects_bad_input() {
        let limits = Limits::default();
        assert!(matches!(decode(&header(0, 1, 1, 24, 0), &limits), Err(Error::Malformed { .. })));
        assert!(matches!(
            decode(&header(2, 1, 1, 7, 0), &limits),
            Err(Error::UnsupportedFeature { .. })
        ));
        assert!(matches!(decode(&header(1, 1, 1, 8, 0), &limits), Err(Error::Malformed { .. })));
        assert_eq!(decode(&header(2, 0, 1, 24, 0), &limits), Err(Error::EmptyImage));
        assert_eq!(decode(&header(2, 2, 2, 24, 0), &limits), Err(Error::Truncated));
        assert_eq!(
            decode(&header(10, 65535, 65535, 32, 0), &limits),
            Err(Error::LimitExceeded(rupamotion_image_core::LimitKind::Pixels))
        );
    }

    fn round_trip(format: PixelFormat, width: u32, height: u32) {
        let len = (width * height) as usize * usize::from(format.bytes_per_pixel());
        let data: Vec<u8> =
            (0..len).map(|i| if (i / 5) % 2 == 0 { 42 } else { (i * 13 % 256) as u8 }).collect();
        let image = Image::from_raw(width, height, format, data, &Limits::default()).unwrap();
        let decoded = decode(&encode(&image).unwrap(), &Limits::default()).unwrap();
        let expected = image.to_pixel_format(decoded.pixel_format(), &Limits::default()).unwrap();
        assert_eq!(decoded, expected, "{format:?} {width}x{height}");
    }

    #[test]
    fn round_trips() {
        for (w, h) in [(1, 1), (7, 5), (300, 2)] {
            round_trip(PixelFormat::Gray8, w, h);
            round_trip(PixelFormat::Rgb8, w, h);
            round_trip(PixelFormat::Rgba8, w, h);
        }
    }

    #[test]
    fn compresses_flat_rows() {
        let image = Image::new(300, 2, PixelFormat::Rgb8, &Limits::default()).unwrap();
        let encoded = encode(&image).unwrap();
        // Per row: runs of 128, 128 and 44 pixels, each 1 + 1 bytes (gray).
        assert_eq!(encoded.len(), 18 + 2 * 3 * 2 + 26);
    }

    #[test]
    fn truncated_input_never_panics() {
        let data: Vec<u8> = (0..120).map(|i: u32| (i % 7) as u8).collect();
        let image = Image::from_raw(6, 5, PixelFormat::Rgba8, data, &Limits::default()).unwrap();
        let encoded = encode(&image).unwrap();
        for end in 0..encoded.len() {
            let _ = decode(&encoded[..end], &Limits::default());
        }
    }
}
