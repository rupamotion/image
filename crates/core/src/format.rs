/// Image file formats Rupamotion Image knows about.
///
/// Knowing a format does not mean this build can decode or encode it; that
/// depends on which codec features are enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Format {
    /// Portable Network Graphics.
    Png,
    /// JPEG (JFIF / Exif).
    Jpeg,
    /// WebP, lossy or lossless.
    WebP,
    /// Graphics Interchange Format.
    Gif,
    /// Windows bitmap.
    Bmp,
    /// Quite OK Image format.
    Qoi,
    /// Netpbm family: PBM, PGM, PPM and PAM.
    Pnm,
    /// Windows icon.
    Ico,
    /// Truevision TGA. Has no signature, so [`Format::detect`] never returns it.
    Tga,
    /// Tagged Image File Format, including `BigTIFF`.
    Tiff,
    /// AV1 Image File Format.
    Avif,
    /// HEIF/HEIC (HEVC-based).
    Heif,
    /// JPEG XL, bare codestream or container.
    JpegXl,
}

impl Format {
    /// Every known format.
    pub const ALL: [Self; 13] = [
        Self::Png,
        Self::Jpeg,
        Self::WebP,
        Self::Gif,
        Self::Bmp,
        Self::Qoi,
        Self::Pnm,
        Self::Ico,
        Self::Tga,
        Self::Tiff,
        Self::Avif,
        Self::Heif,
        Self::JpegXl,
    ];

    /// Detects the format from the first bytes of a file.
    ///
    /// 32 bytes are enough for every format except some AVIF/HEIF files, whose
    /// brand list can be longer; pass more to be safe. Never panics, whatever
    /// the input.
    #[must_use]
    pub fn detect(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Some(Self::Png),
            [0xFF, 0xD8, 0xFF, ..] => Some(Self::Jpeg),
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => Some(Self::WebP),
            [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(Self::Gif),
            [b'q', b'o', b'i', b'f', ..] if bytes.len() >= 14 => Some(Self::Qoi),
            [b'P', b'1'..=b'7', b' ' | b'\t' | b'\n' | b'\r', ..] => Some(Self::Pnm),
            [b'I', b'I', 42 | 43, 0, ..] | [b'M', b'M', 0, 42 | 43, ..] => Some(Self::Tiff),
            [0xFF, 0x0A, ..]
            | [
                0,
                0,
                0,
                0x0C,
                b'J',
                b'X',
                b'L',
                b' ',
                0x0D,
                0x0A,
                0x87,
                0x0A,
                ..,
            ] => Some(Self::JpegXl),
            [
                b'B',
                b'M',
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                _,
                h0,
                h1,
                h2,
                h3,
                ..,
            ] => {
                // The DIB header size identifies the bitmap header version.
                let header_size = u32::from_le_bytes([*h0, *h1, *h2, *h3]);
                matches!(header_size, 12 | 16 | 40 | 52 | 56 | 64 | 108 | 124).then_some(Self::Bmp)
            }
            // Reserved 0, type 1 (icon), image count > 0, first entry's reserved byte 0.
            [0, 0, 1, 0, c0, c1, _, _, _, 0, ..] if (*c0, *c1) != (0, 0) => Some(Self::Ico),
            [_, _, _, _, b'f', b't', b'y', b'p', ..] => detect_isobmff(bytes),
            _ => None,
        }
    }

    /// Short lowercase identifier, such as `"png"` or `"jxl"`. Stable across releases.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
            Self::WebP => "webp",
            Self::Gif => "gif",
            Self::Bmp => "bmp",
            Self::Qoi => "qoi",
            Self::Pnm => "pnm",
            Self::Ico => "ico",
            Self::Tga => "tga",
            Self::Tiff => "tiff",
            Self::Avif => "avif",
            Self::Heif => "heif",
            Self::JpegXl => "jxl",
        }
    }

    /// Human-readable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::WebP => "WebP",
            Self::Gif => "GIF",
            Self::Bmp => "BMP",
            Self::Qoi => "QOI",
            Self::Pnm => "Netpbm",
            Self::Ico => "ICO",
            Self::Tga => "TGA",
            Self::Tiff => "TIFF",
            Self::Avif => "AVIF",
            Self::Heif => "HEIF",
            Self::JpegXl => "JPEG XL",
        }
    }

    /// File extensions, lowercase and without the dot. The first is preferred.
    #[must_use]
    pub const fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Png => &["png"],
            Self::Jpeg => &["jpg", "jpeg", "jpe", "jfif"],
            Self::WebP => &["webp"],
            Self::Gif => &["gif"],
            Self::Bmp => &["bmp", "dib"],
            Self::Qoi => &["qoi"],
            Self::Pnm => &["pnm", "pbm", "pgm", "ppm", "pam"],
            Self::Ico => &["ico"],
            Self::Tga => &["tga"],
            Self::Tiff => &["tif", "tiff"],
            Self::Avif => &["avif"],
            Self::Heif => &["heic", "heif"],
            Self::JpegXl => &["jxl"],
        }
    }

    /// MIME type.
    #[must_use]
    pub const fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::WebP => "image/webp",
            Self::Gif => "image/gif",
            Self::Bmp => "image/bmp",
            Self::Qoi => "image/qoi",
            Self::Pnm => "image/x-portable-anymap",
            Self::Ico => "image/x-icon",
            Self::Tga => "image/x-tga",
            Self::Tiff => "image/tiff",
            Self::Avif => "image/avif",
            Self::Heif => "image/heif",
            Self::JpegXl => "image/jxl",
        }
    }

    /// Looks up a format by file extension, ignoring case and a leading dot.
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        let extension = extension.strip_prefix('.').unwrap_or(extension);
        Self::ALL.into_iter().find(|format| {
            format
                .extensions()
                .iter()
                .any(|e| e.eq_ignore_ascii_case(extension))
        })
    }

    /// Looks up a format by its [`id`](Self::id), ignoring case.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|format| format.id().eq_ignore_ascii_case(id))
    }
}

/// AVIF and HEIF share the ISO base media file format; the `ftyp` box brands tell them apart.
fn detect_isobmff(bytes: &[u8]) -> Option<Format> {
    let (size, _) = bytes.split_first_chunk::<4>()?;
    let size = usize::try_from(u32::from_be_bytes(*size)).ok()?;
    // Size 0 means the box runs to the end of the file.
    let end = if size == 0 {
        bytes.len()
    } else {
        size.min(bytes.len())
    };
    // Layout after the 8-byte box header: major brand, minor version, compatible brands.
    let body = bytes.get(8..end)?;
    let (major, rest) = body.split_first_chunk::<4>()?;
    let compatible = rest.get(4..).unwrap_or_default();
    let brands = || core::iter::once(major).chain(compatible.as_chunks::<4>().0);

    if brands().any(|brand| matches!(brand, b"avif" | b"avis")) {
        return Some(Format::Avif);
    }
    if brands().any(|brand| {
        matches!(
            brand,
            b"heic" | b"heix" | b"heim" | b"heis" | b"hevc" | b"hevx" | b"hevm" | b"hevs"
        )
    }) {
        return Some(Format::Heif);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::Format;

    fn samples() -> Vec<(Format, Vec<u8>)> {
        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&[0; 12]);
        bmp.extend_from_slice(&40u32.to_le_bytes());

        vec![
            (Format::Png, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec()),
            (Format::Jpeg, vec![0xFF, 0xD8, 0xFF, 0xE0]),
            (Format::WebP, b"RIFF\x24\0\0\0WEBPVP8 ".to_vec()),
            (Format::Gif, b"GIF89a\x01\0\x01\0".to_vec()),
            (Format::Gif, b"GIF87a".to_vec()),
            (Format::Qoi, b"qoif\0\0\0\x01\0\0\0\x01\x04\0".to_vec()),
            (Format::Pnm, b"P6\n1 1\n255\n".to_vec()),
            (Format::Pnm, b"P7\nWIDTH 1\n".to_vec()),
            (Format::Tiff, b"II*\0\x08\0\0\0".to_vec()),
            (Format::Tiff, b"MM\0*\0\0\0\x08".to_vec()),
            (Format::Tiff, b"II+\0\x08\0\0\0".to_vec()),
            (Format::JpegXl, vec![0xFF, 0x0A, 0xFA]),
            (Format::JpegXl, b"\0\0\0\x0cJXL \r\n\x87\n".to_vec()),
            (Format::Bmp, bmp),
            (Format::Ico, vec![0, 0, 1, 0, 1, 0, 16, 16, 0, 0]),
            (
                Format::Avif,
                b"\0\0\0\x1cftypavif\0\0\0\0avifmif1miaf".to_vec(),
            ),
            (Format::Avif, b"\0\0\0\x18ftypmif1\0\0\0\0avifmif1".to_vec()),
            (Format::Heif, b"\0\0\0\x18ftypheic\0\0\0\0mif1heic".to_vec()),
        ]
    }

    #[test]
    fn detects_every_sample() {
        for (expected, bytes) in samples() {
            assert_eq!(Format::detect(&bytes), Some(expected), "{bytes:02x?}");
        }
    }

    #[test]
    fn rejects_unknown_and_lookalikes() {
        let cases: [&[u8]; 9] = [
            b"",
            b"hello world",
            b"BM",                                   // too short for a DIB header
            b"BM\0\0\0\0\0\0\0\0\0\0\0\0\x07\0\0\0", // unknown DIB header size
            b"P8\n",                                 // not a Netpbm variant
            b"P6",                                   // no whitespace after magic
            &[0, 0, 1, 0, 0, 0, 16, 16, 0, 0],       // ICO with zero images
            b"\0\0\0\x14ftypmif1\0\0\0\0mif1",       // generic HEIF container, no codec brand
            b"\0\0\0\x10ftypisom\0\0\0\0",           // MP4
        ];
        for bytes in cases {
            assert_eq!(Format::detect(bytes), None, "{bytes:02x?}");
        }
    }

    #[test]
    fn truncated_input_never_panics() {
        for (_, bytes) in samples() {
            for end in 0..=bytes.len() {
                let _ = Format::detect(&bytes[..end]);
            }
        }
    }

    #[test]
    fn ftyp_box_size_bounds_brand_list() {
        // Box size 16 excludes the compatible brands that follow it.
        let bytes = b"\0\0\0\x10ftypmif1\0\0\0\0avif";
        assert_eq!(Format::detect(bytes), None);
        // Box size 0 runs to the end of the input.
        let bytes = b"\0\0\0\0ftypmif1\0\0\0\0avif";
        assert_eq!(Format::detect(bytes), Some(Format::Avif));
    }

    #[test]
    fn looks_up_by_extension_and_id() {
        assert_eq!(Format::from_extension("JPG"), Some(Format::Jpeg));
        assert_eq!(Format::from_extension(".webp"), Some(Format::WebP));
        assert_eq!(Format::from_extension("txt"), None);
        assert_eq!(Format::from_id("JXL"), Some(Format::JpegXl));
        for format in Format::ALL {
            assert_eq!(Format::from_id(format.id()), Some(format));
            assert_eq!(Format::from_extension(format.extensions()[0]), Some(format));
        }
    }
}
