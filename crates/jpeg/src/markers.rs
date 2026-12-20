//! JPEG marker segments: reading the metadata of a file and writing segments.

use rupamotion_image_core::{Error, Result};

/// Segments before the image data that the encoder may carry over.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Metadata {
    /// The ICC color profile, reassembled from its `APP2` chunks.
    pub(crate) icc: Option<Vec<u8>>,
    /// The `APP1` Exif payload, from its TIFF header on.
    pub(crate) exif: Option<Vec<u8>>,
    /// Other segments worth keeping with the metadata: `APP1` XMP and comments,
    /// as (marker, payload).
    pub(crate) other: Vec<(u8, Vec<u8>)>,
}

impl Metadata {
    /// The Exif orientation (1 to 8), or 1 when there is none.
    pub(crate) fn orientation(&self) -> u16 {
        self.exif.as_deref().and_then(exif_orientation).filter(|o| (1..=8).contains(o)).unwrap_or(1)
    }
}

const EXIF_ID: &[u8] = b"Exif\0\0";
const ICC_ID: &[u8] = b"ICC_PROFILE\0";
const XMP_ID: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const SOS: u8 = 0xDA;
const EOI: u8 = 0xD9;
const APP1: u8 = 0xE1;
const APP2: u8 = 0xE2;
const COM: u8 = 0xFE;

/// The metadata segments before the first scan. Damaged files give what was
/// read before the damage: the decoder reports errors in the image itself.
pub(crate) fn read_metadata(bytes: &[u8]) -> Metadata {
    let mut metadata = Metadata::default();
    let mut icc_chunks: Vec<(u8, &[u8])> = Vec::new();
    let mut at = 2; // after SOI
    while let Some((marker, payload, next)) = segment(bytes, at) {
        match marker {
            APP1 if payload.starts_with(EXIF_ID) && metadata.exif.is_none() => {
                metadata.exif = payload.get(EXIF_ID.len()..).map(<[u8]>::to_vec);
            }
            APP1 if payload.starts_with(XMP_ID) => metadata.other.push((marker, payload.to_vec())),
            APP2 if payload.starts_with(ICC_ID) => {
                // Sequence number and chunk count, then the chunk.
                if let Some((&[sequence, _], chunk)) =
                    payload.get(ICC_ID.len()..).and_then(|rest| rest.split_first_chunk::<2>())
                {
                    icc_chunks.push((sequence, chunk));
                }
            }
            COM => metadata.other.push((marker, payload.to_vec())),
            _ => {}
        }
        if marker == SOS || marker == EOI {
            break;
        }
        at = next;
    }
    if !icc_chunks.is_empty() {
        icc_chunks.sort_by_key(|&(sequence, _)| sequence);
        metadata.icc = Some(icc_chunks.iter().flat_map(|&(_, chunk)| chunk).copied().collect());
    }
    metadata
}

/// The segment starting at `at`: its marker, payload and where the next starts.
fn segment(bytes: &[u8], at: usize) -> Option<(u8, &[u8], usize)> {
    let mut at = at;
    // Markers may be preceded by any number of 0xFF fill bytes.
    while bytes.get(at) == Some(&0xFF) && bytes.get(at.checked_add(1)?) == Some(&0xFF) {
        at = at.checked_add(1)?;
    }
    if bytes.get(at) != Some(&0xFF) {
        return None;
    }
    let marker = *bytes.get(at.checked_add(1)?)?;
    if marker == EOI {
        return Some((marker, &[], at.checked_add(2)?));
    }
    let length = bytes.get(at.checked_add(2)?..at.checked_add(4)?)?;
    let length = usize::from(u16::from_be_bytes([*length.first()?, *length.get(1)?]));
    let start = at.checked_add(4)?;
    let end = at.checked_add(2)?.checked_add(length)?;
    let payload = bytes.get(start..end)?;
    Some((marker, payload, end))
}

/// Reads tag 0x0112 (orientation) from IFD0 of a TIFF structure.
pub(crate) fn exif_orientation(tiff: &[u8]) -> Option<u16> {
    let at = orientation_value_at(tiff)?;
    u16::try_from(read_tiff(tiff, at, 2)?).ok()
}

/// `tiff` with its orientation tag set to 1 (as stored), for files whose
/// pixels were already turned upright.
pub(crate) fn upright_exif(tiff: &[u8]) -> Vec<u8> {
    let mut out = tiff.to_vec();
    let one = if tiff.starts_with(b"MM") { 1_u16.to_be_bytes() } else { 1_u16.to_le_bytes() };
    if let Some(at) = orientation_value_at(tiff)
        && let Some(slot) = out.get_mut(at..at.saturating_add(2))
    {
        slot.copy_from_slice(&one);
    }
    out
}

/// An `n`-byte unsigned value at `at`, in the TIFF structure's byte order.
fn read_tiff(tiff: &[u8], at: usize, n: usize) -> Option<u32> {
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let bytes = tiff.get(at..at.checked_add(n)?)?;
    Some(bytes.iter().enumerate().fold(0_u32, |value, (i, &byte)| {
        let shift = if big { 8 * (n - 1 - i) } else { 8 * i };
        value | (u32::from(byte) << shift)
    }))
}

/// Where the orientation tag's value is in `tiff`.
fn orientation_value_at(tiff: &[u8]) -> Option<usize> {
    let ifd = usize::try_from(read_tiff(tiff, 4, 4)?).ok()?;
    let entries = usize::try_from(read_tiff(tiff, ifd, 2)?).ok()?;
    (0..entries).find_map(|i| {
        let entry = ifd.checked_add(2)?.checked_add(i.checked_mul(12)?)?;
        (read_tiff(tiff, entry, 2)? == 0x0112).then(|| entry.checked_add(8)).flatten()
    })
}

/// A minimal Exif structure holding only `orientation`.
pub(crate) fn orientation_exif(orientation: u16) -> Vec<u8> {
    let mut tiff = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    tiff.extend_from_slice(&orientation.to_le_bytes());
    tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    tiff
}

/// Appends a marker segment. Payloads over 65 533 bytes cannot be stored.
pub(crate) fn write_segment(out: &mut Vec<u8>, marker: u8, payload: &[u8]) -> Result<()> {
    let length = u16::try_from(payload.len().saturating_add(2))
        .map_err(|_| Error::Unrepresentable { reason: "JPEG segment longer than 65 533 bytes" })?;
    out.extend_from_slice(&[0xFF, marker]);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(payload);
    Ok(())
}

/// Appends an ICC profile as `APP2` chunks.
pub(crate) fn write_icc(out: &mut Vec<u8>, icc: &[u8]) -> Result<()> {
    // Room in a segment after the identifier and two counter bytes.
    const CHUNK: usize = 65_533 - 12 - 2;
    let chunks: Vec<&[u8]> = icc.chunks(CHUNK).collect();
    let count = u8::try_from(chunks.len())
        .map_err(|_| Error::Unrepresentable { reason: "ICC profile too large for JPEG" })?;
    for (sequence, chunk) in (1_u8..).zip(chunks) {
        let mut payload = Vec::with_capacity(chunk.len().saturating_add(14));
        payload.extend_from_slice(ICC_ID);
        payload.extend_from_slice(&[sequence, count]);
        payload.extend_from_slice(chunk);
        write_segment(out, APP2, &payload)?;
    }
    Ok(())
}

/// Appends an Exif payload (from its TIFF header on) as `APP1`.
pub(crate) fn write_exif(out: &mut Vec<u8>, tiff: &[u8]) -> Result<()> {
    let mut payload = EXIF_ID.to_vec();
    payload.extend_from_slice(tiff);
    write_segment(out, APP1, &payload)
}

#[cfg(test)]
mod tests {
    use super::{read_metadata, upright_exif, write_exif, write_icc, write_segment};

    /// A little or big endian TIFF header with one IFD0 entry: orientation.
    #[allow(clippy::type_complexity, reason = "a pair of byte-order functions")]
    fn tiff(big: bool, orientation: u16) -> Vec<u8> {
        let (u16b, u32b): (fn(u16) -> [u8; 2], fn(u32) -> [u8; 4]) = if big {
            (u16::to_be_bytes, u32::to_be_bytes)
        } else {
            (u16::to_le_bytes, u32::to_le_bytes)
        };
        let mut t = if big { b"MM".to_vec() } else { b"II".to_vec() };
        t.extend(u16b(42));
        t.extend(u32b(8));
        t.extend(u16b(1));
        t.extend(u16b(0x0112));
        t.extend(u16b(3));
        t.extend(u32b(1));
        t.extend(u16b(orientation));
        t.extend([0, 0, 0, 0, 0, 0]);
        t
    }

    #[test]
    fn reads_icc_chunks_exif_and_orientation() {
        let icc: Vec<u8> = (0..150_000_u32).map(|i| (i % 251) as u8).collect();
        for big in [false, true] {
            let mut file = vec![0xFF, 0xD8];
            write_exif(&mut file, &tiff(big, 6)).unwrap();
            write_icc(&mut file, &icc).unwrap();
            write_segment(&mut file, 0xFE, b"hello").unwrap();
            file.extend_from_slice(&[0xFF, 0xDA, 0, 2, 0xFF, 0xD9]);
            let metadata = read_metadata(&file);
            assert_eq!(metadata.icc.as_deref(), Some(&icc[..]));
            assert_eq!(metadata.orientation(), 6);
            assert_eq!(metadata.other, vec![(0xFE, b"hello".to_vec())]);
            let upright = upright_exif(metadata.exif.as_deref().unwrap());
            let mut again = vec![0xFF, 0xD8];
            write_exif(&mut again, &upright).unwrap();
            assert_eq!(read_metadata(&again).orientation(), 1);
        }
    }

    #[test]
    fn survives_damaged_segments() {
        assert_eq!(read_metadata(&[0xFF, 0xD8, 0xFF, 0xE1, 0xFF]).exif, None);
        assert_eq!(read_metadata(&[0xFF, 0xD8]).orientation(), 1);
        let mut bad = vec![0xFF, 0xD8];
        write_exif(&mut bad, b"II*\0\xff\xff\xff\xff").unwrap();
        assert_eq!(read_metadata(&bad).orientation(), 1);
    }
}
