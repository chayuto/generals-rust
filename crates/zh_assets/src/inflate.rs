//! zlib streams (RFC 1950/1951), for the `ZL1`..`ZL9` blobs of
//! `CompressionManager::decompressData` that `zh_common::io::compression` leaves
//! unsupported. One retail map is stored this way.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InflateError {
    /// Not a zlib header, a reserved block type or an impossible code.
    Corrupt,
    /// The stream ends early.
    Truncated,
    /// The Adler-32 trailer does not match the output.
    Checksum,
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    bit: u32,
    count: u32,
}

impl<'a> Bits<'a> {
    fn need(&mut self, n: u32) -> Result<(), InflateError> {
        while self.count < n {
            let b = *self.data.get(self.at).ok_or(InflateError::Truncated)?;
            self.at += 1;
            self.bit |= u32::from(b) << self.count;
            self.count += 8;
        }
        Ok(())
    }

    fn take(&mut self, n: u32) -> Result<u32, InflateError> {
        if n == 0 {
            return Ok(0);
        }
        self.need(n)?;
        let v = self.bit & ((1u32 << n) - 1);
        self.bit >>= n;
        self.count -= n;
        Ok(v)
    }
}

/// A canonical Huffman code: symbol counts per length and the symbols in code order.
struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Result<Huffman, InflateError> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            counts[usize::from(l)] += 1;
        }
        counts[0] = 0;
        let mut offsets = [0u16; 16];
        for i in 1..16 {
            offsets[i] = offsets[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[usize::from(offsets[usize::from(l)])] = sym as u16;
                offsets[usize::from(l)] += 1;
            }
        }
        Ok(Huffman { counts, symbols })
    }

    fn decode(&self, bits: &mut Bits) -> Result<u16, InflateError> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= bits.take(1)? as i32;
            let count = i32::from(self.counts[len]);
            if code - count < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(InflateError::Corrupt)
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

fn codes(
    bits: &mut Bits,
    out: &mut Vec<u8>,
    lit: &Huffman,
    dist: &Huffman,
) -> Result<(), InflateError> {
    loop {
        let sym = usize::from(lit.decode(bits)?);
        match sym {
            0..=255 => out.push(sym as u8),
            256 => return Ok(()),
            _ => {
                let s = sym - 257;
                if s >= 29 {
                    return Err(InflateError::Corrupt);
                }
                let len =
                    usize::from(LENGTH_BASE[s]) + bits.take(u32::from(LENGTH_EXTRA[s]))? as usize;
                let d = usize::from(dist.decode(bits)?);
                if d >= 30 {
                    return Err(InflateError::Corrupt);
                }
                let back =
                    usize::from(DIST_BASE[d]) + bits.take(u32::from(DIST_EXTRA[d]))? as usize;
                if back > out.len() {
                    return Err(InflateError::Corrupt);
                }
                for _ in 0..len {
                    out.push(out[out.len() - back]);
                }
            }
        }
    }
}

/// Raw deflate (RFC 1951).
fn inflate_raw(data: &[u8], out: &mut Vec<u8>) -> Result<usize, InflateError> {
    let mut bits = Bits {
        data,
        at: 0,
        bit: 0,
        count: 0,
    };
    loop {
        let last = bits.take(1)?;
        match bits.take(2)? {
            0 => {
                // Stored: drop to a byte boundary, then LEN and NLEN.
                bits.bit = 0;
                bits.count = 0;
                let head = data
                    .get(bits.at..bits.at + 4)
                    .ok_or(InflateError::Truncated)?;
                let len = usize::from(u16::from_le_bytes([head[0], head[1]]));
                let nlen = u16::from_le_bytes([head[2], head[3]]);
                if nlen != !(len as u16) {
                    return Err(InflateError::Corrupt);
                }
                bits.at += 4;
                let body = data
                    .get(bits.at..bits.at + len)
                    .ok_or(InflateError::Truncated)?;
                out.extend_from_slice(body);
                bits.at += len;
            }
            1 => {
                let mut l = [8u8; 288];
                l[144..256].fill(9);
                l[256..280].fill(7);
                let lit = Huffman::new(&l)?;
                let dist = Huffman::new(&[5u8; 30])?;
                codes(&mut bits, out, &lit, &dist)?;
            }
            2 => {
                let hlit = bits.take(5)? as usize + 257;
                let hdist = bits.take(5)? as usize + 1;
                let hclen = bits.take(4)? as usize + 4;
                const ORDER: [usize; 19] = [
                    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                ];
                let mut cl = [0u8; 19];
                for &o in ORDER.iter().take(hclen) {
                    cl[o] = bits.take(3)? as u8;
                }
                let clh = Huffman::new(&cl)?;
                let mut lengths = vec![0u8; hlit + hdist];
                let mut i = 0;
                while i < hlit + hdist {
                    let sym = clh.decode(&mut bits)?;
                    let (value, repeat) = match sym {
                        0..=15 => (sym as u8, 1),
                        16 => {
                            if i == 0 {
                                return Err(InflateError::Corrupt);
                            }
                            (lengths[i - 1], 3 + bits.take(2)? as usize)
                        }
                        17 => (0, 3 + bits.take(3)? as usize),
                        _ => (0, 11 + bits.take(7)? as usize),
                    };
                    if i + repeat > hlit + hdist {
                        return Err(InflateError::Corrupt);
                    }
                    lengths[i..i + repeat].fill(value);
                    i += repeat;
                }
                let lit = Huffman::new(&lengths[..hlit])?;
                let dist = Huffman::new(&lengths[hlit..])?;
                codes(&mut bits, out, &lit, &dist)?;
            }
            _ => return Err(InflateError::Corrupt),
        }
        if last == 1 {
            // Whole bytes the bit buffer still holds were read ahead.
            return Ok(bits.at - (bits.count / 8) as usize);
        }
    }
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// A zlib stream: the two-byte header, deflate data and the Adler-32 trailer.
pub fn zlib_decompress(data: &[u8]) -> Result<Vec<u8>, InflateError> {
    if data.len() < 2 {
        return Err(InflateError::Truncated);
    }
    let (cmf, flg) = (data[0], data[1]);
    if cmf & 15 != 8 || (u16::from(cmf) * 256 + u16::from(flg)) % 31 != 0 || flg & 0x20 != 0 {
        return Err(InflateError::Corrupt);
    }
    let mut out = Vec::new();
    let used = inflate_raw(&data[2..], &mut out)?;
    let trailer = data
        .get(2 + used..2 + used + 4)
        .ok_or(InflateError::Truncated)?;
    if u32::from_be_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]) != adler32(&out) {
        return Err(InflateError::Checksum);
    }
    Ok(out)
}

/// `CompressionManager::decompressData` for a `ZL1`..`ZL9` blob: the header carries
/// the decompressed length. `None` for anything else.
pub fn decompress_zl(blob: &[u8]) -> Option<Result<Vec<u8>, InflateError>> {
    if blob.len() < 8 || !(blob[..2] == *b"ZL" && (b'1'..=b'9').contains(&blob[2]) && blob[3] == 0)
    {
        return None;
    }
    let declared = u32::from_le_bytes([blob[4], blob[5], blob[6], blob[7]]) as usize;
    Some(zlib_decompress(&blob[8..]).and_then(|v| {
        if v.len() == declared {
            Ok(v)
        } else {
            Err(InflateError::Corrupt)
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn sample() -> Vec<u8> {
        let mut v: Vec<u8> = (0..600usize)
            .map(|i| ((i * 7 + i / 5) % 251) as u8)
            .collect();
        for _ in 0..40 {
            v.extend_from_slice(b"abcabcabc");
        }
        v
    }

    #[test]
    fn fixed_block() {
        let z = hex("78dacb48cdc9c957c8402701680308b1");
        assert_eq!(zlib_decompress(&z).unwrap(), b"hello hello hello hello");
    }

    #[test]
    fn dynamic_block() {
        let z = hex("78daedcfe73610000080517b1695480b95bd5291a644c326524629a365af764654b46dda7b08953ddba8144db2498306edf9cbf95ec22fe7dc17b802e232f2e35475a6ce34b5b05fb6d2c73f6cdbcef884f49317b20bcaef3e7cdad8f1bef7a7a084acc27835dd69b3e65b3a2cf7581310be3d666f62c6a98b398515f76a9e357576f7fd12921c364a495dcf70b699d51297556b0337ee88dd9774e4f4a5ab45372a1f3d6f7eddf3e5b7b0d47045650d7da339e6d68eaeabd7056d8ad8b53ff9e899cbd78a6f563d7ed1d2f5e1eb1f11e911a35534274f9fbbc0c6c9cd737df0e6c8dd07528e9dcdbc5e72abbaf665eb9b8fdffe8a0e911b3341cbc0d864a1ed5277af0d215ba2f61c4c3d7eee4a6ee9edfb75f56d6f3f7dff273674e4d889da5366cc5b64e7bcc2db37746b74dca1b413e7b3f2caee3c78d2d0feeef38fff9c27715eccd98ff361cef99c5f7116e0accad982b33fe704ce059c1b390b7256e36cc939807322e742ce4d9c8538ab73b6e21cc839897311e766cec29c35385b730ee29cccb998730b6711ce9a9c6d3807734ee15cc2b995b328672dceb69c4338a7722ee5dcc6598cb336673bcea19cd33897716ee72cce5987b33de730cee99ccb39777096e0accbd9817338e70cce159c3b394b72d6f3f4f21e3400fa01c9a7abe2");
        assert_eq!(zlib_decompress(&z).unwrap(), sample());
        let mut bad = z.clone();
        let n = bad.len();
        bad[n - 1] ^= 1;
        assert_eq!(zlib_decompress(&bad), Err(InflateError::Checksum));
        assert_eq!(
            zlib_decompress(&z[..z.len() - 9]),
            Err(InflateError::Truncated)
        );
    }

    #[test]
    fn stored_block_and_manager_header() {
        // 78 01, a final stored block of "abc", Adler-32 of "abc".
        let mut z = hex("7801010300fcff616263024d0127");
        assert_eq!(zlib_decompress(&z).unwrap(), b"abc");
        let mut blob = b"ZL5\0".to_vec();
        blob.extend_from_slice(&3u32.to_le_bytes());
        blob.append(&mut z);
        assert_eq!(decompress_zl(&blob).unwrap().unwrap(), b"abc");
        assert!(decompress_zl(b"EAR\0....").is_none());
    }
}
