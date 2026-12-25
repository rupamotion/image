//! The one Exif field that decides how an image is shown: its orientation.
//! PNG, JPEG and WebP all store Exif as a TIFF structure.

/// The orientation (1 to 8) in a TIFF structure, or `None` without a valid one.
#[must_use]
pub fn orientation(tiff: &[u8]) -> Option<u16> {
    let at = orientation_at(tiff)?;
    u16::try_from(read(tiff, at, 2)?).ok().filter(|o| (1..=8).contains(o))
}

/// `tiff` with its orientation set to 1 (as stored), for pixels that were
/// already turned upright.
#[must_use]
pub fn upright(tiff: &[u8]) -> Vec<u8> {
    let mut out = tiff.to_vec();
    let one = if tiff.starts_with(b"MM") { 1_u16.to_be_bytes() } else { 1_u16.to_le_bytes() };
    if let Some(at) = orientation_at(tiff)
        && let Some(slot) = out.get_mut(at..at.saturating_add(2))
    {
        slot.copy_from_slice(&one);
    }
    out
}

/// What must stay of `tiff` when metadata goes: a structure with only the
/// orientation, or `None` when the image is upright anyway.
#[must_use]
pub fn orientation_only(tiff: &[u8]) -> Option<Vec<u8>> {
    let orientation = orientation(tiff).filter(|&o| o != 1)?;
    let mut out = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    out.extend_from_slice(&orientation.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    Some(out)
}

/// An `n`-byte unsigned value at `at`, in the structure's byte order.
fn read(tiff: &[u8], at: usize, n: usize) -> Option<u32> {
    let big = match tiff.get(..2)? {
        b"MM" => true,
        b"II" => false,
        _ => return None,
    };
    let bytes = tiff.get(at..at.checked_add(n)?)?;
    let push = |value: u32, &byte: &u8| (value << 8) | u32::from(byte);
    Some(if big { bytes.iter().fold(0, push) } else { bytes.iter().rev().fold(0, push) })
}

/// Where the value of tag 0x0112 is in the first directory.
fn orientation_at(tiff: &[u8]) -> Option<usize> {
    let ifd = usize::try_from(read(tiff, 4, 4)?).ok()?;
    let entries = usize::try_from(read(tiff, ifd, 2)?).ok()?;
    (0..entries).find_map(|i| {
        let entry = ifd.checked_add(2)?.checked_add(i.checked_mul(12)?)?;
        (read(tiff, entry, 2)? == 0x0112).then(|| entry.checked_add(8)).flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::{orientation, orientation_only, upright};

    const BIG: &[u8] = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0";

    #[test]
    fn reads_and_resets_orientation() {
        assert_eq!(orientation(BIG), Some(6));
        assert_eq!(orientation(&upright(BIG)), Some(1));
        assert_eq!(orientation(b"II*\0"), None);
        assert_eq!(orientation(b""), None);
    }

    #[test]
    fn keeps_only_a_turned_orientation() {
        let minimal = orientation_only(BIG).unwrap();
        assert_eq!(orientation(&minimal), Some(6));
        assert!(minimal.len() <= BIG.len());
        assert_eq!(orientation_only(&upright(BIG)), None);
    }
}
