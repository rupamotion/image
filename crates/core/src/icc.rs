//! The part of ICC profiles that codecs must check: which color space a
//! profile describes. A profile may only be stored with samples of that space.

use crate::{Error, Result, buffer};

/// Largest profile carried from one file to another. Real ones are far
/// smaller; the cap keeps a tiny compressed profile from expanding without end.
pub const MAX_LEN: usize = 16 << 20;

/// Color space of the samples a profile describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileSpace {
    /// One gray channel.
    Gray,
    /// Red, green and blue.
    Rgb,
    /// Anything else, such as CMYK or Lab.
    Other,
}

/// The color space in a profile's header, or `None` when the bytes are not an
/// ICC profile.
#[must_use]
pub fn space(profile: &[u8]) -> Option<ProfileSpace> {
    // A 128-byte header with the space at 16 and the signature at 36.
    let header = profile.get(..128)?;
    if header.get(36..40)? != b"acsp" {
        return None;
    }
    Some(match header.get(16..20)? {
        b"GRAY" => ProfileSpace::Gray,
        b"RGB " => ProfileSpace::Rgb,
        _ => ProfileSpace::Other,
    })
}

/// A copy of `profile` when it is valid, within [`MAX_LEN`], and describes
/// gray samples (`gray`) or RGB samples (not `gray`); otherwise `None`.
///
/// # Errors
///
/// [`Error::OutOfMemory`].
pub fn matching(profile: &[u8], gray: bool) -> Result<Option<Vec<u8>>> {
    let wanted = if gray { ProfileSpace::Gray } else { ProfileSpace::Rgb };
    if profile.len() > MAX_LEN || space(profile) != Some(wanted) {
        return Ok(None);
    }
    let mut copy = buffer::try_with_capacity(profile.len()).map_err(|_| Error::OutOfMemory)?;
    copy.extend_from_slice(profile);
    Ok(Some(copy))
}

#[cfg(test)]
mod tests {
    use super::{ProfileSpace, matching, space};

    fn profile(name: [u8; 4]) -> Vec<u8> {
        let mut bytes = vec![0; 200];
        bytes[16..20].copy_from_slice(&name);
        bytes[36..40].copy_from_slice(b"acsp");
        bytes
    }

    #[test]
    fn reads_the_color_space() {
        assert_eq!(space(&profile(*b"RGB ")), Some(ProfileSpace::Rgb));
        assert_eq!(space(&profile(*b"GRAY")), Some(ProfileSpace::Gray));
        assert_eq!(space(&profile(*b"CMYK")), Some(ProfileSpace::Other));
        assert_eq!(space(b"not a profile"), None);
    }

    #[test]
    fn copies_only_a_profile_for_the_samples() {
        let rgb = profile(*b"RGB ");
        assert_eq!(matching(&rgb, false).unwrap(), Some(rgb.clone()));
        assert_eq!(matching(&rgb, true).unwrap(), None);
        assert_eq!(matching(&profile(*b"CMYK"), false).unwrap(), None);
    }
}
