//! `zh_client_core::shroud` against the reference `W3DShroud`
//! (`tests/cpp_harness/gen_shroud_texture.cpp`, vector `docs/golden_vectors/ShroudTexture.json`):
//! scripted grids of cell states, one count and FNV-1a 64 digest per scenario and field (the
//! pixels `setShroudLevel` stores, the levels `getShroudLevel` reads back, the texture
//! `W3DShroud::render` leaves with its border, its size, and `fillShroudData`).
//! Synthetic input only; runs without the game.

use zh_client_core::shroud::{ShroudSettings, ShroudTexture};
use zh_common::golden_json::{extract_vector_lines, get_str, get_u32};

const JSON: &str = include_str!("../../../docs/golden_vectors/ShroudTexture.json");

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn words(v: &[u16]) -> u64 {
    fnv(&v.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<u8>>())
}

/// Width, height, shroud alpha, fog alpha, clear alpha, colour, border level: the oracle's table.
const SCENARIOS: [(i32, i32, u8, u8, u8, u32, u8); 6] = [
    (7, 5, 0, 127, 255, 0xffffff, 0),
    (30, 14, 0, 127, 255, 0xffffff, 255),
    (33, 33, 50, 127, 255, 0x8040c0, 50),
    (64, 40, 0, 90, 200, 0x00ffff, 90),
    (1, 1, 0, 127, 255, 0xffffff, 0),
    (256, 1, 20, 127, 255, 0xff7f01, 0),
];

#[test]
fn the_shroud_texture_matches_the_reference() {
    let mut got: Vec<(usize, &str, usize, u64)> = Vec::new();
    for (seed, &(w, h, shroud_alpha, fog_alpha, clear_alpha, color, border)) in
        SCENARIOS.iter().enumerate()
    {
        let settings = ShroudSettings {
            shroud_alpha,
            fog_alpha,
            clear_alpha,
            color,
        };
        let mut tex = ShroudTexture::new(w, h, 40.0, 40.0, settings);
        tex.set_border_level(border);
        let mut state = 12345u32.wrapping_add(seed as u32);
        for y in 0..h {
            for x in 0..w {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                let status = (state >> 16) % 3;
                let level = if w == 256 {
                    x as u8
                } else {
                    [shroud_alpha, fog_alpha, clear_alpha][status as usize]
                };
                tex.set_level(x, y, level);
            }
        }
        let n = (w * h) as usize;
        got.push((seed, "cells", n, words(&tex.data)));
        let levels: Vec<u8> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| tex.level(x, y))
            .collect();
        got.push((seed, "levels", n, fnv(&levels)));
        let texture = tex.render();
        got.push((seed, "texture", texture.len(), words(&texture)));
        let dims = [tex.texture_width, tex.texture_height];
        let bytes: Vec<u8> = dims.iter().flat_map(|d| d.to_le_bytes()).collect();
        got.push((seed, "texture_size", 2, fnv(&bytes)));
        let fills: Vec<u16> = [0u8, 1, 50, 77, 127, 128, 200, 254, 255]
            .iter()
            .map(|&l| {
                tex.fill(l);
                tex.data[0]
            })
            .collect();
        got.push((seed, "fill", fills.len(), words(&fills)));
    }
    let expected = extract_vector_lines(JSON);
    assert_eq!(expected.len(), got.len());
    for (e, (seed, field, count, digest)) in expected.into_iter().zip(got) {
        assert_eq!(get_u32(e, "seed"), Some(seed as u32));
        assert_eq!(get_str(e, "field"), Some(field), "scenario {seed}");
        assert_eq!(
            get_u32(e, "count"),
            Some(count as u32),
            "{seed} {field}: count"
        );
        assert_eq!(
            get_str(e, "digest"),
            Some(format!("{digest:016x}").as_str()),
            "scenario {seed}, {field}: digest"
        );
    }
}
