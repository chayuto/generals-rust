//! The Huffman trees of the video bundles.
//!
//! Sixteen fixed prefix codes (sixteen symbols each, lengths up to 7 bits, read least
//! significant bit first) give an index; each bundle then carries its own permutation that maps
//! the index to the value, read from the stream by [`Tree::read`].

use crate::bits::BitReader;

/// A prefix code over up to 16 symbols, decoded through a direct lookup table.
#[derive(Clone)]
pub struct Vlc {
    table: Vec<(u8, u8)>,
    bits: u32,
}

impl Vlc {
    /// `lens[i]` is the code length of symbol `i` and `codes[i]` its code, first bit lowest.
    pub fn new(lens: &[u8], codes: &[u8]) -> Vlc {
        let bits = lens.iter().copied().max().unwrap_or(1) as u32;
        let mut table = vec![(0u8, 0u8); 1 << bits];
        for (sym, (&l, &c)) in lens.iter().zip(codes).enumerate() {
            let l = l as u32;
            for hi in 0..(1usize << (bits - l)) {
                table[(c as usize) | (hi << l)] = (sym as u8, l as u8);
            }
        }
        Vlc { table, bits }
    }

    pub fn decode(&self, br: &mut BitReader) -> u8 {
        let (sym, len) = self.table[br.peek(self.bits) as usize];
        br.skip(len as u32);
        sym
    }
}

/// One bundle's code: which of the 16 prefix codes it uses, and its index to value map.
#[derive(Clone, Copy, Default)]
pub struct Tree {
    pub num: u8,
    pub syms: [u8; 16],
}

impl Tree {
    pub fn read(br: &mut BitReader) -> Tree {
        let mut t = Tree {
            num: br.get(4) as u8,
            syms: [0; 16],
        };
        if t.num == 0 {
            for (i, s) in t.syms.iter_mut().enumerate() {
                *s = i as u8;
            }
            return t;
        }
        if br.get1() {
            // the first symbols are listed, the rest follow in numeric order
            let len = br.get(3) as usize;
            let mut used = [false; 16];
            for i in 0..=len {
                let s = br.get(4) as u8;
                t.syms[i] = s;
                used[s as usize] = true;
            }
            let mut n = len;
            for (v, &u) in used.iter().enumerate() {
                if n >= 15 {
                    break;
                }
                if !u {
                    n += 1;
                    t.syms[n] = v as u8;
                }
            }
        } else {
            // a merge sort whose comparisons are read from the stream, `len + 1` passes
            let len = br.get(2);
            let mut a: [u8; 16] = std::array::from_fn(|i| i as u8);
            let mut b = [0u8; 16];
            for pass in 0..=len {
                let size = 1usize << pass;
                let mut t0 = 0;
                while t0 < 16 {
                    merge(br, &mut b[t0..], &a[t0..], size);
                    t0 += size << 1;
                }
                std::mem::swap(&mut a, &mut b);
            }
            t.syms = a;
        }
        t
    }

    pub fn decode(&self, vlcs: &[Vlc; 16], br: &mut BitReader) -> u8 {
        self.syms[vlcs[self.num as usize].decode(br) as usize]
    }
}

/// Merge the two runs `src[..size]` and `src[size..2 * size]`, one stream bit per choice.
fn merge(br: &mut BitReader, dst: &mut [u8], src: &[u8], size: usize) {
    let (mut i1, mut i2, mut o) = (0, size, 0);
    while i1 < size && i2 < 2 * size {
        if !br.get1() {
            dst[o] = src[i1];
            i1 += 1;
        } else {
            dst[o] = src[i2];
            i2 += 1;
        }
        o += 1;
    }
    while i1 < size {
        dst[o] = src[i1];
        i1 += 1;
        o += 1;
    }
    while i2 < 2 * size {
        dst[o] = src[i2];
        i2 += 1;
        o += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_a_prefix_code() {
        // symbol 0: "0", symbol 1: "10", symbol 2: "11" (first bit lowest)
        let v = Vlc::new(&[1, 2, 2], &[0, 1, 3]);
        // bits in order: 0, 1 0, 1 1 -> 0b11010 read from the low end
        let data = [0b0001_1010u8];
        let mut br = BitReader::new(&data);
        assert_eq!(v.decode(&mut br), 0);
        assert_eq!(v.decode(&mut br), 1);
        assert_eq!(v.decode(&mut br), 2);
        assert_eq!(br.bit_pos(), 5);
    }

    #[test]
    fn identity_tree_when_num_is_zero() {
        let mut br = BitReader::new(&[0x00]);
        let t = Tree::read(&mut br);
        assert_eq!(t.num, 0);
        assert_eq!(t.syms[7], 7);
    }

    #[test]
    fn listed_symbols_come_first() {
        // num = 3 (4 bits), listed form (1), len = 1 (3 bits), symbols 9 then 2 (4 bits each)
        let mut bits: u64 = 3;
        bits |= 1 << 4;
        bits |= 1 << 5;
        bits |= 9 << 8;
        bits |= 2 << 12;
        let bytes = bits.to_le_bytes();
        let mut br = BitReader::new(&bytes);
        let t = Tree::read(&mut br);
        assert_eq!(&t.syms[..5], &[9, 2, 0, 1, 3]);
        assert_eq!(t.syms[15], 15);
    }

    #[test]
    fn merge_pass_with_all_zero_bits_keeps_order() {
        // num = 1, merge form (0), len = 3: all comparisons read 0, so the order is unchanged
        let bytes = [0x01u8 | (3 << 5), 0, 0, 0, 0, 0, 0, 0];
        let mut br = BitReader::new(&bytes);
        let t = Tree::read(&mut br);
        for i in 0..16 {
            assert_eq!(t.syms[i], i as u8);
        }
    }
}
