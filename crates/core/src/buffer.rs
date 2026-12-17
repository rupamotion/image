//! Fallible allocation. Running out of memory is reported as
//! [`Error::OutOfMemory`] instead of aborting the process.

use crate::{Error, Result};

/// Allocates an empty vector that can hold `capacity` bytes without reallocating.
///
/// # Errors
///
/// [`Error::OutOfMemory`] if the memory cannot be allocated.
pub fn try_with_capacity(capacity: usize) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(capacity).map_err(|_| Error::OutOfMemory)?;
    Ok(buffer)
}

/// Allocates `len` zeroed bytes.
///
/// # Errors
///
/// [`Error::OutOfMemory`] if the memory cannot be allocated.
pub fn try_zeroed(len: usize) -> Result<Vec<u8>> {
    let mut buffer = try_with_capacity(len)?;
    buffer.resize(len, 0);
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::{try_with_capacity, try_zeroed};
    use crate::Error;

    #[test]
    fn allocates() {
        assert_eq!(try_zeroed(3), Ok(vec![0, 0, 0]));
        assert!(try_with_capacity(10).unwrap().capacity() >= 10);
    }

    #[test]
    fn reports_impossible_allocation() {
        assert_eq!(try_with_capacity(usize::MAX), Err(Error::OutOfMemory));
    }
}
