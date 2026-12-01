//! Animated cursors (`.ani`, a RIFF `ACON` file) and the `.cur`/`.ico` images in
//! their frames, as `SDL3Mouse::loadCursorFromFile` takes them apart
//! (`vendor/GeneralsX/GeneralsMD/Code/GameEngineDevice/Source/SDL3Device/GameClient/SDL3Mouse.cpp`;
//! the Windows build hands the file to `LoadCursorFromFile`).
//!
//! The frame images are decoded to top-down RGBA. A frame holding a PNG instead of a
//! DIB is an error: no retail cursor has one.

use crate::chunk::{Cursor, Read, Truncated};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorError(pub String);

impl std::fmt::Display for CursorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

type Res<T> = Result<T, CursorError>;

fn err<T>(m: impl Into<String>) -> Res<T> {
    Err(CursorError(m.into()))
}

impl From<Truncated> for CursorError {
    fn from(_: Truncated) -> Self {
        CursorError("truncated".into())
    }
}

/// `ANIHeader`: the `anih` chunk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AniHeader {
    pub cb_size: u32,
    pub frames: u32,
    pub steps: u32,
    pub width: u32,
    pub height: u32,
    pub bit_count: u32,
    pub planes: u32,
    /// Jiffies (1/60 s) a frame shows, unless `rates` says otherwise.
    pub display_rate: u32,
    pub flags: u32,
}

/// One decoded image of an icon or cursor file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorImage {
    pub width: u32,
    pub height: u32,
    /// The hot spot of a `.cur` entry; zero for an icon.
    pub hot_x: u16,
    pub hot_y: u16,
    /// Bits per pixel of the stored bitmap.
    pub bit_count: u16,
    /// `width * height * 4` bytes, rows top to bottom.
    pub rgba: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct AnimatedCursor {
    /// The `INAM` and `IART` entries of the `INFO` list, empty when absent.
    pub title: String,
    pub artist: String,
    pub header: AniHeader,
    /// `rate`: jiffies per step.
    pub rates: Vec<u32>,
    /// `seq `: the frame of each step.
    pub sequence: Vec<u32>,
    pub frames: Vec<CursorImage>,
}

fn le(d: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]])
}

/// The sub-chunks of a RIFF body: `(id, data)`, each padded to an even length.
fn riff_chunks(mut d: &[u8]) -> Res<Vec<([u8; 4], &[u8])>> {
    let mut out = Vec::new();
    while d.len() >= 8 {
        let id = [d[0], d[1], d[2], d[3]];
        let size = le(d, 4) as usize;
        if size > d.len() - 8 {
            return err(format!(
                "chunk {:?} overruns its parent",
                String::from_utf8_lossy(&id)
            ));
        }
        out.push((id, &d[8..8 + size]));
        d = &d[(8 + size + (size & 1)).min(d.len())..];
    }
    if !d.is_empty() {
        return err("bytes after the last chunk");
    }
    Ok(out)
}

fn words(d: &[u8]) -> Vec<u32> {
    d.chunks_exact(4).map(|w| le(w, 0)).collect()
}

fn string(d: &[u8]) -> String {
    d.iter()
        .take_while(|&&b| b != 0)
        .map(|&b| b as char)
        .collect()
}

pub fn parse_ani(data: &[u8]) -> Res<AnimatedCursor> {
    if data.len() < 12 || &data[..4] != b"RIFF" {
        return err("not a RIFF file");
    }
    if &data[8..12] != b"ACON" {
        return err("not an animated cursor file");
    }
    let riff = (le(data, 4) as usize).min(data.len() - 8);
    let mut header = None;
    let (mut title, mut artist) = (String::new(), String::new());
    let (mut rates, mut sequence, mut frames) = (Vec::new(), Vec::new(), Vec::new());
    for (id, body) in riff_chunks(&data[12..8 + riff])? {
        match &id {
            b"anih" => {
                let mut c = Cursor::new(body);
                header = Some(AniHeader {
                    cb_size: c.u32()?,
                    frames: c.u32()?,
                    steps: c.u32()?,
                    width: c.u32()?,
                    height: c.u32()?,
                    bit_count: c.u32()?,
                    planes: c.u32()?,
                    display_rate: c.u32()?,
                    flags: c.u32()?,
                });
            }
            b"rate" => rates = words(body),
            b"seq " => sequence = words(body),
            b"LIST" if body.len() >= 4 && &body[..4] == b"INFO" => {
                for (id, v) in riff_chunks(&body[4..])? {
                    match &id {
                        b"INAM" => title = string(v),
                        b"IART" => artist = string(v),
                        _ => {}
                    }
                }
            }
            b"LIST" if body.len() >= 4 && &body[..4] == b"fram" => {
                for (id, v) in riff_chunks(&body[4..])? {
                    if &id == b"icon" {
                        frames.push(parse_icon(v)?);
                    } else {
                        return err("a frame list holds a chunk that is not an icon");
                    }
                }
            }
            _ => {}
        }
    }
    let Some(header) = header else {
        return err("no anih chunk");
    };
    Ok(AnimatedCursor {
        title,
        artist,
        header,
        rates,
        sequence,
        frames,
    })
}

/// The image of an `.ico` or `.cur` file: the directory entry with the most bits per
/// pixel (the first of those), decoded from its DIB.
pub fn parse_icon(data: &[u8]) -> Res<CursorImage> {
    let mut c = Cursor::new(data);
    if c.u16()? != 0 {
        return err("icon directory reserved word is not 0");
    }
    let kind = c.u16()?;
    let count = c.u16()?;
    if kind != 1 && kind != 2 {
        return err(format!("icon directory type {kind}"));
    }
    struct Entry {
        width: u32,
        height: u32,
        hot: (u16, u16),
        bits: u16,
        size: usize,
        offset: usize,
    }
    let mut best: Option<Entry> = None;
    for _ in 0..count {
        let (w, h) = (c.u8()?, c.u8()?);
        let _colors = c.u8()?;
        let _reserved = c.u8()?;
        let (a, b) = (c.u16()?, c.u16()?);
        let size = c.u32()? as usize;
        let offset = c.u32()? as usize;
        // For a cursor the planes and bit count words hold the hot spot; the bit
        // count is then in the bitmap header.
        let e = Entry {
            width: if w == 0 { 256 } else { u32::from(w) },
            height: if h == 0 { 256 } else { u32::from(h) },
            hot: if kind == 2 { (a, b) } else { (0, 0) },
            bits: if kind == 2 { 0 } else { b },
            size,
            offset,
        };
        let better = |old: &Entry| e.bits > old.bits;
        if best.as_ref().is_none_or(better) {
            best = Some(e);
        }
    }
    let Some(e) = best else {
        return err("icon directory is empty");
    };
    let body = data
        .get(e.offset..e.offset.checked_add(e.size).ok_or(Truncated)?)
        .ok_or(Truncated)?;
    let mut img = decode_dib(body, e.width, e.height)?;
    img.hot_x = e.hot.0;
    img.hot_y = e.hot.1;
    Ok(img)
}

/// A `BITMAPINFOHEADER` image whose height counts the AND mask too.
fn decode_dib(d: &[u8], dir_w: u32, dir_h: u32) -> Res<CursorImage> {
    if d.len() >= 8 && d[..8] == [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] {
        return err("PNG frame");
    }
    let mut c = Cursor::new(d);
    let header = c.u32()? as usize;
    if header < 40 {
        return err("not a BITMAPINFOHEADER");
    }
    let width = c.i32()?;
    let height2 = c.i32()?;
    let _planes = c.u16()?;
    let bits = c.u16()?;
    let compression = c.u32()?;
    let _size_image = c.u32()?;
    let _ = (c.u32()?, c.u32()?);
    let colors_used = c.u32()? as usize;
    let _important = c.u32()?;
    if compression != 0 {
        return err(format!("compressed bitmap ({compression})"));
    }
    if width <= 0 || height2 <= 0 || height2 % 2 != 0 {
        return err("bitmap size");
    }
    let (w, h) = (width as usize, (height2 / 2) as usize);
    if (w as u32, h as u32) != (dir_w, dir_h) {
        return err(format!("directory says {dir_w}x{dir_h}, bitmap {w}x{h}"));
    }
    let palette_len = match bits {
        1 | 4 | 8 => {
            if colors_used == 0 {
                1 << bits
            } else {
                colors_used
            }
        }
        24 | 32 => 0,
        _ => return err(format!("{bits} bits per pixel")),
    };
    let pal_at = header;
    let pal = d.get(pal_at..pal_at + palette_len * 4).ok_or(Truncated)?;
    let xor_at = pal_at + palette_len * 4;
    let xor_stride = (w * usize::from(bits)).div_ceil(32) * 4;
    let and_stride = w.div_ceil(32) * 4;
    let xor = d.get(xor_at..xor_at + xor_stride * h).ok_or(Truncated)?;
    let and_at = xor_at + xor_stride * h;
    let mask = d.get(and_at..and_at + and_stride * h).ok_or(Truncated)?;

    let mut rgba = vec![0u8; w * h * 4];
    let any_alpha = bits == 32
        && (0..w * h).any(|i| {
            let (y, x) = (i / w, i % w);
            xor[y * xor_stride + x * 4 + 3] != 0
        });
    for y in 0..h {
        let src_row = h - 1 - y; // bottom-up
        for x in 0..w {
            let (b, g, r, a) = match bits {
                32 => {
                    let p = &xor[src_row * xor_stride + x * 4..][..4];
                    (p[0], p[1], p[2], p[3])
                }
                24 => {
                    let p = &xor[src_row * xor_stride + x * 3..][..3];
                    (p[0], p[1], p[2], 255)
                }
                _ => {
                    let per_byte = 8 / usize::from(bits);
                    let byte = xor[src_row * xor_stride + x / per_byte];
                    let shift = 8 - usize::from(bits) * (x % per_byte + 1);
                    let idx = usize::from(byte >> shift) & ((1 << bits) - 1);
                    let e = pal.get(idx * 4..idx * 4 + 3).ok_or(Truncated)?;
                    (e[0], e[1], e[2], 255)
                }
            };
            let transparent = mask[src_row * and_stride + x / 8] >> (7 - x % 8) & 1 != 0;
            let a = if bits == 32 && any_alpha {
                a
            } else if transparent {
                0
            } else {
                255
            };
            rgba[(y * w + x) * 4..][..4].copy_from_slice(&[r, g, b, a]);
        }
    }
    Ok(CursorImage {
        width: w as u32,
        height: h as u32,
        hot_x: 0,
        hot_y: 0,
        bit_count: bits,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 x 2 cursor with a 24-bit bitmap: the bottom row red and green, the top
    /// row blue and white with the top right pixel masked out.
    fn cur() -> Vec<u8> {
        let mut dib = Vec::new();
        for v in [40u32, 2, 4] {
            dib.extend_from_slice(&v.to_le_bytes());
        }
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&24u16.to_le_bytes());
        dib.extend_from_slice(&[0; 24]);
        // Bottom row first, BGR, rows padded to 8 bytes.
        dib.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);
        dib.extend_from_slice(&[255, 0, 0, 255, 255, 255, 0, 0]);
        // AND mask rows of 4 bytes: bottom row opaque, top row's right pixel masked.
        dib.extend_from_slice(&[0, 0, 0, 0, 0b0100_0000, 0, 0, 0]);
        let mut f = vec![0, 0, 2, 0, 1, 0, 2, 2, 0, 0, 1, 0, 2, 0];
        f.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        f.extend_from_slice(&22u32.to_le_bytes());
        f.extend_from_slice(&dib);
        f
    }

    #[test]
    fn a_cursor_image() {
        let i = parse_icon(&cur()).unwrap();
        assert_eq!(
            (i.width, i.height, i.hot_x, i.hot_y, i.bit_count),
            (2, 2, 1, 2, 24)
        );
        assert_eq!(
            i.rgba,
            [0, 0, 255, 255, 255, 255, 255, 0, 255, 0, 0, 255, 0, 255, 0, 255]
        );
    }

    #[test]
    fn an_animated_cursor() {
        let icon = cur();
        let chunk = |id: &[u8; 4], body: &[u8]| {
            let mut v = id.to_vec();
            v.extend_from_slice(&(body.len() as u32).to_le_bytes());
            v.extend_from_slice(body);
            if body.len() % 2 == 1 {
                v.push(0);
            }
            v
        };
        let mut anih = Vec::new();
        for v in [36u32, 1, 1, 2, 2, 24, 1, 10, 1] {
            anih.extend_from_slice(&v.to_le_bytes());
        }
        let mut fram = b"fram".to_vec();
        fram.extend(chunk(b"icon", &icon));
        let mut info = b"INFO".to_vec();
        info.extend(chunk(b"INAM", b"Go\0"));
        let mut body = b"ACON".to_vec();
        body.extend(chunk(b"LIST", &info));
        body.extend(chunk(b"anih", &anih));
        body.extend(chunk(b"rate", &7u32.to_le_bytes()));
        body.extend(chunk(b"LIST", &fram));
        let mut file = b"RIFF".to_vec();
        file.extend_from_slice(&(body.len() as u32).to_le_bytes());
        file.extend(body);
        let a = parse_ani(&file).unwrap();
        assert_eq!(a.title, "Go");
        assert_eq!(a.header.frames, 1);
        assert_eq!(a.rates, [7]);
        assert_eq!(a.frames.len(), 1);
        assert!(parse_ani(&file[..file.len() - 3]).is_err());
    }
}
