//! Image size from file headers, without decoding any pixels.

use rupamotion_image_core::Format;

/// Width and height an encoded image declares in its header, or `None` when
/// `format` is not one this crate reads or the header is damaged.
///
/// These are the dimensions as stored. A JPEG with an Exif orientation may be
/// shown, and decoded, with width and height swapped.
///
/// ```
/// use rupamotion_image::{Format, dimensions};
///
/// assert_eq!(dimensions(b"P6 640 480 255\n", Format::Pnm), Some((640, 480)));
/// ```
#[must_use]
pub fn dimensions(bytes: &[u8], format: Format) -> Option<(u32, u32)> {
    let (width, height) = match format {
        Format::Png => (u32_be(bytes, 16)?, u32_be(bytes, 20)?),
        Format::Jpeg => jpeg(bytes)?,
        Format::WebP => webp(bytes)?,
        Format::Bmp => bmp(bytes)?,
        Format::Qoi => (u32_be(bytes, 4)?, u32_be(bytes, 8)?),
        Format::Pnm => pnm(bytes)?,
        Format::Tga => (u16_le(bytes, 12)?, u16_le(bytes, 14)?),
        _ => return None,
    };
    (width > 0 && height > 0).then_some((width, height))
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> Option<[u8; N]> {
    bytes.get(at..)?.first_chunk().copied()
}

fn u32_be(bytes: &[u8], at: usize) -> Option<u32> {
    array(bytes, at).map(u32::from_be_bytes)
}

fn u16_be(bytes: &[u8], at: usize) -> Option<u32> {
    array(bytes, at).map(|b| u32::from(u16::from_be_bytes(b)))
}

fn u16_le(bytes: &[u8], at: usize) -> Option<u32> {
    array(bytes, at).map(|b| u32::from(u16::from_le_bytes(b)))
}

/// The start-of-frame segment holds the size; the segments before it are skipped.
fn jpeg(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2_usize;
    loop {
        let [0xFF, marker] = array(bytes, at)? else { return None };
        // Any number of FF bytes may come before a marker.
        if marker == 0xFF {
            at = at.checked_add(1)?;
            continue;
        }
        let segment = at.checked_add(2)?;
        // SOF0 to SOF15, except DHT (C4), JPG (C8) and DAC (CC).
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let height = u16_be(bytes, segment.checked_add(3)?)?;
            let width = u16_be(bytes, segment.checked_add(5)?)?;
            return Some((width, height));
        }
        let length = usize::try_from(u16_be(bytes, segment)?).ok()?;
        at = segment.checked_add(length)?;
    }
}

/// The first chunk says which kind of WebP this is, and holds the size.
fn webp(bytes: &[u8]) -> Option<(u32, u32)> {
    match &array::<4>(bytes, 12)? {
        // A 3-byte frame tag and a start code, then 14 bits per side.
        b"VP8 " => Some((u16_le(bytes, 26)? & 0x3FFF, u16_le(bytes, 28)? & 0x3FFF)),
        // A signature byte, then 14 bits per side, minus one.
        b"VP8L" => {
            let bits = u32::from_le_bytes(array(bytes, 21)?);
            let side = |bits: u32| (bits & 0x3FFF).checked_add(1);
            Some((side(bits)?, side(bits >> 14)?))
        }
        // Flags, then 24 bits per side, minus one.
        b"VP8X" => {
            let side = |at: usize| {
                let [a, b, c] = array(bytes, at)?;
                u32::from_le_bytes([a, b, c, 0]).checked_add(1)
            };
            Some((side(24)?, side(27)?))
        }
        _ => None,
    }
}

fn bmp(bytes: &[u8]) -> Option<(u32, u32)> {
    // The oldest header has 16-bit sides.
    if u32::from_le_bytes(array(bytes, 14)?) == 12 {
        return Some((u16_le(bytes, 18)?, u16_le(bytes, 20)?));
    }
    // A negative height means rows go from top to bottom.
    let side = |at| array(bytes, at).map(|b| i32::from_le_bytes(b).unsigned_abs());
    Some((side(18)?, side(22)?))
}

/// Netpbm headers are text: words between white space, with `#` comments.
fn pnm(bytes: &[u8]) -> Option<(u32, u32)> {
    let mut rest = bytes;
    let mut word = || {
        loop {
            rest = rest.trim_ascii_start();
            if rest.first() != Some(&b'#') {
                break;
            }
            rest = rest.get(rest.iter().position(|&b| b == b'\n')?..)?;
        }
        let end = rest.iter().position(u8::is_ascii_whitespace).unwrap_or(rest.len());
        let (word, after) = rest.split_at_checked(end)?;
        rest = after;
        core::str::from_utf8(word).ok().filter(|word| !word.is_empty())
    };
    if word()? != "P7" {
        return Some((word()?.parse().ok()?, word()?.parse().ok()?));
    }
    let (mut width, mut height) = (None, None);
    while width.is_none() || height.is_none() {
        match word()? {
            "WIDTH" => width = Some(word()?.parse().ok()?),
            "HEIGHT" => height = Some(word()?.parse().ok()?),
            "ENDHDR" => return None,
            _ => {}
        }
    }
    width.zip(height)
}

#[cfg(test)]
mod tests {
    use super::dimensions;
    use crate::Format;

    #[test]
    fn reads_every_kind_of_webp() {
        let file = |chunk: &[u8]| [b"RIFF\0\0\0\0WEBP", chunk].concat();
        let lossy = file(b"VP8 \0\0\0\0\0\0\0\x9d\x01\x2a\x80\x42\xe0\x01");
        assert_eq!(dimensions(&lossy, Format::WebP), Some((640, 480)));
        let bits: u32 = 639 + (479 << 14);
        let lossless = [file(b"VP8L\0\0\0\0\x2f"), bits.to_le_bytes().to_vec()].concat();
        assert_eq!(dimensions(&lossless, Format::WebP), Some((640, 480)));
        let extended = file(b"VP8X\x0a\0\0\0\0\0\0\0\x7f\x02\0\xdf\x01\0");
        assert_eq!(dimensions(&extended, Format::WebP), Some((640, 480)));
    }

    #[test]
    fn reads_netpbm_with_comments_and_pam() {
        assert_eq!(dimensions(b"P5 # a 9 9\n #b\n12\n34 255\n", Format::Pnm), Some((12, 34)));
        let pam = b"P7\nDEPTH 3\nHEIGHT 5\n# x\nWIDTH 4\nENDHDR\n";
        assert_eq!(dimensions(pam, Format::Pnm), Some((4, 5)));
        assert_eq!(dimensions(b"P7\nWIDTH 4\nENDHDR\nHEIGHT 5\n", Format::Pnm), None);
    }

    #[test]
    fn damaged_headers_have_no_size() {
        for &format in Format::ALL {
            assert_eq!(dimensions(b"", format), None);
            assert_eq!(dimensions(&[0; 64], format), None);
            assert_eq!(dimensions(&[0xFF; 8], format), None);
        }
    }
}
