//! Huffman coding of quantized blocks (ITU T.81 §F.1.2): symbol statistics
//! for building optimal tables, and the bit stream itself.

#![allow(
    clippy::arithmetic_side_effects,
    reason = "bit counts stay below 64, coefficients within ±2047"
)]

use rupamotion_image_core::{Error, Result};

use crate::huffman::Table;

/// Bits needed for the magnitude of `value`: its JPEG size category.
#[allow(clippy::cast_possible_truncation, reason = "at most 32")]
pub(crate) const fn category(value: i32) -> u8 {
    (32 - value.unsigned_abs().leading_zeros()) as u8
}

/// The `size` low bits that code `value` after its category: the value
/// itself if positive, else its ones' complement.
#[allow(clippy::cast_sign_loss, reason = "masked to the category's bits")]
const fn magnitude_bits(value: i32, size: u8) -> u32 {
    let bits = if value < 0 { value.wrapping_sub(1) } else { value };
    (bits as u32) & (1_u32 << size).wrapping_sub(1)
}

/// Writes JPEG entropy-coded data: bits from the most significant, with
/// every 0xFF byte followed by a stuffed 0x00.
pub(crate) struct BitWriter {
    out: Vec<u8>,
    bits: u64,
    count: u32,
    /// Set once the output could not grow; what follows is dropped.
    out_of_memory: bool,
}

impl BitWriter {
    pub(crate) fn new(out: Vec<u8>) -> Self {
        Self { out, bits: 0, count: 0, out_of_memory: false }
    }

    /// Appends the low `count` bits of `value` (at most 24 at a time).
    pub(crate) fn put(&mut self, value: u32, count: u8) {
        if count == 0 {
            return;
        }
        let count = u32::from(count);
        self.bits = (self.bits << count) | u64::from(value & ((1 << count) - 1));
        self.count = self.count.saturating_add(count);
        while self.count >= 8 {
            self.count -= 8;
            #[allow(clippy::cast_possible_truncation, reason = "one byte")]
            let byte = (self.bits >> self.count) as u8;
            // Room for the byte and its stuffing. `reserve` would abort.
            if self.out.capacity() - self.out.len() < 2 && self.out.try_reserve(2).is_err() {
                self.out_of_memory = true;
                return;
            }
            self.out.push(byte);
            if byte == 0xFF {
                self.out.push(0);
            }
        }
    }

    /// Pads the last byte with 1 bits, as T.81 asks, and returns the bytes,
    /// or [`Error::OutOfMemory`] if they did not fit.
    pub(crate) fn finish(mut self) -> Result<Vec<u8>> {
        let pad = (8 - self.count % 8) % 8;
        #[allow(clippy::cast_possible_truncation, reason = "below 8")]
        self.put((1 << pad) - 1, pad as u8);
        if self.out_of_memory { Err(Error::OutOfMemory) } else { Ok(self.out) }
    }
}

/// Calls `emit(symbol, extra bits, extra bit count)` for each Huffman symbol
/// of one block in zigzag order: first the DC difference (with `dc` true),
/// then the AC run-length symbols.
fn symbols(block: &[i16; 64], previous_dc: i16, mut emit: impl FnMut(bool, u8, u32, u8)) {
    let diff = i32::from(block[0]) - i32::from(previous_dc);
    let size = category(diff);
    emit(true, size, magnitude_bits(diff, size), size);
    let mut run = 0_u8;
    for &coefficient in &block[1..] {
        if coefficient == 0 {
            run = run.saturating_add(1);
            continue;
        }
        while run >= 16 {
            emit(false, 0xF0, 0, 0); // ZRL: sixteen zeros
            run -= 16;
        }
        let value = i32::from(coefficient);
        let size = category(value);
        emit(false, (run << 4) | size, magnitude_bits(value, size), size);
        run = 0;
    }
    if run > 0 {
        emit(false, 0x00, 0, 0); // EOB
    }
}

/// Adds one block's symbols to the frequencies of its DC and AC tables,
/// given the DC coefficient of the previous block of the same component.
pub(crate) fn count(block: &[i16; 64], previous_dc: i16, dc: &mut [u32; 256], ac: &mut [u32; 256]) {
    symbols(block, previous_dc, |is_dc, symbol, _, _| {
        let table = if is_dc { &mut *dc } else { &mut *ac };
        if let Some(f) = table.get_mut(usize::from(symbol)) {
            *f = f.saturating_add(1);
        }
    });
}

/// Codes one block, given the DC coefficient of the previous block of the
/// same component.
pub(crate) fn encode_block(
    writer: &mut BitWriter,
    block: &[i16; 64],
    previous_dc: i16,
    dc: &Table,
    ac: &Table,
) {
    symbols(block, previous_dc, |is_dc, symbol, bits, size| {
        let table = if is_dc { dc } else { ac };
        let (code, length) = table.codes.get(usize::from(symbol)).copied().unwrap_or((0, 0));
        writer.put(u32::from(code), length);
        writer.put(bits, size);
    });
}

#[cfg(test)]
mod tests {
    use super::{BitWriter, category, magnitude_bits};

    #[test]
    fn categories_and_magnitudes_follow_t81() {
        assert_eq!([0, 1, -1, 2, 3, -3, 1023, -2047].map(category), [0, 1, 1, 2, 2, 2, 10, 11]);
        assert_eq!(magnitude_bits(3, 2), 0b11);
        assert_eq!(magnitude_bits(-3, 2), 0b00);
        assert_eq!(magnitude_bits(-2, 2), 0b01);
        assert_eq!(magnitude_bits(-1, 1), 0);
    }

    #[test]
    fn stuffs_ff_bytes_and_pads_with_ones() {
        let mut writer = BitWriter::new(Vec::new());
        writer.put(0xFF, 8);
        writer.put(0b101, 3);
        assert_eq!(writer.finish().unwrap(), vec![0xFF, 0x00, 0b1011_1111]);
    }
}
