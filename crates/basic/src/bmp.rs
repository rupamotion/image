//! Windows bitmap (BMP).
//!
//! Reads OS/2 core and Windows `BITMAPINFOHEADER` through V5 headers: 1, 2, 4
//! and 8-bit palettes, 16, 24 and 32-bit color, bit fields, RLE4 and RLE8.
//! Embedded JPEG or PNG data is not supported.

use rupamotion_image_core::{
    Decoder, Encoder, Error, Format, Image, Limits, PixelFormat, Reader, Result, buffer,
};

use crate::util;

/// The BMP codec.
#[derive(Debug, Clone, Copy, Default)]
pub struct Bmp;

impl Decoder for Bmp {
    fn format(&self) -> Format {
        Format::Bmp
    }

    fn decode(&self, bytes: &[u8], limits: &Limits) -> Result<Image> {
        decode(bytes, limits)
    }
}

impl Encoder for Bmp {
    type Options = ();

    fn format(&self) -> Format {
        Format::Bmp
    }

    fn encode(&self, image: &Image, (): &()) -> Result<Vec<u8>> {
        encode(image)
    }
}

const fn malformed(reason: &'static str) -> Error {
    Error::Malformed { reason }
}

const FILE_HEADER_LEN: usize = 14;
const BI_RGB: u32 = 0;
const BI_RLE8: u32 = 1;
const BI_RLE4: u32 = 2;
const BI_BITFIELDS: u32 = 3;
const BI_JPEG: u32 = 4;
const BI_PNG: u32 = 5;
const BI_ALPHABITFIELDS: u32 = 6;
/// 72 DPI in pixels per meter.
const PIXELS_PER_METER: i32 = 2835;
/// `LCS_sRGB`
const COLOR_SPACE_SRGB: u32 = 0x7352_4742;

struct Info {
    width: u32,
    height: u32,
    top_down: bool,
    bits: u16,
    compression: u32,
    colors_used: u32,
    /// Red, green, blue and alpha bit masks.
    masks: [u32; 4],
    palette_entry_len: usize,
    /// Offset where the palette starts.
    header_end: usize,
}

fn read_info(reader: &mut Reader<'_>) -> Result<Info> {
    let header_len = reader.u32_le()?;
    let header_end = util::add(FILE_HEADER_LEN, util::usize_from(header_len)?)?;
    if header_len == 12 {
        let width = u32::from(reader.u16_le()?);
        let height = u32::from(reader.u16_le()?);
        reader.skip(2)?; // planes
        let bits = reader.u16_le()?;
        return Ok(Info {
            width,
            height,
            top_down: false,
            bits,
            compression: BI_RGB,
            colors_used: 0,
            masks: [0; 4],
            palette_entry_len: 3,
            header_end,
        });
    }
    if header_len < 40 {
        return Err(malformed("unknown BMP header size"));
    }
    let width = u32::try_from(reader.i32_le()?).map_err(|_| malformed("negative BMP width"))?;
    let height = reader.i32_le()?;
    reader.skip(2)?; // planes
    let bits = reader.u16_le()?;
    let compression = reader.u32_le()?;
    reader.skip(12)?; // image size, horizontal and vertical resolution
    let colors_used = reader.u32_le()?;
    reader.skip(4)?; // important colors
    if header_len == 64 && matches!(compression, 3 | 4) {
        return Err(Error::UnsupportedFeature { feature: "OS/2 Huffman or RLE24 BMP" });
    }

    let mut masks = [0; 4];
    let mut palette_start = header_end;
    let mask_count = match header_len {
        40 if compression == BI_BITFIELDS => 3,
        40 if compression == BI_ALPHABITFIELDS => 4,
        40 => 0,
        41..=55 => 3,
        _ => 4,
    };
    // In a 40-byte header the masks follow the header; in later versions they are part of it.
    if header_len == 40 && mask_count > 0 {
        palette_start = util::add(header_end, util::mul(mask_count, 4)?)?;
    }
    for mask in masks.iter_mut().take(mask_count) {
        *mask = reader.u32_le()?;
    }
    Ok(Info {
        width,
        height: height.unsigned_abs(),
        top_down: height < 0,
        bits,
        compression,
        colors_used,
        masks,
        palette_entry_len: 4,
        header_end: palette_start,
    })
}

fn read_palette(reader: &mut Reader<'_>, info: &Info, data_offset: usize) -> Result<Vec<[u8; 3]>> {
    let max = match info.bits {
        1 => 2,
        2 => 4,
        4 => 16,
        _ => 256,
    };
    let mut count = match util::usize_from(info.colors_used)? {
        0 => max,
        used => used.min(max),
    };
    // Some writers claim more colors than they store before the pixel data.
    if let Some(room) = data_offset.checked_sub(info.header_end) {
        count = count.min(room.checked_div(info.palette_entry_len).unwrap_or(0));
    }
    reader.seek(info.header_end)?;
    let raw = reader.take(util::mul(count, info.palette_entry_len)?)?;
    Ok(raw
        .chunks_exact(info.palette_entry_len)
        .map(|entry| match *entry {
            [b, g, r, ..] => [r, g, b],
            _ => [0, 0, 0],
        })
        .collect())
}

/// Scales the bits of `value` selected by `mask` to 8 bits. Narrower channels
/// are widened by bit replication (5-bit `abcde` becomes `abcdeabc`), the
/// convention of `stb_image`, ffmpeg and browsers: 0 stays 0 and the maximum
/// becomes 255. Wider channels keep their top 8 bits.
#[allow(clippy::arithmetic_side_effects, reason = "shifts stay below 32 bits")]
fn channel(value: u32, mask: u32) -> Option<u8> {
    if mask == 0 {
        return None;
    }
    let shift = mask.trailing_zeros();
    let sample = (value & mask) >> shift;
    let bits = 32 - (mask >> shift).leading_zeros();
    if bits >= 8 {
        return Some(u8::try_from(sample >> (bits - 8)).unwrap_or(u8::MAX));
    }
    let mut replicated = 0_u32;
    let mut filled = 0;
    while filled < 8 {
        replicated = (replicated << bits) | sample;
        filled += bits;
    }
    Some(u8::try_from(replicated >> (filled - 8)).unwrap_or(u8::MAX))
}

fn masked(value: u32, masks: [u32; 4]) -> [u8; 4] {
    let [r, g, b, a] = masks;
    [
        channel(value, r).unwrap_or(0),
        channel(value, g).unwrap_or(0),
        channel(value, b).unwrap_or(0),
        channel(value, a).unwrap_or(u8::MAX),
    ]
}

fn put(dst: &mut [u8], rgba: [u8; 4]) {
    for (d, s) in dst.iter_mut().zip(rgba) {
        *d = s;
    }
}

fn palette_color(palette: &[[u8; 3]], index: u8) -> [u8; 4] {
    let [r, g, b] = palette.get(usize::from(index)).copied().unwrap_or([0, 0, 0]);
    [r, g, b, u8::MAX]
}

/// The palette index of pixel `k` among the `8 / bits` pixels packed in `byte`.
#[allow(clippy::arithmetic_side_effects, reason = "bits is 1, 2, 4 or 8 and k < 8 / bits")]
fn unpack(byte: u8, bits: u16, k: usize) -> u8 {
    let bits = u32::from(bits);
    let shift = 8 - bits * (u32::try_from(k).unwrap_or(0) + 1);
    (byte >> shift) & (u8::MAX >> (8 - bits))
}

/// Decodes a BMP file into gray (gray palettes), RGB or RGBA.
///
/// # Errors
///
/// Fails on an invalid header, unsupported compression, truncated data, or
/// dimensions beyond `limits`.
pub fn decode(bytes: &[u8], limits: &Limits) -> Result<Image> {
    let mut reader = Reader::new(bytes);
    if reader.array::<2>()? != *b"BM" {
        return Err(malformed("missing BMP signature"));
    }
    reader.skip(8)?; // file size, reserved
    let data_offset = util::usize_from(reader.u32_le()?)?;
    let info = read_info(&mut reader)?;

    let bitfields = matches!(info.compression, BI_BITFIELDS | BI_ALPHABITFIELDS);
    let rle = matches!(info.compression, BI_RLE8 | BI_RLE4);
    let valid = match info.compression {
        BI_RGB => matches!(info.bits, 1 | 2 | 4 | 8 | 16 | 24 | 32),
        BI_RLE8 => info.bits == 8 && !info.top_down,
        BI_RLE4 => info.bits == 4 && !info.top_down,
        BI_BITFIELDS | BI_ALPHABITFIELDS => matches!(info.bits, 16 | 32),
        BI_JPEG | BI_PNG => {
            return Err(Error::UnsupportedFeature { feature: "BMP with embedded JPEG or PNG" });
        }
        _ => {
            return Err(Error::UnsupportedFeature { feature: "BMP compression method" });
        }
    };
    if !valid {
        return Err(malformed("BMP bit depth does not match its compression"));
    }

    let palette =
        if info.bits <= 8 { read_palette(&mut reader, &info, data_offset)? } else { Vec::new() };
    if info.bits <= 8 && palette.is_empty() {
        return Err(malformed("BMP palette is missing"));
    }
    let masks = match (bitfields, info.bits) {
        (true, _) => info.masks,
        (false, 16) => [0x7C00, 0x03E0, 0x001F, 0],
        _ => [0; 4],
    };
    let format = match info.bits {
        0..=8 if palette.iter().all(|[r, g, b]| r == g && g == b) => PixelFormat::Gray8,
        0..=8 | 24 => PixelFormat::Rgb8,
        16 if masks[3] == 0 => PixelFormat::Rgb8,
        32 if bitfields && masks[3] == 0 => PixelFormat::Rgb8,
        _ => PixelFormat::Rgba8,
    };
    limits.buffer_len(info.width, info.height, format)?;
    if data_offset < info.header_end {
        return Err(malformed("BMP pixel data overlaps its header"));
    }
    reader.seek(data_offset)?;

    let width = util::usize_from(info.width)?;
    let height = util::usize_from(info.height)?;
    let out_len = usize::from(format.bytes_per_pixel());
    let row_len = util::mul(width, out_len)?;
    let mut image;
    if rle {
        image = Image::new(info.width, info.height, format, limits)?;
        decode_rle(&mut reader, &mut image, &info, &palette);
    } else {
        let row_bytes = util::mul(width, usize::from(info.bits))?.div_ceil(8);
        let stride = row_bytes.next_multiple_of(4);
        // The last row may lack its padding.
        let needed = util::add(util::mul(stride, height.saturating_sub(1))?, row_bytes)?;
        if needed > reader.remaining() {
            return Err(Error::Truncated);
        }
        image = Image::new(info.width, info.height, format, limits)?;
        let rows = image.data_mut().chunks_exact_mut(row_len).zip(reader.rest().chunks(stride));
        for (dst, src) in rows {
            decode_row(dst, src, &info, &palette, masks, out_len);
        }
    }

    let data = image.data_mut();
    // 32-bit BI_RGB officially has no alpha, yet many writers store it there.
    // An explicit alpha mask (bit fields) is always honored, even if all zero.
    if format == PixelFormat::Rgba8 && !bitfields {
        util::opaque_if_alpha_all_zero(data);
    }
    if !info.top_down {
        util::flip_vertical(data, row_len);
    }
    Ok(image)
}

fn decode_row(
    dst: &mut [u8],
    src: &[u8],
    info: &Info,
    palette: &[[u8; 3]],
    masks: [u32; 4],
    out_len: usize,
) {
    let pixels = dst.chunks_exact_mut(out_len);
    match info.bits {
        0..=8 => {
            let per_byte = match info.bits {
                1 => 8,
                2 => 4,
                4 => 2,
                _ => 1,
            };
            let indexes =
                src.iter().flat_map(|&byte| (0..per_byte).map(move |k| unpack(byte, info.bits, k)));
            for (pixel, index) in pixels.zip(indexes) {
                put(pixel, palette_color(palette, index));
            }
        }
        16 => {
            for (pixel, raw) in pixels.zip(src.as_chunks::<2>().0) {
                put(pixel, masked(u32::from(u16::from_le_bytes(*raw)), masks));
            }
        }
        24 => {
            for (pixel, &[b, g, r]) in pixels.zip(src.as_chunks::<3>().0) {
                put(pixel, [r, g, b, u8::MAX]);
            }
        }
        _ => {
            let bitfields = matches!(info.compression, BI_BITFIELDS | BI_ALPHABITFIELDS);
            for (pixel, &[b, g, r, a]) in pixels.zip(src.as_chunks::<4>().0) {
                let rgba = if bitfields {
                    masked(u32::from_le_bytes([b, g, r, a]), masks)
                } else {
                    [r, g, b, a]
                };
                put(pixel, rgba);
            }
        }
    }
}

/// Decodes RLE4 or RLE8 into bottom-up rows. Pixels the stream skips keep
/// palette color 0. A missing end-of-bitmap marker ends decoding quietly. So a
/// valid stream can be far shorter than its image, and only `Limits` bound the
/// memory a small file asks for.
fn decode_rle(reader: &mut Reader<'_>, image: &mut Image, info: &Info, palette: &[[u8; 3]]) {
    let width = usize::try_from(info.width).unwrap_or(0);
    let height = usize::try_from(info.height).unwrap_or(0);
    let out_len = usize::from(image.pixel_format().bytes_per_pixel());
    let data = image.data_mut();
    let background = palette_color(palette, 0);
    for pixel in data.chunks_exact_mut(out_len) {
        put(pixel, background);
    }
    let rle8 = info.compression == BI_RLE8;
    let nibble = |value: u8, k: usize| {
        if rle8 {
            value
        } else if k.is_multiple_of(2) {
            value >> 4
        } else {
            value & 0x0F
        }
    };
    let mut set = |x: usize, y: usize, index: u8| {
        if x >= width {
            return;
        }
        let offset = y
            .checked_mul(width)
            .and_then(|p| p.checked_add(x))
            .and_then(|p| p.checked_mul(out_len));
        if let Some(pixel) = offset.and_then(|o| data.get_mut(o..o.saturating_add(out_len))) {
            put(pixel, palette_color(palette, index));
        }
    };

    let (mut x, mut y) = (0_usize, 0_usize);
    while y < height {
        let (Ok(count), Ok(value)) = (reader.u8(), reader.u8()) else {
            break;
        };
        if count > 0 {
            for k in 0..usize::from(count) {
                set(x, y, nibble(value, k));
                x = x.saturating_add(1);
            }
            continue;
        }
        match value {
            0 => {
                x = 0;
                y = y.saturating_add(1);
            }
            1 => break,
            2 => {
                let (Ok(dx), Ok(dy)) = (reader.u8(), reader.u8()) else {
                    break;
                };
                x = x.saturating_add(usize::from(dx));
                y = y.saturating_add(usize::from(dy));
            }
            literal => {
                let count = usize::from(literal);
                let byte_len = if rle8 { count } else { count.div_ceil(2) };
                let Ok(bytes) = reader.take(byte_len) else {
                    break;
                };
                for k in 0..count {
                    let byte = bytes.get(if rle8 { k } else { k / 2 }).copied().unwrap_or(0);
                    set(x, y, nibble(byte, k));
                    x = x.saturating_add(1);
                }
                // Literal runs are padded to a 16-bit boundary.
                if !byte_len.is_multiple_of(2) && reader.skip(1).is_err() {
                    break;
                }
            }
        }
    }
}

/// Encodes an image as an uncompressed BMP: 8-bit gray palette, 24-bit, or
/// 32-bit with alpha, whichever is smallest without losing pixels. 16-bit
/// images are reduced to 8 bits.
///
/// # Errors
///
/// [`Error::Unrepresentable`] if the image does not fit the BMP format's size
/// fields, or [`Error::OutOfMemory`] if the output cannot be allocated.
pub fn encode(image: &Image) -> Result<Vec<u8>> {
    let too_large = Error::Unrepresentable { reason: "BMP files are limited to 4 GiB" };
    let width_field = i32::try_from(image.width()).map_err(|_| too_large.clone())?;
    let height_field = i32::try_from(image.height()).map_err(|_| too_large.clone())?;
    let format = util::smallest_8bit(image, true);
    let image = util::as_format(image, format)?;
    let (bits, header_len, palette_len): (u16, usize, usize) = match format {
        PixelFormat::Gray8 => (8, 40, 1024),
        PixelFormat::Rgb8 => (24, 40, 0),
        _ => (32, 108, 0),
    };
    let pixel_len = usize::from(format.bytes_per_pixel());
    let row_len = util::mul(util::usize_from(image.width())?, pixel_len)?;
    let stride = row_len.checked_next_multiple_of(4).ok_or(too_large.clone())?;
    let image_size = util::mul(stride, util::usize_from(image.height())?)?;
    let offset = util::add(util::add(FILE_HEADER_LEN, header_len)?, palette_len)?;
    let file_size = util::add(offset, image_size)?;
    let file_size_field = u32::try_from(file_size).map_err(|_| too_large.clone())?;
    let image_size_field = u32::try_from(image_size).map_err(|_| too_large)?;

    let mut out = buffer::try_with_capacity(file_size)?;
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size_field.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&u32::try_from(offset).unwrap_or(0).to_le_bytes());

    out.extend_from_slice(&u32::try_from(header_len).unwrap_or(40).to_le_bytes());
    out.extend_from_slice(&width_field.to_le_bytes());
    out.extend_from_slice(&height_field.to_le_bytes()); // positive: bottom-up rows
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    let compression = if format == PixelFormat::Rgba8 { BI_BITFIELDS } else { BI_RGB };
    out.extend_from_slice(&compression.to_le_bytes());
    out.extend_from_slice(&image_size_field.to_le_bytes());
    out.extend_from_slice(&PIXELS_PER_METER.to_le_bytes());
    out.extend_from_slice(&PIXELS_PER_METER.to_le_bytes());
    let colors: u32 = if format == PixelFormat::Gray8 { 256 } else { 0 };
    out.extend_from_slice(&colors.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    if format == PixelFormat::Rgba8 {
        // BITMAPV4HEADER: masks, so readers honor the alpha channel, and sRGB.
        for mask in [0x00FF_0000_u32, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000] {
            out.extend_from_slice(&mask.to_le_bytes());
        }
        out.extend_from_slice(&COLOR_SPACE_SRGB.to_le_bytes());
        out.extend_from_slice(&[0; 48]); // endpoints and gamma, unused for sRGB
    }
    if format == PixelFormat::Gray8 {
        for level in 0..=u8::MAX {
            out.extend_from_slice(&[level, level, level, 0]);
        }
    }

    let padding = [0_u8; 3];
    let pad = padding.get(..stride.saturating_sub(row_len)).unwrap_or_default();
    for row in image.data().chunks_exact(row_len).rev() {
        match format {
            PixelFormat::Gray8 => out.extend_from_slice(row),
            PixelFormat::Rgb8 => {
                for &[r, g, b] in row.as_chunks::<3>().0 {
                    out.extend_from_slice(&[b, g, r]);
                }
            }
            _ => {
                for &[r, g, b, a] in row.as_chunks::<4>().0 {
                    out.extend_from_slice(&[b, g, r, a]);
                }
            }
        }
        out.extend_from_slice(pad);
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)]
mod tests {
    use super::{decode, encode};
    use rupamotion_image_core::{Error, Image, Limits, PixelFormat};

    /// A BMP with a 40-byte info header around `pixels`.
    fn bmp(
        width: i32,
        height: i32,
        bits: u16,
        compression: u32,
        palette: &[[u8; 4]],
        masks: &[u32],
        pixels: &[u8],
    ) -> Vec<u8> {
        let offset = 14 + 40 + masks.len() * 4 + palette.len() * 4;
        let mut out = b"BM".to_vec();
        out.extend_from_slice(&((offset + pixels.len()) as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(offset as u32).to_le_bytes());
        out.extend_from_slice(&40_u32.to_le_bytes());
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        out.extend_from_slice(&1_u16.to_le_bytes());
        out.extend_from_slice(&bits.to_le_bytes());
        out.extend_from_slice(&compression.to_le_bytes());
        out.extend_from_slice(&[0; 12]);
        out.extend_from_slice(&(palette.len() as u32).to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        for mask in masks {
            out.extend_from_slice(&mask.to_le_bytes());
        }
        for entry in palette {
            out.extend_from_slice(entry);
        }
        out.extend_from_slice(pixels);
        out
    }

    fn decoded(bytes: &[u8]) -> Image {
        decode(bytes, &Limits::default()).unwrap()
    }

    #[test]
    fn decodes_24_bit_with_padding_bottom_up() {
        // 2x2: each row 6 bytes + 2 padding. Bottom row first.
        let pixels = [1, 2, 3, 4, 5, 6, 0, 0, 7, 8, 9, 10, 11, 12, 0, 0];
        let image = decoded(&bmp(2, 2, 24, 0, &[], &[], &pixels));
        assert_eq!(image.pixel_format(), PixelFormat::Rgb8);
        assert_eq!(image.data(), &[9, 8, 7, 12, 11, 10, 3, 2, 1, 6, 5, 4]);
    }

    #[test]
    fn decodes_top_down() {
        let pixels = [1, 2, 3, 0, 4, 5, 6, 0];
        let image = decoded(&bmp(1, -2, 24, 0, &[], &[], &pixels));
        assert_eq!(image.data(), &[3, 2, 1, 6, 5, 4]);
    }

    #[test]
    fn decodes_palettes() {
        // 1-bit, width 3: bits 101 then padding.
        let palette = [[0, 0, 0, 0], [255, 255, 255, 0]];
        let image = decoded(&bmp(3, 1, 1, 0, &palette, &[], &[0b1010_0000, 0, 0, 0]));
        assert_eq!(image.pixel_format(), PixelFormat::Gray8);
        assert_eq!(image.data(), &[255, 0, 255]);
        // 4-bit color palette.
        let palette = [[0, 0, 255, 0], [0, 255, 0, 0]];
        let image = decoded(&bmp(2, 1, 4, 0, &palette, &[], &[0x10, 0, 0, 0]));
        assert_eq!(image.data(), &[0, 255, 0, 255, 0, 0]);
    }

    #[test]
    fn decodes_rle8_and_rle4() {
        let palette: Vec<[u8; 4]> = (0..16).map(|i| [i * 10, i * 10, i * 10, 0]).collect();
        // RLE8 4x2. Bottom row: run of 2 x index 1, literal (3, 4, 7) padded to
        // an even length, whose third pixel falls outside the row; end of line.
        // Top row: run of 4 x index 5; end of bitmap.
        let stream = [2, 1, 0, 3, 3, 4, 7, 0, 0, 0, 4, 5, 0, 1];
        let image = decoded(&bmp(4, 2, 8, 1, &palette, &[], &stream));
        assert_eq!(image.data(), &[50, 50, 50, 50, 10, 10, 30, 40]);
        // RLE4: a run of 3 alternating indexes 1 and 2.
        let stream = [3, 0x12, 0, 1];
        let image = decoded(&bmp(3, 1, 4, 2, &palette, &[], &stream));
        assert_eq!(image.data(), &[10, 20, 10]);
    }

    #[test]
    fn decodes_bit_fields_and_16_bit() {
        // 565: pure green.
        let image = decoded(&bmp(1, 1, 16, 3, &[], &[0xF800, 0x07E0, 0x001F], &[0xE0, 0x07, 0, 0]));
        assert_eq!(image.data(), &[0, 255, 0]);
        // Default 555: pure blue.
        let image = decoded(&bmp(1, 1, 16, 0, &[], &[], &[0x1F, 0, 0, 0]));
        assert_eq!(image.data(), &[0, 0, 255]);
    }

    #[test]
    fn widens_narrow_channels_by_bit_replication() {
        use super::channel;
        assert_eq!(channel(0b1_1111, 0b1_1111), Some(255));
        assert_eq!(channel(0, 0b1_1111), Some(0));
        assert_eq!(channel(0b0_0111, 0b1_1111), Some(57)); // 00111 -> 00111001
        assert_eq!(channel(0b11_0100, 0b11_1111), Some(211)); // 110100 -> 11010011
        assert_eq!(channel(0b1, 0b1), Some(255));
        assert_eq!(channel(0x3FF, 0x3FF), Some(255)); // 10 bits keep the top 8
        assert_eq!(channel(1, 0), None);
    }

    #[test]
    fn keeps_fully_transparent_images() {
        let data = vec![10, 20, 30, 0, 40, 50, 60, 0];
        let image = Image::from_raw(2, 1, PixelFormat::Rgba8, data, &Limits::default()).unwrap();
        assert_eq!(decoded(&encode(&image).unwrap()), image);
    }

    #[test]
    fn treats_all_zero_alpha_as_opaque() {
        let image = decoded(&bmp(1, 1, 32, 0, &[], &[], &[1, 2, 3, 0]));
        assert_eq!(image.data(), &[3, 2, 1, 255]);
    }

    #[test]
    fn rejects_bad_input() {
        let limits = Limits::default();
        assert!(matches!(
            decode(&bmp(1, 1, 24, 4, &[], &[], &[0; 4]), &limits),
            Err(Error::UnsupportedFeature { .. })
        ));
        assert!(matches!(
            decode(&bmp(1, 1, 8, 0, &[], &[], &[0; 4]), &limits),
            Err(Error::Malformed { .. })
        ));
        assert!(matches!(
            decode(&bmp(-1, 1, 24, 0, &[], &[], &[0; 4]), &limits),
            Err(Error::Malformed { .. })
        ));
        assert!(matches!(
            decode(&bmp(1, 1, 7, 0, &[], &[], &[0; 4]), &limits),
            Err(Error::Malformed { .. })
        ));
        assert_eq!(decode(&bmp(4, 4, 24, 0, &[], &[], &[0; 4]), &limits), Err(Error::Truncated));
        assert_eq!(decode(b"BM", &limits), Err(Error::Truncated));
    }

    fn round_trip(format: PixelFormat, width: u32, height: u32) {
        let len = (width * height) as usize * usize::from(format.bytes_per_pixel());
        let data: Vec<u8> = (0..len).map(|i| (i * 31 % 256) as u8).collect();
        let image = Image::from_raw(width, height, format, data, &Limits::default()).unwrap();
        let decoded = decoded(&encode(&image).unwrap());
        let expected = image.to_pixel_format(decoded.pixel_format(), &Limits::default()).unwrap();
        assert_eq!(decoded, expected, "{format:?} {width}x{height}");
    }

    #[test]
    fn round_trips() {
        for (w, h) in [(1, 1), (3, 2), (5, 7)] {
            round_trip(PixelFormat::Gray8, w, h);
            round_trip(PixelFormat::Rgb8, w, h);
            round_trip(PixelFormat::Rgba8, w, h);
        }
    }

    #[test]
    fn truncated_input_never_panics() {
        let data: Vec<u8> = (0..60).map(|i: u32| (i * 7 % 256) as u8).collect();
        let image = Image::from_raw(5, 3, PixelFormat::Rgba8, data, &Limits::default()).unwrap();
        let encoded = encode(&image).unwrap();
        for end in 0..encoded.len() {
            let _ = decode(&encoded[..end], &Limits::default());
        }
    }
}
