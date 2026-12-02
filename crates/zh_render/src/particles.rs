//! The particle pass: the quads `W3DParticleSystemManager::doParticles` hands to `PointGroupClass`
//! (`vendor/GeneralsX/Core/GameEngineDevice/Source/W3DDevice/GameClient/W3DParticleSys.cpp` line
//! 114, `Core/Libraries/Source/WWVegas/WW3D2/pointgr.cpp`), built on the CPU from the batches of
//! `zh_client_core::particle_draw`.
//!
//! What is the reference's:
//! * A billboard point is a quad of edge `size` in camera space, its corners
//!   `(-0.5, 0.5), (-0.5, -0.5), (0.5, -0.5), (0.5, 0.5)` turned by the orientation byte
//!   (`angle * 2pi / 256`, the table `_QuadVertexLocationOrientationTable`), with the texture
//!   coordinates `(0,0), (0,1), (1,1), (1,0)` of frame 0 (`Set_Point_Frame(0)`: no frame grid).
//! * A ground-aligned point (`ParticleAlignment` XY plane or conforming) is the quad of
//!   `QUADS_SIZE_ORIENT` with `Billboard` off: corners `(X+Y)`, `(X-Y)`, `-(X+Y)`, `(-X+Y)` times
//!   `size` in world xy, so twice the edge of a billboard of the same size (as the reference does).
//! * The shaders are `_PresetAdditiveSpriteShader` (one, one), `_PresetAlphaSpriteShader`,
//!   `_PresetATestSpriteShader` (alpha test 0x60, writes depth) and
//!   `_PresetMultiplicativeSpriteShader` (zero, source colour), all depth tested `LEQUAL`.
//! * Draw order: the alpha-tested quads and the ones that are not sorted (ground aligned, streaks)
//!   go to the device in system order; the translucent billboards are sorted back to front
//!   (`PointGroupClass::Render`: `sort = Billboard && dst blend != ZERO && no alpha test`) and
//!   come after them (the sorting renderer flushes at the end of the frame).
//! * A streak system (`isUsingStreak`, two or more points) is a camera facing ribbon through its
//!   points, each point's size its width and the first point's colour zeroed
//!   (`m_streakLine->Set_LocsWidthsColors`); a single point is drawn as a billboard.
//!
//! What is not: volume particles (`RenderVolumeParticle`'s layers) are drawn as one billboard,
//! conforming particles lie flat at their height instead of draping over the terrain
//! (`W3DTerrainParticles`), smudges (heat distortion) are not drawn, and the streak ribbon's
//! texture coordinates run once along its length.

use zh_client_core::particle_draw::{ParticleBatch, ParticleBlend};

/// Floats per vertex: position, texture coordinate, colour.
pub const PARTICLE_VERTEX_FLOATS: usize = 9;

/// The camera's axes in world space, read off the world-to-clip matrix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraAxes {
    pub right: [f32; 3],
    pub up: [f32; 3],
    /// The direction the camera looks along.
    pub forward: [f32; 3],
}

fn normalized(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        v
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl CameraAxes {
    /// For a row-major world-to-clip matrix `m` (`clip = m * [p, 1]`): `clip.x` grows along the
    /// camera's right, `clip.y` along its up and `clip.w` (the view depth) along its forward.
    pub fn from_view_proj(m: &[[f32; 4]; 4]) -> Self {
        let row = |r: usize| normalized([m[r][0], m[r][1], m[r][2]]);
        CameraAxes {
            right: row(0),
            up: row(1),
            forward: row(3),
        }
    }
}

/// A run of vertices drawn with one blend and one texture.
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleRun {
    pub blend: ParticleBlend,
    /// The batch's texture file as the template names it.
    pub texture: String,
    /// The first vertex and the vertex count (three per triangle).
    pub first: u32,
    pub count: u32,
}

/// The triangles of a frame's particles, in draw order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParticleMesh {
    /// [`PARTICLE_VERTEX_FLOATS`] floats a vertex: x, y, z, u, v, r, g, b, a.
    pub vertices: Vec<f32>,
    pub runs: Vec<ParticleRun>,
}

impl ParticleMesh {
    pub fn vertex_count(&self) -> usize {
        self.vertices.len() / PARTICLE_VERTEX_FLOATS
    }
}

/// The quad's corner uv, in the corner order of `quad_locs`.
const QUAD_UV: [[f32; 2]; 4] = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];

type Vertex = [f32; PARTICLE_VERTEX_FLOATS];

fn vertex(pos: [f32; 3], uv: [f32; 2], rgba: [f32; 4]) -> Vertex {
    let c = |v: f32| v.clamp(0.0, 1.0);
    [
        pos[0],
        pos[1],
        pos[2],
        uv[0],
        uv[1],
        c(rgba[0]),
        c(rgba[1]),
        c(rgba[2]),
        c(rgba[3]),
    ]
}

/// Two triangles for the four corners `0 1 2 3` (the index order `0 1 2, 2 3 0`).
fn quad(c: [Vertex; 4]) -> [Vertex; 6] {
    [c[0], c[1], c[2], c[2], c[3], c[0]]
}

/// The corners of one point of a batch.
fn point_quad(
    batch: &ParticleBatch,
    p: &zh_client_core::particle_draw::ParticlePoint,
    axes: &CameraAxes,
) -> [Vertex; 6] {
    let theta = f32::from(p.angle) * std::f32::consts::TAU / 256.0;
    let (s, c) = theta.sin_cos();
    let pos = [p.pos.x, p.pos.y, p.pos.z];
    let size = p.size;
    let corners: [[f32; 3]; 4] = if batch.alignment == 0 {
        const LOCS: [[f32; 2]; 4] = [[-0.5, 0.5], [-0.5, -0.5], [0.5, -0.5], [0.5, 0.5]];
        std::array::from_fn(|i| {
            let (x, y) = (LOCS[i][0], LOCS[i][1]);
            let (rx, ry) = ((x * c - y * s) * size, (x * s + y * c) * size);
            std::array::from_fn(|k| pos[k] + axes.right[k] * rx + axes.up[k] * ry)
        })
    } else {
        // `Rotate(-s, c)` of (1, 0) and (0, 1).
        let (xv, yv) = ([c, -s], [s, c]);
        let sum = [xv[0] + yv[0], xv[1] + yv[1]];
        let diff = [xv[0] - yv[0], xv[1] - yv[1]];
        let off: [[f32; 2]; 4] = [sum, diff, [-sum[0], -sum[1]], [-diff[0], -diff[1]]];
        std::array::from_fn(|i| [pos[0] + off[i][0] * size, pos[1] + off[i][1] * size, pos[2]])
    };
    quad(std::array::from_fn(|i| {
        vertex(corners[i], QUAD_UV[i], p.rgba)
    }))
}

/// A ribbon through the points of a streak system: a quad a segment, `size` wide, facing the
/// camera, the colour of the first point zero.
fn streak_quads(batch: &ParticleBatch, axes: &CameraAxes) -> Vec<Vertex> {
    let n = batch.points.len();
    let mut out = Vec::new();
    let colour = |i: usize| {
        if i == 0 {
            [0.0; 4]
        } else {
            batch.points[i].rgba
        }
    };
    for i in 0..n - 1 {
        let (a, b) = (&batch.points[i], &batch.points[i + 1]);
        let pa = [a.pos.x, a.pos.y, a.pos.z];
        let pb = [b.pos.x, b.pos.y, b.pos.z];
        let dir = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
        // The side of the ribbon: across the line, in the camera's view plane.
        let f = axes.forward;
        let cross = [
            dir[1] * f[2] - dir[2] * f[1],
            dir[2] * f[0] - dir[0] * f[2],
            dir[0] * f[1] - dir[1] * f[0],
        ];
        let side = normalized(cross);
        let at = |p: [f32; 3], w: f32, sign: f32| {
            [
                p[0] + side[0] * w * 0.5 * sign,
                p[1] + side[1] * w * 0.5 * sign,
                p[2] + side[2] * w * 0.5 * sign,
            ]
        };
        let (u0, u1) = (i as f32 / (n - 1) as f32, (i + 1) as f32 / (n - 1) as f32);
        out.extend(quad([
            vertex(at(pa, a.size, 1.0), [u0, 0.0], colour(i)),
            vertex(at(pa, a.size, -1.0), [u0, 1.0], colour(i)),
            vertex(at(pb, b.size, -1.0), [u1, 1.0], colour(i + 1)),
            vertex(at(pb, b.size, 1.0), [u1, 0.0], colour(i + 1)),
        ]));
    }
    out
}

fn push_run(mesh: &mut ParticleMesh, blend: ParticleBlend, texture: &str, verts: &[Vertex]) {
    if verts.is_empty() {
        return;
    }
    let first = mesh.vertex_count() as u32;
    for v in verts {
        mesh.vertices.extend_from_slice(v);
    }
    let count = verts.len() as u32;
    if let Some(last) = mesh.runs.last_mut() {
        if last.blend == blend && last.texture == texture && last.first + last.count == first {
            last.count += count;
            return;
        }
    }
    mesh.runs.push(ParticleRun {
        blend,
        texture: texture.to_owned(),
        first,
        count,
    });
}

/// The triangles of `batches` in the reference's draw order (see the module comment).
pub fn build_particle_mesh(batches: &[ParticleBatch], axes: &CameraAxes) -> ParticleMesh {
    let mut mesh = ParticleMesh::default();
    // Translucent billboards wait to be sorted: (depth, quad, blend, texture).
    let mut sorted: Vec<(f32, [Vertex; 6], ParticleBlend, &str)> = Vec::new();
    for batch in batches {
        let Some(blend) = batch.blend else { continue };
        if batch.is_smudge || batch.points.is_empty() {
            continue;
        }
        if batch.is_streak && batch.points.len() >= 2 {
            push_run(&mut mesh, blend, &batch.texture, &streak_quads(batch, axes));
            continue;
        }
        // `dst blend != ZERO` holds for every blend but the alpha test.
        let sort = batch.alignment == 0 && blend != ParticleBlend::AlphaTest;
        for p in &batch.points {
            let q = point_quad(batch, p, axes);
            if sort {
                let depth = dot(axes.forward, [p.pos.x, p.pos.y, p.pos.z]);
                sorted.push((depth, q, blend, &batch.texture));
            } else {
                push_run(&mut mesh, blend, &batch.texture, &q);
            }
        }
    }
    // Back to front: the largest view depth first.
    sorted.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, q, blend, texture) in sorted {
        push_run(&mut mesh, blend, texture, &q);
    }
    mesh
}

/// The shader of the pass: the vertex colour times the texture, per blend. The shroud texture
/// (when bound) dims what stands in shrouded cells: additive and multiplicative particles fade
/// towards nothing, translucent ones by their alpha.
pub const PARTICLE_SHADER: &str = r#"
struct Uniforms { view_proj: mat4x4<f32>, shroud: vec4<f32>, params: vec4<f32> };
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var shroud_tex: texture_2d<f32>;
@group(0) @binding(4) var shroud_samp: sampler;

fn visible_at(world: vec2<f32>) -> f32 {
    if (u.params.x < 0.5) { return 1.0; }
    let uv = world * u.shroud.zw + u.shroud.xy;
    return textureSampleLevel(shroud_tex, shroud_samp, uv, 0.0).r;
}

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) world: vec2<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.uv = v.uv;
    o.color = v.color;
    o.world = v.pos.xy;
    return o;
}

// One, one: the colour carries the fade.
@fragment
fn fs_add(i: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(tex, samp, i.uv);
    return vec4<f32>(t.rgb * i.color.rgb * visible_at(i.world), 1.0);
}

// Source alpha, one minus source alpha.
@fragment
fn fs_alpha(i: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(tex, samp, i.uv);
    return vec4<f32>(t.rgb * i.color.rgb, t.a * i.color.a * visible_at(i.world));
}

// `ALPHATEST_ENABLE` with the alpha reference of 0x60.
@fragment
fn fs_test(i: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(tex, samp, i.uv);
    let vis = visible_at(i.world);
    if (t.a * i.color.a < 0.376 || vis < 0.02) { discard; }
    return vec4<f32>(t.rgb * i.color.rgb * vis, 1.0);
}

// Zero, source colour: the destination times the particle's colour, towards one when shrouded.
@fragment
fn fs_mul(i: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(tex, samp, i.uv);
    return vec4<f32>(mix(vec3<f32>(1.0), t.rgb * i.color.rgb, visible_at(i.world)), 1.0);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use zh_client_core::particle_draw::ParticlePoint;
    use zh_common::math::Coord3D;

    fn axes() -> CameraAxes {
        CameraAxes {
            right: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            forward: [0.0, 1.0, 0.0],
        }
    }

    fn batch(blend: ParticleBlend, alignment: i32, points: Vec<ParticlePoint>) -> ParticleBatch {
        ParticleBatch {
            system: 1,
            shader: 0,
            blend: Some(blend),
            texture: "t.tga".into(),
            alignment,
            is_streak: false,
            is_smudge: false,
            volume_depth: 1,
            points,
        }
    }

    fn point(x: f32, y: f32, z: f32, size: f32, angle: u8) -> ParticlePoint {
        ParticlePoint {
            pos: Coord3D::new(x, y, z),
            size,
            rgba: [1.0, 0.5, 0.25, 1.0],
            angle,
            personality: 0,
        }
    }

    #[test]
    fn camera_axes_follow_the_matrix_rows() {
        let m = [
            [2.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 3.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
        ];
        assert_eq!(CameraAxes::from_view_proj(&m), axes());
    }

    #[test]
    fn a_billboard_is_a_quad_of_edge_size_facing_the_camera() {
        let b = batch(
            ParticleBlend::Alpha,
            0,
            vec![point(10.0, 20.0, 5.0, 4.0, 0)],
        );
        let m = build_particle_mesh(&[b], &axes());
        assert_eq!(m.vertex_count(), 6);
        let v = |i: usize| &m.vertices[i * 9..i * 9 + 9];
        // Corner 0 is (-0.5, 0.5) of the size: left and up, uv (0, 0).
        assert_eq!(v(0)[..5], [8.0, 20.0, 7.0, 0.0, 0.0]);
        // Corner 2 is (0.5, -0.5): right and down, uv (1, 1).
        assert_eq!(v(2)[..5], [12.0, 20.0, 3.0, 1.0, 1.0]);
        assert_eq!(v(0)[5..], [1.0, 0.5, 0.25, 1.0]);
    }

    #[test]
    fn the_angle_byte_turns_the_quad_in_the_view_plane() {
        // 64 of 256 is a quarter turn: corner (-0.5, 0.5) goes to (-0.5, -0.5).
        let b = batch(ParticleBlend::Alpha, 0, vec![point(0.0, 0.0, 0.0, 2.0, 64)]);
        let m = build_particle_mesh(&[b], &axes());
        assert!(
            (m.vertices[0] - -1.0).abs() < 1e-5,
            "{:?}",
            &m.vertices[..3]
        );
        assert!((m.vertices[2] - -1.0).abs() < 1e-5);
    }

    #[test]
    fn a_ground_aligned_quad_is_flat_and_twice_the_edge() {
        let b = batch(
            ParticleBlend::Additive,
            1,
            vec![point(0.0, 0.0, 3.0, 2.0, 0)],
        );
        let m = build_particle_mesh(&[b], &axes());
        for i in 0..6 {
            assert_eq!(m.vertices[i * 9 + 2], 3.0);
        }
        // Corner 0 is X + Y = (1, 1) times the size.
        assert_eq!(m.vertices[..2], [2.0, 2.0]);
        // Corner 1 is X - Y = (1, -1): an edge of 2 * size from corner 0.
        assert_eq!(m.vertices[9..11], [2.0, -2.0]);
    }

    #[test]
    fn translucent_billboards_sort_back_to_front_and_the_rest_keep_system_order() {
        let near = point(0.0, 10.0, 0.0, 1.0, 0);
        let far = point(0.0, 90.0, 0.0, 1.0, 0);
        let a = batch(ParticleBlend::Alpha, 0, vec![near, far]);
        let test = batch(ParticleBlend::AlphaTest, 0, vec![near]);
        let m = build_particle_mesh(&[a, test], &axes());
        // The alpha-tested quad comes first although its system is second; then the far
        // alpha quad, then the near one.
        assert_eq!(m.runs[0].blend, ParticleBlend::AlphaTest);
        assert_eq!(m.runs.len(), 2, "the two alpha quads share a run");
        assert_eq!(m.vertices[m.runs[1].first as usize * 9 + 1], 90.0);
        assert_eq!(m.vertices[(m.runs[1].first as usize + 6) * 9 + 1], 10.0);
    }

    #[test]
    fn a_streak_is_a_ribbon_with_its_first_colour_zeroed() {
        let mut b = batch(
            ParticleBlend::Additive,
            0,
            vec![
                point(0.0, 0.0, 0.0, 2.0, 0),
                point(10.0, 0.0, 0.0, 2.0, 0),
                point(20.0, 0.0, 0.0, 2.0, 0),
            ],
        );
        b.is_streak = true;
        let m = build_particle_mesh(&[b], &axes());
        // Two segments, two triangles each.
        assert_eq!(m.vertex_count(), 12);
        assert_eq!(m.vertices[5..9], [0.0; 4], "the trailing end is black");
        assert_eq!(m.vertices[2 * 9 + 5..2 * 9 + 9], [1.0, 0.5, 0.25, 1.0]);
        // The ribbon is 2 wide across the line (in the view plane of the camera).
        let width =
            (m.vertices[1] - m.vertices[9 + 1]).abs() + (m.vertices[2] - m.vertices[9 + 2]).abs();
        assert!((width - 2.0).abs() < 1e-5, "{width}");
    }

    #[test]
    fn invalid_shaders_and_smudges_draw_nothing() {
        let mut b = batch(ParticleBlend::Alpha, 0, vec![point(0.0, 0.0, 0.0, 1.0, 0)]);
        b.blend = None;
        let mut s = batch(ParticleBlend::Alpha, 0, vec![point(0.0, 0.0, 0.0, 1.0, 0)]);
        s.is_smudge = true;
        assert_eq!(build_particle_mesh(&[b, s], &axes()).vertex_count(), 0);
    }
}
