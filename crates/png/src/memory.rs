//! Fallible allocation for element types other than bytes: buffers that grow
//! with the image must report [`Error::OutOfMemory`], not abort.

use rupamotion_image_core::{Error, Result};

/// `len` copies of `value`.
pub(crate) fn try_filled<T: Clone>(value: T, len: usize) -> Result<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(|_| Error::OutOfMemory)?;
    out.resize(len, value);
    Ok(out)
}

/// Appends `items`, growing `out` as `push` would.
pub(crate) fn try_extend<T: Copy>(out: &mut Vec<T>, items: &[T]) -> Result<()> {
    out.try_reserve(items.len()).map_err(|_| Error::OutOfMemory)?;
    out.extend_from_slice(items);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{try_extend, try_filled};
    use rupamotion_image_core::Error;

    #[test]
    fn reports_impossible_allocations() {
        assert_eq!(try_filled(7_u32, 2), Ok(vec![7, 7]));
        assert_eq!(try_filled(0_u32, usize::MAX), Err(Error::OutOfMemory));
        let mut list = vec![1];
        try_extend(&mut list, &[2, 3]).unwrap();
        assert_eq!(list, [1, 2, 3]);
    }
}
