//! `AdaptiveDeltaMotionChannelClass` against the reference
//! (`tests/cpp_harness/gen_adaptive_delta.cpp`, vector
//! `docs/golden_vectors/AdaptiveDelta.json`). No retail file has these channels, so
//! the data is synthetic: sixteen channels from a xorshift64* stream, each read at 64
//! frames chosen to take every path of the reference's two frame cache (a step of
//! one or two, a jump ahead, back, anywhere, the same frame), one FNV-1a 64 digest
//! per channel over the result bits. Needs no game data.

use zh_assets::w3d::anim::AdaptiveDeltaChannel;
use zh_common::golden_json::{extract_vector_lines, get_str};

const JSON: &str = include_str!("../../../docs/golden_vectors/AdaptiveDelta.json");

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(2685821657736338717)
    }
}

fn mix(h: &mut u64, v: f32) {
    let bits = if v.is_nan() { 0x7fc0_0000 } else { v.to_bits() };
    for b in bits.to_le_bytes() {
        *h = (*h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
}

fn digest(c: u64) -> u64 {
    const NF: [u32; 8] = [2, 3, 17, 18, 40, 100, 260, 33];
    let mut r = Rng(0x9E37_79B9_7F4A_7C15u64.wrapping_add(c.wrapping_mul(0x0100_0000_01b3)));
    let vlen = if c % 2 == 0 { 1usize } else { 4 };
    let n = NF[(c / 2) as usize];
    let scale = (1 + r.next() % 1000) as f32 * 0.001f32;
    let mut body: Vec<u8> = Vec::new();
    for _ in 0..vlen {
        let f = ((r.next() % 2001) as i32 - 1000) as f32 * 0.01f32;
        body.extend(f.to_bits().to_le_bytes());
    }
    let packets = (n - 1).div_ceil(16);
    for _ in 0..packets {
        for _ in 0..vlen {
            let filter = if r.next() % 8 == 0 {
                (r.next() % 16) as u8
            } else {
                (16 + r.next() % 240) as u8
            };
            body.push(filter);
            for _ in 0..8 {
                body.push(r.next() as u8);
            }
        }
    }
    while body.len() % 4 != 0 {
        body.push(0);
    }
    let data: Vec<u32> = body
        .chunks(4)
        .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
        .collect();
    let kind = if vlen == 4 { 6 } else { 0 };
    let channel = AdaptiveDeltaChannel::new(n, c as u16, vlen as u8, kind, scale, data);

    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut cur: i64 = 0;
    for _ in 0..64 {
        let mut target = match r.next() % 6 {
            0 => cur + 1,
            1 => cur + 2,
            2 => cur + 3 + (r.next() % 10) as i64,
            3 => cur - 1 - (r.next() % 5) as i64,
            4 => (r.next() % (u64::from(n) + 2)) as i64,
            _ => cur,
        };
        target = target.clamp(0, i64::from(n) + 1);
        cur = target;
        let frame = cur as f32 + (r.next() % 4) as f32 * 0.25f32;
        if vlen == 1 {
            mix(&mut h, channel.get(frame));
        } else {
            let q = channel.quat(frame).0;
            // The reference's `Quaternion` order is X, Y, Z, W.
            for v in q {
                mix(&mut h, v);
            }
        }
    }
    h
}

#[test]
fn adaptive_delta_channels_decode_as_the_reference() {
    let lines = extract_vector_lines(JSON);
    assert_eq!(lines.len(), 16);
    for l in lines {
        let field = get_str(l, "field").unwrap();
        let c: u64 = field[1..].parse().unwrap();
        assert_eq!(
            get_str(l, "digest"),
            Some(format!("{:016x}", digest(c)).as_str()),
            "channel {field}"
        );
    }
}
