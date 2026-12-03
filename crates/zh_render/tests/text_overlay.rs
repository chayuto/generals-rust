//! Text in the 2D overlay (`docs/CLIENT_ARCHITECTURE_PLAN.md`, text slice): the glyph coverage of a
//! synthetic string in Arial, which every Mac has, and the string drawn offscreen.
//!
//! `fontdue` does not hint, so the coverage is the same bytes on every run. It does depend on the
//! font file, so the recorded hash applies to the Arial file of the recorded length only; with
//! another Arial (a newer macOS) or none, that check skips. To re-record:
//! `ZH_RENDER_BLESS=1 cargo test -p zh_render --test text_overlay -- --nocapture`.

use zh_client_core::terrain_mesh::{build_terrain_mesh, synthetic_map, MeshOptions};
use zh_render::{
    build_atlas, default_tactical_camera, procedural_class_image, view_projection, Extras,
    FontLibrary, OverlayTexture, Renderer, Scene, TextFormat, TextStyle, TEXT_ATLAS_ID,
};

const ARIAL: &str = "/System/Library/Fonts/Supplemental/Arial.ttf";
const ARIAL_LEN: u64 = 773236;
const COVERAGE_HASH: u64 = 0x3576f914730bed2c;
const WIDTH: u32 = 160;
const HEIGHT: u32 = 60;

fn fnv(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

fn arial_len() -> Option<u64> {
    std::fs::metadata(ARIAL).ok().map(|m| m.len())
}

#[test]
fn the_coverage_of_a_synthetic_string_is_recorded() {
    let Some(len) = arial_len() else {
        eprintln!("no Arial: skipped");
        return;
    };
    let mut lib = FontLibrary::new();
    let font = lib.get("Arial", 12, false).unwrap();
    let mut quads = Vec::new();
    let style = TextStyle::new(4, 4, [1.0; 4], Some([0.0, 0.0, 0.0, 1.0]));
    lib.draw(
        font,
        "Zero Hour 0123",
        TextFormat::default(),
        &style,
        &mut quads,
    );
    let hash = fnv(&lib.atlas().0.rgba);
    // A fixed width for the string at 12 points: sixteen pixel text.
    let (w, h) = lib.measure(font, "Zero Hour 0123", TextFormat::default());
    if std::env::var_os("ZH_RENDER_BLESS").is_some() {
        println!("const ARIAL_LEN: u64 = {len};\nconst COVERAGE_HASH: u64 = {hash:#018x};");
        println!("size {w}x{h}");
    }
    assert!(h >= 16 && h <= 20, "height {h}");
    assert!(w > 60 && w < 120, "width {w}");
    if len == ARIAL_LEN {
        assert_eq!(hash, COVERAGE_HASH, "the glyph coverage changed");
    }
}

#[test]
fn a_string_draws_bright_text_over_a_shadow_offscreen() {
    if arial_len().is_none() {
        eprintln!("no Arial: skipped");
        return;
    }
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let map = synthetic_map(8, 8);
    let mesh = build_terrain_mesh(&map, MeshOptions::default()).unwrap();
    let bt = map.blend_tile_data.as_ref().unwrap();
    let widths: Vec<i32> = bt.texture_classes.iter().map(|c| c.width).collect();
    let images: Vec<_> = (0..widths.len())
        .map(|k| Some(procedural_class_image(k, 64)))
        .collect();
    let atlas = build_atlas(&mesh.atlas, &widths, &images);
    let camera = default_tactical_camera([60.0, 60.0, 0.0], 3000.0, 160.0 / 60.0, 6000.0);
    let scene = Scene {
        mesh: &mesh,
        atlas: &atlas,
        boxes: &[],
        objects: &[],
        textures: &Default::default(),
        view_proj: view_projection(&camera, 5.0),
        width: WIDTH,
        height: HEIGHT,
        clear: [0.05, 0.07, 0.12],
    };
    let plain = renderer.render(&scene);

    let mut lib = FontLibrary::new();
    let font = lib.get("Arial", 14, true).unwrap();
    let mut quads = Vec::new();
    // A backing panel, then white text with a black shadow, clipped at 100 pixels.
    quads.push(zh_render::OverlayQuad::fill(
        0.0,
        0.0,
        160.0,
        60.0,
        [0.2, 0.2, 0.6, 1.0],
    ));
    let mut style = TextStyle::new(6, 8, [1.0; 4], Some([0.0, 0.0, 0.0, 1.0]));
    style.clip = Some([0, 0, 100, 60]);
    lib.draw(
        font,
        "Money 12345 Credits",
        TextFormat::default(),
        &style,
        &mut quads,
    );
    let (img, version) = lib.atlas();
    let textures = [OverlayTexture {
        id: TEXT_ATLAS_ID,
        version,
        image: img,
    }];
    let extras = Extras {
        overlay: &quads,
        overlay_textures: &textures,
        ..Extras::default()
    };
    let rgba = renderer.render_with(&scene, &extras);
    let px = |x: u32, y: u32| {
        let i = ((y * WIDTH + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    };
    let mut white = 0;
    let mut dark = 0;
    let mut beyond_clip = 0;
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let p = px(x, y);
            if p[0] > 200 && p[1] > 200 && p[2] > 200 {
                white += 1;
                if x >= 100 {
                    beyond_clip += 1;
                }
            }
            if p[2] < 40 {
                dark += 1;
            }
        }
    }
    assert!(white > 60, "text pixels: {white}");
    assert!(dark > 30, "shadow pixels: {dark}");
    assert_eq!(beyond_clip, 0, "the clip rectangle holds the text");
    assert_ne!(rgba, plain);
    if let Ok(dir) = std::env::var("ZH_TEXT_SCRATCH") {
        let _ = std::fs::write(
            format!("{dir}/text_overlay.png"),
            zh_render::png::encode_rgba(WIDTH, HEIGHT, &rgba),
        );
    }
}
