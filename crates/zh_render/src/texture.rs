//! Texture files as RGBA images: TGA and the top level of a DDS (DXT1, DXT3, DXT5 or 32-bit
//! uncompressed), the formats the retail model textures come in.

use zh_assets::{dds, tga};

use crate::atlas::Image;

/// A TGA as a top-down RGBA image.
pub fn tga_image(bytes: &[u8]) -> Option<Image> {
    let t = tga::parse(bytes).ok()?;
    let bpp = t.bytes_per_pixel();
    if !(3..=4).contains(&bpp) || t.color_map_type != 0 {
        return None;
    }
    let (w, h) = (usize::from(t.width), usize::from(t.height));
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in (0..h).rev() {
        for x in 0..w {
            let p = &t.pixels[(y * w + x) * bpp..];
            rgba.extend_from_slice(&[p[2], p[1], p[0], if bpp == 4 { p[3] } else { 255 }]);
        }
    }
    Some(Image {
        width: w as u32,
        height: h as u32,
        rgba,
    })
}

fn rgb565(c: u16) -> [u8; 3] {
    let (r, g, b) = (
        u32::from(c >> 11),
        u32::from((c >> 5) & 63),
        u32::from(c & 31),
    );
    [
        ((r * 255 + 15) / 31) as u8,
        ((g * 255 + 31) / 63) as u8,
        ((b * 255 + 15) / 31) as u8,
    ]
}

/// The 16 colours of a DXT colour block; `opaque_only` is the DXT1 rule for three colours
/// and transparent black.
fn color_block(b: &[u8], dxt1: bool) -> [[u8; 4]; 4] {
    let c0 = u16::from_le_bytes([b[0], b[1]]);
    let c1 = u16::from_le_bytes([b[2], b[3]]);
    let (p0, p1) = (rgb565(c0), rgb565(c1));
    let mix = |a: u8, b: u8, wa: u32, wb: u32, d: u32| {
        ((u32::from(a) * wa + u32::from(b) * wb) / d) as u8
    };
    let mut pal = [[0u8; 4]; 4];
    pal[0] = [p0[0], p0[1], p0[2], 255];
    pal[1] = [p1[0], p1[1], p1[2], 255];
    if !dxt1 || c0 > c1 {
        for k in 0..3 {
            pal[2][k] = mix(p0[k], p1[k], 2, 1, 3);
            pal[3][k] = mix(p0[k], p1[k], 1, 2, 3);
        }
        pal[2][3] = 255;
        pal[3][3] = 255;
    } else {
        for k in 0..3 {
            pal[2][k] = mix(p0[k], p1[k], 1, 1, 2);
        }
        pal[2][3] = 255;
        pal[3] = [0, 0, 0, 0];
    }
    pal
}

fn alpha_block(b: &[u8]) -> [u8; 16] {
    let (a0, a1) = (u32::from(b[0]), u32::from(b[1]));
    let mut pal = [0u8; 8];
    pal[0] = a0 as u8;
    pal[1] = a1 as u8;
    if a0 > a1 {
        for i in 1..7u32 {
            pal[1 + i as usize] = (((7 - i) * a0 + i * a1) / 7) as u8;
        }
    } else {
        for i in 1..5u32 {
            pal[1 + i as usize] = (((5 - i) * a0 + i * a1) / 5) as u8;
        }
        pal[6] = 0;
        pal[7] = 255;
    }
    let bits = b[2..8]
        .iter()
        .enumerate()
        .fold(0u64, |acc, (i, &v)| acc | (u64::from(v) << (8 * i)));
    let mut out = [0u8; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = pal[((bits >> (3 * i)) & 7) as usize];
    }
    out
}

/// A DDS as a top-down RGBA image (the largest mip level).
pub fn dds_image(bytes: &[u8]) -> Option<Image> {
    let d = dds::parse(bytes).ok()?;
    let level = d.levels.first()?;
    let (w, h) = (d.width as usize, d.height as usize);
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    let mut rgba = vec![0u8; w * h * 4];
    match &d.four_cc {
        b"DXT1" | b"DXT3" | b"DXT5" => {
            let block = if &d.four_cc == b"DXT1" { 8 } else { 16 };
            let (bw, bh) = (w.div_ceil(4), h.div_ceil(4));
            if level.len() < bw * bh * block {
                return None;
            }
            for by in 0..bh {
                for bx in 0..bw {
                    let b = &level[(by * bw + bx) * block..][..block];
                    let (color, alpha): (&[u8], Option<[u8; 16]>) = match &d.four_cc {
                        b"DXT1" => (b, None),
                        b"DXT3" => {
                            let mut a = [0u8; 16];
                            for (i, v) in a.iter_mut().enumerate() {
                                let nib = (b[i / 2] >> (4 * (i % 2))) & 15;
                                *v = nib * 17;
                            }
                            (&b[8..], Some(a))
                        }
                        _ => (&b[8..], Some(alpha_block(b))),
                    };
                    let pal = color_block(color, block == 8);
                    let idx = u32::from_le_bytes([color[4], color[5], color[6], color[7]]);
                    for i in 0..16 {
                        let (x, y) = (bx * 4 + i % 4, by * 4 + i / 4);
                        if x < w && y < h {
                            let mut px = pal[((idx >> (2 * i)) & 3) as usize];
                            if let Some(a) = alpha {
                                px[3] = a[i];
                            }
                            rgba[(y * w + x) * 4..][..4].copy_from_slice(&px);
                        }
                    }
                }
            }
        }
        _ if d.rgb_bit_count == 32 && level.len() >= w * h * 4 => {
            // Channel positions from the masks (usually A8R8G8B8).
            let shift = |m: u32| {
                if m == 0 {
                    None
                } else {
                    Some(m.trailing_zeros())
                }
            };
            let (sr, sg, sb, sa) = (
                shift(d.masks[0])?,
                shift(d.masks[1])?,
                shift(d.masks[2])?,
                shift(d.masks[3]),
            );
            for (i, p) in level.chunks_exact(4).take(w * h).enumerate() {
                let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                rgba[i * 4..][..4].copy_from_slice(&[
                    (v >> sr) as u8,
                    (v >> sg) as u8,
                    (v >> sb) as u8,
                    sa.map_or(255, |s| (v >> s) as u8),
                ]);
            }
        }
        _ => return None,
    }
    Some(Image {
        width: w as u32,
        height: h as u32,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dxt1_block_decodes_its_two_endpoint_colours() {
        // Red (0xF800) and blue (0x001F), every pixel index 0: all red.
        let mut dds = Vec::new();
        dds.extend_from_slice(b"DDS ");
        dds.extend_from_slice(&124u32.to_le_bytes());
        let mut header = vec![0u8; 120];
        header[4..8].copy_from_slice(&4u32.to_le_bytes()); // height
        header[8..12].copy_from_slice(&4u32.to_le_bytes()); // width
        header[76 - 4 + 4..76 - 4 + 8].copy_from_slice(b"DXT1");
        dds.extend_from_slice(&header);
        dds.extend_from_slice(&[0x00, 0xf8, 0x1f, 0x00, 0, 0, 0, 0]);
        {
            let img = dds_image(&dds).expect("a DXT1 block decodes");
            assert_eq!((img.width, img.height), (4, 4));
            assert_eq!(&img.rgba[0..4], &[255, 0, 0, 255]);
        }
    }

    #[test]
    fn the_565_expansion_reaches_full_range() {
        assert_eq!(rgb565(0xffff), [255, 255, 255]);
        assert_eq!(rgb565(0), [0, 0, 0]);
    }
}
