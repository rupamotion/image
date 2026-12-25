//! Buffers that grow with the image: running out of memory for them is
//! reported as [`Error::OutOfMemory`] instead of aborting the process.

use rupamotion_image_core::{Error, Result};

/// An empty vector with room for exactly `len` elements.
pub(crate) fn with_capacity<T>(len: usize) -> Result<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(|_| Error::OutOfMemory)?;
    Ok(out)
}

/// `len` copies of `value`.
pub(crate) fn filled<T: Copy>(value: T, len: usize) -> Result<Vec<T>> {
    let mut out = with_capacity(len)?;
    out.resize(len, value);
    Ok(out)
}

/// A copy of `items`.
pub(crate) fn copied<T: Copy>(items: &[T]) -> Result<Vec<T>> {
    let mut out = with_capacity(items.len())?;
    out.extend_from_slice(items);
    Ok(out)
}

/// The items of `iter`, which must know its length exactly.
pub(crate) fn collected<T>(iter: impl ExactSizeIterator<Item = T>) -> Result<Vec<T>> {
    let mut out = with_capacity(iter.len())?;
    out.extend(iter);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{collected, copied, filled, with_capacity};
    use rupamotion_image_core::Error;

    #[test]
    fn allocates_or_reports() {
        assert_eq!(filled(7_u16, 3).unwrap(), [7, 7, 7]);
        assert_eq!(copied(&[1, 2]).unwrap(), [1, 2]);
        assert_eq!(collected((0..3).map(|v| v * 2)).unwrap(), [0, 2, 4]);
        assert_eq!(with_capacity::<u32>(usize::MAX / 2), Err(Error::OutOfMemory));
        assert_eq!(filled(0_u8, usize::MAX), Err(Error::OutOfMemory));
    }
}
