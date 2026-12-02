//! A minimal PNG encoder: 8-bit RGBA, no filtering, stored (uncompressed) deflate blocks.
//! Written here because no image crate is approved (OPEN_DECISIONS item 12). Files are large but
//! every viewer opens them.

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
}
