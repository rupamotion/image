//! PNG chunk layout: reading the chunk list and writing chunks with CRCs.

use rupamotion_image_core::{Error, Reader, Result};

pub(crate) const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// A chunk's type and data, borrowed from the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Chunk<'a> {
    pub(crate) kind: [u8; 4],
    pub(crate) data: &'a [u8],
    /// Comes after the image data, where it must stay if copied.
    pub(crate) after_idat: bool,
}

impl Chunk<'_> {
    /// Ancillary chunks have a lowercase first letter.
    pub(crate) const fn is_ancillary(&self) -> bool {
        self.kind[0].is_ascii_lowercase()
    }

    /// May be copied unchanged into a file whose image data was modified.
    pub(crate) const fn is_safe_to_copy(&self) -> bool {
        self.kind[3].is_ascii_lowercase()
    }
}

/// Every chunk up to and including `IEND`, without ancillary chunks whose CRC
/// is wrong: decoders skip those, and copying one would give it a valid CRC.
/// The decoder verifies critical chunks while reading the image. It reads no
/// further than the image data, so damage after that only ends the list.
pub(crate) fn read_chunks(bytes: &[u8]) -> Result<Vec<Chunk<'_>>> {
    let mut chunks = Vec::new();
    let mut reader = Chunks::new(bytes)?;
    while let Some(chunk) = reader.next() {
        match chunk {
            Ok(chunk) => chunks.push(chunk),
            Err(_) if reader.seen_idat => break,
            Err(error) => return Err(error),
        }
    }
    Ok(chunks)
}

/// The ICC profile chunk's data, if the file has a usable one. Damage
/// elsewhere in the file is not reported.
pub(crate) fn find_profile(bytes: &[u8]) -> Option<&[u8]> {
    Chunks::new(bytes)
        .ok()?
        .map_while(Result::ok)
        .take_while(|chunk| !chunk.after_idat && &chunk.kind != b"IDAT")
        .find(|chunk| &chunk.kind == b"iCCP")
        .map(|chunk| chunk.data)
}

/// Reads chunks one by one, ending after `IEND` or an error.
struct Chunks<'a> {
    reader: Reader<'a>,
    seen_idat: bool,
    /// Another chunk came after the image data: a later `IDAT` is not part of it.
    idat_over: bool,
    done: bool,
}

impl<'a> Chunks<'a> {
    fn new(bytes: &'a [u8]) -> Result<Self> {
        let mut reader = Reader::new(bytes);
        if reader.array::<8>()? != SIGNATURE {
            return Err(Error::Malformed { reason: "missing PNG signature" });
        }
        Ok(Self { reader, seen_idat: false, idat_over: false, done: false })
    }

    /// The next chunk and whether its CRC is right (assumed for critical chunks).
    fn read(&mut self) -> Result<(Chunk<'a>, bool)> {
        let len = usize::try_from(self.reader.u32_be()?)
            .map_err(|_| Error::Malformed { reason: "PNG chunk too long" })?;
        let kind = self.reader.array::<4>()?;
        let data = self.reader.take(len)?;
        let crc = self.reader.u32_be()?;
        self.idat_over |= self.seen_idat && &kind != b"IDAT";
        let after_idat = self.idat_over;
        self.seen_idat |= &kind == b"IDAT";
        let chunk = Chunk { kind, data, after_idat };
        Ok((chunk, !chunk.is_ancillary() || crc == crc32(&[&kind, data])))
    }
}

impl<'a> Iterator for Chunks<'a> {
    type Item = Result<Chunk<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        while !self.done {
            match self.read() {
                Ok((chunk, intact)) => {
                    self.done = &chunk.kind == b"IEND";
                    if intact {
                        return Some(Ok(chunk));
                    }
                }
                Err(error) => {
                    self.done = true;
                    return Some(Err(error));
                }
            }
        }
        None
    }
}

#[allow(clippy::cast_possible_truncation, clippy::indexing_slicing, reason = "n < 256")]
const CRC_TABLE: [u32; 256] = {
    let mut table = [0_u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 == 0 { c >> 1 } else { 0xEDB8_8320 ^ (c >> 1) };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
};

/// CRC-32 as PNG uses it, over the chunk type and data.
pub(crate) fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = u32::MAX;
    for byte in parts.iter().flat_map(|part| part.iter()) {
        let index = usize::from(crc.to_le_bytes()[0] ^ byte);
        crc = CRC_TABLE.get(index).copied().unwrap_or(0) ^ (crc >> 8);
    }
    !crc
}

/// Appends a chunk. Data longer than 2^31 - 1 bytes is not allowed by PNG.
pub(crate) fn write_chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) -> Result<()> {
    let len = u32::try_from(data.len())
        .ok()
        .filter(|&len| len <= 0x7FFF_FFFF)
        .ok_or(Error::Unrepresentable { reason: "PNG chunk longer than 2 GiB" })?;
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[&kind, data]).to_be_bytes());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Chunk, SIGNATURE, crc32, read_chunks, write_chunk};

    #[test]
    fn computes_the_png_crc() {
        // The CRC of an IEND chunk is always AE 42 60 82.
        assert_eq!(crc32(&[b"IEND", b""]), 0xAE42_6082);
        assert_eq!(crc32(&[b"123456789"]), 0xCBF4_3926);
    }

    #[test]
    fn writes_and_reads_chunks() {
        let mut bytes = SIGNATURE.to_vec();
        write_chunk(&mut bytes, *b"tEXt", b"key\0value").unwrap();
        write_chunk(&mut bytes, *b"IEND", b"").unwrap();
        let chunks = read_chunks(&bytes).unwrap();
        assert_eq!(
            chunks,
            vec![
                Chunk { kind: *b"tEXt", data: b"key\0value", after_idat: false },
                Chunk { kind: *b"IEND", data: b"", after_idat: false },
            ]
        );
        assert!(chunks[0].is_ancillary() && chunks[0].is_safe_to_copy());
        assert!(!chunks[1].is_ancillary());
        assert!(read_chunks(&bytes[..bytes.len() - 1]).is_err(), "no image data before the damage");
        assert!(read_chunks(b"not a png").is_err());
    }

    #[test]
    fn skips_damaged_ancillary_chunks_and_notes_their_side() {
        let mut bytes = SIGNATURE.to_vec();
        write_chunk(&mut bytes, *b"tEXt", b"damaged").unwrap();
        let end = bytes.len();
        bytes[end - 1] ^= 1; // its CRC
        write_chunk(&mut bytes, *b"tIME", b"before").unwrap();
        write_chunk(&mut bytes, *b"IDAT", b"").unwrap();
        write_chunk(&mut bytes, *b"tEXt", b"after").unwrap();
        write_chunk(&mut bytes, *b"IEND", b"").unwrap();
        let found: Vec<_> =
            read_chunks(&bytes).unwrap().iter().map(|c| (c.kind, c.after_idat)).collect();
        assert_eq!(
            found,
            [(*b"tIME", false), (*b"IDAT", false), (*b"tEXt", true), (*b"IEND", true)]
        );
    }
}
