use crate::{Error, Result};

/// A cursor over untrusted input. Every read is bounds-checked and returns
/// [`Error::Truncated`] instead of panicking when the input is too short.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    /// Starts reading at the beginning of `data`.
    #[must_use]
    pub const fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    /// Bytes consumed so far.
    #[must_use]
    pub const fn position(&self) -> usize {
        self.pos
    }

    /// Bytes left to read.
    #[must_use]
    pub const fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    /// The unread part of the input.
    #[must_use]
    pub fn rest(&self) -> &'a [u8] {
        self.data.get(self.pos..).unwrap_or_default()
    }

    /// Moves to absolute offset `pos`.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`] if `pos` is past the end of the input.
    pub fn seek(&mut self, pos: usize) -> Result<()> {
        if pos > self.data.len() {
            return Err(Error::Truncated);
        }
        self.pos = pos;
        Ok(())
    }

    /// Reads the next `len` bytes.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`] if fewer than `len` bytes are left.
    pub fn take(&mut self, len: usize) -> Result<&'a [u8]> {
        let end = self.pos.checked_add(len).ok_or(Error::Truncated)?;
        let bytes = self.data.get(self.pos..end).ok_or(Error::Truncated)?;
        self.pos = end;
        Ok(bytes)
    }

    /// Skips `len` bytes.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`] if fewer than `len` bytes are left.
    pub fn skip(&mut self, len: usize) -> Result<()> {
        self.take(len).map(|_| ())
    }

    /// Reads the next `N` bytes as an array.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`] if fewer than `N` bytes are left.
    pub fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (array, _) = self.take(N)?.split_first_chunk::<N>().ok_or(Error::Truncated)?;
        Ok(*array)
    }

    /// Returns the next byte without consuming it.
    #[must_use]
    pub fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    /// Reads one byte.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`] at the end of the input.
    pub fn u8(&mut self) -> Result<u8> {
        self.array::<1>().map(|[byte]| byte)
    }

    /// Reads a little-endian `u16`.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`] if fewer than 2 bytes are left.
    pub fn u16_le(&mut self) -> Result<u16> {
        self.array().map(u16::from_le_bytes)
    }

    /// Reads a big-endian `u16`.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`] if fewer than 2 bytes are left.
    pub fn u16_be(&mut self) -> Result<u16> {
        self.array().map(u16::from_be_bytes)
    }

    /// Reads a little-endian `u32`.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`] if fewer than 4 bytes are left.
    pub fn u32_le(&mut self) -> Result<u32> {
        self.array().map(u32::from_le_bytes)
    }

    /// Reads a big-endian `u32`.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`] if fewer than 4 bytes are left.
    pub fn u32_be(&mut self) -> Result<u32> {
        self.array().map(u32::from_be_bytes)
    }

    /// Reads a little-endian `i32`.
    ///
    /// # Errors
    ///
    /// [`Error::Truncated`] if fewer than 4 bytes are left.
    pub fn i32_le(&mut self) -> Result<i32> {
        self.array().map(i32::from_le_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::Reader;
    use crate::Error;

    #[test]
    fn reads_values_in_order() {
        let mut reader = Reader::new(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        assert_eq!(reader.u8(), Ok(1));
        assert_eq!(reader.u16_le(), Ok(0x0302));
        assert_eq!(reader.u16_be(), Ok(0x0405));
        assert_eq!(reader.u32_le(), Ok(0x0908_0706));
        assert_eq!(reader.position(), 9);
        assert_eq!(reader.remaining(), 2);
        assert_eq!(reader.peek(), Some(10));
        assert_eq!(reader.rest(), &[10, 11]);
    }

    #[test]
    fn reports_truncation_without_moving() {
        let mut reader = Reader::new(&[1, 2, 3]);
        assert_eq!(reader.u32_be(), Err(Error::Truncated));
        assert_eq!(reader.position(), 0);
        assert_eq!(reader.take(usize::MAX), Err(Error::Truncated));
        assert_eq!(reader.seek(4), Err(Error::Truncated));
        assert_eq!(reader.seek(3), Ok(()));
        assert_eq!(reader.u8(), Err(Error::Truncated));
        assert_eq!(reader.rest(), &[] as &[u8]);
    }
}
