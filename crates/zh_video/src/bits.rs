//! The bit reader of the Bink file format: bits are taken from the least significant end of
//! each byte first, so a value of `n` bits has its first bit in the lowest position.

/// A bit position over a byte slice. Reads past the end return zero bits and set a flag the
/// caller checks with [`BitReader::overrun`].
pub struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BitReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        BitReader { data, pos: 0 }
    }

    /// The next `n` bits (`n <= 32`) without consuming them.
    pub fn peek(&self, n: u32) -> u32 {
        debug_assert!(n <= 32);
        let byte = self.pos >> 3;
        let mut word = 0u64;
        for i in 0..8 {
            if let Some(&b) = self.data.get(byte + i) {
                word |= (b as u64) << (8 * i);
            }
        }
        let v = word >> (self.pos & 7);
        (v & ((1u64 << n) - 1)) as u32
    }

    pub fn skip(&mut self, n: u32) {
        self.pos += n as usize;
    }

    /// Take `n` bits (`n <= 32`); `get(0)` is zero.
    pub fn get(&mut self, n: u32) -> u32 {
        let v = self.peek(n);
        self.pos += n as usize;
        v
    }

    pub fn get1(&mut self) -> bool {
        self.get(1) != 0
    }

    pub fn bit_pos(&self) -> usize {
        self.pos
    }

    /// Skip to the next multiple of 32 bits (the planes and audio blocks start there).
    pub fn align32(&mut self) {
        self.pos = (self.pos + 31) & !31;
    }

    /// True once a read has gone past the last byte.
    pub fn overrun(&self) -> bool {
        self.pos > self.data.len() * 8
    }

    pub fn bits_left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_low_bits_first() {
        let mut br = BitReader::new(&[0b1010_0110, 0xFF, 0x01]);
        assert_eq!(br.get(3), 0b110);
        assert_eq!(br.get(5), 0b10100);
        assert_eq!(br.get(8), 0xFF);
        assert_eq!(br.get(1), 1);
        assert!(!br.overrun());
        br.get(16);
        assert!(br.overrun());
    }

    #[test]
    fn spans_bytes_and_aligns() {
        let mut br = BitReader::new(&[0x34, 0x12, 0x78, 0x56, 0xEF, 0xBE, 0xAD, 0xDE]);
        assert_eq!(br.get(4), 0x4);
        assert_eq!(br.get(16), 0x8123);
        br.align32();
        assert_eq!(br.bit_pos(), 32);
        assert_eq!(br.get(32), 0xDEAD_BEEF);
        assert_eq!(br.get(0), 0);
    }
}
