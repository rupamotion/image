//! JPEG marker segments: finding the parts of a file, reading its metadata,
//! deciding what of it to keep, and writing segments.

use std::borrow::Cow;

use rupamotion_image_core::{Error, Result, buffer, exif};

/// What the encoder carries over from a source file, besides the color
/// profile, which travels with the image.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Metadata {
    /// The `APP1` Exif payload, from its TIFF header on.
    pub(crate) exif: Option<Vec<u8>>,
    /// Other application segments and comments, as (marker, payload).
    pub(crate) other: Vec<(u8, Vec<u8>)>,
    /// The JFIF unit byte, then the horizontal and vertical density.
    pub(crate) density: Option<(u8, [u8; 2], [u8; 2])>,
}

const EXIF_ID: &[u8] = b"Exif\0\0";
const ICC_ID: &[u8] = b"ICC_PROFILE\0";
const SOI: u8 = 0xD8;
const EOI: u8 = 0xD9;
const SOS: u8 = 0xDA;
const APP0: u8 = 0xE0;
const APP1: u8 = 0xE1;
const APP2: u8 = 0xE2;
const APP14: u8 = 0xEE;
const COM: u8 = 0xFE;

/// What a segment is for, as far as keeping it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Jfif,
    Exif,
    Icc,
    Adobe,
    /// Any other application segment, or a comment.
    Other,
    /// Tables, frame and scan headers: needed to decode.
    Coding,
    /// Markers T.81 reserves, which decoders skip.
    Reserved,
}

/// One marker segment of a file.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Segment<'a> {
    marker: u8,
    payload: &'a [u8],
    /// The bytes as stored, from the marker on, with a scan's coded data.
    whole: &'a [u8],
    /// Whether it follows the first scan header. Decoders have settled how
    /// the image looks by then, so an orientation or profile there is ignored.
    late: bool,
}

impl Segment<'_> {
    fn kind(&self) -> Kind {
        match self.marker {
            APP0 if self.payload.starts_with(b"JFIF\0") => Kind::Jfif,
            APP1 if self.payload.starts_with(EXIF_ID) => Kind::Exif,
            APP2 if self.payload.starts_with(ICC_ID) => Kind::Icc,
            APP14 if self.payload.starts_with(b"Adobe") => Kind::Adobe,
            APP0..=0xEF | COM => Kind::Other,
            0xC0..=0xDF => Kind::Coding,
            _ => Kind::Reserved,
        }
    }
}

/// The parts of a JPEG file. Damaged files give what can be told apart: the
/// decoder reports errors in the image itself.
#[derive(Debug)]
pub(crate) struct Layout<'a> {
    segments: Vec<Segment<'a>>,
    ended: bool,
    /// What follows the end of the image, such as the video of a Motion Photo.
    pub(crate) trailer: &'a [u8],
}

impl<'a> Layout<'a> {
    /// All parts of `bytes`.
    pub(crate) fn read(bytes: &'a [u8]) -> Self {
        Self::walk(bytes, false)
    }

    /// Only the parts before the first scan, which hold all that decides how
    /// the image looks.
    pub(crate) fn read_header(bytes: &'a [u8]) -> Self {
        Self::walk(bytes, true)
    }

    fn walk(bytes: &'a [u8], header_only: bool) -> Self {
        let mut layout = Self { segments: Vec::new(), ended: false, trailer: &[] };
        let mut late = false;
        let mut at = 2; // after SOI
        while let Some(start) = next_marker(bytes, at) {
            let after = start.saturating_add(2);
            let Some(&marker) = bytes.get(start.saturating_add(1)) else { break };
            match marker {
                EOI => {
                    layout.ended = true;
                    layout.trailer = bytes.get(after..).unwrap_or_default();
                    break;
                }
                // These stand alone, without a length.
                0x01 | 0xD0..=SOI => {
                    at = after;
                    continue;
                }
                _ => {}
            }
            let Some(&length) = bytes.get(after..).and_then(<[u8]>::first_chunk::<2>) else {
                break;
            };
            let end = after.saturating_add(usize::from(u16::from_be_bytes(length)).max(2));
            let Some(payload) = bytes.get(after.saturating_add(2)..end) else { break };
            late |= marker == SOS;
            at = if marker == SOS && !header_only { scan_end(bytes, end) } else { end };
            let whole = bytes.get(start..at).unwrap_or_default();
            layout.segments.push(Segment { marker, payload, whole, late });
            if late && header_only {
                break;
            }
        }
        layout
    }

    /// The first Exif structure, from its TIFF header on.
    fn exif(&self) -> Option<&'a [u8]> {
        let first = self.segments.iter().find(|s| !s.late && s.kind() == Kind::Exif)?;
        first.payload.get(EXIF_ID.len()..)
    }

    /// The Exif orientation (1 to 8), or 1 when there is none.
    pub(crate) fn orientation(&self) -> u16 {
        self.exif().and_then(exif::orientation).unwrap_or(1)
    }

    /// The color profile, put together from its chunks; `None` if they do not
    /// make up exactly one profile, as a part of one would give wrong colors.
    pub(crate) fn icc(&self) -> Option<Vec<u8>> {
        let mut chunks = Vec::new();
        for segment in self.segments.iter().filter(|s| !s.late && s.kind() == Kind::Icc) {
            let (&[sequence, count], chunk) =
                segment.payload.get(ICC_ID.len()..)?.split_first_chunk::<2>()?;
            chunks.push((sequence, count, chunk));
        }
        chunks.sort_by_key(|&(sequence, _, _)| sequence);
        let total = u8::try_from(chunks.len()).ok().filter(|&n| n > 0)?;
        let complete = (1..=total)
            .zip(&chunks)
            .all(|(expected, &(sequence, count, _))| sequence == expected && count == total);
        complete.then(|| chunks.iter().flat_map(|&(_, _, chunk)| chunk).copied().collect())
    }

    /// What encoding the image again carries over: the density always, the
    /// rest only with `keep`.
    pub(crate) fn metadata(&self, keep: bool) -> Metadata {
        let density = self.segments.iter().find(|s| s.kind() == Kind::Jfif).and_then(|s| {
            let &[unit, x0, x1, y0, y1] = s.payload.get(7..12)?.first_chunk::<5>()?;
            (unit <= 2 && [x0, x1] != [0, 0] && [y0, y1] != [0, 0]).then_some((
                unit,
                [x0, x1],
                [y0, y1],
            ))
        });
        let mut metadata = Metadata { density, ..Metadata::default() };
        if keep {
            metadata.exif = self.exif().map(<[u8]>::to_vec);
            metadata.other = self
                .segments
                .iter()
                // JFXX only holds a thumbnail of the stored image.
                .filter(|s| s.kind() == Kind::Other && !s.payload.starts_with(b"JFXX\0"))
                .map(|s| (s.marker, s.payload.to_vec()))
                .collect();
        }
        metadata
    }

    /// Whether keeping all metadata leaves no way to change the file. A
    /// Multi-Picture index holds offsets into the file, which would go stale;
    /// an orientation or profile that decoders ignore because it follows a
    /// scan would come to life in the header.
    pub(crate) fn is_fixed(&self) -> bool {
        self.segments.iter().any(|s| {
            (s.marker == APP2 && s.payload.starts_with(b"MPF\0"))
                || (s.late && matches!(s.kind(), Kind::Jfif | Kind::Exif | Kind::Icc | Kind::Adobe))
        })
    }

    /// The payload to write for a metadata segment, if it stays. Without
    /// `keep`, that is only what decides how the image looks.
    fn kept(&self, segment: &Segment<'a>, keep: bool) -> Option<Cow<'a, [u8]>> {
        let payload = segment.payload;
        if keep {
            return Some(Cow::Borrowed(payload));
        }
        if segment.late {
            return None;
        }
        match segment.kind() {
            Kind::Icc | Kind::Adobe => Some(Cow::Borrowed(payload)),
            // The header without its thumbnail, whose size is in the last two bytes.
            Kind::Jfif => Some(match payload.first_chunk::<14>() {
                Some(&[ref fields @ .., _, _]) if payload.len() > 14 => {
                    Cow::Owned([fields.as_slice(), &[0, 0]].concat())
                }
                _ => Cow::Borrowed(payload),
            }),
            // Pixels stay as stored, so their orientation must stay too. Only
            // the first Exif segment counts.
            Kind::Exif => {
                let tiff = payload.get(EXIF_ID.len()..)?;
                if !self.exif().is_some_and(|first| std::ptr::eq(first, tiff)) {
                    return None;
                }
                let minimal = exif::orientation_only(tiff)?;
                Some(if tiff.len() <= minimal.len() {
                    Cow::Borrowed(payload)
                } else {
                    Cow::Owned([EXIF_ID, &minimal].concat())
                })
            }
            _ => None,
        }
    }

    /// SOI and the metadata segments that stay, for coding the image again.
    pub(crate) fn header(&self, keep: bool) -> Result<Vec<u8>> {
        let mut out = vec![0xFF, SOI];
        for segment in &self.segments {
            if matches!(segment.kind(), Kind::Coding | Kind::Reserved) {
                continue;
            }
            if let Some(payload) = self.kept(segment, keep) {
                write_segment(&mut out, segment.marker, &payload)?;
            }
        }
        Ok(out)
    }

    /// The file without the metadata and trailer, its image data untouched.
    pub(crate) fn stripped(&self) -> Result<Vec<u8>> {
        let length = self.segments.iter().fold(4_usize, |n, s| n.saturating_add(s.whole.len()));
        let mut out = buffer::try_with_capacity(length)?;
        out.extend_from_slice(&[0xFF, SOI]);
        for segment in &self.segments {
            match segment.kind() {
                Kind::Coding => out.extend_from_slice(segment.whole),
                Kind::Reserved => {}
                _ => {
                    if let Some(payload) = self.kept(segment, false) {
                        write_segment(&mut out, segment.marker, &payload)?;
                    }
                }
            }
        }
        if self.ended {
            out.extend_from_slice(&[0xFF, EOI]);
        }
        Ok(out)
    }
}

/// Where the next marker starts, from `at` on: at the last 0xFF before a byte
/// other than 0 and 0xFF. Decoders skip stray bytes between segments.
fn next_marker(bytes: &[u8], at: usize) -> Option<usize> {
    let found = bytes
        .get(at..)?
        .windows(2)
        .position(|pair| matches!(*pair, [0xFF, marker] if marker != 0 && marker != 0xFF))?;
    at.checked_add(found)
}

/// Where a scan's coded data ends: at the next marker other than a restart,
/// or the end of the file.
fn scan_end(bytes: &[u8], mut at: usize) -> usize {
    while let Some(marker) = next_marker(bytes, at) {
        if !matches!(bytes.get(marker.saturating_add(1)), Some(0xD0..=0xD7)) {
            return marker;
        }
        at = marker.saturating_add(2);
    }
    bytes.len()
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
    for (sequence, chunk) in (1..=count).zip(chunks) {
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
    use super::{Layout, write_exif, write_icc, write_segment};
    use rupamotion_image_core::exif;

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
            let layout = Layout::read_header(&file);
            assert_eq!(layout.icc().as_deref(), Some(&icc[..]));
            assert_eq!(layout.orientation(), 6);
            let metadata = layout.metadata(true);
            assert_eq!(metadata.other, vec![(0xFE, b"hello".to_vec())]);
            let upright = exif::upright(metadata.exif.as_deref().unwrap());
            let mut again = vec![0xFF, 0xD8];
            write_exif(&mut again, &upright).unwrap();
            assert_eq!(Layout::read(&again).orientation(), 1);
        }
    }

    #[test]
    fn survives_damaged_segments() {
        assert_eq!(Layout::read(&[0xFF, 0xD8, 0xFF, 0xE1, 0xFF]).metadata(true).exif, None);
        assert_eq!(Layout::read(&[0xFF, 0xD8]).orientation(), 1);
        let mut bad = vec![0xFF, 0xD8];
        write_exif(&mut bad, b"II*\0\xff\xff\xff\xff").unwrap();
        assert_eq!(Layout::read(&bad).orientation(), 1);
    }

    /// A file with one profile chunk per (sequence, count) pair.
    fn chunks(list: &[(u8, u8)]) -> Vec<u8> {
        let mut file = vec![0xFF, 0xD8];
        for &(sequence, count) in list {
            let payload = [b"ICC_PROFILE\0".as_slice(), &[sequence, count, sequence]].concat();
            write_segment(&mut file, 0xE2, &payload).unwrap();
        }
        file
    }

    #[test]
    fn refuses_a_damaged_list_of_profile_chunks() {
        let icc = |list: &[(u8, u8)]| Layout::read(&chunks(list)).icc();
        assert_eq!(icc(&[(1, 1)]), Some(vec![1]));
        assert_eq!(icc(&[(2, 2), (1, 2)]), Some(vec![1, 2]));
        assert_eq!(icc(&[]), None);
        assert_eq!(icc(&[(1, 2)]), None, "missing chunk");
        assert_eq!(icc(&[(1, 2), (1, 2)]), None, "duplicate");
        assert_eq!(icc(&[(1, 3), (3, 3)]), None, "gap");
        assert_eq!(icc(&[(1, 2), (2, 3)]), None, "different counts");
        assert_eq!(icc(&[(0, 1)]), None, "sequence starts at 1");
    }

    #[test]
    fn finds_scans_restarts_and_the_trailer() {
        let mut file = vec![0xFF, 0xD8];
        write_segment(&mut file, 0xFE, b"a").unwrap();
        let scan = [0xFF, 0xDA, 0, 2, 1, 0xFF, 0, 2, 0xFF, 0xD0, 3];
        file.extend_from_slice(&scan);
        write_segment(&mut file, 0xFE, b"b").unwrap();
        file.extend_from_slice(&scan);
        file.extend_from_slice(&[0xFF, 0xD9, 7, 8]);
        let layout = Layout::read(&file);
        assert_eq!(layout.trailer, [7, 8]);
        assert_eq!(layout.metadata(true).other.len(), 2);
        let expected = [&[0xFF, 0xD8], &scan[..], &scan[..], &[0xFF, 0xD9]].concat();
        assert_eq!(layout.stripped().unwrap(), expected);
    }
}
