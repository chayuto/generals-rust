//! The 8x8 inverse DCT of the video coder, in the fixed point the format specifies: constants
//! scaled by 4096, products shifted right by 11, a column pass with no rounding and a row pass
//! that adds 127 and shifts right by 8.

const A1: i64 = 2896; // sqrt(1/2) * 4096
const A2: i64 = 2217;
const A3: i64 = 3784;
const A4: i64 = -5352;

/// One 8-point transform. The outputs are in the order of the sample positions.
fn idct8(s: [i64; 8]) -> [i64; 8] {
    let a0 = s[0] + s[4];
    let a1 = s[0] - s[4];
    let a2 = s[2] + s[6];
    let a3 = (A1 * (s[2] - s[6])) >> 11;
    let a4 = s[5] + s[3];
    let a5 = s[5] - s[3];
    let a6 = s[1] + s[7];
    let a7 = s[1] - s[7];
    let b0 = a4 + a6;
    let b1 = (A3 * (a5 + a7)) >> 11;
    let b2 = ((A4 * a5) >> 11) - b0 + b1;
    let b3 = ((A1 * (a6 - a4)) >> 11) - b2;
    let b4 = ((A2 * a7) >> 11) + b3 - b1;
    [
        a0 + a2 + b0,
        a1 + a3 - a2 + b2,
        a1 - a3 + a2 + b3,
        a0 - a2 - b4,
        a0 - a2 + b4,
        a1 - a3 + a2 - b3,
        a1 + a3 - a2 - b2,
        a0 + a2 - b0,
    ]
}

/// The transform of a block of dequantised coefficients (raster order) to residual samples.
pub fn idct(block: &[i32; 64]) -> [i32; 64] {
    let mut tmp = [0i64; 64];
    for c in 0..8 {
        let col = idct8(std::array::from_fn(|r| block[r * 8 + c] as i64));
        for r in 0..8 {
            tmp[r * 8 + c] = col[r];
        }
    }
    let mut out = [0i32; 64];
    for r in 0..8 {
        let row = idct8(std::array::from_fn(|c| tmp[r * 8 + c]));
        for c in 0..8 {
            out[r * 8 + c] = ((row[c] + 0x7F) >> 8) as i32;
        }
    }
    out
}

fn clamp8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

/// Write the transform of `block` into the 8x8 pixels at `dst`, row pitch `stride`.
pub fn idct_put(dst: &mut [u8], stride: usize, block: &[i32; 64]) {
    let o = idct(block);
    for r in 0..8 {
        for c in 0..8 {
            dst[r * stride + c] = clamp8(o[r * 8 + c]);
        }
    }
}

/// Add the transform of `block` to the 8x8 pixels at `dst`.
pub fn idct_add(dst: &mut [u8], stride: usize, block: &[i32; 64]) {
    let o = idct(block);
    for r in 0..8 {
        for c in 0..8 {
            let p = &mut dst[r * stride + c];
            *p = clamp8(*p as i32 + o[r * 8 + c]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dc_only_block_is_flat() {
        let mut b = [0i32; 64];
        b[0] = 800;
        let o = idct(&b);
        // 800 passes both stages: (800 + 127) >> 8
        assert!(o.iter().all(|&v| v == (800 + 0x7F) >> 8));
        let mut px = [0u8; 8 * 8];
        idct_put(&mut px, 8, &b);
        assert!(px.iter().all(|&v| v == 3));
    }

    #[test]
    fn the_first_horizontal_basis_is_a_cosine() {
        let mut b = [0i32; 64];
        b[1] = 2048; // first AC column coefficient
        let o = idct(&b);
        // antisymmetric about the middle column and decreasing left to right
        for r in 0..8 {
            for c in 0..4 {
                assert_eq!(o[r * 8 + c] + o[r * 8 + 7 - c], 0, "{r} {c}");
            }
            assert!(o[r * 8] > o[r * 8 + 1] && o[r * 8 + 1] > o[r * 8 + 2]);
        }
        // the rows are identical (no vertical frequency)
        assert_eq!(&o[0..8], &o[8..16]);
    }

    #[test]
    fn add_clamps() {
        let mut b = [0i32; 64];
        b[0] = 100 * 256;
        let mut px = [200u8; 64];
        idct_add(&mut px, 8, &b);
        assert!(px.iter().all(|&v| v == 255));
        b[0] = -100 * 256;
        idct_add(&mut px, 8, &b);
        assert!(px.iter().all(|&v| v == 155));
    }
}
