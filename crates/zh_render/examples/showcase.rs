//! Renders one showcase image of the engine from original, generated content only, offscreen:
//!
//!   cargo run --release -p zh_render --example showcase -- <out.png> [width height [supersample]]
//!
//! Nothing is read from disk but the output path's directory: the landscape (layered noise
//! heights, five procedural ground textures blended through the engine's blend-tile layer), the
//! lake, the road, the buildings, vehicles, trees and rocks (built in code from boxes and
//! frusta, the vehicles skinned to bones and posed), the textures of the water, the road, the
//! particles and the scorch marks are all made here. The engine draws them with its terrain,
//! model, water, road, particle, tracer, scorch, shroud and volume shadow passes. The default
//! is 1600 x 900 from a 2x supersampled render, the PNG compressed by the crate's own encoder.

use std::collections::BTreeMap;

use zh_assets::client_ini::particle::ParticleSystemTemplate;
use zh_assets::map::{
    BlendTileData, BlendTileInfo, CliffInfo, GlobalLighting, HeightMapData, LightValues,
    MapObjectEntry, MapVisual, TextureClass,
};
use zh_client_core::fx_nuggets::TracerRequest;
use zh_client_core::mesh_prep::{Material, Pass, PreparedMesh};
use zh_client_core::model_scene::{draw_mesh, ObjectDraw};
use zh_client_core::particle_sys::{
    NoHost, ParticleSystemManager, SHADER_ADDITIVE, SHADER_ALPHA, VEL_ORTHO, VOL_SPHERE,
};
use zh_client_core::pose::{Matrix3D, Pose};
use zh_client_core::roads::{build_roads, road_draw, MapTerrain, RoadType};
use zh_client_core::scorch::{scorch_draw, Scorches, SCORCH_TEXTURE};
use zh_client_core::shadow_volume::{light_position, object_volume};
use zh_client_core::terrain_mesh::{
    build_terrain_mesh, MeshOptions, MAP_HEIGHT_SCALE, MAP_XY_FACTOR,
};
use zh_client_core::tracer::{tracer_draw, LiveTracer};
use zh_client_core::water::{water_draw, WaterPolygon, WaterStyle};
use zh_common::ini::GameClientRandomVariable;
use zh_common::math::{Coord3D, RGBColor};
use zh_common::random_value::DistributionType;
use zh_render::{
    build_atlas, default_view_camera, png, texture_key, view_projection, Extras, Image, Renderer,
    Scene, ShroudImage, TextureKey, ViewDefaults,
};

type V3 = [f32; 3];
type M34 = [[f32; 4]; 3];

// ---------------------------------------------------------------------------------------------
// small maths

fn sstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn norm(v: V3) -> V3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
    [v[0] / l, v[1] / l, v[2] / l]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

const ID: M34 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

fn mmul(a: &M34, b: &M34) -> M34 {
    let mut r = [[0.0; 4]; 3];
    for i in 0..3 {
        for j in 0..4 {
            r[i][j] =
                (0..3).map(|k| a[i][k] * b[k][j]).sum::<f32>() + if j == 3 { a[i][3] } else { 0.0 };
        }
    }
    r
}

fn mpt(m: &M34, p: V3) -> V3 {
    [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3])
}

fn mdir(m: &M34, p: V3) -> V3 {
    [0, 1, 2].map(|i| m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2])
}

fn tr(x: f32, y: f32, z: f32) -> M34 {
    [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, y], [0.0, 0.0, 1.0, z]]
}

fn rz(a: f32) -> M34 {
    let (s, c) = a.sin_cos();
    [[c, -s, 0.0, 0.0], [s, c, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]
}

fn ry(a: f32) -> M34 {
    let (s, c) = a.sin_cos();
    [[c, 0.0, s, 0.0], [0.0, 1.0, 0.0, 0.0], [-s, 0.0, c, 0.0]]
}

fn rx(a: f32) -> M34 {
    let (s, c) = a.sin_cos();
    [[1.0, 0.0, 0.0, 0.0], [0.0, c, -s, 0.0], [0.0, s, c, 0.0]]
}

fn scale_m(s: f32) -> M34 {
    [[s, 0.0, 0.0, 0.0], [0.0, s, 0.0, 0.0], [0.0, 0.0, s, 0.0]]
}

fn pose(m: M34) -> Pose {
    Pose {
        transform: Matrix3D(m),
        visible: true,
    }
}

struct Rng(u32);

impl Rng {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1664525).wrapping_add(1013904223);
        ((self.0 >> 8) & 0xffff) as f32 / 65536.0
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.next()
    }
}

// ---------------------------------------------------------------------------------------------
// noise

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9e37_79b1)
        ^ (y as u32).wrapping_mul(0x85eb_ca77)
        ^ seed.wrapping_mul(0xc2b2_ae3d);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^= h >> 15;
    (h & 0x00ff_ffff) as f32 / 16_777_215.0
}

/// Value noise at `(x, y)` in lattice units; the lattice wraps every `wrap` cells when `wrap > 0`.
fn vnoise(x: f32, y: f32, seed: u32, wrap: i32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (ix, iy) = (x0 as i32, y0 as i32);
    let w = |v: i32| if wrap > 0 { v.rem_euclid(wrap) } else { v };
    let g = |dx: i32, dy: i32| hash(w(ix + dx), w(iy + dy), seed);
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    lerp(lerp(g(0, 0), g(1, 0), sx), lerp(g(0, 1), g(1, 1), sx), sy)
}

/// Fractal noise in 0..1. With `wrap > 0` the first octave has `wrap` cells over the unit square
/// and the result tiles seamlessly; otherwise `x`, `y` are in first-octave cells.
fn fbm(x: f32, y: f32, octaves: u32, seed: u32, wrap: i32) -> f32 {
    let (mut sum, mut amp, mut norm_) = (0.0, 0.5, 0.0);
    for o in 0..octaves {
        let f = (1 << o) as f32;
        let (wr, sx, sy) = if wrap > 0 {
            (wrap << o, x * (wrap << o) as f32, y * (wrap << o) as f32)
        } else {
            (0, x * f, y * f)
        };
        sum += amp * vnoise(sx, sy, seed.wrapping_add(o * 31), wr);
        norm_ += amp;
        amp *= 0.5;
    }
    sum / norm_
}

// ---------------------------------------------------------------------------------------------
// the landscape

const CELLS_X: i32 = 121;
const CELLS_Y: i32 = 83;
const WORLD_W: f32 = (CELLS_X - 1) as f32 * MAP_XY_FACTOR;
const WORLD_H: f32 = (CELLS_Y - 1) as f32 * MAP_XY_FACTOR;
const WATER_Z: f32 = 21.0;
const LAKE: (f32, f32, f32, f32) = (600.0, 345.0, 100.0, 62.0);
/// Flat pads of the two bases: x, y, radius.
const PADS: [(f32, f32, f32); 2] = [(425.0, 255.0, 78.0), (800.0, 445.0, 78.0)];
const ROAD_CONTROL: [(f32, f32); 9] = [
    (440.0, 232.0),
    (490.0, 200.0),
    (550.0, 186.0),
    (620.0, 190.0),
    (685.0, 214.0),
    (735.0, 262.0),
    (760.0, 322.0),
    (772.0, 385.0),
    (792.0, 430.0),
];

/// The road as a Catmull-Rom curve through its control points, a point every 24 units or so.
fn road_path() -> Vec<(f32, f32)> {
    let c = &ROAD_CONTROL;
    let at = |i: i32| c[i.clamp(0, c.len() as i32 - 1) as usize];
    let mut out = Vec::new();
    for i in 0..c.len() as i32 - 1 {
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let len = ((p2.0 - p1.0).powi(2) + (p2.1 - p1.1).powi(2)).sqrt();
        let steps = (len / 24.0).ceil().max(1.0) as i32;
        for k in 0..steps {
            let t = k as f32 / steps as f32;
            let f = |a: f32, b: f32, c: f32, d: f32| {
                0.5 * (2.0 * b
                    + (-a + c) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                    + (-a + 3.0 * b - 3.0 * c + d) * t * t * t)
            };
            out.push((f(p0.0, p1.0, p2.0, p3.0), f(p0.1, p1.1, p2.1, p3.1)));
        }
    }
    out.push(c[c.len() - 1]);
    out
}

/// The distance of a point from the lake centre in units of the lake's own (wobbling) radius.
fn lake_d(x: f32, y: f32) -> f32 {
    let (dx, dy) = ((x - LAKE.0) / LAKE.2, (y - LAKE.1) / LAKE.3);
    let a = dy.atan2(dx);
    let wob = 1.0 + 0.10 * (2.0 * a + 0.7).sin() + 0.06 * (3.0 * a + 2.0).sin();
    (dx * dx + dy * dy).sqrt() / wob
}

fn raw_height(x: f32, y: f32) -> f32 {
    let mut h = 33.0 + 17.0 * fbm(x * 0.0045, y * 0.0045, 4, 3, 0);
    h += 6.0 * fbm(x * 0.03, y * 0.03, 2, 9, 0);
    let bump = |cx: f32, cy: f32, r: f32, a: f32| {
        let d2 = ((x - cx) * (x - cx) + (y - cy) * (y - cy)) / (r * r);
        a * (-d2).exp()
    };
    h += bump(930.0, 560.0, 170.0, 62.0);
    h += bump(250.0, 640.0, 160.0, 75.0);
    h += bump(600.0, 690.0, 240.0, 55.0);
    h += bump(1010.0, 250.0, 130.0, 42.0);
    h += bump(170.0, 190.0, 120.0, 30.0);
    // Terraces with cliffs on the western rise.
    let t = fbm(x * 0.0038 + 7.0, y * 0.0038 + 3.0, 3, 21, 0);
    let west_or_east = (1.0 - sstep(380.0, 470.0, x)).max(sstep(880.0, 960.0, x));
    h += 34.0 * sstep(0.50, 0.57, t) * sstep(380.0, 470.0, y) * west_or_east;
    // A rim of hills round the map, so that no edge shows.
    h += 60.0 * sstep(540.0, 800.0, y);
    h += 60.0 * sstep(150.0, 20.0, x);
    h += 60.0 * sstep(1050.0, 1190.0, x);
    h += 25.0 * sstep(60.0, 0.0, y);
    h
}

fn terrain_height_world(x: f32, y: f32) -> f32 {
    let mut h = raw_height(x, y);
    for &(cx, cy, r) in &PADS {
        let ph = raw_height(cx, cy).min(52.0);
        let d = ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt();
        h = lerp(h, ph, 1.0 - sstep(r, r * 1.45, d));
    }
    // The land falls gently to the shore, then the basin goes down below the water plane.
    let d = lake_d(x, y);
    let shore = WATER_Z + 2.0 + 14.0 * (d - 1.0).max(0.0);
    h = lerp(h.min(shore), h, sstep(2.2, 3.4, d));
    let f = 1.0 - sstep(0.6, 1.25, d);
    lerp(h, WATER_Z - 7.0 + 3.0 * fbm(x * 0.05, y * 0.05, 2, 5, 0), f)
}

struct Terrain {
    data: Vec<u8>,
}

impl Terrain {
    fn new() -> Terrain {
        let mut data = vec![0u8; (CELLS_X * CELLS_Y) as usize];
        for j in 0..CELLS_Y {
            for i in 0..CELLS_X {
                let h = terrain_height_world(i as f32 * MAP_XY_FACTOR, j as f32 * MAP_XY_FACTOR);
                data[(j * CELLS_X + i) as usize] =
                    (h / MAP_HEIGHT_SCALE).round().clamp(0.0, 255.0) as u8;
            }
        }
        Terrain { data }
    }

    fn grid(&self, i: i32, j: i32) -> f32 {
        let (i, j) = (i.clamp(0, CELLS_X - 1), j.clamp(0, CELLS_Y - 1));
        f32::from(self.data[(j * CELLS_X + i) as usize]) * MAP_HEIGHT_SCALE
    }

    fn height(&self, x: f32, y: f32) -> f32 {
        let (gx, gy) = (x / MAP_XY_FACTOR, y / MAP_XY_FACTOR);
        let (i, j) = (gx.floor() as i32, gy.floor() as i32);
        let (fx, fy) = (gx - i as f32, gy - j as f32);
        lerp(
            lerp(self.grid(i, j), self.grid(i + 1, j), fx),
            lerp(self.grid(i, j + 1), self.grid(i + 1, j + 1), fx),
            fy,
        )
    }

    /// Height gradient per world unit.
    fn gradient(&self, x: f32, y: f32) -> (f32, f32) {
        let e = MAP_XY_FACTOR;
        (
            (self.height(x + e, y) - self.height(x - e, y)) / (2.0 * e),
            (self.height(x, y + e) - self.height(x, y - e)) / (2.0 * e),
        )
    }

    fn slope(&self, x: f32, y: f32) -> f32 {
        let (gx, gy) = self.gradient(x, y);
        (gx * gx + gy * gy).sqrt()
    }

    /// A frame sitting on the ground at `(x, y)`, facing `yaw`, x forward, y left, z the normal.
    fn frame(&self, x: f32, y: f32, yaw: f32) -> M34 {
        let (gx, gy) = self.gradient(x, y);
        let n = norm([-gx, -gy, 1.0]);
        let f0 = [yaw.cos(), yaw.sin(), 0.0];
        let f = norm(sub(
            f0,
            [n[0] * dot(f0, n), n[1] * dot(f0, n), n[2] * dot(f0, n)],
        ));
        let l = cross(n, f);
        [
            [f[0], l[0], n[0], x],
            [f[1], l[1], n[1], y],
            [f[2], l[2], n[2], self.height(x, y)],
        ]
    }
}

fn near_pad(x: f32, y: f32, margin: f32) -> bool {
    PADS.iter()
        .any(|&(cx, cy, r)| ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() < r + margin)
}

fn road_distance(x: f32, y: f32) -> f32 {
    let mut best = f32::MAX;
    let path = road_path();
    for w in path.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (ax, ay, bx, by) = (a.0, a.1, b.0, b.1);
        let (dx, dy) = (bx - ax, by - ay);
        let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        let (px, py) = (ax + t * dx, ay + t * dy);
        best = best.min(((x - px).powi(2) + (y - py).powi(2)).sqrt());
    }
    best
}

// ---------------------------------------------------------------------------------------------
// ground textures

#[derive(Clone, Copy)]
enum Ground {
    Grass,
    Dry,
    Rock,
    Sand,
    Pad,
}

fn mix3(a: V3, b: V3, t: f32) -> V3 {
    [
        lerp(a[0], b[0], t),
        lerp(a[1], b[1], t),
        lerp(a[2], b[2], t),
    ]
}

fn to_u8(c: V3, a: f32) -> [u8; 4] {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    [q(c[0]), q(c[1]), q(c[2]), q(a)]
}

/// A seamlessly tiling ground texture of `side` pixels.
fn ground_texture(kind: Ground, side: u32) -> Image {
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    for py in 0..side {
        for px in 0..side {
            let (u, v) = (px as f32 / side as f32, py as f32 / side as f32);
            let big = fbm(u, v, 3, 11, 2);
            let mid = fbm(u, v, 3, 17, 8);
            let fine = fbm(u, v, 2, 29, 48);
            let c = match kind {
                Ground::Grass => {
                    let c = mix3([0.30, 0.46, 0.17], [0.44, 0.60, 0.23], mid);
                    let c = mix3(c, [0.52, 0.55, 0.26], sstep(0.55, 0.8, big) * 0.6);
                    let k = 0.88 + 0.24 * fine;
                    [c[0] * k, c[1] * k, c[2] * k]
                }
                Ground::Dry => {
                    let c = mix3([0.46, 0.50, 0.24], [0.60, 0.62, 0.31], mid);
                    let c = mix3(c, [0.42, 0.36, 0.22], sstep(0.5, 0.85, big) * 0.5);
                    let k = 0.9 + 0.2 * fine;
                    [c[0] * k, c[1] * k, c[2] * k]
                }
                Ground::Rock => {
                    let ridge = 1.0 - (fbm(u, v, 4, 41, 6) - 0.5).abs() * 2.0;
                    let c = mix3([0.34, 0.31, 0.28], [0.60, 0.55, 0.49], mid);
                    let k = 0.72 + 0.4 * ridge.powi(3) + 0.12 * fine;
                    [c[0] * k, c[1] * k, c[2] * k]
                }
                Ground::Sand => {
                    let ripple = ((u * 24.0 + big * 3.0) * std::f32::consts::TAU).sin() * 0.04;
                    let c = mix3([0.76, 0.68, 0.49], [0.86, 0.78, 0.58], mid);
                    let k = 0.95 + 0.12 * fine + ripple;
                    [c[0] * k, c[1] * k, c[2] * k]
                }
                Ground::Pad => {
                    let c = mix3([0.46, 0.45, 0.43], [0.56, 0.55, 0.52], mid);
                    // Panel seams every quarter of the texture (four cells).
                    let seam = |t: f32| {
                        let d = (t * 4.0).fract();
                        let d = d.min(1.0 - d);
                        1.0 - 0.28 * (1.0 - sstep(0.0, 0.012 * 4.0, d))
                    };
                    let k = (0.93 + 0.14 * fine) * seam(u) * seam(v);
                    [c[0] * k, c[1] * k, c[2] * k]
                }
            };
            rgba.extend_from_slice(&to_u8(c, 1.0));
        }
    }
    Image {
        width: side,
        height: side,
        rgba,
    }
}

const CLASS_WIDTH: i32 = 8;
const CLASS_TILES: i32 = CLASS_WIDTH * CLASS_WIDTH;
const PERIOD: i32 = CLASS_WIDTH * 2;

/// The tile index (`tile * 4 + sub-tile`) whose picture continues the class's texture across
/// neighbouring cells: a class is `CLASS_WIDTH` squared tiles (row 0 at the bottom), a tile is
/// 2 x 2 cells, and +y is up the picture.
fn tile_ndx(class: i32, cx: i32, cy: i32) -> i16 {
    let (qx, qy) = (cx.rem_euclid(PERIOD), cy.rem_euclid(PERIOD));
    let qy_top = PERIOD - 1 - qy;
    let (i, sx) = (qx / 2, qx % 2);
    let (rt, sy_top) = (qy_top / 2, qy_top % 2);
    let j = CLASS_WIDTH - 1 - rt;
    let tile = class * CLASS_TILES + j * CLASS_WIDTH + i;
    (tile * 4 + sx + 2 * (1 - sy_top)) as i16
}

/// Which ground a cell is, by height, slope, shore, base and noise.
fn classify(t: &Terrain, cx: i32, cy: i32) -> i32 {
    let (x, y) = (
        (cx as f32 + 0.5) * MAP_XY_FACTOR,
        (cy as f32 + 0.5) * MAP_XY_FACTOR,
    );
    let h = t.height(x, y);
    let s = t.slope(x, y);
    let n = fbm(x * 0.0055, y * 0.0055, 3, 77, 0);
    let jitter = (hash(cx, cy, 5) - 0.5) * 0.06;
    if near_pad(x, y, -6.0) {
        return 4;
    }
    let d = lake_d(x, y);
    if d < 1.18 + jitter {
        return 3;
    }
    if s > 0.50 + jitter {
        return 2;
    }
    let v = n * 0.9 + ((h - 30.0) / 110.0) * 0.6;
    if v > 0.86 && s > 0.30 {
        2
    } else if v > 0.78 {
        1
    } else {
        0
    }
}

fn build_map(t: &Terrain) -> MapVisual {
    let cells = (CELLS_X * CELLS_Y) as usize;
    let hm = HeightMapData {
        version: 4,
        width: CELLS_X,
        height: CELLS_Y,
        border_size: 0,
        boundaries: Vec::new(),
        data_size: CELLS_X * CELLS_Y,
        data: t.data.clone(),
    };
    let names = ["grass", "dry", "rock", "sand", "pad"];
    let classes: Vec<TextureClass> = names
        .iter()
        .enumerate()
        .map(|(k, n)| TextureClass {
            first_tile: k as i32 * CLASS_TILES,
            num_tiles: CLASS_TILES,
            width: CLASS_WIDTH,
            legacy: 0,
            name: (*n).to_string(),
        })
        .collect();
    let mut class_of = vec![0i32; cells];
    for cy in 0..CELLS_Y {
        for cx in 0..CELLS_X {
            class_of[(cy * CELLS_X + cx) as usize] = classify(t, cx, cy);
        }
    }
    let at = |cx: i32, cy: i32| {
        class_of[(cy.clamp(0, CELLS_Y - 1) * CELLS_X + cx.clamp(0, CELLS_X - 1)) as usize]
    };
    let mut blended = vec![BlendTileInfo::default()];
    let mut blend_index: BTreeMap<(i32, u8), i16> = BTreeMap::new();
    let mut tile_ndxes = vec![0i16; cells];
    let mut blend_tile_ndxes = vec![0i16; cells];
    for cy in 0..CELLS_Y {
        for cx in 0..CELLS_X {
            let k = (cy * CELLS_X + cx) as usize;
            let me = class_of[k];
            tile_ndxes[k] = tile_ndx(me, cx, cy);
            // The first neighbour of another class (right, left, up, down) blends toward it.
            let dirs: [(i32, i32, u8); 4] = [(1, 0, 0), (-1, 0, 1), (0, 1, 2), (0, -1, 3)];
            for (dx, dy, dir) in dirs {
                let other = at(cx + dx, cy + dy);
                if other != me {
                    let target = i32::from(tile_ndx(other, cx, cy));
                    let idx = *blend_index.entry((target, dir)).or_insert_with(|| {
                        blended.push(BlendTileInfo {
                            blend_ndx: target,
                            horiz: u8::from(dir < 2),
                            vert: u8::from(dir >= 2),
                            right_diagonal: 0,
                            left_diagonal: 0,
                            inverted: u8::from(dir % 2 == 1),
                            long_diagonal: 0,
                            custom_blend_edge_class: -1,
                        });
                        (blended.len() - 1) as i16
                    });
                    blend_tile_ndxes[k] = idx;
                    break;
                }
            }
        }
    }
    let bt = BlendTileData {
        version: 8,
        data_size: CELLS_X * CELLS_Y,
        width: CELLS_X,
        height: CELLS_Y,
        tile_ndxes,
        blend_tile_ndxes,
        extra_blend_tile_ndxes: vec![0; cells],
        cliff_info_ndxes: vec![0; cells],
        cell_cliff_state: vec![0; ((CELLS_X + 7) / 8 * CELLS_Y) as usize],
        flip_state_width: (CELLS_X + 7) / 8,
        num_bitmap_tiles: CLASS_TILES * names.len() as i32,
        num_blended_tiles: blended.len() as i32,
        texture_classes: classes,
        num_edge_tiles: 0,
        edge_texture_classes: Vec::new(),
        blended_tiles: blended,
        num_cliff_info: 1,
        cliff_info: vec![CliffInfo::default()],
        patched_indices: 0,
    };
    MapVisual {
        height_map: Some(hm),
        blend_tile_data: Some(bt),
        lighting: Some(lighting()),
        ..MapVisual::default()
    }
}

/// The direction the sun's rays travel, as `GlobalLighting` stores it: from the south-west and
/// above, so the shadows fall to the east where the camera can see them.
const SUN_RAY: V3 = [0.549, 0.249, -0.798];

fn lighting() -> GlobalLighting {
    let off = LightValues {
        ambient: [0.0; 3],
        diffuse: [0.0; 3],
        light_pos: [0.0, 0.0, -1.0],
    };
    let mut terrain = [[off; 3]; 4];
    terrain[1][0] = LightValues {
        ambient: [0.36, 0.38, 0.45],
        diffuse: [0.88, 0.80, 0.62],
        light_pos: SUN_RAY,
    };
    GlobalLighting {
        version: 3,
        time_of_day: 2,
        terrain_lighting: terrain,
        terrain_objects_lighting: terrain,
        shadow_color: None,
    }
}

// ---------------------------------------------------------------------------------------------
// models built in code

struct Mb {
    vertices: Vec<V3>,
    normals: Vec<V3>,
    polygons: Vec<[u32; 3]>,
    links: Vec<u16>,
    vmat: Vec<u32>,
    mats: Vec<Material>,
    cols: Vec<V3>,
}

impl Mb {
    fn new() -> Mb {
        Mb {
            vertices: Vec::new(),
            normals: Vec::new(),
            polygons: Vec::new(),
            links: Vec::new(),
            vmat: Vec::new(),
            mats: Vec::new(),
            cols: Vec::new(),
        }
    }

    fn mat(&mut self, c: V3) -> u32 {
        if let Some(i) = self.cols.iter().position(|&x| x == c) {
            return i as u32;
        }
        self.cols.push(c);
        self.mats.push(Material {
            ambient: [1.0; 3],
            diffuse: c,
            emissive: [0.0; 3],
            specular: [0.0; 3],
            shininess: 0.0,
            opacity: 1.0,
        });
        (self.cols.len() - 1) as u32
    }

    fn vert(&mut self, bone: u16, m: u32, p: V3, n: V3) -> u32 {
        self.vertices.push(p);
        self.normals.push(n);
        self.links.push(bone);
        self.vmat.push(m);
        (self.vertices.len() - 1) as u32
    }

    fn quad(&mut self, bone: u16, color: V3, p: [V3; 4]) {
        let m = self.mat(color);
        let n = norm(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        let ix = p.map(|q| self.vert(bone, m, q, n));
        self.polygons.push([ix[0], ix[1], ix[2]]);
        self.polygons.push([ix[0], ix[2], ix[3]]);
    }

    /// A hexahedron from eight corners (bit 0 = +x, bit 1 = +y, bit 2 = +z), moved by `xf`.
    fn hexa(&mut self, bone: u16, color: V3, xf: &M34, c: [V3; 8]) {
        let p: Vec<V3> = c.iter().map(|&q| mpt(xf, q)).collect();
        for q in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ] {
            self.quad(bone, color, [p[q[0]], p[q[1]], p[q[2]], p[q[3]]]);
        }
    }

    /// A box centred on the origin in x and y with its base at z = 0.
    fn boxx(&mut self, bone: u16, color: V3, xf: &M34, size: V3) {
        let c = std::array::from_fn(|i| {
            [
                if i & 1 == 0 {
                    -size[0] / 2.0
                } else {
                    size[0] / 2.0
                },
                if i & 2 == 0 {
                    -size[1] / 2.0
                } else {
                    size[1] / 2.0
                },
                if i & 4 == 0 { 0.0 } else { size[2] },
            ]
        });
        self.hexa(bone, color, xf, c);
    }

    /// A frustum (or cone when `r1` is 0) up the z axis from z = 0.
    fn frustum(
        &mut self,
        bone: u16,
        color: V3,
        xf: &M34,
        r0: f32,
        r1: f32,
        h: f32,
        sides: u32,
        smooth: bool,
    ) {
        let m = self.mat(color);
        let ring = |r: f32, z: f32, i: u32| {
            let a = std::f32::consts::TAU * (i % sides) as f32 / sides as f32;
            [r * a.cos(), r * a.sin(), z]
        };
        for i in 0..sides {
            let (b0, b1) = (mpt(xf, ring(r0, 0.0, i)), mpt(xf, ring(r0, 0.0, i + 1)));
            let (t0, t1) = (mpt(xf, ring(r1, h, i)), mpt(xf, ring(r1, h, i + 1)));
            let face_n = norm(cross(sub(b1, b0), sub(t1, b0)));
            let face_n = if r1 <= 1e-4 {
                norm(cross(sub(b1, b0), sub(t0, b0)))
            } else {
                face_n
            };
            let smooth_n = |i: u32| {
                let a = std::f32::consts::TAU * (i % sides) as f32 / sides as f32;
                norm(mdir(xf, [a.cos() * h, a.sin() * h, r0 - r1]))
            };
            let (n0, n1) = if smooth {
                (smooth_n(i), smooth_n(i + 1))
            } else {
                (face_n, face_n)
            };
            if r1 <= 1e-4 {
                let ix = [
                    self.vert(bone, m, b0, n0),
                    self.vert(bone, m, b1, n1),
                    self.vert(
                        bone,
                        m,
                        t0,
                        norm([n0[0] + n1[0], n0[1] + n1[1], n0[2] + n1[2]]),
                    ),
                ];
                self.polygons.push(ix);
            } else {
                let ix = [
                    self.vert(bone, m, b0, n0),
                    self.vert(bone, m, b1, n1),
                    self.vert(bone, m, t1, n1),
                    self.vert(bone, m, t0, n0),
                ];
                self.polygons.push([ix[0], ix[1], ix[2]]);
                self.polygons.push([ix[0], ix[2], ix[3]]);
            }
            if r1 > 1e-4 {
                let up = norm(mdir(xf, [0.0, 0.0, 1.0]));
                let c = self.vert(bone, m, mpt(xf, [0.0, 0.0, h]), up);
                let (a, b) = (self.vert(bone, m, t0, up), self.vert(bone, m, t1, up));
                self.polygons.push([c, a, b]);
            }
            let down = norm(mdir(xf, [0.0, 0.0, -1.0]));
            let c = self.vert(bone, m, mpt(xf, [0.0, 0.0, 0.0]), down);
            let (a, b) = (self.vert(bone, m, b1, down), self.vert(bone, m, b0, down));
            self.polygons.push([c, a, b]);
        }
    }

    /// Moves everything after `from` onto `bone`.
    fn relink(&mut self, from: usize, bone: u16) {
        for l in &mut self.links[from..] {
            *l = bone;
        }
    }

    fn finish(self) -> PreparedMesh {
        let n = self.polygons.len();
        PreparedMesh {
            name: "generated".into(),
            skin: true,
            vertices: self.vertices,
            normals: self.normals,
            polygons: self.polygons,
            bone_links: self.links,
            materials: self.mats,
            passes: vec![Pass {
                vertex_material: self.vmat,
                shaders: vec![0; n],
                stages: Default::default(),
            }],
            ..PreparedMesh::default()
        }
    }
}

const RED: V3 = [0.84, 0.19, 0.15];
const RED_LIGHT: V3 = [0.95, 0.42, 0.28];
const BLUE: V3 = [0.15, 0.44, 0.90];
const BLUE_LIGHT: V3 = [0.38, 0.65, 0.97];
const METAL: V3 = [0.60, 0.62, 0.65];
const DARK: V3 = [0.20, 0.21, 0.24];
const WALL: V3 = [0.74, 0.70, 0.62];
const GLASS: V3 = [0.16, 0.30, 0.36];

fn team(blue: bool) -> (V3, V3) {
    if blue {
        (BLUE, BLUE_LIGHT)
    } else {
        (RED, RED_LIGHT)
    }
}

/// A faceted watch tower: a hexagonal shaft, a lit cabin, a cone roof and a mast. One bone.
fn tower_mesh(blue: bool) -> PreparedMesh {
    let (c, cl) = team(blue);
    let mut b = Mb::new();
    b.boxx(1, DARK, &ID, [44.0, 44.0, 3.0]);
    for k in 0..4 {
        let a = std::f32::consts::FRAC_PI_2 * k as f32 + 0.785;
        b.boxx(
            1,
            METAL,
            &mmul(&tr(15.0 * a.cos(), 15.0 * a.sin(), 3.0), &rz(a)),
            [8.0, 4.0, 14.0],
        );
    }
    b.frustum(1, c, &tr(0.0, 0.0, 3.0), 13.5, 10.5, 32.0, 6, false);
    b.frustum(1, METAL, &tr(0.0, 0.0, 22.0), 12.6, 12.6, 2.5, 6, false);
    b.frustum(1, DARK, &tr(0.0, 0.0, 35.0), 16.5, 16.5, 4.0, 8, false);
    b.frustum(1, GLASS, &tr(0.0, 0.0, 39.0), 12.0, 11.0, 7.0, 8, false);
    b.frustum(1, cl, &tr(0.0, 0.0, 46.0), 15.5, 0.0, 11.0, 8, false);
    b.frustum(1, METAL, &tr(0.0, 0.0, 57.0), 0.9, 0.5, 20.0, 6, false);
    b.frustum(
        1,
        [1.0, 0.82, 0.25],
        &tr(0.0, 0.0, 77.0),
        2.2,
        0.0,
        3.5,
        6,
        false,
    );
    b.finish()
}

/// A long hall with saw-tooth skylights, two silos and a turning radar dish (bone 2).
fn hall_mesh(blue: bool) -> PreparedMesh {
    let (c, cl) = team(blue);
    let mut b = Mb::new();
    b.boxx(1, [0.50, 0.50, 0.49], &ID, [66.0, 46.0, 2.0]);
    b.boxx(1, WALL, &tr(0.0, 0.0, 2.0), [54.0, 32.0, 17.0]);
    b.boxx(1, DARK, &tr(0.0, 0.0, 19.0), [56.0, 34.0, 2.0]);
    b.boxx(1, c, &tr(0.0, -16.3, 11.0), [54.0, 1.2, 5.0]);
    b.boxx(1, DARK, &tr(-12.0, -16.4, 2.0), [20.0, 1.0, 11.0]);
    b.boxx(1, METAL, &tr(-12.0, -16.9, 2.0), [22.0, 0.6, 1.2]);
    for k in -1..=1 {
        let x = k as f32 * 17.0;
        let (h0, h1) = (21.0, 27.0);
        let c8 = std::array::from_fn(|i| {
            [
                x + if i & 1 == 0 { -7.5 } else { 7.5 },
                if i & 2 == 0 { -14.0 } else { 14.0 },
                if i & 4 == 0 {
                    21.0
                } else if i & 2 == 0 {
                    h0
                } else {
                    h1
                },
            ]
        });
        b.hexa(1, cl, &ID, c8);
    }
    for (x, y) in [(-22.0, 26.0), (-8.0, 27.0)] {
        b.frustum(1, METAL, &tr(x, y, 2.0), 6.2, 6.2, 24.0, 10, true);
        b.frustum(1, c, &tr(x, y, 26.0), 6.6, 0.0, 6.0, 10, true);
    }
    b.boxx(1, DARK, &tr(-15.0, 20.0, 18.0), [18.0, 1.6, 1.6]);
    let from = b.vertices.len();
    b.frustum(2, METAL, &ID, 1.0, 0.8, 7.0, 6, false);
    b.frustum(
        2,
        WALL,
        &mmul(&tr(0.0, 0.0, 7.0), &rx(-1.05)),
        7.5,
        1.5,
        3.0,
        12,
        true,
    );
    b.relink(from, 2);
    b.finish()
}

/// A stack of supply crates.
fn crates_mesh() -> PreparedMesh {
    let mut b = Mb::new();
    let tan = [0.62, 0.50, 0.31];
    let olive = [0.36, 0.41, 0.27];
    let strap = [0.25, 0.20, 0.14];
    for (x, y, z, w, d, h, yaw, col) in [
        (0.0, 0.0, 0.0, 11.0, 11.0, 9.0, 0.2, tan),
        (1.5, 1.0, 9.0, 9.0, 9.0, 8.0, -0.3, olive),
        (15.0, -4.0, 0.0, 13.0, 9.0, 7.0, -0.1, olive),
        (-14.0, 5.0, 0.0, 9.0, 9.0, 9.0, 0.5, tan),
    ] {
        let xf = mmul(&tr(x, y, z), &rz(yaw));
        b.boxx(1, col, &xf, [w, d, h]);
        b.boxx(1, strap, &xf, [w + 0.5, 1.6, h + 0.5]);
        b.boxx(1, strap, &xf, [1.6, d + 0.5, h + 0.5]);
    }
    b.finish()
}

/// A tracked tank: bone 1 hull, bone 2 turret, bone 3 gun.
fn tank_mesh(c: V3, cl: V3, charred: bool) -> PreparedMesh {
    let (c, cl, dark, metal) = if charred {
        (
            [0.16, 0.13, 0.12],
            [0.22, 0.18, 0.16],
            [0.09, 0.09, 0.1],
            [0.24, 0.22, 0.21],
        )
    } else {
        (c, cl, DARK, METAL)
    };
    let mut b = Mb::new();
    for s in [-8.2f32, 8.2] {
        b.boxx(1, dark, &tr(0.0, s, 0.0), [27.0, 5.2, 6.4]);
        b.boxx(1, metal, &tr(0.0, s, 6.0), [25.0, 5.6, 1.4]);
        for k in 0..5 {
            b.frustum(
                1,
                [0.32, 0.32, 0.35],
                &mmul(
                    &tr(-9.0 + 4.5 * k as f32, s + 2.7, 3.2),
                    &rx(-std::f32::consts::FRAC_PI_2),
                ),
                2.6,
                2.6,
                0.5,
                8,
                true,
            );
        }
    }
    let hull = std::array::from_fn(|i| {
        let front = i & 1 == 1;
        let w = if front {
            if i & 4 != 0 {
                6.2
            } else {
                7.6
            }
        } else {
            8.2
        };
        [
            if front { 13.5 } else { -12.5 },
            if i & 2 == 0 { -w } else { w },
            if i & 4 == 0 {
                3.0
            } else if front {
                6.4
            } else {
                9.0
            },
        ]
    });
    b.hexa(1, c, &ID, hull);
    b.boxx(1, cl, &tr(-1.0, 0.0, 9.0), [9.0, 10.0, 0.8]);
    b.boxx(1, dark, &tr(-8.5, 0.0, 9.0), [6.0, 12.0, 1.6]);
    let from = b.vertices.len();
    b.frustum(2, c, &tr(0.0, 0.0, 9.0), 7.8, 6.2, 4.6, 8, false);
    b.boxx(2, dark, &tr(7.2, 0.0, 9.6), [3.4, 6.4, 3.2]);
    b.frustum(2, metal, &tr(-2.2, 3.0, 13.6), 2.0, 1.8, 1.3, 6, false);
    b.frustum(2, dark, &tr(-4.5, -3.2, 13.6), 0.35, 0.3, 9.0, 4, false);
    b.relink(from, 2);
    let from = b.vertices.len();
    b.boxx(3, dark, &tr(0.0, 0.0, -0.95), [16.0, 1.9, 1.9]);
    b.boxx(3, metal, &tr(15.0, 0.0, -1.4), [3.0, 2.8, 2.8]);
    b.relink(from, 3);
    b.finish()
}

/// A wheeled scout: bone 1 body, bone 2 gun mount.
fn buggy_mesh(c: V3, cl: V3) -> PreparedMesh {
    let mut b = Mb::new();
    let body = std::array::from_fn(|i| {
        let front = i & 1 == 1;
        [
            if front { 11.0 } else { -10.0 },
            if i & 2 == 0 { -6.5 } else { 6.5 },
            if i & 4 == 0 {
                3.5
            } else if front {
                6.0
            } else {
                7.5
            },
        ]
    });
    b.hexa(1, c, &ID, body);
    let cab = std::array::from_fn(|i| {
        let front = i & 1 == 1;
        [
            if front { 3.0 } else { -6.0 },
            if i & 2 == 0 { -5.0 } else { 5.0 },
            if i & 4 == 0 {
                7.5
            } else if front {
                10.5
            } else {
                13.0
            },
        ]
    });
    b.hexa(1, GLASS, &ID, cab);
    b.boxx(1, cl, &tr(-3.0, 0.0, 13.0), [9.5, 10.6, 1.1]);
    for (x, side) in [(-6.5f32, -1.0f32), (6.5, -1.0), (-6.5, 1.0), (6.5, 1.0)] {
        let y = if side > 0.0 { 9.2 } else { -6.2 };
        b.frustum(
            1,
            DARK,
            &mmul(&tr(x, y, 4.2), &rx(std::f32::consts::FRAC_PI_2)),
            4.2,
            4.2,
            3.0,
            10,
            true,
        );
        let y2 = if side > 0.0 { 9.4 } else { -6.4 };
        b.frustum(
            1,
            METAL,
            &mmul(&tr(x, y2, 4.2), &rx(std::f32::consts::FRAC_PI_2)),
            2.0,
            2.0,
            0.5,
            8,
            true,
        );
    }
    b.boxx(1, DARK, &tr(-9.5, 0.0, 7.5), [3.0, 12.0, 4.5]);
    let from = b.vertices.len();
    b.frustum(2, METAL, &tr(0.0, 0.0, 0.0), 1.6, 1.6, 3.0, 6, false);
    b.boxx(2, DARK, &tr(1.5, 0.0, 1.4), [10.0, 1.4, 1.4]);
    b.boxx(2, METAL, &tr(1.0, 0.0, 0.4), [3.5, 3.6, 2.6]);
    b.relink(from, 2);
    b.finish()
}

fn pine_mesh(tint: f32) -> PreparedMesh {
    let mut b = Mb::new();
    let g = |k: f32| {
        [
            0.12 + 0.06 * tint + 0.03 * k,
            0.30 + 0.08 * tint + 0.04 * k,
            0.13 + 0.04 * k,
        ]
    };
    b.frustum(1, [0.30, 0.21, 0.14], &ID, 1.7, 1.1, 8.0, 6, false);
    b.frustum(1, g(0.0), &tr(0.0, 0.0, 3.0), 9.5, 0.0, 11.0, 8, false);
    b.frustum(1, g(1.0), &tr(0.0, 0.0, 9.0), 7.5, 0.0, 10.0, 8, false);
    b.frustum(1, g(2.0), &tr(0.0, 0.0, 15.0), 5.2, 0.0, 9.5, 8, false);
    b.finish()
}

fn broadleaf_mesh(tint: f32) -> PreparedMesh {
    let mut b = Mb::new();
    let g = |k: f32| {
        [
            0.20 + 0.10 * tint + 0.04 * k,
            0.40 + 0.08 * tint + 0.04 * k,
            0.16 + 0.04 * k,
        ]
    };
    b.frustum(1, [0.33, 0.24, 0.16], &ID, 2.0, 1.4, 9.0, 6, false);
    b.frustum(1, g(0.0), &tr(0.0, 0.0, 6.0), 4.5, 9.5, 5.0, 7, false);
    b.frustum(1, g(1.0), &tr(0.0, 0.0, 11.0), 9.5, 5.0, 6.5, 7, false);
    b.frustum(1, g(2.0), &tr(0.0, 0.0, 17.5), 5.0, 0.0, 3.5, 7, false);
    b.finish()
}

fn rock_mesh(tint: f32) -> PreparedMesh {
    let mut b = Mb::new();
    let c = |k: f32| {
        [
            0.42 + 0.1 * tint + 0.05 * k,
            0.40 + 0.09 * tint + 0.05 * k,
            0.37 + 0.08 * tint + 0.04 * k,
        ]
    };
    b.frustum(1, c(0.0), &ID, 6.5, 4.0, 5.0, 6, false);
    b.frustum(
        1,
        c(1.0),
        &mmul(&tr(1.0, -0.5, 4.0), &rz(0.6)),
        4.2,
        1.8,
        4.0,
        5,
        false,
    );
    b.finish()
}

fn draw_of(mesh: &PreparedMesh, bones: &[M34]) -> ObjectDraw {
    let poses: Vec<Pose> = bones.iter().map(|&m| pose(m)).collect();
    ObjectDraw {
        meshes: draw_mesh(mesh, &poses, 0, 1.0, 0),
        house_color: 0,
        shrouded: true,
        ..ObjectDraw::default()
    }
}

struct Tank {
    draw: ObjectDraw,
    muzzle: V3,
}

fn tank(
    t: &Terrain,
    mesh: &PreparedMesh,
    x: f32,
    y: f32,
    yaw: f32,
    turret: f32,
    pitch: f32,
    s: f32,
) -> Tank {
    let hull = mmul(&t.frame(x, y, yaw), &scale_m(s));
    let tur = mmul(&mmul(&hull, &tr(0.0, 0.0, 9.0)), &rz(turret));
    let tur = mmul(&tur, &tr(0.0, 0.0, -9.0));
    let barrel = mmul(&mmul(&tur, &tr(7.0, 0.0, 11.2)), &ry(-pitch));
    let muzzle = mpt(&barrel, [17.0, 0.0, 0.0]);
    Tank {
        draw: draw_of(mesh, &[ID, hull, tur, barrel]),
        muzzle,
    }
}

// ---------------------------------------------------------------------------------------------
// textures of the effects

fn soft_disc(side: u32, noise: f32, tint: V3, hard: f32) -> Image {
    let mut rgba = Vec::new();
    for y in 0..side {
        for x in 0..side {
            let (u, v) = (
                (x as f32 + 0.5) / side as f32 * 2.0 - 1.0,
                (y as f32 + 0.5) / side as f32 * 2.0 - 1.0,
            );
            let r = (u * u + v * v).sqrt();
            let n = fbm(
                x as f32 / side as f32 * 5.0,
                y as f32 / side as f32 * 5.0,
                3,
                13,
                0,
            );
            let a = (1.0 - sstep(hard, 1.0, r + (n - 0.5) * noise)).clamp(0.0, 1.0);
            rgba.extend_from_slice(&to_u8(tint, a));
        }
    }
    Image {
        width: side,
        height: side,
        rgba,
    }
}

fn water_texture() -> Image {
    let side = 128u32;
    let mut rgba = Vec::new();
    for y in 0..side {
        for x in 0..side {
            let (u, v) = (x as f32 / side as f32, y as f32 / side as f32);
            let a = fbm(u, v, 3, 61, 6);
            let b = fbm(u + 0.3, v * 0.8, 3, 67, 12);
            let ripple = ((a * 9.0 + b * 4.0) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            let k = 0.82 + 0.10 * a + 0.14 * ripple.powi(6);
            rgba.extend_from_slice(&to_u8([k, k * 0.99, k], 1.0));
        }
    }
    Image {
        width: side,
        height: side,
        rgba,
    }
}

fn road_texture() -> Image {
    // The engine maps a segment's length to v and restarts it every segment, so the picture must
    // not change along v: the road is the same at every v and varies across it only.
    let (w, h) = (64u32, 128u32);
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            let edge = sstep(0.0, 0.16, u) * (1.0 - sstep(0.84, 1.0, u));
            let n = fbm(u, 0.37 + 0.0 * v, 3, 83, 4);
            let rut = (-((u - 0.34) * 11.0).powi(2)).exp() + (-((u - 0.66) * 11.0).powi(2)).exp();
            let k = 0.86 + 0.22 * n - 0.09 * rut;
            let c = mix3([0.68, 0.58, 0.42], [0.76, 0.66, 0.50], n);
            rgba.extend_from_slice(&to_u8([c[0] * k, c[1] * k, c[2] * k], edge));
        }
    }
    Image {
        width: w,
        height: h,
        rgba,
    }
}

fn scorch_sheet() -> Image {
    let (cell, n) = (64u32, 3u32);
    let side = cell * n;
    let mut rgba = Vec::new();
    for y in 0..side {
        for x in 0..side {
            let (cx, cy) = (x / cell, y / cell);
            let (u, v) = (
                ((x % cell) as f32 + 0.5) / cell as f32 * 2.0 - 1.0,
                ((y % cell) as f32 + 0.5) / cell as f32 * 2.0 - 1.0,
            );
            let r = (u * u + v * v).sqrt();
            let nz = fbm(x as f32 * 0.12, y as f32 * 0.12, 3, 90 + cx + cy * 3, 0);
            let a = (1.0 - sstep(0.25, 0.95, r + (nz - 0.5) * 0.7)) * 0.9;
            rgba.extend_from_slice(&to_u8([0.05, 0.04, 0.035], a));
        }
    }
    Image {
        width: side,
        height: side,
        rgba,
    }
}

// ---------------------------------------------------------------------------------------------
// particles

fn rv(lo: f32, hi: f32) -> GameClientRandomVariable {
    let mut r = GameClientRandomVariable::default();
    r.set_range(lo, hi, DistributionType::Uniform);
    r
}

struct Fx {
    shader: i32,
    texture: &'static str,
    burst_delay: f32,
    burst_count: f32,
    life: (f32, f32),
    size: (f32, f32),
    size_rate: (f32, f32),
    size_damping: f32,
    vel: [(f32, f32); 3],
    damping: f32,
    gravity: f32,
    drift: V3,
    alpha: &'static [(f32, f32, u32)],
    color: &'static [(V3, u32)],
    radius: f32,
    spin: f32,
}

fn template(fx: &Fx) -> ParticleSystemTemplate {
    let mut t = ParticleSystemTemplate::new();
    t.shader_type = fx.shader;
    t.particle_type = 1;
    t.particle_type_name = fx.texture.into();
    t.burst_delay = rv(fx.burst_delay, fx.burst_delay);
    t.burst_count = rv(fx.burst_count, fx.burst_count);
    t.lifetime = rv(fx.life.0, fx.life.1);
    t.start_size = rv(fx.size.0, fx.size.1);
    t.size_rate = rv(fx.size_rate.0, fx.size_rate.1);
    t.size_rate_damping = rv(fx.size_damping, fx.size_damping);
    t.vel_damping = rv(fx.damping, fx.damping);
    t.gravity = fx.gravity;
    t.drift_velocity = Coord3D::new(fx.drift[0], fx.drift[1], fx.drift[2]);
    t.angle_z = rv(0.0, std::f32::consts::TAU);
    t.angular_rate_z = rv(-fx.spin, fx.spin);
    t.angular_damping = rv(1.0, 1.0);
    t.volume_particle_depth = 1;
    t.emission_velocity_type = VEL_ORTHO;
    t.emission_velocity = [
        rv(fx.vel[0].0, fx.vel[0].1),
        rv(fx.vel[1].0, fx.vel[1].1),
        rv(fx.vel[2].0, fx.vel[2].1),
    ];
    t.emission_volume_type = VOL_SPHERE;
    t.emission_volume[0] = fx.radius;
    for (i, &(lo, hi, frame)) in fx.alpha.iter().enumerate() {
        t.alpha_key[i].var = rv(lo, hi);
        t.alpha_key[i].frame = frame;
    }
    for (i, &(c, frame)) in fx.color.iter().enumerate() {
        t.color_key[i].color = RGBColor {
            red: c[0],
            green: c[1],
            blue: c[2],
        };
        t.color_key[i].frame = frame;
    }
    t
}

const SMOKE: Fx = Fx {
    shader: SHADER_ALPHA,
    texture: "smoke.tga",
    burst_delay: 2.0,
    burst_count: 1.0,
    life: (130.0, 170.0),
    size: (10.0, 14.0),
    size_rate: (0.55, 0.75),
    size_damping: 0.99,
    vel: [(-0.25, 0.25), (-0.25, 0.25), (1.9, 2.7)],
    damping: 0.985,
    gravity: 0.0,
    drift: [0.30, 0.16, 0.0],
    alpha: &[(0.0, 0.0, 0), (0.60, 0.80, 18), (0.0, 0.0, 160)],
    color: &[
        ([0.07, 0.07, 0.08], 0),
        ([0.26, 0.25, 0.25], 60),
        ([0.60, 0.59, 0.58], 160),
    ],
    radius: 3.0,
    spin: 0.03,
};

const DUST: Fx = Fx {
    shader: SHADER_ALPHA,
    texture: "smoke.tga",
    burst_delay: 2.0,
    burst_count: 1.0,
    life: (50.0, 70.0),
    size: (4.0, 6.0),
    size_rate: (0.35, 0.5),
    size_damping: 0.98,
    vel: [(-0.15, 0.15), (-0.15, 0.15), (0.15, 0.4)],
    damping: 0.97,
    gravity: 0.0,
    drift: [0.22, 0.1, 0.0],
    alpha: &[(0.0, 0.0, 0), (0.45, 0.55, 8), (0.0, 0.0, 60)],
    color: &[([0.70, 0.60, 0.44], 0), ([0.74, 0.65, 0.50], 60)],
    radius: 4.0,
    spin: 0.02,
};

const FIRE: Fx = Fx {
    shader: SHADER_ADDITIVE,
    texture: "fire.tga",
    burst_delay: 1.0,
    burst_count: 2.0,
    life: (14.0, 24.0),
    size: (10.0, 15.0),
    size_rate: (-0.34, -0.16),
    size_damping: 0.99,
    vel: [(-0.35, 0.35), (-0.35, 0.35), (1.0, 2.2)],
    damping: 0.97,
    gravity: 0.0,
    drift: [0.12, 0.06, 0.0],
    alpha: &[(0.0, 0.0, 0), (0.85, 1.0, 4), (0.0, 0.0, 22)],
    color: &[
        ([1.0, 0.95, 0.65], 0),
        ([1.0, 0.55, 0.14], 9),
        ([0.55, 0.12, 0.04], 22),
    ],
    radius: 3.5,
    spin: 0.08,
};

const SPARKS: Fx = Fx {
    shader: SHADER_ADDITIVE,
    texture: "spark.tga",
    burst_delay: 2.0,
    burst_count: 3.0,
    life: (16.0, 30.0),
    size: (2.0, 3.4),
    size_rate: (-0.05, -0.02),
    size_damping: 0.99,
    vel: [(-2.4, 2.4), (-2.4, 2.4), (1.5, 4.2)],
    damping: 0.96,
    gravity: -0.16,
    drift: [0.0, 0.0, 0.0],
    alpha: &[(0.0, 0.0, 0), (0.9, 1.0, 3), (0.0, 0.0, 28)],
    color: &[
        ([1.0, 0.95, 0.7], 0),
        ([1.0, 0.6, 0.2], 12),
        ([0.7, 0.2, 0.05], 28),
    ],
    radius: 1.0,
    spin: 0.0,
};

fn emit(m: &mut ParticleSystemManager, name: &str, fx: &Fx, at: V3) {
    m.add_template(name, template(fx));
    let id = m.create_particle_system(name, true).expect("template");
    m.system_mut(id)
        .unwrap()
        .set_position(&Coord3D::new(at[0], at[1], at[2]));
}

// ---------------------------------------------------------------------------------------------

fn project(vp: &[[f32; 4]; 4], p: V3) -> [f32; 3] {
    let v = [p[0], p[1], p[2], 1.0];
    let o: Vec<f32> = (0..4)
        .map(|r| (0..4).map(|c| vp[r][c] * v[c]).sum())
        .collect();
    [o[0] / o[3], o[1] / o[3], o[2] / o[3]]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(out_path) = args.first() else {
        eprintln!("usage: showcase <out.png> [width height [supersample]]");
        std::process::exit(2);
    };
    let width: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1600);
    let height: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(900);
    let ss: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2);
    let Some(renderer) = Renderer::new() else {
        eprintln!("no GPU adapter");
        std::process::exit(1);
    };

    // The land.
    let terrain = Terrain::new();
    let map = build_map(&terrain);
    let mesh = build_terrain_mesh(&map, MeshOptions::default()).expect("terrain mesh");
    let bt = map.blend_tile_data.as_ref().unwrap();
    let widths: Vec<i32> = bt.texture_classes.iter().map(|c| c.width).collect();
    let kinds = [
        Ground::Grass,
        Ground::Dry,
        Ground::Rock,
        Ground::Sand,
        Ground::Pad,
    ];
    let images: Vec<Option<Image>> = kinds
        .iter()
        .map(|&k| Some(ground_texture(k, 512)))
        .collect();
    let atlas = build_atlas(&mesh.atlas, &widths, &images);
    let hm = map.height_map.as_ref().unwrap();

    // The camera at the game's usual pitch, looking north over the middle of the map.
    let aspect = width as f32 / height as f32;
    let target = [610.0, 380.0, terrain.height(610.0, 380.0)];
    let camera = default_view_camera(
        target,
        ViewDefaults {
            pitch_degrees: 37.5,
            yaw_degrees: 0.0,
            max_camera_height: 360.0,
        },
        aspect,
        4000.0,
    );
    let view_proj = view_projection(&camera, 5.0);

    let mut objects: Vec<ObjectDraw> = Vec::new();
    let mut textures: BTreeMap<TextureKey, Image> = BTreeMap::new();
    let mut casters: Vec<ObjectDraw> = Vec::new();

    // The lake.
    let wp: Vec<[i32; 3]> = (0..14)
        .map(|i| {
            let a = std::f32::consts::TAU * i as f32 / 14.0;
            // The polygon's radius follows the wobble so that the plane meets the banks.
            let (c, s) = (a.cos(), a.sin());
            let wob = 1.0 + 0.10 * (2.0 * a + 0.7).sin() + 0.06 * (3.0 * a + 2.0).sin();
            [
                (LAKE.0 + LAKE.2 * c * wob * 1.14) as i32,
                (LAKE.1 + LAKE.3 * s * wob * 1.14) as i32,
                WATER_Z as i32,
            ]
        })
        .collect();
    let lake = WaterPolygon {
        points: wp,
        is_river: false,
        river_start: 0,
    };
    let style = WaterStyle {
        texture: "water.tga".into(),
        additive: false,
        standing_color: [0.16, 0.50, 0.70],
        water_diffuse: [255, 255, 255, 190],
        ambient: [0.0; 3],
        lights: Vec::new(),
    };
    objects.push(water_draw(&[lake], &style, 0.0));
    textures.insert(texture_key("water.tga", 0), water_texture());

    // The road, draped over the land.
    // Each piece reaches a little past its ends, so that the pieces overlap on the bends instead
    // of leaving wedges, and no two share an end (which would make the engine join them).
    let path = road_path();
    let road_objects: Vec<MapObjectEntry> = path
        .windows(2)
        .flat_map(|w| {
            let (dx, dy) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
            let len = (dx * dx + dy * dy).sqrt().max(1e-3);
            let (ux, uy) = (dx / len * 9.0, dy / len * 9.0);
            let o = |x: f32, y: f32, flags: i32| MapObjectEntry {
                location: [x, y, 0.0],
                angle: 0.0,
                flags,
                name: "Road".into(),
                properties: Vec::new(),
            };
            [
                o(w[0].0 - ux, w[0].1 - uy, 2),
                o(w[1].0 + ux, w[1].1 + uy, 4),
            ]
        })
        .collect();
    let find = |name: &str| {
        (name == "Road").then(|| RoadType {
            id: 1,
            texture: "road.tga".into(),
            width: 30.0,
            width_in_texture: 1.0,
        })
    };
    let layers = build_roads(
        &road_objects,
        &find,
        &MapTerrain {
            height_map: hm,
            mesh: &mesh,
        },
    );
    for layer in &layers {
        objects.push(road_draw(layer));
    }
    textures.insert(texture_key("road.tga", 0), road_texture());

    // Bases: a hall, a tower and crates on each pad, in two player colours.
    let spots = [
        // (blue, pad index)
        (false, 0usize),
        (true, 1usize),
    ];
    let mut radar = 0.5f32;
    for (blue, p) in spots {
        let (cx, cy, _) = PADS[p];
        let sign = if blue { -1.0 } else { 1.0 };
        let z = terrain.height(cx, cy);
        let yaw = if blue {
            std::f32::consts::PI + 0.35
        } else {
            0.12
        };
        let hall = draw_of(
            &hall_mesh(blue),
            &[
                ID,
                mmul(&tr(cx, cy, z), &rz(yaw)),
                mmul(
                    &mmul(&tr(cx, cy, z), &rz(yaw)),
                    &mmul(&tr(17.0, 7.0, 19.0), &rz(radar)),
                ),
            ],
        );
        radar += 1.7;
        casters.push(hall);
        let (tx, ty) = (cx + sign * 50.0, cy + 34.0);
        let tz = terrain.height(tx, ty);
        casters.push(draw_of(
            &tower_mesh(blue),
            &[ID, mmul(&tr(tx, ty, tz), &rz(0.3))],
        ));
        let (kx, ky) = (cx - sign * 44.0, cy - 36.0);
        let kz = terrain.height(kx, ky);
        casters.push(draw_of(
            &crates_mesh(),
            &[ID, mmul(&tr(kx, ky, kz), &rz(0.4 * sign))],
        ));
    }

    // Trees and rocks, scattered where the land is gentle and clear of the lake, bases and road.
    let mut rng = Rng(20241204);
    let pines = [pine_mesh(0.0), pine_mesh(0.6), pine_mesh(1.0)];
    let leafy = [broadleaf_mesh(0.0), broadleaf_mesh(0.7)];
    let rocks = [rock_mesh(0.0), rock_mesh(0.8), rock_mesh(0.4)];
    let mut forest = ObjectDraw {
        shrouded: true,
        ..ObjectDraw::default()
    };
    let mut stones = ObjectDraw {
        shrouded: true,
        ..ObjectDraw::default()
    };
    let mut planted = 0;
    let mut tries = 0;
    while planted < 330 && tries < 20000 {
        tries += 1;
        let (x, y) = (
            rng.range(40.0, WORLD_W - 40.0),
            rng.range(30.0, WORLD_H - 20.0),
        );
        let density = fbm(x * 0.0065 + 1.0, y * 0.0065 + 4.0, 3, 301, 0);
        let rim = sstep(430.0, 640.0, y);
        let want = sstep(0.50, 0.62, density) * 0.85 + rim * 0.45;
        if rng.next() > want
            || terrain.slope(x, y) > 0.40
            || lake_d(x, y) < 1.45
            || near_pad(x, y, 26.0)
            || road_distance(x, y) < 26.0
        {
            continue;
        }
        let mesh = if rng.next() < 0.6 {
            &pines[(rng.next() * 3.0) as usize % 3]
        } else {
            &leafy[(rng.next() * 2.0) as usize % 2]
        };
        let s = rng.range(0.8, 1.45);
        let m = mmul(
            &mmul(
                &tr(x, y, terrain.height(x, y) - 0.5),
                &rz(rng.range(0.0, 6.28)),
            ),
            &scale_m(s),
        );
        forest
            .meshes
            .extend(draw_mesh(mesh, &[pose(ID), pose(m)], 0, 1.0, 0));
        planted += 1;
    }
    let mut placed = 0;
    tries = 0;
    while placed < 70 && tries < 20000 {
        tries += 1;
        let (x, y) = (
            rng.range(60.0, WORLD_W - 60.0),
            rng.range(40.0, WORLD_H - 30.0),
        );
        let s = terrain.slope(x, y);
        if (s < 0.30 && rng.next() > 0.03)
            || lake_d(x, y) < 1.3
            || near_pad(x, y, 20.0)
            || road_distance(x, y) < 18.0
        {
            continue;
        }
        let k = rng.range(1.0, 2.6);
        let m = mmul(
            &mmul(
                &terrain.frame(x, y, rng.range(0.0, 6.28)),
                &tr(0.0, 0.0, -1.0),
            ),
            &scale_m(k),
        );
        stones.meshes.extend(draw_mesh(
            &rocks[(rng.next() * 3.0) as usize % 3],
            &[pose(ID), pose(m)],
            0,
            1.0,
            0,
        ));
        placed += 1;
    }
    objects.push(stones);
    casters.push(forest);

    // The skirmish: two tank groups on and beside the road, a scout each, a burning wreck.
    let tank_a = tank_mesh(RED, RED_LIGHT, false);
    let tank_b = tank_mesh(BLUE, BLUE_LIGHT, false);
    let wreck = tank_mesh(BLUE, BLUE_LIGHT, true);
    let a_tanks = [
        (578.0, 156.0, 0.10, 0.40),
        (622.0, 160.0, 0.22, 0.50),
        (668.0, 172.0, 0.45, 0.62),
    ];
    let b_tanks = [
        (782.0, 290.0, 3.65, 3.62),
        (806.0, 336.0, 3.95, 3.7),
        (758.0, 346.0, 3.5, 3.75),
    ];
    let mut a_units = Vec::new();
    let mut b_units = Vec::new();
    for &(x, y, yaw, tur) in &a_tanks {
        a_units.push(tank(
            &terrain,
            &tank_a,
            x,
            y,
            yaw,
            tur - yaw + 0.1,
            0.12,
            1.3,
        ));
    }
    for &(x, y, yaw, tur) in &b_tanks {
        b_units.push(tank(&terrain, &tank_b, x, y, yaw, tur - yaw, 0.1, 1.3));
    }
    let wreck_at = (712.0, 246.0);
    let wreck_unit = tank(
        &terrain, &wreck, wreck_at.0, wreck_at.1, 2.4, 0.9, 0.35, 1.3,
    );
    casters.push(wreck_unit.draw);
    for u in a_units.iter().chain(&b_units) {
        casters.push(u.draw.clone());
    }
    casters.push(tank(&terrain, &tank_b, 842.0, 380.0, 3.85, 0.1, 0.1, 1.3).draw);
    casters.push(tank(&terrain, &tank_a, 492.0, 170.0, 0.4, 0.0, 0.1, 1.3).draw);
    let buggy_a = buggy_mesh(RED, RED_LIGHT);
    let buggy_b = buggy_mesh(BLUE, BLUE_LIGHT);
    let g = terrain.frame(528.0, 192.0, 0.28);
    casters.push(draw_of(
        &buggy_a,
        &[
            ID,
            mmul(&g, &scale_m(1.25)),
            mmul(
                &mmul(&g, &scale_m(1.25)),
                &mmul(&tr(-3.0, 0.0, 13.0), &rz(0.4)),
            ),
        ],
    ));
    let g = terrain.frame(774.0, 392.0, 4.4);
    casters.push(draw_of(
        &buggy_b,
        &[
            ID,
            mmul(&g, &scale_m(1.25)),
            mmul(
                &mmul(&g, &scale_m(1.25)),
                &mmul(&tr(-3.0, 0.0, 13.0), &rz(3.5)),
            ),
        ],
    ));

    // Sun shadows: the volumes of everything that stands.
    let light = light_position(SUN_RAY);
    let mut volumes: Vec<[f32; 3]> = Vec::new();
    for c in &casters {
        volumes.extend(object_volume(c, light, 0.0));
    }
    objects.extend(casters);

    // Scorch marks and tracers.
    let mut scorches = Scorches::default();
    scorches.add([wreck_at.0, wreck_at.1, 0.0], 30.0, 4);
    scorches.add([wreck_at.0 + 14.0, wreck_at.1 - 8.0, 0.0], 17.0, 1);
    scorches.add([655.0, 218.0, 0.0], 14.0, 7);
    scorches.add([752.0, 262.0, 0.0], 18.0, 3);
    if let Some(d) = scorch_draw(&scorches, hm, [0.55; 3], &|_, _| false) {
        objects.push(d);
    }
    textures.insert(texture_key(SCORCH_TEXTURE, 0), scorch_sheet());
    let mut tracer_lines = Vec::new();
    for (shooter, target, color, frac) in [
        (
            &b_units[0].muzzle,
            &a_units[2].muzzle,
            [1.0, 0.78, 0.25],
            0.45,
        ),
        (
            &b_units[2].muzzle,
            &a_units[1].muzzle,
            [1.0, 0.84, 0.35],
            0.62,
        ),
        (
            &a_units[2].muzzle,
            &b_units[0].muzzle,
            [1.0, 0.45, 0.3],
            0.5,
        ),
        (
            &a_units[0].muzzle,
            &wreck_unit.muzzle,
            [1.0, 0.5, 0.32],
            0.55,
        ),
    ] {
        let dir = norm(sub(*target, *shooter));
        let dist = dot(sub(*target, *shooter), dir);
        let p = [
            shooter[0] + dir[0] * dist * frac,
            shooter[1] + dir[1] * dist * frac,
            shooter[2] + dir[2] * dist * frac,
        ];
        tracer_lines.push(LiveTracer {
            request: TracerRequest {
                template: "Tracer".into(),
                position: Coord3D::new(p[0], p[1], p[2]),
                direction: Coord3D::new(dir[0], dir[1], dir[2]),
                speed: 0.0,
                length: 46.0,
                width: 2.4,
                color: RGBColor {
                    red: color[0],
                    green: color[1],
                    blue: color[2],
                },
                expiration_frame: 60,
            },
            born: 10,
        });
    }
    for t in &tracer_lines {
        if let Some(d) = tracer_draw(t, 12) {
            objects.push(d);
        }
    }

    // Particles: smoke over the wreck, fire in it, sparks on a hit tank, dust behind the scouts.
    let mut pm = ParticleSystemManager::new();
    pm.settings.max_particle_count = 6000;
    let top = |p: (f32, f32), up: f32| [p.0, p.1, terrain.height(p.0, p.1) + up];
    emit(&mut pm, "smoke1", &SMOKE, top(wreck_at, 12.0));
    emit(&mut pm, "fire1", &FIRE, top(wreck_at, 9.0));
    emit(
        &mut pm,
        "fire2",
        &FIRE,
        top((wreck_at.0 + 6.0, wreck_at.1 + 4.0), 6.0),
    );
    emit(
        &mut pm,
        "sparks1",
        &SPARKS,
        [
            a_units[2].muzzle[0] + 6.0,
            a_units[2].muzzle[1] + 2.0,
            terrain.height(a_tanks[2].0, a_tanks[2].1) + 12.0,
        ],
    );
    emit(
        &mut pm,
        "sparks2",
        &SPARKS,
        [
            b_units[0].muzzle[0] - 10.0,
            b_units[0].muzzle[1] - 5.0,
            terrain.height(b_tanks[0].0, b_tanks[0].1) + 11.0,
        ],
    );
    emit(&mut pm, "dust1", &DUST, top((505.0, 192.0), 3.0));
    emit(&mut pm, "dust2", &DUST, top((794.0, 384.0), 3.0));
    let thin = Fx {
        size: (5.0, 7.0),
        size_rate: (0.25, 0.35),
        vel: [(-0.2, 0.2), (-0.2, 0.2), (1.0, 1.5)],
        life: (90.0, 120.0),
        alpha: &[(0.0, 0.0, 0), (0.45, 0.6, 14), (0.0, 0.0, 105)],
        color: &[
            ([0.10, 0.10, 0.11], 0),
            ([0.32, 0.31, 0.31], 50),
            ([0.6, 0.6, 0.6], 105),
        ],
        ..SMOKE
    };
    emit(
        &mut pm,
        "smoke3",
        &thin,
        top((a_tanks[0].0 - 175.0, a_tanks[0].1 + 28.0), 12.0),
    );
    for frame in 1..=230 {
        pm.frame = frame;
        pm.update(&NoHost);
    }
    let batches = zh_client_core::particle_draw::gather_batches(&pm);
    textures.insert(
        texture_key("smoke.tga", 0),
        soft_disc(64, 0.6, [1.0, 1.0, 1.0], 0.1),
    );
    textures.insert(
        texture_key("fire.tga", 0),
        soft_disc(64, 0.3, [1.0, 0.96, 0.9], 0.0),
    );
    textures.insert(
        texture_key("spark.tga", 0),
        soft_disc(16, 0.0, [1.0, 1.0, 1.0], 0.0),
    );

    // Fog of war over the left edge of the view, with a soft, wavy boundary.
    let (sw, sh) = (CELLS_X as u32 * 2, CELLS_Y as u32 * 2);
    let mut shroud = vec![255u8; (sw * sh * 4) as usize];
    for j in 0..sh {
        for i in 0..sw {
            let (x, y) = ((i as f32 + 0.5) * 5.0, (j as f32 + 0.5) * 5.0);
            let ndc = project(&view_proj, [x, y, terrain.height(x, y)]);
            // Black where unexplored, a dim band where explored but out of sight, then clear.
            let wave = 0.02 * (y * 0.011).sin() + 0.015 * (y * 0.031 + 1.0).sin();
            let x = ndc[0] - wave;
            let v = 0.02 + 0.50 * sstep(-1.00, -0.90, x) + 0.48 * sstep(-0.85, -0.72, x);
            let k = ((j * sw + i) * 4) as usize;
            let b = (v * 255.0) as u8;
            shroud[k..k + 4].copy_from_slice(&[b, b, b, 255]);
        }
    }
    let extras = Extras {
        shroud: Some(ShroudImage {
            width: sw,
            height: sh,
            rgba: &shroud,
            offset: [0.0, 0.0],
            scale: [1.0 / (sw as f32 * 5.0), 1.0 / (sh as f32 * 5.0)],
        }),
        particles: &batches,
        shadow_volumes: &volumes,
        shadow_color: [0.50, 0.54, 0.67],
        ..Extras::default()
    };

    let (rw, rh) = (width * ss, height * ss);
    let scene = Scene {
        mesh: &mesh,
        atlas: &atlas,
        boxes: &[],
        objects: &objects,
        textures: &textures,
        view_proj,
        width: rw,
        height: rh,
        clear: [0.55, 0.66, 0.80],
    };
    let big = renderer.render_with(&scene, &extras);
    // Average each ss x ss block.
    let mut rgba = vec![255u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let mut acc = [0u32; 3];
            for sy in 0..ss {
                for sx in 0..ss {
                    let k = (((y * ss + sy) * rw + x * ss + sx) * 4) as usize;
                    for c in 0..3 {
                        acc[c] += u32::from(big[k + c]);
                    }
                }
            }
            let o = ((y * width + x) * 4) as usize;
            for c in 0..3 {
                rgba[o + c] = (acc[c] / (ss * ss)) as u8;
            }
        }
    }
    let bytes = png::encode_rgba_compressed(width, height, &rgba);
    std::fs::write(out_path, &bytes).expect("write the PNG");
    println!(
        "{out_path}: {width}x{height}, {} bytes; {} objects, {} shadow triangles, {} particle batches",
        bytes.len(),
        objects.len(),
        volumes.len() / 3,
        batches.len()
    );
}
