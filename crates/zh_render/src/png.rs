//! A minimal PNG encoder, written here because no image crate is approved (OPEN_DECISIONS item 12).
//! [`encode_rgba`] stores 8-bit RGBA uncompressed (the simplest); [`encode_rgba_compressed`] filters
//! each row and deflates it, for images that are published.

fn crc32_table() -> [u32; 256] {
    let mut t = [0u32; 256];
    for (n, slot) in t.iter_mut().enumerate() {
        let mut c = n as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *slot = c;
    }
    t
}

fn crc32(table: &[u32; 256], chunks: &[&[u8]]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for chunk in chunks {
        for &b in *chunk {
            c = table[((c ^ u32::from(b)) & 0xff) as usize] ^ (c >> 8);
        }
    }
    c ^ 0xffff_ffff
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, table: &[u32; 256], kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(table, &[kind, data]).to_be_bytes());
}

/// Encodes `rgba` (`width * height * 4` bytes, top row first) as a PNG file.
pub fn encode_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(rgba.len(), (width as usize) * (height as usize) * 4);
    let table = crc32_table();
    let mut raw = Vec::with_capacity(rgba.len() + height as usize);
    for row in rgba.chunks(width as usize * 4) {
        raw.push(0); // filter: none
        raw.extend_from_slice(row);
    }
    // zlib: header, stored blocks of at most 65535 bytes, adler32.
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65535).peekable();
    if blocks.peek().is_none() {
        z.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(block) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        z.extend_from_slice(&(block.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8 bit, RGBA, deflate, no filter, no interlace
    chunk(&mut out, &table, b"IHDR", &ihdr);
    chunk(&mut out, &table, b"IDAT", &z);
    chunk(&mut out, &table, b"IEND", &[]);
    out
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Encodes `rgba` as a compressed PNG: 8-bit RGB when every pixel is opaque, RGBA otherwise, each
/// row with the PNG filter (none, sub, up, average or Paeth) of the smallest absolute sum, then
/// deflated with dynamic Huffman codes ([`crate::deflate`]). Far smaller than [`encode_rgba`]'s.
pub fn encode_rgba_compressed(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    assert_eq!(rgba.len(), (width as usize) * (height as usize) * 4);
    let opaque = rgba.chunks_exact(4).all(|p| p[3] == 255);
    let bpp = if opaque { 3 } else { 4 };
    let stride = width as usize * bpp;
    let pixels: Vec<u8> = if opaque {
        rgba.chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect()
    } else {
        rgba.to_vec()
    };
    let zero = vec![0u8; stride];
    let mut raw = Vec::with_capacity((stride + 1) * height as usize);
    for y in 0..height as usize {
        let row = &pixels[y * stride..(y + 1) * stride];
        let above = if y == 0 {
            &zero[..]
        } else {
            &pixels[(y - 1) * stride..y * stride]
        };
        let mut best: Option<(u64, u8, Vec<u8>)> = None;
        for filter in 0..5u8 {
            let out: Vec<u8> = (0..stride)
                .map(|x| {
                    let a = if x >= bpp { row[x - bpp] } else { 0 };
                    let b = above[x];
                    let c = if x >= bpp { above[x - bpp] } else { 0 };
                    row[x].wrapping_sub(match filter {
                        0 => 0,
                        1 => a,
                        2 => b,
                        3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                        _ => paeth(a, b, c),
                    })
                })
                .collect();
            let cost: u64 = out
                .iter()
                .map(|&v| u64::from((v as i8).unsigned_abs()))
                .sum();
            if best.as_ref().map_or(true, |(c, _, _)| cost < *c) {
                best = Some((cost, filter, out));
            }
        }
        let (_, filter, out) = best.unwrap();
        raw.push(filter);
        raw.extend_from_slice(&out);
    }
    let table = crc32_table();
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, if opaque { 2 } else { 6 }, 0, 0, 0]);
    chunk(&mut out, &table, b"IHDR", &ihdr);
    chunk(&mut out, &table, b"IDAT", &crate::deflate::zlib_compress(&raw));
    chunk(&mut out, &table, b"IEND", &[]);
    out
}

/// Decodes a PNG made by [`encode_rgba`] (stored blocks only): `(width, height, rgba)`. For tests.
pub fn decode_stored_rgba(png: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if png.get(..8)? != [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] {
        return None;
    }
    let mut at = 8;
    let (mut w, mut h, mut idat) = (0u32, 0u32, Vec::new());
    while at + 8 <= png.len() {
        let len = u32::from_be_bytes(png[at..at + 4].try_into().ok()?) as usize;
        let kind = &png[at + 4..at + 8];
        let data = png.get(at + 8..at + 8 + len)?;
        match kind {
            b"IHDR" => {
                w = u32::from_be_bytes(data[0..4].try_into().ok()?);
                h = u32::from_be_bytes(data[4..8].try_into().ok()?);
            }
            b"IDAT" => idat.extend_from_slice(data),
            _ => {}
        }
        at += 12 + len;
    }
    let mut raw = Vec::new();
    let mut p = 2;
    loop {
        let last = idat.get(p)? & 1 == 1;
        let len = u16::from_le_bytes([*idat.get(p + 1)?, *idat.get(p + 2)?]) as usize;
        raw.extend_from_slice(idat.get(p + 5..p + 5 + len)?);
        p += 5 + len;
        if last {
            break;
        }
    }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for row in raw.chunks(w as usize * 4 + 1) {
        rgba.extend_from_slice(&row[1..]);
    }
    Some((w, h, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_checksums() {
        // CRC-32 of "123456789" and Adler-32 of "Wikipedia" are the standard check values.
        assert_eq!(crc32(&crc32_table(), &[b"123456789"]), 0xcbf4_3926);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
    }

    #[test]
    fn round_trips_across_block_boundaries() {
        let (w, h) = (300u32, 100u32); // 120_100 raw bytes: three stored blocks
        let rgba: Vec<u8> = (0..(w * h * 4)).map(|i| (i % 251) as u8).collect();
        let png = encode_rgba(w, h, &rgba);
        assert_eq!(&png[1..4], b"PNG");
        let (dw, dh, back) = decode_stored_rgba(&png).unwrap();
        assert_eq!((dw, dh), (w, h));
        assert_eq!(back, rgba);
    }

    #[test]
    fn a_compressed_png_is_rgb_when_opaque_and_much_smaller_than_stored() {
        let (w, h) = (64u32, 48u32);
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|i| [(i % w) as u8 * 3, (i / w) as u8 * 5, 90, 255])
            .collect();
        let small = encode_rgba_compressed(w, h, &rgba);
        assert_eq!(&small[1..4], b"PNG");
        assert_eq!(small[25], 2, "colour type RGB");
        assert!(small.len() < encode_rgba(w, h, &rgba).len() / 4);
        let mut translucent = rgba.clone();
        translucent[3] = 10;
        assert_eq!(encode_rgba_compressed(w, h, &translucent)[25], 6, "RGBA when not opaque");
    }
}
