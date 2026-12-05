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
    build_map(synthetic_map(24, 20))
}

fn build_map(map: zh_assets::map::MapVisual) -> Built {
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
        objects: &[],
        textures: &Default::default(),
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

// --- A synthetic skinned model (made here, no retail content) ---

use std::collections::BTreeMap;
use zh_client_core::mesh_prep::{Material, Pass, PreparedMesh, Stage};
use zh_client_core::model_scene::{draw_mesh, ObjectDraw};
use zh_client_core::pose::Matrix3D;
use zh_client_core::pose::Pose;
use zh_render::{texture_key, Image};

/// A vertical slab of two columns of vertices: the left pair on bone 1, the right pair on bone
/// 2, textured with a magenta image and shaded opaque (texturing on, culling on).
fn slab() -> PreparedMesh {
    let shader_bits = (3u32) | (1 << 3) | (1 << 4) | (1 << 10) | (1 << 14) | (1 << 16) | (1 << 19);
    PreparedMesh {
        name: "slab.body".into(),
        skin: true,
        vertices: vec![
            [-20.0, 0.0, 0.0],
            [-20.0, 0.0, 40.0],
            [20.0, 0.0, 0.0],
            [20.0, 0.0, 40.0],
        ],
        normals: vec![[0.0, -1.0, 0.0]; 4],
        polygons: vec![[0, 2, 3], [0, 3, 1]],
        bone_links: vec![1, 1, 2, 2],
        textures: vec!["mag.tga".into()],
        materials: vec![Material {
            ambient: [1.0; 3],
            diffuse: [1.0; 3],
            emissive: [0.0; 3],
            specular: [0.0; 3],
            shininess: 0.0,
            opacity: 1.0,
        }],
        passes: vec![Pass {
            vertex_material: vec![0; 4],
            shaders: vec![shader_bits; 2],
            stages: [
                Stage {
                    uv: Some(vec![[0.0, 1.0], [0.0, 0.0], [1.0, 1.0], [1.0, 0.0]]),
                    textures: Some(vec![Some(0); 2]),
                },
                Stage::default(),
            ],
        }],
        ..PreparedMesh::default()
    }
}

fn bone(x: f32, y: f32, z: f32) -> Pose {
    Pose {
        transform: Matrix3D([[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]]),
        visible: true,
    }
}

/// The extent in pixels of the magenta the slab leaves: `(width, height, count)`.
fn magenta_extent(rgba: &[u8]) -> (u32, u32, u32) {
    let (mut x0, mut y0, mut x1, mut y1, mut n) = (WIDTH, HEIGHT, 0, 0, 0);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let i = ((y * WIDTH + x) * 4) as usize;
            let (r, g, b) = (rgba[i], rgba[i + 1], rgba[i + 2]);
            if r > 100 && b > 100 && g < 40 {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
                n += 1;
            }
        }
    }
    if n == 0 {
        (0, 0, 0)
    } else {
        (x1 - x0 + 1, y1 - y0 + 1, n)
    }
}

#[test]
fn skinned_model_follows_its_bones_and_takes_its_texture() {
    // On the CPU first: bone 2 lifted by 30 moves the right vertices only.
    let rest = [
        bone(0.0, 0.0, 0.0),
        bone(115.0, 95.0, 60.0),
        bone(115.0, 95.0, 60.0),
    ];
    let bent = [
        bone(0.0, 0.0, 0.0),
        bone(115.0, 95.0, 60.0),
        bone(115.0, 95.0, 90.0),
    ];
    let a = draw_mesh(&slab(), &rest, 0, 1.0, 0);
    let b = draw_mesh(&slab(), &bent, 0, 1.0, 0);
    assert_eq!(a[0].vertices[0].pos, b[0].vertices[0].pos);
    assert_eq!(b[0].vertices[2].pos[2] - a[0].vertices[2].pos[2], 30.0);
    assert_eq!(a[0].groups.len(), 1);
    assert_eq!(a[0].groups[0].texture.as_deref(), Some("mag.tga"));

    // Then on the GPU: both fill magenta, and the bent one reaches higher.
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped the pixel check");
        return;
    };
    let built = build();
    let mut textures = BTreeMap::new();
    textures.insert(
        texture_key("mag.tga", 0),
        Image {
            width: 2,
            height: 2,
            rgba: [255, 0, 255, 255].repeat(4),
        },
    );
    let draw = |parts| {
        let objects = [ObjectDraw {
            meshes: parts,
            house_color: 0,
            ..ObjectDraw::default()
        }];
        let scene = Scene {
            mesh: &built.mesh,
            atlas: &built.atlas,
            boxes: &[],
            objects: &objects,
            textures: &textures,
            view_proj: built.view_proj,
            width: WIDTH,
            height: HEIGHT,
            clear: [0.05, 0.07, 0.12],
        };
        magenta_extent(&renderer.render(&scene))
    };
    let (w0, h0, n0) = draw(a);
    let (_, h1, n1) = draw(b);
    assert!(
        n0 > 200 && w0 > 8 && h0 > 8,
        "the slab is visible: {w0}x{h0}, {n0} px"
    );
    assert!(h1 > h0 + 4, "the lifted bone raises the slab: {h0} -> {h1}");
    assert!(n1 > n0, "{n0} -> {n1}");
}

// --- A synthetic animated model: a turret bone turning across frames ---

use zh_assets::w3d::anim::{Hierarchy, Pivot};
use zh_client_core::live_client::rotation_z;
use zh_client_core::pose::Skeleton;

fn pivot(name: &str, parent: i32, t: [f32; 3]) -> Pivot {
    Pivot {
        name: name.into(),
        parent,
        translation: t,
        euler: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
    }
}

/// The slab's skeleton: the root, a hull bone where the slab stands and a turret bone on it.
fn slab_skeleton() -> Skeleton {
    Skeleton::new(&Hierarchy {
        pivots: vec![
            pivot("root", -1, [0.0; 3]),
            pivot("hull", 0, [115.0, 95.0, 60.0]),
            pivot("turret", 1, [0.0; 3]),
        ],
        ..Hierarchy::default()
    })
}

#[test]
fn a_turret_bone_turned_between_frames_changes_the_image() {
    let sk = slab_skeleton();
    let frame = |angle: f32| {
        let bones = sk.pose_controlled(&Matrix3D::IDENTITY, None, &[(2, rotation_z(angle))]);
        draw_mesh(&slab(), &bones, 0, 1.0, 0)
    };
    let (a, b) = (frame(0.0), frame(std::f32::consts::FRAC_PI_2));
    // The hull vertices stay, the turret's move a quarter turn about z.
    assert_eq!(a[0].vertices[0].pos, b[0].vertices[0].pos);
    let (p, q) = (a[0].vertices[2].pos, b[0].vertices[2].pos);
    assert!(
        (p[0] - 135.0).abs() < 1e-3 && (p[1] - 95.0).abs() < 1e-3,
        "{p:?}"
    );
    assert!(
        (q[0] - 115.0).abs() < 1e-3 && (q[1] - 115.0).abs() < 1e-3,
        "{q:?}"
    );
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped the pixel check");
        return;
    };
    let built = build();
    let mut textures = BTreeMap::new();
    textures.insert(
        texture_key("mag.tga", 0),
        Image {
            width: 2,
            height: 2,
            rgba: [255, 0, 255, 255].repeat(4),
        },
    );
    let draw = |parts| {
        let objects = [ObjectDraw {
            meshes: parts,
            house_color: 0,
            ..ObjectDraw::default()
        }];
        let scene = Scene {
            mesh: &built.mesh,
            atlas: &built.atlas,
            boxes: &[],
            objects: &objects,
            textures: &textures,
            view_proj: built.view_proj,
            width: WIDTH,
            height: HEIGHT,
            clear: [0.05, 0.07, 0.12],
        };
        magenta_extent(&renderer.render(&scene))
    };
    let (w0, _, n0) = draw(a);
    let (w1, _, n1) = draw(b);
    assert!(
        n0 > 200 && n1 > 100,
        "both frames show the slab: {n0}, {n1}"
    );
    // The pose changed what is drawn.
    assert!(
        w1.abs_diff(w0) >= 3 || n1.abs_diff(n0) > 100,
        "{w0}x{n0} -> {w1}x{n1}"
    );
}

// --- A synthetic water plane ---

use zh_client_core::water::{water_draw, WaterPolygon, WaterStyle};

/// Pixels of the blue the water leaves (red low, blue high), and the pixels of any water-like
/// blue at all.
fn water_pixels(rgba: &[u8]) -> (u32, u32) {
    let (mut strong, mut any) = (0, 0);
    for px in rgba.chunks(4) {
        if px[2] > 200 && px[0] < 40 && (100..170).contains(&px[1]) {
            strong += 1;
        }
        if px[2] > px[0].saturating_add(40) && px[2] > px[1] {
            any += 1;
        }
    }
    (strong, any)
}

#[test]
fn a_water_plane_covers_its_polygon_and_blends_by_its_alpha() {
    let lake = WaterPolygon {
        points: vec![[70, 55, 90], [160, 55, 90], [160, 135, 90], [70, 135, 90]],
        is_river: false,
        river_start: 0,
    };
    let style = |alpha| WaterStyle {
        texture: "Water.tga".into(),
        additive: false,
        standing_color: [0.0, 0.5, 1.0],
        water_diffuse: [255, 255, 255, alpha],
        ambient: [0.0; 3],
        lights: Vec::new(),
    };
    let opaque = water_draw(std::slice::from_ref(&lake), &style(255), 0.0);
    let m = &opaque.meshes[0];
    assert_eq!(m.vertices.len(), 3 * 3, "2 by 2 squares of 8 map cells");
    assert!(m.vertices.iter().all(|v| v.pos[2] == 90.0));
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped the pixel check");
        return;
    };
    let built = build();
    let mut textures = BTreeMap::new();
    textures.insert(
        texture_key("water.tga", 0),
        Image {
            width: 2,
            height: 2,
            rgba: [255, 255, 255, 255].repeat(4),
        },
    );
    let draw = |water: ObjectDraw| {
        let objects = [water];
        let scene = Scene {
            mesh: &built.mesh,
            atlas: &built.atlas,
            boxes: &[],
            objects: &objects,
            textures: &textures,
            view_proj: built.view_proj,
            width: WIDTH,
            height: HEIGHT,
            clear: [0.05, 0.07, 0.12],
        };
        water_pixels(&renderer.render(&scene))
    };
    let (strong, _) = draw(opaque);
    let (strong_half, any_half) = draw(water_draw(&[lake], &style(128), 0.0));
    assert!(
        strong > 300,
        "an opaque plane shows its colour: {strong} px"
    );
    assert!(
        strong_half * 4 < strong,
        "half alpha blends with what lies below: {strong_half} against {strong}"
    );
    assert!(
        any_half > 200,
        "the blended water still tints: {any_half} px"
    );
}

// ---- shroud, roads and decal shadows (synthetic: no retail content) ----

fn shaded_scene(
    renderer: &Renderer,
    built: &Built,
    objects: &[ObjectDraw],
    textures: &BTreeMap<zh_render::TextureKey, Image>,
    extras: &zh_render::Extras,
) -> Vec<u8> {
    let scene = Scene {
        mesh: &built.mesh,
        atlas: &built.atlas,
        boxes: &[],
        objects,
        textures,
        view_proj: built.view_proj,
        width: WIDTH,
        height: HEIGHT,
        clear: [0.05, 0.07, 0.12],
    };
    renderer.render_with(&scene, extras)
}

fn mean_brightness(rgba: &[u8]) -> f64 {
    let sum: u64 = rgba
        .chunks_exact(4)
        .map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2]))
        .sum();
    sum as f64 / (rgba.len() / 4) as f64 / 3.0
}

#[test]
fn the_shroud_texture_darkens_terrain_by_cell_state() {
    use zh_client_core::shroud::{ShroudSettings, ShroudTexture};
    use zh_logic::spatial::partition_manager::CellShroudStatus;
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped the pixel check");
        return;
    };
    let built = build();
    let settings = ShroudSettings::default();
    let grid = |status: &dyn Fn(i32, i32) -> CellShroudStatus| {
        let mut t = ShroudTexture::new(64, 64, 10.0, 10.0, settings);
        for y in 0..64 {
            for x in 0..64 {
                t.set_status(x, y, status(x, y));
            }
        }
        t
    };
    let render = |t: Option<&ShroudTexture>| {
        let pixels = t.map(|t| (t.render_rgba(), t.uv_transform()));
        let extras = zh_render::Extras {
            shroud: t
                .zip(pixels.as_ref())
                .map(|(t, (rgba, (offset, scale)))| zh_render::ShroudImage {
                    width: t.texture_width,
                    height: t.texture_height,
                    rgba,
                    offset: *offset,
                    scale: *scale,
                }),
            ..Default::default()
        };
        shaded_scene(&renderer, &built, &[], &BTreeMap::new(), &extras)
    };
    let none = render(None);
    let clear = render(Some(&grid(&|_, _| CellShroudStatus::Clear)));
    // The middle of the picture: the map's border, outside the shroud's cells, is black.
    let middle = |a: &[u8]| -> Vec<u8> {
        let (w, h) = (WIDTH as usize, HEIGHT as usize);
        (h / 3..2 * h / 3)
            .flat_map(|y| a[(y * w + w / 3) * 4..(y * w + 2 * w / 3) * 4].to_vec())
            .collect()
    };
    assert!(
        middle(&none) == middle(&clear),
        "an all clear shroud changes nothing inside the map"
    );
    let fogged = render(Some(&grid(&|_, _| CellShroudStatus::Fogged)));
    let ratio = mean_brightness(&middle(&fogged)) / mean_brightness(&middle(&none));
    assert!(
        (0.40..0.56).contains(&ratio),
        "fog is about half light (127/255 less the 5-6-5 rounding): {ratio}"
    );
    let shrouded = render(Some(&grid(&|_, _| CellShroudStatus::Shrouded)));
    assert!(
        mean_brightness(&middle(&shrouded)) < mean_brightness(&middle(&fogged)),
        "shroud is darker than fog"
    );
    // Half the map shrouded: the left side is darker than the right, and the clear side is no
    // brighter than with no shroud.
    let half = render(Some(&grid(&|x, _| {
        if x < 12 {
            CellShroudStatus::Shrouded
        } else {
            CellShroudStatus::Clear
        }
    })));
    let (mut left, mut right, mut right_none) = (0u64, 0u64, 0u64);
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let v = |a: &[u8]| u64::from(a[i]) + u64::from(a[i + 1]) + u64::from(a[i + 2]);
            if x < w / 4 {
                left += v(&half);
            } else if x >= 3 * w / 4 {
                right += v(&half);
                right_none += v(&none);
            }
        }
    }
    assert!(left < right, "the shrouded side is darker: {left} against {right}");
    assert!(right <= right_none, "the clear side is not brighter than with no shroud");
}

#[test]
fn a_synthetic_road_and_a_decal_shadow_show_over_the_terrain() {
    use zh_client_core::roads::{build_roads, road_draw, RoadTerrain, RoadType};
    use zh_client_core::shadow::{decal_draw, Decal, DecalKind, Ground};
    struct Level;
    impl RoadTerrain for Level {
        fn max_cell_height(&self, _: f32, _: f32) -> f32 {
            90.0
        }
        fn height_range(&self) -> (f32, f32) {
            (90.0, 90.0)
        }
        fn static_diffuse(&self, _: i32, _: i32) -> u32 {
            0xff_ffff
        }
        fn border_size(&self) -> i32 {
            0
        }
    }
    impl Ground for Level {
        fn height_and_normal(&self, _: f32, _: f32) -> (f32, [f32; 3]) {
            (90.0, [0.0, 0.0, 1.0])
        }
    }
    let object = |x: f32, y: f32, flag: i32| zh_assets::map::MapObjectEntry {
        location: [x, y, 0.0],
        angle: 0.0,
        flags: flag,
        name: "Road".into(),
        properties: Vec::new(),
    };
    let objects = [object(60.0, 95.0, 2), object(170.0, 95.0, 4)];
    let find = |name: &str| {
        (name == "Road").then(|| RoadType {
            id: 1,
            texture: "road.tga".into(),
            width: 24.0,
            width_in_texture: 1.0,
        })
    };
    let layers = build_roads(&objects, &find, &Level);
    assert_eq!(layers.len(), 1);
    let road = road_draw(&layers[0]);
    let decal = decal_draw(
        &Decal {
            position: [115.0, 60.0],
            yaw: 0.0,
            size: [30.0, 20.0],
            texture: "shadow.tga".into(),
            kind: DecalKind::Multiplicative,
        },
        &Level,
    );
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped the pixel check");
        return;
    };
    let built = build();
    let mut textures = BTreeMap::new();
    textures.insert(
        texture_key("road.tga", 0),
        Image {
            width: 2,
            height: 2,
            rgba: [255, 255, 255, 255].repeat(4),
        },
    );
    textures.insert(
        texture_key("shadow.tga", 0),
        Image {
            width: 2,
            height: 2,
            rgba: [20, 20, 20, 255].repeat(4),
        },
    );
    let extras = zh_render::Extras::default();
    let base = shaded_scene(&renderer, &built, &[], &textures, &extras);
    let with_road = shaded_scene(&renderer, &built, &[road], &textures, &extras);
    let with_decal = shaded_scene(&renderer, &built, &[decal], &textures, &extras);
    let changed = |a: &[u8], b: &[u8], dark: bool| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(p, q)| {
                let s = u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
                let t = u32::from(q[0]) + u32::from(q[1]) + u32::from(q[2]);
                if dark {
                    t + 60 < s
                } else {
                    t > s + 60
                }
            })
            .count()
    };
    // The white road strip brightens the terrain along its length; the dark multiplicative decal
    // darkens it.
    assert!(changed(&base, &with_road, false) > 200, "road pixels");
    assert!(changed(&base, &with_decal, true) > 50, "decal pixels");
}

/// A synthetic particle system of one shader with one particle at `pos`, as the manager makes it.
fn particle_batches(
    shader: i32,
    pos: [f32; 3],
    size: f32,
    color: [f32; 3],
) -> Vec<zh_client_core::particle_draw::ParticleBatch> {
    use zh_assets::client_ini::particle::ParticleSystemTemplate;
    use zh_client_core::particle_sys::{NoHost, ParticleSystemManager};
    use zh_common::ini::GameClientRandomVariable;
    use zh_common::math::{Coord3D, RGBColor};
    use zh_common::random_value::DistributionType;
    let constant = |v: f32| {
        let mut r = GameClientRandomVariable::default();
        r.set_range(v, v, DistributionType::Uniform);
        r
    };
    let mut t = ParticleSystemTemplate::new();
    t.shader_type = shader;
    t.particle_type = 1;
    t.particle_type_name = "Dot.tga".into();
    t.burst_count = constant(1.0);
    t.burst_delay = constant(99999.0);
    t.lifetime = constant(100.0);
    t.vel_damping = constant(1.0);
    t.size_rate_damping = constant(1.0);
    t.start_size = constant(size);
    t.volume_particle_depth = 1;
    t.alpha_key[0].var = constant(1.0);
    t.color_key[0].color = RGBColor {
        red: color[0],
        green: color[1],
        blue: color[2],
    };
    let mut m = ParticleSystemManager::new();
    m.settings.max_particle_count = 100;
    m.add_template("S", t);
    let id = m.create_particle_system("S", true).unwrap();
    m.system_mut(id)
        .unwrap()
        .set_position(&Coord3D::new(pos[0], pos[1], pos[2]));
    m.frame = 1;
    m.update(&NoHost);
    zh_client_core::particle_draw::gather_batches(&m)
}

#[test]
fn particles_draw_in_each_blend_mode_and_respect_the_shroud() {
    use zh_client_core::particle_sys::{
        SHADER_ADDITIVE, SHADER_ALPHA, SHADER_ALPHA_TEST, SHADER_MULTIPLY,
    };
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped the pixel check");
        return;
    };
    let built = build();
    let dot = |rgb: [u8; 3], a: u8| Image {
        width: 2,
        height: 2,
        rgba: [rgb[0], rgb[1], rgb[2], a].repeat(4),
    };
    let pos = [115.0, 95.0, 95.0];
    let black = [0u8, 0, 0, 255];
    let render = |shader: Option<i32>, color: [f32; 3], texture: Image, shrouded: bool| {
        let batches = shader.map_or(Vec::new(), |s| particle_batches(s, pos, 40.0, color));
        let extras = zh_render::Extras {
            shroud: shrouded.then_some(zh_render::ShroudImage {
                width: 1,
                height: 1,
                rgba: &black,
                offset: [0.0, 0.0],
                scale: [0.0, 0.0],
            }),
            particles: &batches,
            ..Default::default()
        };
        let mut textures = BTreeMap::new();
        textures.insert(texture_key("dot.tga", 0), texture);
        shaded_scene(&renderer, &built, &[], &textures, &extras)
    };
    let base = render(None, [0.0; 3], dot([0; 3], 0), false);
    let draw = |shader: i32, color: [f32; 3], texture: Image| {
        render(Some(shader), color, texture, false)
    };
    // Pixels whose channel `c` moved by more than 40 in the given direction.
    let moved = |img: &[u8], c: usize, up: bool| {
        base.chunks_exact(4)
            .zip(img.chunks_exact(4))
            .filter(|(p, q)| {
                if up {
                    i32::from(q[c]) > i32::from(p[c]) + 40
                } else {
                    i32::from(q[c]) + 40 < i32::from(p[c])
                }
            })
            .count()
    };
    let changed = |a: &[u8], b: &[u8]| a.iter().zip(b).filter(|(p, q)| p != q).count();

    // Additive: one, one. A red particle adds red and nothing else.
    let add = draw(SHADER_ADDITIVE, [1.0, 0.0, 0.0], dot([255; 3], 255));
    assert!(moved(&add, 0, true) > 100, "additive adds red");
    assert_eq!(moved(&add, 2, true), 0, "and no blue");
    // Alpha: the particle's colour replaces the terrain where alpha is 1.
    let alpha = draw(SHADER_ALPHA, [0.0, 0.0, 1.0], dot([255; 3], 255));
    assert!(moved(&alpha, 2, true) > 100, "alpha blue");
    assert!(moved(&alpha, 1, false) > 20, "removes green of the terrain");
    // A half transparent texture blends: less change than the opaque one.
    let half = draw(SHADER_ALPHA, [0.0, 0.0, 1.0], dot([255; 3], 100));
    let blue_gain = |img: &[u8]| -> i64 {
        base.chunks_exact(4)
            .zip(img.chunks_exact(4))
            .map(|(p, q)| i64::from(q[2]) - i64::from(p[2]))
            .sum()
    };
    assert!(blue_gain(&half) > 0 && blue_gain(&half) < blue_gain(&alpha) * 3 / 4);
    // Alpha test: texture alpha under 0x60 is discarded, above it the particle is opaque.
    let low = draw(SHADER_ALPHA_TEST, [1.0, 0.0, 1.0], dot([255; 3], 80));
    assert_eq!(changed(&base, &low), 0, "alpha 80 fails the test");
    let high = draw(SHADER_ALPHA_TEST, [1.0, 0.0, 1.0], dot([255; 3], 200));
    assert!(moved(&high, 2, true) > 100, "alpha 200 passes");
    // Multiply: a dark particle darkens the terrain.
    let mul = draw(SHADER_MULTIPLY, [1.0, 1.0, 1.0], dot([40; 3], 255));
    assert!(moved(&mul, 1, false) > 100, "multiply darkens");
    // A shroud that is black everywhere takes the particles away: the image is the shrouded
    // terrain alone.
    let dark_base = render(None, [0.0; 3], dot([0; 3], 0), true);
    for shader in [SHADER_ADDITIVE, SHADER_ALPHA, SHADER_MULTIPLY, SHADER_ALPHA_TEST] {
        let dark = render(Some(shader), [1.0, 0.0, 0.0], dot([255; 3], 255), true);
        assert_eq!(changed(&dark_base, &dark), 0, "shroud hides shader {shader}");
    }
}

// ---- volume shadows (synthetic) ----

/// A cube of edge `s` with its base centre at `c`, as a drawn model (opaque, outward faces).
fn cube_draw(c: [f32; 3], s: f32) -> ObjectDraw {
    use zh_client_core::model_scene::{DrawGroup, DrawVertex, MeshDraw};
    let h = s / 2.0;
    let corner = |i: u32| {
        [
            c[0] + if i & 1 == 0 { -h } else { h },
            c[1] + if i & 2 == 0 { -h } else { h },
            c[2] + if i & 4 == 0 { 0.0 } else { s },
        ]
    };
    let vertices = (0..8)
        .map(|i| DrawVertex {
            pos: corner(i),
            normal: [0.0, 0.0, 1.0],
            uv: [0.0; 2],
            color: [1.0; 4],
        })
        .collect();
    // Corner index bits: x = 1, y = 2, z = 4. Faces counter-clockwise seen from outside.
    let quads: [[u32; 4]; 6] = [
        [0, 2, 3, 1],
        [4, 5, 7, 6],
        [0, 1, 5, 4],
        [2, 6, 7, 3],
        [0, 4, 6, 2],
        [1, 3, 7, 5],
    ];
    let indices = quads
        .iter()
        .flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]])
        .collect();
    ObjectDraw {
        meshes: vec![MeshDraw {
            casts_shadow: true,
            vertices,
            groups: vec![DrawGroup {
                texture: None,
                shader: 0,
                indices,
            }],
        }],
        ..ObjectDraw::default()
    }
}

#[test]
fn a_volume_shadow_darkens_the_ground_along_the_sun_and_nothing_else() {
    use zh_client_core::shadow_volume::{light_position, object_volume};
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped the pixel check");
        return;
    };
    let built = build();
    let light = light_position([-0.5, 0.3, -0.8]);
    // A cube flying clear of the ground (terrain is at 90 on the synthetic map), so its shadow
    // falls on the ground apart from it.
    let cube = cube_draw([115.0, 60.0, 130.0], 14.0);
    let volume = object_volume(&cube, light, 80.0);
    assert!(volume.len() >= 6 * 4, "at least the four sides");
    let none = shaded_scene(&renderer, &built, &[], &BTreeMap::new(), &Default::default());
    let extras = zh_render::Extras {
        shadow_volumes: &volume,
        ..Default::default()
    };
    let shaded = shaded_scene(&renderer, &built, &[], &BTreeMap::new(), &extras);
    // The shade multiplies by 0xa0 / 255 = 0.627 where it lands, and changes nothing elsewhere.
    let mut darkened = 0;
    for (p, q) in none.chunks_exact(4).zip(shaded.chunks_exact(4)) {
        if p == q {
            continue;
        }
        darkened += 1;
        for k in 0..3 {
            let want = f32::from(p[k]) * 160.0 / 255.0;
            assert!(
                (f32::from(q[k]) - want).abs() <= 2.0,
                "{:?} -> {:?}, expected {want}",
                p,
                q
            );
        }
    }
    assert!(darkened > 100, "the shadow covers some ground: {darkened}");
    // No volumes, no shade.
    let again = shaded_scene(&renderer, &built, &[], &BTreeMap::new(), &Default::default());
    assert_eq!(none, again);
}

// ---- the extra-blend pass (synthetic) ----

#[test]
fn the_extra_blend_pass_draws_a_third_tile_over_marked_cells() {
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped the pixel check");
        return;
    };
    let plain = build();
    assert!(plain.mesh.extra.is_empty());
    let mut map = synthetic_map(24, 20);
    {
        // A run of cells with a horizontal third blend (the sand class's tile).
        let bt = map.blend_tile_data.as_mut().unwrap();
        for x in 8..14 {
            bt.extra_blend_tile_ndxes[9 * 24 + x] = 1;
        }
    }
    let with = build_map(map);
    assert_eq!(with.mesh.extra.len(), 6, "one cell each");
    let a = shaded_scene(&renderer, &plain, &[], &BTreeMap::new(), &Default::default());
    let b = shaded_scene(&renderer, &with, &[], &BTreeMap::new(), &Default::default());
    let changed = a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(p, q)| p != q).count();
    assert!(changed > 10, "the marked cells show the third tile: {changed}");
    // The base terrain is untouched elsewhere: the changed pixels sit in a band.
    assert!(changed < (WIDTH * HEIGHT / 4) as usize, "only those cells: {changed}");
}

// ---- scorch marks and tracers (synthetic) ----

#[test]
fn a_scorch_mark_darkens_the_ground_and_a_tracer_draws_a_flat_coloured_line() {
    use zh_client_core::fx_nuggets::TracerRequest;
    use zh_client_core::scorch::{scorch_draw, Scorches};
    use zh_client_core::tracer::{tracer_draw, LiveTracer};
    use zh_common::math::{Coord3D, RGBColor};
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter: skipped the pixel check");
        return;
    };
    let built = build();
    let hm = synthetic_map(24, 20).height_map.unwrap();
    let mut scorches = Scorches::default();
    scorches.add([115.0, 95.0, 0.0], 30.0, 4);
    let mark = scorch_draw(&scorches, &hm, [0.5; 3], &|_, _| false).unwrap();
    let mut textures = BTreeMap::new();
    textures.insert(
        texture_key(zh_client_core::scorch::SCORCH_TEXTURE, 0),
        Image {
            width: 2,
            height: 2,
            rgba: [5, 5, 5, 255].repeat(4),
        },
    );
    let none = shaded_scene(&renderer, &built, &[], &textures, &Default::default());
    let marked = shaded_scene(&renderer, &built, &[mark], &textures, &Default::default());
    let darker = none
        .chunks_exact(4)
        .zip(marked.chunks_exact(4))
        .filter(|(p, q)| {
            u32::from(q[0]) + u32::from(q[1]) + u32::from(q[2]) + 60
                < u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
        })
        .count();
    assert!(darker > 60, "the mark darkens the ground: {darker}");

    let tracer = LiveTracer {
        request: TracerRequest {
            template: "GenericTracer".into(),
            position: Coord3D::new(95.0, 95.0, 75.0),
            direction: Coord3D::new(1.0, 0.0, 0.0),
            speed: 0.0,
            length: 40.0,
            width: 6.0,
            color: RGBColor {
                red: 1.0,
                green: 0.0,
                blue: 1.0,
            },
            expiration_frame: 50,
        },
        born: 10,
    };
    let line = tracer_draw(&tracer, 10).unwrap();
    let with_line = shaded_scene(&renderer, &built, &[line], &textures, &Default::default());
    let magenta = with_line
        .chunks_exact(4)
        .filter(|p| p[0] > 240 && p[1] < 15 && p[2] > 240)
        .count();
    assert!(magenta > 20, "the tracer is a flat magenta line: {magenta}");
    // Once expired it is gone.
    assert!(tracer_draw(&tracer, 50).is_none());
}
