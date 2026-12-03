//! A small zlib compressor: greedy LZ77 over hash chains, then dynamic Huffman blocks. Written here
//! because no compression crate is approved (OPEN_DECISIONS item 12). It serves
//! [`crate::png::encode_rgba_compressed`], so that published images are not stored raw. It uses
//! no hash map and no heap, so its output depends on the input alone.

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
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
const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// A token of the LZ77 pass: a literal byte, or a match packed as `MATCH | len << 16 | dist`.
const MATCH: u32 = 1 << 31;

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

struct BitWriter {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl BitWriter {
    /// Writes the low `bits` of `value`, least significant bit first.
    fn put(&mut self, value: u32, bits: u32) {
        self.acc |= u64::from(value) << self.n;
        self.n += bits;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// Writes a Huffman code, which deflate packs most significant bit first.
    fn put_code(&mut self, code: u32, len: u32) {
        let mut rev = 0;
        for i in 0..len {
            rev |= ((code >> i) & 1) << (len - 1 - i);
        }
        self.put(rev, len);
    }
}

fn symbol_of(table: &[u16], value: u16) -> usize {
    table.partition_point(|&b| b <= value) - 1
}

/// Greedy LZ77 with hash chains over a 32 KiB window.
fn lz77(data: &[u8]) -> Vec<u32> {
    const WINDOW: usize = 32768;
    const HASH_BITS: u32 = 15;
    const CHAIN: usize = 64;
    let n = data.len();
    let mut head = vec![usize::MAX; 1 << HASH_BITS];
    let mut prev = vec![usize::MAX; n];
    let hash = |i: usize| {
        ((usize::from(data[i]) << 10) ^ (usize::from(data[i + 1]) << 5) ^ usize::from(data[i + 2]))
            & ((1 << HASH_BITS) - 1)
    };
    let mut tokens = Vec::with_capacity(n / 2);
    let mut i = 0;
    while i < n {
        let (mut best_len, mut best_dist) = (0usize, 0usize);
        if i + 3 <= n {
            let h = hash(i);
            let mut cand = head[h];
            let mut steps = 0;
            let max_len = (n - i).min(258);
            while cand != usize::MAX && i - cand <= WINDOW && steps < CHAIN {
                let mut l = 0;
                while l < max_len && data[cand + l] == data[i + l] {
                    l += 1;
                }
                if l > best_len {
                    best_len = l;
                    best_dist = i - cand;
                    if l == max_len {
                        break;
                    }
                }
                cand = prev[cand];
                steps += 1;
            }
            prev[i] = head[h];
            head[h] = i;
        }
        if best_len >= 3 {
            tokens.push(MATCH | ((best_len as u32) << 16) | best_dist as u32);
            for k in i + 1..i + best_len {
                if k + 3 <= n {
                    let h = hash(k);
                    prev[k] = head[h];
                    head[h] = k;
                }
            }
            i += best_len;
        } else {
            tokens.push(u32::from(data[i]));
            i += 1;
        }
    }
    tokens
}

/// Code lengths of a Huffman code for `freq`, none longer than `limit` (frequencies are halved
/// until the code fits). Built with the two-queue method.
fn huffman_lengths(freq: &[u32], limit: u32) -> Vec<u8> {
    let mut f: Vec<u64> = freq.iter().map(|&x| u64::from(x)).collect();
    loop {
        let mut leaves: Vec<usize> = (0..f.len()).filter(|&s| f[s] > 0).collect();
        let mut lens = vec![0u8; f.len()];
        if leaves.len() == 1 {
            lens[leaves[0]] = 1;
            return lens;
        }
        leaves.sort_by_key(|&s| (f[s], s));
        // Nodes 0..n are the leaves in order, the rest the merged nodes in the order made.
        let n = leaves.len();
        let mut weight: Vec<u64> = leaves.iter().map(|&s| f[s]).collect();
        let mut parent = vec![usize::MAX; 2 * n];
        let (mut next_leaf, mut next_node) = (0, n);
        for _ in 0..n.saturating_sub(1) {
            let mut pick = |weight: &[u64]| {
                let leaf_ok = next_leaf < n;
                let node_ok = next_node < weight.len();
                if leaf_ok && (!node_ok || weight[next_leaf] <= weight[next_node]) {
                    next_leaf += 1;
                    next_leaf - 1
                } else {
                    next_node += 1;
                    next_node - 1
                }
            };
            let a = pick(&weight);
            let b = pick(&weight);
            let at = weight.len();
            weight.push(weight[a] + weight[b]);
            parent[a] = at;
            parent[b] = at;
        }
        let mut too_long = false;
        for (k, &s) in leaves.iter().enumerate() {
            let (mut depth, mut at) = (0u32, k);
            while parent[at] != usize::MAX {
                at = parent[at];
                depth += 1;
            }
            too_long |= depth > limit;
            lens[s] = depth.min(255) as u8;
        }
        if !too_long {
            return lens;
        }
        for x in f.iter_mut().filter(|x| **x > 0) {
            *x = (*x / 2).max(1);
        }
    }
}

/// The canonical code of each symbol for the lengths.
fn canonical_codes(lens: &[u8]) -> Vec<u32> {
    let mut count = [0u32; 16];
    for &l in lens {
        count[usize::from(l)] += 1;
    }
    count[0] = 0;
    let mut next = [0u32; 16];
    let mut code = 0;
    for bits in 1..16 {
        code = (code + count[bits - 1]) << 1;
        next[bits] = code;
    }
    lens.iter()
        .map(|&l| {
            if l == 0 {
                return 0;
            }
            let c = next[usize::from(l)];
            next[usize::from(l)] += 1;
            c
        })
        .collect()
}

/// One dynamic Huffman block of `tokens`.
fn write_block(w: &mut BitWriter, tokens: &[u32], last: bool) {
    let mut lit_freq = vec![0u32; 286];
    let mut dist_freq = vec![0u32; 30];
    lit_freq[256] = 1;
    for &t in tokens {
        if t & MATCH != 0 {
            let (len, dist) = (((t >> 16) & 0x7fff) as u16, (t & 0xffff) as u16);
            lit_freq[257 + symbol_of(&LEN_BASE, len)] += 1;
            dist_freq[symbol_of(&DIST_BASE, dist)] += 1;
        } else {
            lit_freq[t as usize] += 1;
        }
    }
    if dist_freq.iter().all(|&f| f == 0) {
        dist_freq[0] = 1;
    }
    let lit_lens = huffman_lengths(&lit_freq, 15);
    let dist_lens = huffman_lengths(&dist_freq, 15);
    let hlit = lit_lens.iter().rposition(|&l| l != 0).unwrap().max(256) + 1;
    let hdist = dist_lens.iter().rposition(|&l| l != 0).unwrap() + 1;
    let all: Vec<u8> = lit_lens[..hlit]
        .iter()
        .chain(&dist_lens[..hdist])
        .copied()
        .collect();

    // Run-length code the lengths with symbols 16 (repeat), 17 and 18 (zeros).
    let mut rle: Vec<(u8, u8)> = Vec::new(); // (symbol, extra value)
    let mut i = 0;
    while i < all.len() {
        let v = all[i];
        let mut run = 1;
        while i + run < all.len() && all[i + run] == v {
            run += 1;
        }
        i += run;
        if v == 0 {
            while run >= 3 {
                let take = run.min(138);
                if take >= 11 {
                    rle.push((18, (take - 11) as u8));
                } else {
                    rle.push((17, (take - 3) as u8));
                }
                run -= take;
            }
            rle.extend(std::iter::repeat((0, 0)).take(run));
        } else {
            rle.push((v, 0));
            run -= 1;
            while run >= 3 {
                let take = run.min(6);
                rle.push((16, (take - 3) as u8));
                run -= take;
            }
            rle.extend(std::iter::repeat((v, 0)).take(run));
        }
    }
    let mut cl_freq = vec![0u32; 19];
    for &(s, _) in &rle {
        cl_freq[usize::from(s)] += 1;
    }
    let cl_lens = huffman_lengths(&cl_freq, 7);
    let cl_codes = canonical_codes(&cl_lens);
    let hclen = CODE_LENGTH_ORDER
        .iter()
        .rposition(|&s| cl_lens[s] != 0)
        .unwrap()
        .max(3)
        + 1;

    w.put(u32::from(last), 1);
    w.put(2, 2); // dynamic Huffman
    w.put((hlit - 257) as u32, 5);
    w.put((hdist - 1) as u32, 5);
    w.put((hclen - 4) as u32, 4);
    for &s in &CODE_LENGTH_ORDER[..hclen] {
        w.put(u32::from(cl_lens[s]), 3);
    }
    for &(s, extra) in &rle {
        w.put_code(cl_codes[usize::from(s)], u32::from(cl_lens[usize::from(s)]));
        match s {
            16 => w.put(u32::from(extra), 2),
            17 => w.put(u32::from(extra), 3),
            18 => w.put(u32::from(extra), 7),
            _ => {}
        }
    }
    let lit_codes = canonical_codes(&lit_lens);
    let dist_codes = canonical_codes(&dist_lens);
    for &t in tokens {
        if t & MATCH != 0 {
            let (len, dist) = (((t >> 16) & 0x7fff) as u16, (t & 0xffff) as u16);
            let ls = symbol_of(&LEN_BASE, len);
            w.put_code(lit_codes[257 + ls], u32::from(lit_lens[257 + ls]));
            w.put(u32::from(len - LEN_BASE[ls]), u32::from(LEN_EXTRA[ls]));
            let ds = symbol_of(&DIST_BASE, dist);
            w.put_code(dist_codes[ds], u32::from(dist_lens[ds]));
            w.put(u32::from(dist - DIST_BASE[ds]), u32::from(DIST_EXTRA[ds]));
        } else {
            w.put_code(lit_codes[t as usize], u32::from(lit_lens[t as usize]));
        }
    }
    w.put_code(lit_codes[256], u32::from(lit_lens[256]));
}

/// `data` as a zlib stream of dynamic Huffman blocks.
pub fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let tokens = lz77(data);
    let mut w = BitWriter {
        out: vec![0x78, 0x9c],
        acc: 0,
        n: 0,
    };
    let mut chunks = tokens.chunks(1 << 16).peekable();
    if chunks.peek().is_none() {
        write_block(&mut w, &[], true);
    }
    while let Some(chunk) = chunks.next() {
        write_block(&mut w, chunk, chunks.peek().is_none());
    }
    if w.n > 0 {
        w.out.push(w.acc as u8);
    }
    w.out.extend_from_slice(&adler32(data).to_be_bytes());
    w.out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bits<'a> {
        d: &'a [u8],
        at: usize,
        bit: u32,
    }

    impl Bits<'_> {
        fn get(&mut self, n: u32) -> u32 {
            let mut v = 0;
            for i in 0..n {
                let b = (self.d[self.at] >> self.bit) & 1;
                v |= u32::from(b) << i;
                self.bit += 1;
                if self.bit == 8 {
                    self.bit = 0;
                    self.at += 1;
                }
            }
            v
        }
    }

    /// One symbol of canonical lengths `lens` (the decoder of RFC 1951's reference `puff`).
    fn decode(b: &mut Bits, lens: &[u8]) -> usize {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        let mut count = [0i32; 16];
        for &l in lens {
            count[usize::from(l)] += 1;
        }
        count[0] = 0;
        let mut sorted: Vec<usize> = (0..lens.len()).filter(|&s| lens[s] != 0).collect();
        sorted.sort_by_key(|&s| (lens[s], s));
        for &c in &count[1..16] {
            code |= b.get(1) as i32;
            if code - c < first {
                return sorted[(index + (code - first)) as usize];
            }
            index += c;
            first += c;
            first <<= 1;
            code <<= 1;
        }
        panic!("bad code");
    }

    /// A small inflate for the dynamic blocks this compressor writes.
    fn inflate(z: &[u8]) -> Vec<u8> {
        let mut b = Bits {
            d: &z[2..],
            at: 0,
            bit: 0,
        };
        let mut out: Vec<u8> = Vec::new();
        loop {
            let last = b.get(1);
            assert_eq!(b.get(2), 2, "the compressor writes dynamic blocks only");
            let hlit = b.get(5) as usize + 257;
            let hdist = b.get(5) as usize + 1;
            let hclen = b.get(4) as usize + 4;
            let mut cl = [0u8; 19];
            for &s in &CODE_LENGTH_ORDER[..hclen] {
                cl[s] = b.get(3) as u8;
            }
            let mut lens: Vec<u8> = Vec::new();
            while lens.len() < hlit + hdist {
                match decode(&mut b, &cl) {
                    s @ 0..=15 => lens.push(s as u8),
                    16 => {
                        let p = *lens.last().unwrap();
                        for _ in 0..3 + b.get(2) {
                            lens.push(p);
                        }
                    }
                    17 => lens.extend(std::iter::repeat(0).take(3 + b.get(3) as usize)),
                    _ => lens.extend(std::iter::repeat(0).take(11 + b.get(7) as usize)),
                }
            }
            let (lit, dist) = lens.split_at(hlit);
            loop {
                let s = decode(&mut b, lit);
                if s < 256 {
                    out.push(s as u8);
                } else if s == 256 {
                    break;
                } else {
                    let ls = s - 257;
                    let len = usize::from(LEN_BASE[ls]) + b.get(u32::from(LEN_EXTRA[ls])) as usize;
                    let ds = decode(&mut b, dist);
                    let d = usize::from(DIST_BASE[ds]) + b.get(u32::from(DIST_EXTRA[ds])) as usize;
                    for _ in 0..len {
                        out.push(out[out.len() - d]);
                    }
                }
            }
            if last == 1 {
                return out;
            }
        }
    }

    #[test]
    fn compressed_streams_inflate_back_to_the_input() {
        // Structured data with repeats, runs and noisy stretches, across several blocks.
        let mut data = Vec::new();
        let mut s = 12345u32;
        for i in 0..400_000u32 {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            data.push(match (i / 5000) % 4 {
                0 => (i % 7) as u8,
                1 => (s >> 24) as u8,
                2 => 9,
                _ => ((i / 3) % 251) as u8,
            });
        }
        let z = zlib_compress(&data);
        assert!(
            z.len() < data.len() * 3 / 4,
            "{} bytes from {}",
            z.len(),
            data.len()
        );
        assert_eq!(inflate(&z), data);
        assert_eq!(&z[z.len() - 4..], &adler32(&data).to_be_bytes());
        assert_eq!(inflate(&zlib_compress(&[])), Vec::<u8>::new());
        assert_eq!(inflate(&zlib_compress(&[7])), vec![7]);
    }
}
