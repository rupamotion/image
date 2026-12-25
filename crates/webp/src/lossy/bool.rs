//! The boolean entropy coder of VP8 (RFC 6386, section 7) and the cost of
//! coding bits with it.

#![allow(
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the coder's range stays within 1..=255 and its low bits within 32 bits"
)]

use rupamotion_image_core::{Error, Result};

/// Writes bools, each with the probability (out of 256) that it is 0.
#[derive(Debug)]
pub(crate) struct BoolWriter {
    out: Vec<u8>,
    range: u32,
    bottom: u32,
    bit_count: i32,
}

impl Default for BoolWriter {
    fn default() -> Self {
        Self { out: Vec::new(), range: 255, bottom: 0, bit_count: 24 }
    }
}

impl BoolWriter {
    /// Makes room for `bytes` more, so that writing them cannot run out of
    /// memory.
    pub(crate) fn reserve(&mut self, bytes: usize) -> Result<()> {
        self.out.try_reserve(bytes).map_err(|_| Error::OutOfMemory)
    }

    fn carry(&mut self) {
        for byte in self.out.iter_mut().rev() {
            if *byte == 255 {
                *byte = 0;
            } else {
                *byte += 1;
                return;
            }
        }
    }

    pub(crate) fn put(&mut self, prob: u8, bit: bool) {
        let split = 1 + (((self.range - 1) * u32::from(prob)) >> 8);
        if bit {
            self.bottom = self.bottom.wrapping_add(split);
            self.range -= split;
        } else {
            self.range = split;
        }
        while self.range < 128 {
            self.range <<= 1;
            if self.bottom & (1 << 31) != 0 {
                self.carry();
            }
            self.bottom <<= 1;
            self.bit_count -= 1;
            if self.bit_count == 0 {
                self.out.push((self.bottom >> 24) as u8);
                self.bottom &= (1 << 24) - 1;
                self.bit_count = 8;
            }
        }
    }

    /// `bits` bits of `value`, most significant first, each at even odds.
    pub(crate) fn literal(&mut self, value: u32, bits: u32) {
        for i in (0..bits).rev() {
            self.put(128, (value >> i) & 1 != 0);
        }
    }

    /// A flag, then the magnitude and sign when `value` is not zero.
    pub(crate) fn signed(&mut self, value: i32, bits: u32) {
        self.put(128, value != 0);
        if value != 0 {
            self.literal(value.unsigned_abs(), bits);
            self.put(128, value < 0);
        }
    }

    pub(crate) fn finish(mut self) -> Vec<u8> {
        let mut c = self.bit_count;
        let mut v = self.bottom;
        if v & (1 << (32 - c)) != 0 {
            self.carry();
        }
        v <<= c & 7;
        c >>= 3;
        while c > 0 {
            v <<= 8;
            c -= 1;
        }
        for _ in 0..4 {
            self.out.push((v >> 24) as u8);
            v <<= 8;
        }
        self.out
    }
}

/// Cost in 1/256 bit of coding 0 with probability `p` of 0 (index `p`), and
/// of coding 1 (index `256 + p`).
pub(crate) fn cost_table() -> &'static [u16; 512] {
    static TABLE: std::sync::OnceLock<[u16; 512]> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut t = [0_u16; 512];
        for p in 1..256 {
            let zero = -(f64::from(p) / 256.0).log2() * 256.0;
            let one = -(1.0 - f64::from(p) / 256.0).log2() * 256.0;
            if let Some(slot) = t.get_mut(p as usize) {
                *slot = zero.round() as u16;
            }
            if let Some(slot) = t.get_mut(256 + p as usize) {
                *slot = one.round() as u16;
            }
        }
        t
    })
}

/// Cost in 1/256 bit of `bit` at probability `prob`.
pub(crate) fn bit_cost(prob: u8, bit: bool) -> u32 {
    let index = usize::from(prob) + if bit { 256 } else { 0 };
    u32::from(cost_table().get(index).copied().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::BoolWriter;

    /// The decoder of RFC 6386, section 7.3.
    pub(crate) struct BoolReader<'a> {
        input: &'a [u8],
        pos: usize,
        value: u32,
        range: u32,
        bit_count: i32,
    }

    impl<'a> BoolReader<'a> {
        pub(crate) fn new(input: &'a [u8]) -> Self {
            let mut r = Self { input, pos: 0, value: 0, range: 255, bit_count: 0 };
            for _ in 0..2 {
                r.value = (r.value << 8) | u32::from(r.next());
            }
            r
        }

        fn next(&mut self) -> u8 {
            let b = self.input.get(self.pos).copied().unwrap_or(0);
            self.pos += 1;
            b
        }

        pub(crate) fn get(&mut self, prob: u8) -> bool {
            let split = 1 + (((self.range - 1) * u32::from(prob)) >> 8);
            let big_split = split << 8;
            let bit = if self.value >= big_split {
                self.range -= split;
                self.value -= big_split;
                true
            } else {
                self.range = split;
                false
            };
            while self.range < 128 {
                self.value <<= 1;
                self.range <<= 1;
                self.bit_count += 1;
                if self.bit_count == 8 {
                    self.bit_count = 0;
                    self.value |= u32::from(self.next());
                }
            }
            bit
        }
    }

    #[test]
    fn round_trips_bools() {
        let mut seed = 99_u32;
        let mut bits = Vec::new();
        let mut w = BoolWriter::default();
        for i in 0..20_000 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let prob = ((seed >> 16) % 255 + 1) as u8;
            let bit = (seed >> 8) % 256 >= u32::from(prob) || i % 97 == 0;
            w.put(prob, bit);
            bits.push((prob, bit));
        }
        let bytes = w.finish();
        let mut r = BoolReader::new(&bytes);
        for (i, &(prob, bit)) in bits.iter().enumerate() {
            assert_eq!(r.get(prob), bit, "bit {i}");
        }
    }
}
