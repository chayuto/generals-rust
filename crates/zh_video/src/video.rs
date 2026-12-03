//! The Bink 1 video decoder (revisions up to `i`, no alpha).
//!
//! A frame is three planes (luma, then the two chroma planes at half size; from revision `h`
//! the chroma order is swapped), each cut into 8x8 blocks. Per plane the stream carries nine
//! "bundles": runs of values, one per kind (block types, sub block types, colours, patterns,
//! motion x and y, intra and inter DC, run lengths). A bundle is refilled when a block row needs
//! more values than are left; its values are then taken in block order. The block types are
//! skip, scaled (a 16x16 block of 8x8 content), motion, run, residue, intra DCT, fill, inter DCT,
//! pattern and raw.

use crate::bits::BitReader;
use crate::huff::{Tree, Vlc};
use crate::idct::{idct_add, idct_put};
use crate::tables::{Tables, BLOCK_RUN_LENS};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoError {
    Unsupported(&'static str),
    Overrun(&'static str),
    BadStream(&'static str),
}

impl std::fmt::Display for VideoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VideoError::Unsupported(w) => write!(f, "unsupported: {w}"),
            VideoError::Overrun(w) => write!(f, "ran out of data in {w}"),
            VideoError::BadStream(w) => write!(f, "bad stream: {w}"),
        }
    }
}

impl std::error::Error for VideoError {}

const BLOCK_TYPES: usize = 0;
const SUB_BLOCK_TYPES: usize = 1;
const COLORS: usize = 2;
const PATTERN: usize = 3;
const X_OFF: usize = 4;
const Y_OFF: usize = 5;
const INTRA_DC: usize = 6;
const INTER_DC: usize = 7;
const RUN: usize = 8;

const SKIP_BLOCK: i32 = 0;
const SCALED_BLOCK: i32 = 1;
const MOTION_BLOCK: i32 = 2;
const RUN_BLOCK: i32 = 3;
const RESIDUE_BLOCK: i32 = 4;
const INTRA_BLOCK: i32 = 5;
const FILL_BLOCK: i32 = 6;
const INTER_BLOCK: i32 = 7;
const PATTERN_BLOCK: i32 = 8;
const RAW_BLOCK: i32 = 9;

/// Bits of the first DC value of a row.
const DC_START_BITS: u32 = 11;

/// One image plane, padded so a 16x16 block at the last block position still fits.
#[derive(Clone, Default)]
pub struct Plane {
    pub stride: usize,
    /// Size in blocks.
    pub bw: usize,
    pub bh: usize,
    pub data: Vec<u8>,
}

impl Plane {
    fn new(bw: usize, bh: usize) -> Plane {
        let stride = (bw + 2) * 8;
        Plane {
            stride,
            bw,
            bh,
            data: vec![0; stride * (bh + 2) * 8],
        }
    }
}

/// One bundle: its code, its count field width, and the values read so far.
#[derive(Default, Clone)]
struct Bundle {
    len_bits: u32,
    tree: Tree,
    data: Vec<i32>,
    ptr: usize,
    /// False once a refill read a count of zero: the bundle stays empty for the plane.
    active: bool,
}

impl Bundle {
    /// True when a refill is due: active and every value has been taken.
    fn wants_fill(&self) -> bool {
        self.active && self.ptr >= self.data.len()
    }

    fn start(&mut self, br: &mut BitReader) -> Option<usize> {
        if !self.wants_fill() {
            return None;
        }
        let t = br.get(self.len_bits) as usize;
        if t == 0 {
            self.active = false;
            return None;
        }
        self.data.clear();
        self.ptr = 0;
        Some(t)
    }

    fn take(&mut self) -> Result<i32, VideoError> {
        let v = *self
            .data
            .get(self.ptr)
            .ok_or(VideoError::Overrun("a bundle"))?;
        self.ptr += 1;
        Ok(v)
    }
}

struct PlaneDecoder<'a> {
    tables: &'a Tables,
    revision: u8,
    b: [Bundle; 9],
    col_high: [Tree; 16],
    col_last: usize,
}

fn init_lengths(b: &mut [Bundle; 9], width: usize, bw: usize) {
    let width = (width.max(8) + 7) & !7;
    let lg = |v: usize| (usize::BITS - 1 - v.leading_zeros()) + 1;
    b[BLOCK_TYPES].len_bits = lg((width >> 3) + 511);
    b[SUB_BLOCK_TYPES].len_bits = lg((width >> 4) + 511);
    b[COLORS].len_bits = lg(bw * 64 + 511);
    b[INTRA_DC].len_bits = lg((width >> 3) + 511);
    b[INTER_DC].len_bits = b[INTRA_DC].len_bits;
    b[X_OFF].len_bits = b[INTRA_DC].len_bits;
    b[Y_OFF].len_bits = b[INTRA_DC].len_bits;
    b[PATTERN].len_bits = lg((bw << 3) + 511);
    b[RUN].len_bits = lg(bw * 48 + 511);
}

fn signed(br: &mut BitReader, v: i32) -> i32 {
    if br.get1() {
        -v
    } else {
        v
    }
}

impl<'a> PlaneDecoder<'a> {
    fn vlcs(&self) -> &'a [Vlc; 16] {
        &self.tables.vlcs
    }

    fn read_bundles(&mut self, br: &mut BitReader) {
        for i in 0..9 {
            if i == COLORS {
                for t in self.col_high.iter_mut() {
                    *t = Tree::read(br);
                }
                self.col_last = 0;
            }
            if i != INTRA_DC && i != INTER_DC {
                self.b[i].tree = Tree::read(br);
            }
            self.b[i].data.clear();
            self.b[i].ptr = 0;
            self.b[i].active = true;
        }
    }

    fn read_block_types(&mut self, br: &mut BitReader, which: usize) -> Result<(), VideoError> {
        let vlcs = self.vlcs();
        let b = &mut self.b[which];
        let Some(t) = b.start(br) else { return Ok(()) };
        if br.get1() {
            let v = br.get(4) as i32;
            b.data.extend(std::iter::repeat(v).take(t));
        } else {
            let mut last = 0;
            while b.data.len() < t {
                let v = b.tree.decode(vlcs, br) as i32;
                if v < 12 {
                    last = v;
                    b.data.push(v);
                } else {
                    let run = BLOCK_RUN_LENS[(v - 12) as usize] as usize;
                    if b.data.len() + run > t {
                        return Err(VideoError::BadStream("block type run too long"));
                    }
                    b.data.extend(std::iter::repeat(last).take(run));
                }
            }
        }
        Ok(())
    }

    fn read_colors(&mut self, br: &mut BitReader) -> Result<(), VideoError> {
        let vlcs = self.vlcs();
        let Some(t) = self.b[COLORS].start(br) else {
            return Ok(());
        };
        let next = |s: &mut Self, br: &mut BitReader| -> i32 {
            s.col_last = s.col_high[s.col_last].decode(vlcs, br) as usize;
            let lo = s.b[COLORS].tree.decode(vlcs, br) as usize;
            ((s.col_last << 4) | lo) as i32
        };
        if br.get1() {
            let v = next(self, br);
            self.b[COLORS].data.extend(std::iter::repeat(v).take(t));
        } else {
            for _ in 0..t {
                let v = next(self, br);
                self.b[COLORS].data.push(v);
            }
        }
        Ok(())
    }

    fn read_patterns(&mut self, br: &mut BitReader) {
        let vlcs = self.vlcs();
        let Some(t) = self.b[PATTERN].start(br) else {
            return;
        };
        for _ in 0..t {
            let lo = self.b[PATTERN].tree.decode(vlcs, br) as i32;
            let hi = self.b[PATTERN].tree.decode(vlcs, br) as i32;
            self.b[PATTERN].data.push(lo | (hi << 4));
        }
    }

    fn read_motion(&mut self, br: &mut BitReader, which: usize) {
        let vlcs = self.vlcs();
        let Some(t) = self.b[which].start(br) else {
            return;
        };
        if br.get1() {
            let mut v = br.get(4) as i32;
            if v != 0 {
                v = signed(br, v);
            }
            self.b[which].data.extend(std::iter::repeat(v).take(t));
        } else {
            for _ in 0..t {
                let mut v = self.b[which].tree.decode(vlcs, br) as i32;
                if v != 0 {
                    v = signed(br, v);
                }
                self.b[which].data.push(v);
            }
        }
    }

    fn read_dcs(
        &mut self,
        br: &mut BitReader,
        which: usize,
        has_sign: bool,
    ) -> Result<(), VideoError> {
        let Some(t) = self.b[which].start(br) else {
            return Ok(());
        };
        let mut v = br.get(DC_START_BITS - has_sign as u32) as i32;
        if v != 0 && has_sign {
            v = signed(br, v);
        }
        let d = &mut self.b[which].data;
        d.push(v);
        let mut i = 0;
        let rest = t - 1;
        while i < rest {
            let n = (rest - i).min(8);
            let bsize = br.get(4);
            if bsize != 0 {
                for _ in 0..n {
                    let mut v2 = br.get(bsize) as i32;
                    if v2 != 0 {
                        v2 = signed(br, v2);
                    }
                    v += v2;
                    if !(-32768..=32767).contains(&v) {
                        return Err(VideoError::BadStream("DC out of range"));
                    }
                    d.push(v);
                }
            } else {
                for _ in 0..n {
                    d.push(v);
                }
            }
            i += 8;
        }
        Ok(())
    }

    fn read_runs(&mut self, br: &mut BitReader) {
        let vlcs = self.vlcs();
        let Some(t) = self.b[RUN].start(br) else {
            return;
        };
        if br.get1() {
            let v = br.get(4) as i32;
            self.b[RUN].data.extend(std::iter::repeat(v).take(t));
        } else {
            for _ in 0..t {
                let v = self.b[RUN].tree.decode(vlcs, br) as i32;
                self.b[RUN].data.push(v);
            }
        }
    }
}

/// The lists of the coefficient coder: a stack of pending groups (position, mode).
struct CoefLists {
    pos: [usize; 128],
    mode: [u8; 128],
    start: usize,
    end: usize,
}

impl CoefLists {
    fn new(initial: &[(usize, u8)]) -> CoefLists {
        let mut l = CoefLists {
            pos: [0; 128],
            mode: [0; 128],
            start: 64,
            end: 64,
        };
        for &(p, m) in initial {
            l.pos[l.end] = p;
            l.mode[l.end] = m;
            l.end += 1;
        }
        l
    }
}

/// Read the DCT coefficients of one block into `block` (raster), dequantised. `quant` is the
/// matrix set; `q` is the fixed level or `None` to read it.
fn read_dct_coeffs(
    br: &mut BitReader,
    block: &mut [i32; 64],
    scan: &[u8; 64],
    quant: &[[u32; 64]],
) -> Result<(), VideoError> {
    let mut l = CoefLists::new(&[(4, 0), (24, 0), (44, 0), (1, 3), (2, 3), (3, 3)]);
    let mut coded = [0usize; 64];
    let mut n_coded = 0;
    let bits = br.get(4) as i32 - 1;
    let mut b = bits;
    while b >= 0 {
        let mask = 1i32 << b;
        let mut p = l.start;
        while p < l.end {
            if (l.mode[p] == 0 && l.pos[p] == 0) || !br.get1() {
                p += 1;
                continue;
            }
            let mut c = l.pos[p];
            let mode = l.mode[p];
            match mode {
                0 | 2 => {
                    if mode == 0 {
                        l.pos[p] = c + 4;
                        l.mode[p] = 1;
                    } else {
                        l.pos[p] = 0;
                        l.mode[p] = 0;
                        p += 1;
                    }
                    for _ in 0..4 {
                        if br.get1() {
                            if l.start == 0 {
                                return Err(VideoError::BadStream("coefficient list full"));
                            }
                            l.start -= 1;
                            l.pos[l.start] = c;
                            l.mode[l.start] = 3;
                        } else {
                            let t = read_level(br, b, mask);
                            block[scan[c] as usize] = t;
                            coded[n_coded] = c;
                            n_coded += 1;
                        }
                        c += 1;
                    }
                }
                1 => {
                    l.mode[p] = 2;
                    for _ in 0..3 {
                        c += 4;
                        if l.end >= 128 {
                            return Err(VideoError::BadStream("coefficient list full"));
                        }
                        l.pos[l.end] = c;
                        l.mode[l.end] = 2;
                        l.end += 1;
                    }
                }
                _ => {
                    let t = read_level(br, b, mask);
                    block[scan[c] as usize] = t;
                    coded[n_coded] = c;
                    n_coded += 1;
                    l.pos[p] = 0;
                    l.mode[p] = 0;
                    p += 1;
                }
            }
        }
        b -= 1;
    }
    let qi = br.get(4) as usize;
    let q = &quant[qi];
    block[0] = ((block[0] as i64 * q[0] as i64) >> 11) as i32;
    for &c in &coded[..n_coded] {
        let r = scan[c] as usize;
        block[r] = ((block[r] as i64 * q[r] as i64) >> 11) as i32;
    }
    Ok(())
}

fn read_level(br: &mut BitReader, bits: i32, mask: i32) -> i32 {
    if bits == 0 {
        1 - ((br.get1() as i32) << 1)
    } else {
        let t = br.get(bits as u32) as i32 | mask;
        signed(br, t)
    }
}

/// Read the residue of an inter block: raw signed values in raster positions.
fn read_residue(br: &mut BitReader, block: &mut [i32; 64], scan: &[u8; 64], mut masks_left: i32) {
    let mut l = CoefLists::new(&[(4, 0), (24, 0), (44, 0), (0, 2)]);
    let mut nz = [0usize; 64];
    let mut n_nz = 0;
    let mut mask = 1i32 << br.get(3);
    while mask != 0 {
        for i in 0..n_nz {
            if !br.get1() {
                continue;
            }
            let r = nz[i];
            if block[r] < 0 {
                block[r] -= mask;
            } else {
                block[r] += mask;
            }
            masks_left -= 1;
            if masks_left < 0 {
                return;
            }
        }
        let mut p = l.start;
        while p < l.end {
            if (l.pos[p] == 0 && l.mode[p] == 0) || !br.get1() {
                p += 1;
                continue;
            }
            let mut c = l.pos[p];
            let mode = l.mode[p];
            match mode {
                0 | 2 => {
                    if mode == 0 {
                        l.pos[p] = c + 4;
                        l.mode[p] = 1;
                    } else {
                        l.pos[p] = 0;
                        l.mode[p] = 0;
                        p += 1;
                    }
                    for _ in 0..4 {
                        if br.get1() {
                            if l.start == 0 {
                                return;
                            }
                            l.start -= 1;
                            l.pos[l.start] = c;
                            l.mode[l.start] = 3;
                        } else {
                            let r = scan[c] as usize;
                            nz[n_nz] = r;
                            n_nz += 1;
                            block[r] = signed(br, mask);
                            masks_left -= 1;
                            if masks_left < 0 {
                                return;
                            }
                        }
                        c += 1;
                    }
                }
                1 => {
                    l.mode[p] = 2;
                    for _ in 0..3 {
                        c += 4;
                        if l.end >= 128 {
                            return;
                        }
                        l.pos[l.end] = c;
                        l.mode[l.end] = 2;
                        l.end += 1;
                    }
                }
                _ => {
                    let r = scan[c] as usize;
                    nz[n_nz] = r;
                    n_nz += 1;
                    block[r] = signed(br, mask);
                    l.pos[p] = 0;
                    l.mode[p] = 0;
                    p += 1;
                    masks_left -= 1;
                    if masks_left < 0 {
                        return;
                    }
                }
            }
        }
        mask >>= 1;
    }
}

fn fill8(dst: &mut [u8], stride: usize, v: u8, n: usize) {
    for r in 0..n {
        dst[r * stride..r * stride + n].fill(v);
    }
}

/// Copy the 8x8 block at `(sx, sy)` of `prev` to `(dx, dy)` of `cur`.
fn copy8(cur: &mut Plane, prev: &Plane, dx: usize, dy: usize, sx: usize, sy: usize) {
    for r in 0..8 {
        let s = (sy + r) * prev.stride + sx;
        let d = (dy + r) * cur.stride + dx;
        cur.data[d..d + 8].copy_from_slice(&prev.data[s..s + 8]);
    }
}

/// The source position of a motion block, or an error when it leaves the plane.
fn motion_src(
    bx: usize,
    by: usize,
    xoff: i32,
    yoff: i32,
    p: &Plane,
) -> Result<(usize, usize), VideoError> {
    let x = bx as i64 * 8 + xoff as i64;
    let y = by as i64 * 8 + yoff as i64;
    if x < 0 || y < 0 || x + 8 > (p.bw * 8) as i64 || y + 8 > (p.bh * 8) as i64 {
        return Err(VideoError::BadStream("motion vector leaves the plane"));
    }
    Ok((x as usize, y as usize))
}

impl<'a> PlaneDecoder<'a> {
    fn decode_plane(
        &mut self,
        br: &mut BitReader,
        cur: &mut Plane,
        prev: &Plane,
        width: usize,
    ) -> Result<(), VideoError> {
        let (bw, bh) = (cur.bw, cur.bh);
        init_lengths(&mut self.b, width, bw);
        self.read_bundles(br);
        let stride = cur.stride;
        let scan = &self.tables.scan;
        for by in 0..bh {
            self.read_block_types(br, BLOCK_TYPES)?;
            self.read_block_types(br, SUB_BLOCK_TYPES)?;
            self.read_colors(br)?;
            self.read_patterns(br);
            self.read_motion(br, X_OFF);
            self.read_motion(br, Y_OFF);
            self.read_dcs(br, INTRA_DC, false)?;
            self.read_dcs(br, INTER_DC, true)?;
            self.read_runs(br);
            if br.overrun() {
                return Err(VideoError::Overrun("a block row header"));
            }
            let mut bx = 0;
            while bx < bw {
                let blk = self.b[BLOCK_TYPES].take()?;
                // the second row of a 16x16 block repeats its type: nothing to decode
                if by & 1 == 1 && blk == SCALED_BLOCK {
                    bx += 2;
                    continue;
                }
                let (px, py) = (bx * 8, by * 8);
                let at = py * stride + px;
                match blk {
                    SKIP_BLOCK => copy8(cur, prev, px, py, px, py),
                    SCALED_BLOCK => {
                        let mut ub = [0u8; 64];
                        let sub = self.b[SUB_BLOCK_TYPES].take()?;
                        match sub {
                            RUN_BLOCK => self.run_block(br, &mut ub, 8)?,
                            INTRA_BLOCK => {
                                let mut dct = [0i32; 64];
                                dct[0] = self.b[INTRA_DC].take()?;
                                read_dct_coeffs(br, &mut dct, scan, &self.tables.intra_quant)?;
                                idct_put(&mut ub, 8, &dct);
                            }
                            FILL_BLOCK => {
                                let v = self.b[COLORS].take()? as u8;
                                ub.fill(v);
                            }
                            PATTERN_BLOCK => self.pattern_block(&mut ub, 8)?,
                            RAW_BLOCK => {
                                for p in ub.iter_mut() {
                                    *p = self.b[COLORS].take()? as u8;
                                }
                            }
                            _ => return Err(VideoError::BadStream("sub block type")),
                        }
                        // each pixel becomes a 2x2 square
                        for r in 0..16 {
                            for c in 0..16 {
                                cur.data[at + r * stride + c] = ub[(r >> 1) * 8 + (c >> 1)];
                            }
                        }
                        bx += 1;
                    }
                    MOTION_BLOCK => {
                        let xo = self.b[X_OFF].take()?;
                        let yo = self.b[Y_OFF].take()?;
                        let (sx, sy) = motion_src(bx, by, xo, yo, prev)?;
                        copy8(cur, prev, px, py, sx, sy);
                    }
                    RUN_BLOCK => self.run_block(br, &mut cur.data[at..], stride)?,
                    RESIDUE_BLOCK => {
                        let xo = self.b[X_OFF].take()?;
                        let yo = self.b[Y_OFF].take()?;
                        let (sx, sy) = motion_src(bx, by, xo, yo, prev)?;
                        copy8(cur, prev, px, py, sx, sy);
                        let mut block = [0i32; 64];
                        let masks = br.get(7) as i32;
                        read_residue(br, &mut block, scan, masks);
                        for r in 0..8 {
                            for c in 0..8 {
                                let p = &mut cur.data[at + r * stride + c];
                                *p = (*p as i32 + block[r * 8 + c]).clamp(0, 255) as u8;
                            }
                        }
                    }
                    INTRA_BLOCK => {
                        let mut dct = [0i32; 64];
                        dct[0] = self.b[INTRA_DC].take()?;
                        read_dct_coeffs(br, &mut dct, scan, &self.tables.intra_quant)?;
                        idct_put(&mut cur.data[at..], stride, &dct);
                    }
                    FILL_BLOCK => {
                        let v = self.b[COLORS].take()? as u8;
                        fill8(&mut cur.data[at..], stride, v, 8);
                    }
                    INTER_BLOCK => {
                        let xo = self.b[X_OFF].take()?;
                        let yo = self.b[Y_OFF].take()?;
                        let (sx, sy) = motion_src(bx, by, xo, yo, prev)?;
                        copy8(cur, prev, px, py, sx, sy);
                        let mut dct = [0i32; 64];
                        dct[0] = self.b[INTER_DC].take()?;
                        read_dct_coeffs(br, &mut dct, scan, &self.tables.inter_quant)?;
                        idct_add(&mut cur.data[at..], stride, &dct);
                    }
                    PATTERN_BLOCK => self.pattern_block(&mut cur.data[at..], stride)?,
                    RAW_BLOCK => {
                        for r in 0..8 {
                            for c in 0..8 {
                                cur.data[at + r * stride + c] = self.b[COLORS].take()? as u8;
                            }
                        }
                    }
                    _ => return Err(VideoError::BadStream("block type")),
                }
                bx += 1;
            }
            if br.overrun() {
                return Err(VideoError::Overrun("a block row"));
            }
        }
        br.align32();
        Ok(())
    }

    /// A run block: pixels in the order of one of 16 patterns, in runs of one colour or of
    /// individual colours.
    fn run_block(
        &mut self,
        br: &mut BitReader,
        dst: &mut [u8],
        stride: usize,
    ) -> Result<(), VideoError> {
        let scan = &self.tables.patterns[br.get(4) as usize];
        let at = |pos: u8| (pos as usize >> 3) * stride + (pos as usize & 7);
        let mut i = 0usize;
        loop {
            let run = self.b[RUN].take()? as usize + 1;
            if i + run > 64 {
                return Err(VideoError::BadStream("run block too long"));
            }
            if br.get1() {
                let v = self.b[COLORS].take()? as u8;
                for k in 0..run {
                    dst[at(scan[i + k])] = v;
                }
            } else {
                for k in 0..run {
                    dst[at(scan[i + k])] = self.b[COLORS].take()? as u8;
                }
            }
            i += run;
            if i >= 63 {
                break;
            }
        }
        if i == 63 {
            dst[at(scan[63])] = self.b[COLORS].take()? as u8;
        }
        Ok(())
    }

    fn pattern_block(&mut self, dst: &mut [u8], stride: usize) -> Result<(), VideoError> {
        let col = [self.b[COLORS].take()? as u8, self.b[COLORS].take()? as u8];
        for r in 0..8 {
            let mut v = self.b[PATTERN].take()?;
            for c in 0..8 {
                dst[r * stride + c] = col[(v & 1) as usize];
                v >>= 1;
            }
        }
        Ok(())
    }
}

/// The decoder state of one movie: the two frames the inter blocks need.
pub struct VideoDecoder {
    tables: Arc<Tables>,
    revision: u8,
    pub width: usize,
    pub height: usize,
    gray: bool,
    cur: [Plane; 3],
    prev: [Plane; 3],
    /// Frames decoded so far.
    pub decoded: u64,
}

impl VideoDecoder {
    pub fn new(
        tables: Arc<Tables>,
        revision: u8,
        width: u32,
        height: u32,
        flags: u32,
    ) -> Result<VideoDecoder, VideoError> {
        if flags & crate::container::VIDEO_FLAG_ALPHA != 0 {
            return Err(VideoError::Unsupported("alpha plane"));
        }
        if !(b'b'..=b'i').contains(&revision) {
            return Err(VideoError::Unsupported("revision"));
        }
        if revision == b'b' {
            return Err(VideoError::Unsupported("revision b"));
        }
        let (w, h) = (width as usize, height as usize);
        let mk = || {
            [
                Plane::new((w + 7) >> 3, (h + 7) >> 3),
                Plane::new((w + 15) >> 4, (h + 15) >> 4),
                Plane::new((w + 15) >> 4, (h + 15) >> 4),
            ]
        };
        Ok(VideoDecoder {
            tables,
            revision,
            width: w,
            height: h,
            gray: flags & crate::container::VIDEO_FLAG_GRAY != 0,
            cur: mk(),
            prev: mk(),
            decoded: 0,
        })
    }

    /// Decode one frame's video data. On success the frame is in [`VideoDecoder::planes`].
    pub fn decode(&mut self, data: &[u8]) -> Result<(), VideoError> {
        let mut br = BitReader::new(data);
        let mut pd = PlaneDecoder {
            tables: &self.tables,
            revision: self.revision,
            b: Default::default(),
            col_high: [Tree::default(); 16],
            col_last: 0,
        };
        let planes = if self.gray { 1 } else { 3 };
        if pd.revision >= b'i' {
            // revision i starts the video data with 4 bytes of its own
            br.skip(32);
        }
        for p in 0..planes {
            // from revision h the second plane in the stream is the third plane of the image
            let idx = if p != 0 && pd.revision >= b'h' {
                3 - p
            } else {
                p
            };
            let width = if idx == 0 {
                self.width
            } else {
                self.width >> 1
            };
            let (cur, prev) = (&mut self.cur[idx], &self.prev[idx]);
            if let Err(e) = pd.decode_plane(&mut br, cur, prev, width) {
                // keep what was decoded: a damaged frame is shown rather than frozen on
                std::mem::swap(&mut self.cur, &mut self.prev);
                return Err(e);
            }
        }
        std::mem::swap(&mut self.cur, &mut self.prev);
        self.decoded += 1;
        Ok(())
    }

    /// The most recently decoded frame: luma, then the two chroma planes (padded).
    pub fn planes(&self) -> &[Plane; 3] {
        &self.prev
    }

    /// Forget the previous frame (before decoding from a key frame after a seek).
    pub fn reset(&mut self) {
        for p in self.prev.iter_mut().chain(self.cur.iter_mut()) {
            p.data.fill(0);
        }
    }

    /// The frame as RGBA bytes, `width * height * 4`.
    pub fn rgba(&self, out: &mut Vec<u8>) {
        let (w, h) = (self.width, self.height);
        out.clear();
        out.reserve(w * h * 4);
        let [y, u, v] = &self.prev;
        for r in 0..h {
            for c in 0..w {
                let yy = y.data[r * y.stride + c] as i32;
                let (uu, vv) = if self.gray {
                    (128, 128)
                } else {
                    (
                        u.data[(r >> 1) * u.stride + (c >> 1)] as i32,
                        v.data[(r >> 1) * v.stride + (c >> 1)] as i32,
                    )
                };
                out.extend_from_slice(&yuv_to_rgba(yy, uu, vv));
            }
        }
    }
}

/// Full range BT.601 to RGB.
pub fn yuv_to_rgba(y: i32, u: i32, v: i32) -> [u8; 4] {
    let (u, v) = (u - 128, v - 128);
    let r = y + ((91881 * v) >> 16);
    let g = y - ((22554 * u + 46802 * v) >> 16);
    let b = y + ((116130 * u) >> 16);
    [
        r.clamp(0, 255) as u8,
        g.clamp(0, 255) as u8,
        b.clamp(0, 255) as u8,
        255,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grey_is_grey() {
        assert_eq!(yuv_to_rgba(100, 128, 128), [100, 100, 100, 255]);
        let red = yuv_to_rgba(76, 85, 255);
        assert!(red[0] > 240 && red[1] < 20 && red[2] < 20);
    }

    #[test]
    fn bundle_lengths_follow_the_plane_width() {
        let mut b: [Bundle; 9] = Default::default();
        init_lengths(&mut b, 800, 100);
        assert_eq!(b[BLOCK_TYPES].len_bits, 10);
        assert_eq!(b[COLORS].len_bits, 13);
        assert_eq!(b[RUN].len_bits, 13);
        assert_eq!(b[PATTERN].len_bits, 11);
    }

    #[test]
    fn coefficient_coder_reads_a_lone_dc_block() {
        // 0 bit planes: the 4 bit count reads 0, so bits = -1, no coefficients, then the
        // quantiser index 0 scales the DC by 1.0 (16.16)
        let mut block = [0i32; 64];
        block[0] = 640;
        let scan: [u8; 64] = std::array::from_fn(|i| i as u8);
        let quant = vec![[0x10000u32; 64]; 16];
        let mut br = BitReader::new(&[0u8; 4]);
        read_dct_coeffs(&mut br, &mut block, &scan, &quant).unwrap();
        assert_eq!(block[0], 640 * 0x10000 >> 11);
        assert!(block[1..].iter().all(|&v| v == 0));
    }

    #[test]
    fn motion_sources_are_bounds_checked() {
        let p = Plane::new(4, 4);
        assert_eq!(motion_src(1, 1, -8, 8, &p).unwrap(), (0, 16));
        assert!(motion_src(0, 0, -1, 0, &p).is_err());
        assert!(motion_src(3, 3, 1, 0, &p).is_err());
    }
}
