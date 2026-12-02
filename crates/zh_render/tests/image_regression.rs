//! Image regression for the offscreen renderer on a generated map (no retail content).
//!
//! Two checks, because a GPU's floating point differs between adapters and drivers:
//!  1. `scene_hash`: an exact FNV-1a 64 over everything uploaded (the vertex bytes of the mesh, the
//!     atlas pixels, the matrix bits and the boxes). It is computed on the CPU, so it catches any
//!     change to the mesh, atlas, camera or scene building, and never varies by machine.
//!  2. `SIGNATURE`: the rendered image reduced to the mean colour of an 8 by 6 grid of blocks,
//!     compared per channel with a tolerance of `TOLERANCE` out of 255 (mean over 400 pixels
//!     smooths single-pixel rasterisation and filtering differences, so the tolerance covers
//!     adapters whose interpolation differs in the last bits; a changed shader, camera or
//!     texture moves block means by tens). A block may exceed the tolerance only if at most
//!     `MAX_BAD_BLOCKS` do (an edge falling in a different pixel shifts one block).
//!
//! The GPU part skips when there is no adapter. To re-record after an intended change:
//! `ZH_RENDER_BLESS=1 cargo test -p zh_render --test image_regression -- --nocapture`, then
//! paste the printed constants.

use zh_client_core::terrain_mesh::{build_terrain_mesh, synthetic_map, MeshOptions};
use zh_render::{
    build_atlas, default_tactical_camera, png, procedural_class_image, view_projection,
    BoxInstance, Renderer, Scene,
};

const WIDTH: u32 = 160;
const HEIGHT: u32 = 120;
const TOLERANCE: i32 = 6;
const MAX_BAD_BLOCKS: usize = 3;
const SCENE_HASH: u64 = 0xf4a5e7ac9b072c59;
const SIGNATURE: [[u8; 3]; 48] = [
    [13, 18, 31],
    [13, 18, 31],
    [13, 18, 31],
    [13, 18, 31],
    [13, 18, 31],
    [13, 18, 31],
    [13, 18, 31],
    [13, 18, 31],
    [13, 18, 31],
    [13, 18, 31],
    [13, 18, 31],
    [13, 18, 31],
    [14, 19, 32],
    [13, 18, 31],
    [13, 18, 31],
    [13, 18, 31],
    [13, 18, 31],
    [31, 44, 35],
    [60, 66, 38],
    [62, 69, 70],
    [78, 74, 68],
    [117, 107, 72],
    [56, 55, 48],
    [13, 18, 31],
    [14, 20, 31],
    [58, 82, 42],
    [78, 93, 42],
    [82, 82, 64],
    [97, 91, 70],
    [151, 135, 82],
    [120, 109, 73],
    [14, 19, 31],
    [28, 38, 36],
    [71, 105, 45],
    [68, 98, 43],
    [87, 82, 69],
    [80, 76, 67],
    [134, 121, 82],
    [146, 131, 84],
    [42, 42, 42],
    [22, 30, 34],
    [26, 38, 33],
    [31, 44, 35],
    [30, 32, 39],
    [26, 29, 38],
    [49, 49, 46],
    [50, 49, 46],
    [31, 33, 38],
];

fn fnv(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h = (*h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }
}

struct Built {
    mesh: zh_client_core::terrain_mesh::TerrainMesh,
    atlas: zh_render::Image,
    boxes: Vec<BoxInstance>,
    view_proj: [[f32; 4]; 4],
}

fn build() -> Built {
    let map = synthetic_map(24, 20);
    let mesh = build_terrain_mesh(&map, MeshOptions::default()).unwrap();
    let bt = map.blend_tile_data.as_ref().unwrap();
    let widths: Vec<i32> = bt.texture_classes.iter().map(|c| c.width).collect();
    let images: Vec<_> = (0..widths.len())
        .map(|k| Some(procedural_class_image(k, 128)))
        .collect();
    let atlas = build_atlas(&mesh.atlas, &widths, &images);
    let boxes = vec![
        BoxInstance {
            center: [60.0, 70.0, 70.0],
            size: [12.0, 12.0, 14.0],
            yaw: 0.3,
            color: [0.9, 0.2, 0.2],
        },
        BoxInstance {
            center: [110.0, 100.0, 60.0],
            size: [16.0, 8.0, 10.0],
            yaw: -0.5,
            color: [0.2, 0.3, 0.9],
        },
        BoxInstance {
            center: [150.0, 60.0, 65.0],
            size: [8.0, 8.0, 20.0],
            yaw: 1.0,
            color: [0.95, 0.85, 0.1],
        },
    ];
    let camera = default_tactical_camera(
        [115.0, 95.0, 60.0],
        340.0,
        WIDTH as f32 / HEIGHT as f32,
        3000.0,
    );
    let view_proj = view_projection(&camera, 5.0);
    Built {
        mesh,
        atlas,
        boxes,
        view_proj,
    }
}

fn scene_hash(b: &Built) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for v in &b.mesh.vertices {
        for f in [v.x, v.y, v.z, v.u1, v.v1, v.u2, v.v2] {
            fnv(&mut h, &f.to_bits().to_le_bytes());
        }
        fnv(&mut h, &v.diffuse.to_le_bytes());
    }
    fnv(&mut h, &b.atlas.rgba);
    for row in &b.view_proj {
        for f in row {
            fnv(&mut h, &f.to_bits().to_le_bytes());
        }
    }
    for x in &b.boxes {
        for f in x
            .center
            .iter()
            .chain(&x.size)
            .chain(&x.color)
            .chain([&x.yaw])
        {
            fnv(&mut h, &f.to_bits().to_le_bytes());
        }
    }
    h
}

/// The mean colour of each block of an 8 by 6 grid.
fn signature(rgba: &[u8]) -> Vec<[u8; 3]> {
    let (bw, bh) = (WIDTH / 8, HEIGHT / 6);
    let mut out = Vec::new();
    for by in 0..6 {
        for bx in 0..8 {
            let mut sum = [0u32; 3];
            for y in by * bh..(by + 1) * bh {
                for x in bx * bw..(bx + 1) * bw {
                    let i = ((y * WIDTH + x) * 4) as usize;
                    for c in 0..3 {
                        sum[c] += u32::from(rgba[i + c]);
                    }
                }
            }
            out.push([0, 1, 2].map(|c| (sum[c] / (bw * bh)) as u8));
        }
    }
    out
}

#[test]
fn synthetic_map_renders_as_recorded() {
    let built = build();
    let hash = scene_hash(&built);
    let bless = std::env::var_os("ZH_RENDER_BLESS").is_some();
    if bless {
        println!("const SCENE_HASH: u64 = {hash:#018x};");
    } else {
        assert_eq!(
            hash, SCENE_HASH,
            "the uploaded scene changed (re-record with ZH_RENDER_BLESS=1)"
        );
    }
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped the pixel check");
        return;
    };
    let scene = Scene {
        mesh: &built.mesh,
        atlas: &built.atlas,
        boxes: &built.boxes,
        view_proj: built.view_proj,
        width: WIDTH,
        height: HEIGHT,
        clear: [0.05, 0.07, 0.12],
    };
    let rgba = renderer.render(&scene);
    assert_eq!(rgba.len(), (WIDTH * HEIGHT * 4) as usize);
    let sig = signature(&rgba);
    if let Some(dir) = std::env::var_os("ZH_RENDER_DUMP") {
        std::fs::write(
            std::path::Path::new(&dir).join("synthetic.png"),
            png::encode_rgba(WIDTH, HEIGHT, &rgba),
        )
        .unwrap();
    }
    if bless {
        println!("// adapter: {}", renderer.adapter_name);
        println!("const SIGNATURE: [[u8; 3]; 48] = {sig:?};");
        return;
    }
    // Content that must be there whatever the adapter: the terrain, the clear colour and the boxes.
    let clear = [13u8, 18, 31];
    let covered = sig
        .iter()
        .filter(|b| b.iter().zip(clear).any(|(&p, c)| p.abs_diff(c) > 20))
        .count();
    assert!(
        covered >= 18,
        "terrain should fill most blocks, {covered} do"
    );
    let bad = sig
        .iter()
        .zip(SIGNATURE.iter())
        .filter(|(a, b)| {
            a.iter()
                .zip(b.iter())
                .any(|(&x, &y)| (i32::from(x) - i32::from(y)).abs() > TOLERANCE)
        })
        .count();
    assert!(
        bad <= MAX_BAD_BLOCKS,
        "{bad} of 48 blocks differ by more than {TOLERANCE}: {sig:?}"
    );
}
