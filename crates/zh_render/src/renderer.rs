//! The offscreen device and its pipelines: terrain (base and blend layers from the atlas, lit by
//! the baked vertex colour), plain boxes, and textured models in four blend modes.

use std::collections::BTreeMap;
use std::sync::mpsc;

use wgpu::util::DeviceExt;
use zh_client_core::house_color::is_house_color_texture;
use zh_client_core::mesh_prep::shader;
use zh_client_core::model_scene::ObjectDraw;
use zh_client_core::particle_draw::{ParticleBatch, ParticleBlend};
use zh_client_core::terrain_mesh::TerrainMesh;

/// A stand-in for the time-of-day object lighting (`TerrainObjectsLighting` of `GlobalData`): one
/// sun and an ambient term, applied to the vertex normals.
const MODEL_SHADER: &str = r#"
// `shroud` is the uv offset (xy) and scale (zw) of a world position, `params.x` is 1 when a shroud
// texture is bound, `params.y` the fogged light fraction. The rest is the terrain's (`noise`: the
// cloud's uv offset, then 1 when the light map and the clouds are on).
struct Uniforms {
    view_proj: mat4x4<f32>, shroud: vec4<f32>, params: vec4<f32>, shadow: vec4<f32>,
    noise: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var shroud_tex: texture_2d<f32>;
@group(0) @binding(4) var shroud_samp: sampler;
@group(0) @binding(5) var light_map: texture_2d<f32>;
@group(0) @binding(6) var light_samp: sampler;
@group(0) @binding(7) var cloud_map: texture_2d<f32>;
@group(0) @binding(8) var cloud_samp: sampler;

// `roadnoise2.pso` (`RoadShaderPixelShader`): a road is its texture times its vertex colour times
// the cloud map times the light map, both mapped over the world as on the terrain.
fn noise_at(world: vec2<f32>) -> vec3<f32> {
    let uv = world * (1.0 / 315.0);
    var c = vec3<f32>(1.0);
    if (u.noise.z > 0.5) { c = c * textureSampleLevel(light_map, light_samp, uv, 0.0).rgb; }
    if (u.noise.w > 0.5) {
        c = c * textureSampleLevel(cloud_map, cloud_samp, uv + u.noise.xy, 0.0).rgb;
    }
    return c;
}

// `flags.z` 2: unlit, with the terrain's light and cloud maps (a road).
fn road_noise(i_world: vec2<f32>, flag: f32) -> vec3<f32> {
    if (flag > 1.5) { return noise_at(i_world); }
    return vec3<f32>(1.0);
}

// `ShroudTextureShader::set`: the world position through the shroud's texture transform, sampled
// bilinearly and clamped.
fn shroud_at(world: vec2<f32>) -> vec3<f32> {
    if (u.params.x < 0.5) { return vec3<f32>(1.0); }
    let uv = world * u.shroud.zw + u.shroud.xy;
    return textureSampleLevel(shroud_tex, shroud_samp, uv, 0.0).rgb;
}

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec4<f32>,
    // Shrouded (1 or 0), light scale, lit by the sun (1, or 0 unlit, or 2 unlit with the
    // terrain's light and cloud maps).
    @location(4) flags: vec3<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) light: f32,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
    @location(3) world: vec2<f32>,
    @location(4) flags: vec3<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    let sun = normalize(vec3<f32>(-0.4, -0.5, 0.75));
    let sunlit = min(0.55 + 0.6 * abs(dot(normalize(v.normal), sun)), 1.15);
    o.light = select(1.0, sunlit, v.flags.z > 0.5 && v.flags.z < 1.5) * v.flags.y;
    o.uv = v.uv;
    o.color = v.color;
    o.world = v.pos.xy;
    o.flags = v.flags;
    return o;
}

@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(tex, samp, i.uv);
    let sh = mix(vec3<f32>(1.0), shroud_at(i.world), i.flags.x) * road_noise(i.world, i.flags.z);
    return vec4<f32>(t.rgb * i.color.rgb * i.light * sh, t.a * i.color.a);
}

// `ALPHATEST_ENABLE` with the reference's alpha reference of 0x60.
@fragment
fn fs_test(i: VsOut) -> @location(0) vec4<f32> {
    let t = textureSample(tex, samp, i.uv);
    if (t.a < 0.376) { discard; }
    let sh = mix(vec3<f32>(1.0), shroud_at(i.world), i.flags.x);
    return vec4<f32>(t.rgb * i.color.rgb * i.light * sh, 1.0);
}
"#;

/// How a model batch blends (`ShaderClass` source and destination blend, alpha test).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Blend {
    Opaque,
    AlphaTest,
    Alpha,
    Additive,
    /// Destination times source colour (`_PresetMultiplicativeShader`: the shadow decals).
    Multiplicative,
    /// By the destination alpha (`DESTALPHA`, `INVDESTALPHA`): a lake with the soft shore edge.
    DestAlpha,
    /// `DESTALPHA`, `ONE`: additive water with the soft shore edge.
    DestAlphaAdditive,
}

impl Blend {
    /// Which blend `ShaderClass::Get_Bits` asks for.
    pub fn of_shader(bits: u32) -> Blend {
        let (src, dst) = (shader::src_blend(bits), shader::dst_blend(bits));
        if bits & zh_client_core::water::DEST_ALPHA_BIT != 0 {
            return if dst == 1 {
                Blend::DestAlphaAdditive
            } else {
                Blend::DestAlpha
            };
        }
        match (src, dst) {
            (_, 0) if shader::alpha_test(bits) => Blend::AlphaTest,
            (_, 0) => Blend::Opaque,
            (_, 1) => Blend::Additive,
            (0, 2) => Blend::Multiplicative,
            _ => Blend::Alpha,
        }
    }
}

/// A texture of a model: its lower-case name and, for `ZHC` textures, the house colour made it.
pub type TextureKey = (String, i32);

/// The key a group's texture is found under.
pub fn texture_key(name: &str, house_color: i32) -> TextureKey {
    (
        name.to_owned(),
        if is_house_color_texture(name) {
            house_color
        } else {
            0
        },
    )
}

use crate::atlas::Image;
use crate::exec::block_on;
use crate::overlay::{OverlayPipeline, OverlayQuad, OverlayTexture};
use crate::particles::{build_particle_mesh, CameraAxes, PARTICLE_SHADER, PARTICLE_VERTEX_FLOATS};

const TERRAIN_SHADER: &str = r#"
// `noise` is the cloud's uv offset (xy), then 1 when the light map (z) and the clouds (w) are on.
struct Uniforms {
    view_proj: mat4x4<f32>, shroud: vec4<f32>, params: vec4<f32>, shadow: vec4<f32>,
    noise: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
@group(0) @binding(3) var shroud_tex: texture_2d<f32>;
@group(0) @binding(4) var shroud_samp: sampler;
@group(0) @binding(5) var light_map: texture_2d<f32>;
@group(0) @binding(6) var light_samp: sampler;
@group(0) @binding(7) var cloud_map: texture_2d<f32>;
@group(0) @binding(8) var cloud_samp: sampler;

// `terrainnoise2.nvp`: the cloud map and the light map multiplied over the lit terrain, both
// mapped by world x and y over 315 units (`STRETCH_FACTOR`, the camera-space position through
// the inverse view), the cloud moved by its offset.
fn noise_at(world: vec2<f32>) -> vec3<f32> {
    let uv = world * (1.0 / 315.0);
    var c = vec3<f32>(1.0);
    if (u.noise.z > 0.5) { c = c * textureSampleLevel(light_map, light_samp, uv, 0.0).rgb; }
    if (u.noise.w > 0.5) {
        c = c * textureSampleLevel(cloud_map, cloud_samp, uv + u.noise.xy, 0.0).rgb;
    }
    return c;
}

fn shroud_at(world: vec2<f32>) -> vec3<f32> {
    if (u.params.x < 0.5) { return vec3<f32>(1.0); }
    let uv = world * u.shroud.zw + u.shroud.xy;
    return textureSampleLevel(shroud_tex, shroud_samp, uv, 0.0).rgb;
}

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) diffuse: u32,
    @location(2) uv1: vec2<f32>,
    @location(3) uv2: vec2<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) light: vec3<f32>,
    @location(1) weight: f32,
    @location(2) uv1: vec2<f32>,
    @location(3) uv2: vec2<f32>,
    @location(4) world: vec2<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.world = v.pos.xy;
    // The reference packs 0xAARRGGBB: the lighting in the colour, the blend weight in alpha.
    let b = f32(v.diffuse & 255u) / 255.0;
    let g = f32((v.diffuse >> 8u) & 255u) / 255.0;
    let r = f32((v.diffuse >> 16u) & 255u) / 255.0;
    o.light = vec3<f32>(r, g, b);
    o.weight = f32((v.diffuse >> 24u) & 255u) / 255.0;
    o.uv1 = v.uv1;
    o.uv2 = v.uv2;
    return o;
}

@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
    let base = textureSampleLevel(atlas, samp, i.uv1, 0.0).rgb;
    let blend = textureSampleLevel(atlas, samp, i.uv2, 0.0).rgb;
    return vec4<f32>(mix(base, blend, i.weight) * i.light * noise_at(i.world) * shroud_at(i.world), 1.0);
}

// The extra-blend pass (`renderExtraBlendTiles`): the third tile of a three-way blend over the
// finished terrain, its vertex alpha the weight.
@fragment
fn fs_extra(i: VsOut) -> @location(0) vec4<f32> {
    let base = textureSampleLevel(atlas, samp, i.uv1, 0.0).rgb;
    return vec4<f32>(base * i.light * noise_at(i.world) * shroud_at(i.world), i.weight);
}
"#;

const BOX_SHADER: &str = r#"
struct Uniforms { view_proj: mat4x4<f32> };
@group(0) @binding(0) var<uniform> u: Uniforms;
struct VsIn { @location(0) pos: vec3<f32>, @location(1) color: vec4<f32> };
struct VsOut { @builtin(position) clip: vec4<f32>, @location(0) color: vec4<f32> };
@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
    o.color = v.color;
    return o;
}
@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> { return i.color; }
// The shoreline tiles: `t` (alpha) through `m_destAlphaTexture`, clamped to 0 and the minimum
// opacity (red); only the alpha is written.
@fragment
fn fs_shore(i: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, clamp(i.color.w, 0.0, i.color.x));
}
"#;

/// The volume shadows' two passes. The volumes are drawn without colour: where a ray from the eye
/// enters a volume in front of the scene the stencil goes up, where it leaves one it goes down
/// (`renderShadows`: `STENCILPASS` increment for one face side, decrement for the other, z-pass). A
/// full-screen quad then multiplies what is left with a nonzero stencil by the shadow colour
/// (`renderStencilShadows`: `SRCBLEND = DESTCOLOR`, `DESTBLEND = ZERO`, `STENCILFUNC` on the count).
const VOLUME_SHADER: &str = r#"
struct Uniforms { view_proj: mat4x4<f32>, shroud: vec4<f32>, params: vec4<f32>, shadow: vec4<f32> };
@group(0) @binding(0) var<uniform> u: Uniforms;
@vertex
fn vs_volume(@location(0) pos: vec3<f32>) -> @builtin(position) vec4<f32> {
    return u.view_proj * vec4<f32>(pos, 1.0);
}
@fragment
fn fs_volume() -> @location(0) vec4<f32> { return vec4<f32>(0.0); }
@vertex
fn vs_quad(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    // One triangle covering the screen.
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}
@fragment
fn fs_quad() -> @location(0) vec4<f32> { return vec4<f32>(u.shadow.rgb, 1.0); }
"#;

/// A plain coloured box standing for an object: `center` is the middle of the base, `size` the
/// extents along x, y and z, `yaw` the turn about z in radians.
#[derive(Clone, Copy, Debug)]
pub struct BoxInstance {
    pub center: [f32; 3],
    pub size: [f32; 3],
    pub yaw: f32,
    pub color: [f32; 3],
}

/// What one frame shows.
pub struct Scene<'a> {
    pub mesh: &'a TerrainMesh,
    pub atlas: &'a Image,
    pub boxes: &'a [BoxInstance],
    /// Models already posed in world space, with the texture images they name (by
    /// [`texture_key`]). A group without an image is drawn white.
    pub objects: &'a [ObjectDraw],
    pub textures: &'a BTreeMap<TextureKey, Image>,
    /// Row-major world-to-clip matrix (see [`crate::view_projection`]).
    pub view_proj: [[f32; 4]; 4],
    pub width: u32,
    pub height: u32,
    pub clear: [f64; 3],
}

/// The shroud texture of the local player as `W3DShroud` leaves it, with the transform
/// `ShroudTextureShader::set` builds (`uv = world xy * scale + offset`).
pub struct ShroudImage<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
    pub offset: [f32; 2],
    pub scale: [f32; 2],
}

/// What a frame may add to a [`Scene`].
pub struct Extras<'a> {
    pub shroud: Option<ShroudImage<'a>>,
    /// The fraction of its light a fogged ghost gets (`m_fogAlpha / m_clearAlpha`).
    pub fog_light: f32,
    /// The particle systems' batches (`zh_client_core::particle_draw::gather_batches`), drawn
    /// after everything else. Their textures come from the scene's texture map under
    /// `texture_key(<lower-case file name>, 0)`; a batch without an image is drawn white.
    pub particles: &'a [ParticleBatch],
    /// The 2D layer over the frame (health bars, the drag box, the control bar), drawn last.
    pub overlay: &'a [OverlayQuad],
    /// The textures of the overlay's quads.
    pub overlay_textures: &'a [OverlayTexture<'a>],
    /// The shadow volumes of the models that cast them (`zh_client_core::shadow_volume`): world
    /// space triangles, three vertices each, open at both ends.
    pub shadow_volumes: &'a [[f32; 3]],
    /// What the shadow multiplies the scene by (`W3DShadowManager::m_shadowColor`, `0x7fa0a0a0`).
    pub shadow_color: [f32; 3],
    /// The light map multiplied over the terrain, by its name in the scene's textures
    /// (`texture_key(name, 0)`); none, or a name with no image, leaves the terrain as it is.
    pub light_map: Option<&'a str>,
    /// The cloud map multiplied over the terrain, the same way.
    pub cloud_map: Option<&'a str>,
    /// The cloud map's uv offset (`zh_client_core::frame_scene::cloud_offset`).
    pub cloud_offset: [f32; 2],
    /// The shoreline tiles' triangles, `[x, y, z, t]` a vertex: they write the destination alpha
    /// a soft-edged lake blends by (`renderShoreLinesSorted`).
    pub shoreline: &'a [[f32; 4]],
    /// `TransparentWaterMinOpacity`, the alpha the clear leaves (`WW3D::Begin_Render`); `None`
    /// without a soft water edge (opaque).
    pub water_min_opacity: Option<f32>,
}

/// `m_shadowColor` as the reference initialises it: `0xa0` a channel.
pub const DEFAULT_SHADOW_COLOR: [f32; 3] = [160.0 / 255.0; 3];

impl Default for Extras<'_> {
    fn default() -> Self {
        Self {
            shroud: None,
            fog_light: 127.0 / 255.0,
            particles: &[],
            overlay: &[],
            overlay_textures: &[],
            shadow_volumes: &[],
            shadow_color: DEFAULT_SHADOW_COLOR,
            light_map: None,
            cloud_map: None,
            cloud_offset: [0.0; 2],
            shoreline: &[],
            water_min_opacity: None,
        }
    }
}

/// A device without a surface.
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    terrain: wgpu::RenderPipeline,
    /// The extra-blend cells, alpha blended over the terrain.
    terrain_extra: wgpu::RenderPipeline,
    shoreline: wgpu::RenderPipeline,
    boxes: wgpu::RenderPipeline,
    /// Shadow volumes into the stencil, then the full-screen darkening where it counts.
    volume: wgpu::RenderPipeline,
    shade: wgpu::RenderPipeline,
    models: BTreeMap<Blend, wgpu::RenderPipeline>,
    /// The particle pipelines by [`particle_slot`].
    particles: Vec<wgpu::RenderPipeline>,
    terrain_layout: wgpu::BindGroupLayout,
    box_layout: wgpu::BindGroupLayout,
    overlay: OverlayPipeline,
    /// The colour target's format the pipelines were built for.
    format: wgpu::TextureFormat,
    /// The adapter's name, for logs.
    pub adapter_name: String,
    /// What one frame has in common with the next: the terrain's buffers and atlas, and the model
    /// textures, uploaded once.
    cache: std::sync::Mutex<FrameCache>, // determinism-ok: presentation cache of GPU uploads
}

/// A cheap fingerprint of a byte slice: where it lives, its length and 256 bytes spread over it.
/// Enough to tell one map's terrain or one texture from another's across a renderer's life.
fn fingerprint(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ bytes.as_ptr() as u64 ^ ((bytes.len() as u64) << 32);
    let step = (bytes.len() / 256).max(1);
    for b in bytes.iter().step_by(step) {
        h = (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// A fingerprint of a mesh's vertices: where they live, how many, and 256 of them spread out.
fn mesh_fingerprint(v: &[zh_client_core::terrain_mesh::Vertex]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ v.as_ptr() as u64 ^ ((v.len() as u64) << 32);
    for p in v.iter().step_by((v.len() / 256).max(1)) {
        for bits in [p.x.to_bits(), p.y.to_bits(), p.z.to_bits(), p.diffuse] {
            h = (h ^ u64::from(bits)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// The terrain as the GPU holds it.
#[derive(Clone)]
struct TerrainGpu {
    key: (u64, u64, usize, usize),
    atlas_view: wgpu::TextureView,
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    index_count: u32,
    extra: Option<(wgpu::Buffer, wgpu::Buffer, u32)>,
}

/// One uploaded texture and the fingerprint of the image it came from.
#[derive(Clone)]
struct TextureGpu {
    key: (u64, u32, u32),
    view: wgpu::TextureView,
}

#[derive(Default)]
struct FrameCache {
    terrain: Option<TerrainGpu>,
    textures: BTreeMap<TextureKey, TextureGpu>,
    white: Option<wgpu::TextureView>,
}

const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// With a stencil aspect: the volume shadows count in it (`W3DVolumetricShadowManager`).
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;

/// The index of a particle blend in `Renderer::particles`.
fn particle_slot(b: ParticleBlend) -> usize {
    match b {
        ParticleBlend::Additive => 0,
        ParticleBlend::Alpha => 1,
        ParticleBlend::AlphaTest => 2,
        ParticleBlend::Multiply => 3,
    }
}

/// Whether a world-space triangle winds clockwise on screen (`D3DCULL_CW`, the back face of a
/// W3D mesh). A triangle with a corner behind the eye is kept.
fn back_facing(view_proj: &[[f32; 4]; 4], tri: [[f32; 3]; 3]) -> bool {
    let mut ndc = [[0.0f32; 2]; 3];
    for (k, p) in tri.iter().enumerate() {
        let c = |r: usize| {
            view_proj[r][0] * p[0] + view_proj[r][1] * p[1] + view_proj[r][2] * p[2] + view_proj[r][3]
        };
        let w = c(3);
        if w <= 0.0 {
            return false;
        }
        ndc[k] = [c(0) / w, c(1) / w];
    }
    // Counter-clockwise with y up is positive; clockwise on screen is negative.
    let cross = (ndc[1][0] - ndc[0][0]) * (ndc[2][1] - ndc[0][1])
        - (ndc[2][0] - ndc[0][0]) * (ndc[1][1] - ndc[0][1]);
    cross < 0.0
}

fn f32s(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn matrix_bytes(m: &[[f32; 4]; 4]) -> Vec<u8> {
    // WGSL matrices are column-major.
    let mut v = Vec::with_capacity(16);
    for c in 0..4 {
        for r in 0..4 {
            v.push(m[r][c]);
        }
    }
    f32s(&v)
}

/// The 12 triangles of a box as `(position, colour)` vertices with a fixed shade a face.
fn box_vertices(b: &BoxInstance) -> (Vec<f32>, Vec<u32>) {
    let (s, c) = b.yaw.sin_cos();
    let (hx, hy) = (b.size[0] / 2.0, b.size[1] / 2.0);
    let corner = |dx: f32, dy: f32, z: f32| {
        let (x, y) = (dx * hx, dy * hy);
        [
            b.center[0] + x * c - y * s,
            b.center[1] + x * s + y * c,
            b.center[2] + z * b.size[2],
        ]
    };
    // (corners of a face, shade)
    let faces: [([(f32, f32, f32); 4], f32); 6] = [
        (
            [(-1., -1., 1.), (1., -1., 1.), (1., 1., 1.), (-1., 1., 1.)],
            1.0,
        ),
        (
            [(-1., -1., 0.), (-1., 1., 0.), (1., 1., 0.), (1., -1., 0.)],
            0.4,
        ),
        (
            [(-1., -1., 0.), (1., -1., 0.), (1., -1., 1.), (-1., -1., 1.)],
            0.8,
        ),
        (
            [(1., -1., 0.), (1., 1., 0.), (1., 1., 1.), (1., -1., 1.)],
            0.65,
        ),
        (
            [(1., 1., 0.), (-1., 1., 0.), (-1., 1., 1.), (1., 1., 1.)],
            0.8,
        ),
        (
            [(-1., 1., 0.), (-1., -1., 0.), (-1., -1., 1.), (-1., 1., 1.)],
            0.55,
        ),
    ];
    let mut verts = Vec::new();
    let mut idx = Vec::new();
    for (corners, shade) in faces {
        let base = (verts.len() / 7) as u32;
        for (dx, dy, z) in corners {
            let p = corner(dx, dy, z);
            verts.extend_from_slice(&[
                p[0],
                p[1],
                p[2],
                b.color[0] * shade,
                b.color[1] * shade,
                b.color[2] * shade,
                1.0,
            ]);
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (verts, idx)
}

impl Renderer {
    /// A device on the default adapter, or `None` when the machine has no usable GPU adapter.
    pub fn new() -> Option<Renderer> {
        // Only the Metal backend is built (macOS first; Windows and Linux are a deferred
        // extension, OPEN_DECISIONS.md item 12). Elsewhere wgpu has no backend and panics in
        // `Instance::new`, so there is no adapter to ask for.
        if !cfg!(target_vendor = "apple") {
            return None;
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .ok()?;
        let adapter_name = adapter.get_info().name;
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
        Some(Self::with_device(device, queue, adapter_name, COLOR_FORMAT))
    }

    /// A renderer on a device the caller made (the one a window's surface was made for), with
    /// pipelines that draw into `format`.
    pub(crate) fn with_device(
        device: wgpu::Device,
        queue: wgpu::Queue,
        adapter_name: String,
        format: wgpu::TextureFormat,
    ) -> Renderer {
        let uniform_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let terrain_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("terrain"),
            entries: &[
                uniform_entry,
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                // The shroud texture and its clamping sampler.
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                // The light map and the cloud map, each with its repeating sampler.
                texture_entry(5),
                sampler_entry(6),
                texture_entry(7),
                sampler_entry(8),
            ],
        });
        let box_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("boxes"),
            entries: &[uniform_entry],
        });

        let make = |label: &str,
                    source: &str,
                    layout: &wgpu::BindGroupLayout,
                    stride: u64,
                    attrs: &[wgpu::VertexAttribute],
                    fs: &str,
                    blend: Option<wgpu::BlendState>,
                    depth_write: bool,
                    compare: wgpu::CompareFunction,
                    mask: wgpu::ColorWrites| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: stride,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: attrs,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: mask,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(compare),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let terrain = make(
            "terrain",
            TERRAIN_SHADER,
            &terrain_layout,
            32,
            &wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32, 2 => Float32x2, 3 => Float32x2],
            "fs_main",
            None,
            true,
            wgpu::CompareFunction::Less,
            wgpu::ColorWrites::COLOR,
        );
        let terrain_extra = make(
            "terrain extra blend",
            TERRAIN_SHADER,
            &terrain_layout,
            32,
            &wgpu::vertex_attr_array![0 => Float32x3, 1 => Uint32, 2 => Float32x2, 3 => Float32x2],
            "fs_extra",
            Some(wgpu::BlendState::ALPHA_BLENDING),
            false,
            wgpu::CompareFunction::LessEqual,
            wgpu::ColorWrites::COLOR,
        );
        let boxes = make(
            "boxes",
            BOX_SHADER,
            &box_layout,
            28,
            &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
            "fs_main",
            None,
            true,
            wgpu::CompareFunction::Less,
            wgpu::ColorWrites::COLOR,
        );
        let model_attrs = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4, 4 => Float32x3
        ];
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };
        let multiplicative = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::Src,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };
        let dest_alpha = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::DstAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusDstAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };
        let dest_alpha_additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::DstAlpha,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };
        // `renderShoreLinesSorted`: the alpha only, at the terrain's depth, not written.
        let shoreline = make(
            "shoreline",
            BOX_SHADER,
            &box_layout,
            28,
            &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
            "fs_shore",
            None,
            false,
            wgpu::CompareFunction::LessEqual,
            wgpu::ColorWrites::ALPHA,
        );
        let mut models = BTreeMap::new();
        for (blend, fs, state, write) in [
            (Blend::Opaque, "fs_main", None, true),
            (Blend::AlphaTest, "fs_test", None, true),
            (
                Blend::Alpha,
                "fs_main",
                Some(wgpu::BlendState::ALPHA_BLENDING),
                false,
            ),
            (Blend::Additive, "fs_main", Some(additive), false),
            (Blend::DestAlpha, "fs_main", Some(dest_alpha), false),
            (Blend::DestAlphaAdditive, "fs_main", Some(dest_alpha_additive), false),
            (
                Blend::Multiplicative,
                "fs_main",
                Some(multiplicative),
                false,
            ),
        ] {
            models.insert(
                blend,
                make(
                    "models",
                    MODEL_SHADER,
                    &terrain_layout,
                    60,
                    &model_attrs,
                    fs,
                    state,
                    write,
                    wgpu::CompareFunction::LessEqual,
                    wgpu::ColorWrites::COLOR,
                ),
            );
        }
        // `_PresetAdditiveSpriteShader` (one, one), `_PresetAlphaSpriteShader`,
        // `_PresetATestSpriteShader` (depth written) and `_PresetMultiplicativeSpriteShader`.
        let one_one = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::OVER,
        };
        let particle_attrs =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32x4];
        let particles = [
            ("fs_add", Some(one_one), false),
            ("fs_alpha", Some(wgpu::BlendState::ALPHA_BLENDING), false),
            ("fs_test", None, true),
            ("fs_mul", Some(multiplicative), false),
        ]
        .into_iter()
        .map(|(fs, state, write)| {
            make(
                "particles",
                PARTICLE_SHADER,
                &terrain_layout,
                (PARTICLE_VERTEX_FLOATS * 4) as u64,
                &particle_attrs,
                fs,
                state,
                write,
                wgpu::CompareFunction::LessEqual,
                wgpu::ColorWrites::COLOR,
            )
        })
        .collect();
        let volume_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("volume shadows"),
            source: wgpu::ShaderSource::Wgsl(VOLUME_SHADER.into()),
        });
        let volume_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("volume shadows"),
            bind_group_layouts: &[Some(&box_layout)],
            immediate_size: 0,
        });
        let face = |op: wgpu::StencilOperation| wgpu::StencilFaceState {
            compare: wgpu::CompareFunction::Always,
            fail_op: wgpu::StencilOperation::Keep,
            depth_fail_op: wgpu::StencilOperation::Keep,
            pass_op: op,
        };
        let volume = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("volume shadows"),
            layout: Some(&volume_layout),
            vertex: wgpu::VertexState {
                module: &volume_module,
                entry_point: Some("vs_volume"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &volume_module,
                entry_point: Some("fs_volume"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::empty(),
                })],
            }),
            // Both face sides, one counting up and the other down (wrapping, so the winding of
            // the volume does not matter: a shadowed pixel is a nonzero count either way).
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState {
                    front: face(wgpu::StencilOperation::IncrementWrap),
                    back: face(wgpu::StencilOperation::DecrementWrap),
                    read_mask: 0xff,
                    write_mask: 0xff,
                },
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let keep_if_counted = wgpu::StencilFaceState {
            compare: wgpu::CompareFunction::NotEqual,
            fail_op: wgpu::StencilOperation::Keep,
            depth_fail_op: wgpu::StencilOperation::Keep,
            pass_op: wgpu::StencilOperation::Keep,
        };
        let shade = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("volume shadow fill"),
            layout: Some(&volume_layout),
            vertex: wgpu::VertexState {
                module: &volume_module,
                entry_point: Some("vs_quad"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &volume_module,
                entry_point: Some("fs_quad"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(multiplicative),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState {
                    front: keep_if_counted,
                    back: keep_if_counted,
                    read_mask: 0xff,
                    write_mask: 0,
                },
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let overlay = OverlayPipeline::new(&device, format);
        Renderer {
            cache: Default::default(),
            device,
            queue,
            terrain,
            terrain_extra,
            shoreline,
            boxes,
            volume,
            shade,
            models,
            particles,
            terrain_layout,
            box_layout,
            overlay,
            format,
            adapter_name,
        }
    }

    pub(crate) fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub(crate) fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    fn buffer(&self, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: if bytes.is_empty() { &[0u8; 4] } else { bytes },
                usage,
            })
    }

    /// The terrain's buffers and atlas, uploaded when the map changes and kept for the frames
    /// after it (the mesh does not change while a map plays).
    fn terrain_gpu(&self, scene: &Scene) -> TerrainGpu {
        let key = (
            fingerprint(&scene.atlas.rgba),
            mesh_fingerprint(&scene.mesh.vertices),
            scene.mesh.vertices.len(),
            scene.mesh.extra.len(),
        );
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = cache.terrain.as_ref().filter(|t| t.key == key) {
            return t.clone();
        }
        // `TerrainTextureClass` is `WW3D_FORMAT_A1R5G5B5`: `update` keeps the top five bits of
        // each channel (`pBGR[2]>>3`), and the hardware reads five bits `v` back as `v / 31`.
        let atlas_rgba: Vec<u8> = scene
            .atlas
            .rgba
            .chunks_exact(4)
            .flat_map(|p| {
                let five = |c: u8| (((c >> 3) as u32 * 255 + 15) / 31) as u8;
                [five(p[0]), five(p[1]), five(p[2]), p[3]]
            })
            .collect();
        let atlas = self.device.create_texture_with_data(
            &self.queue,
            &wgpu::TextureDescriptor {
                label: Some("atlas"),
                size: wgpu::Extent3d {
                    width: scene.atlas.width,
                    height: scene.atlas.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &atlas_rgba,
        );
        // Terrain geometry: 32 byte vertices (position, 0xAARRGGBB, two texture coordinates).
        let mut vbytes = Vec::with_capacity(scene.mesh.vertices.len() * 32);
        for v in &scene.mesh.vertices {
            vbytes.extend_from_slice(&f32s(&[v.x, v.y, v.z]));
            vbytes.extend_from_slice(&v.diffuse.to_le_bytes());
            vbytes.extend_from_slice(&f32s(&[v.u1, v.v1, v.u2, v.v2]));
        }
        let indices = scene.mesh.indices();
        let vb = self.buffer(&vbytes, wgpu::BufferUsages::VERTEX);
        let ib = self.buffer(
            &indices.iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<u8>>(),
            wgpu::BufferUsages::INDEX,
        );
        // The extra-blend cells (three-way blends): the same 32 byte vertices.
        let extra_indices = zh_client_core::terrain_mesh::extra_indices(&scene.mesh.extra);
        let extra = (!extra_indices.is_empty()).then(|| {
            let mut bytes = Vec::with_capacity(scene.mesh.extra.len() * 4 * 32);
            for v in scene.mesh.extra.iter().flat_map(|c| &c.vertices) {
                bytes.extend_from_slice(&f32s(&[v.x, v.y, v.z]));
                bytes.extend_from_slice(&v.diffuse.to_le_bytes());
                bytes.extend_from_slice(&f32s(&[v.u1, v.v1, v.u2, v.v2]));
            }
            (
                self.buffer(&bytes, wgpu::BufferUsages::VERTEX),
                self.buffer(
                    &extra_indices
                        .iter()
                        .flat_map(|i| i.to_le_bytes())
                        .collect::<Vec<u8>>(),
                    wgpu::BufferUsages::INDEX,
                ),
                extra_indices.len() as u32,
            )
        });
        let t = TerrainGpu {
            key,
            atlas_view: atlas.create_view(&Default::default()),
            vb,
            ib,
            index_count: indices.len() as u32,
            extra,
        };
        cache.terrain = Some(t.clone());
        t
    }

    /// The view of the texture for `image` under `key` (`None`: the white one), uploaded the
    /// first time and kept while the image is the same.
    fn texture_view(&self, key: Option<&TextureKey>, image: Option<&Image>) -> wgpu::TextureView {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let upload = |image: &Image| {
            self.device
                .create_texture_with_data(
                    &self.queue,
                    &wgpu::TextureDescriptor {
                        label: Some("model texture"),
                        size: wgpu::Extent3d {
                            width: image.width,
                            height: image.height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    },
                    wgpu::util::TextureDataOrder::LayerMajor,
                    &image.rgba,
                )
                .create_view(&Default::default())
        };
        match (key, image) {
            (Some(k), Some(image)) => {
                let fp = (fingerprint(&image.rgba), image.width, image.height);
                if let Some(t) = cache.textures.get(k).filter(|t| t.key == fp) {
                    return t.view.clone();
                }
                let view = upload(image);
                cache.textures.insert(k.clone(), TextureGpu { key: fp, view: view.clone() });
                view
            }
            _ => cache
                .white
                .get_or_insert_with(|| {
                    upload(&Image {
                        width: 1,
                        height: 1,
                        rgba: vec![255; 4],
                    })
                })
                .clone(),
        }
    }

    /// Renders `scene` and returns `width * height * 4` RGBA bytes, top row first.
    pub fn render(&self, scene: &Scene) -> Vec<u8> {
        self.render_with(scene, &Extras::default())
    }

    /// [`render`](Self::render) with the shroud of the local player.
    pub fn render_with(&self, scene: &Scene, extras: &Extras) -> Vec<u8> {
        self.render_inner(scene, extras, None)
    }

    /// Draws `scene` straight into `target` (a window surface's texture view, in this renderer's
    /// colour format and `scene.width` by `scene.height`) and submits: no read back.
    pub(crate) fn render_to_view(
        &self,
        scene: &Scene,
        extras: &Extras,
        target: &wgpu::TextureView,
    ) {
        self.render_inner(scene, extras, Some(target));
    }

    /// Both paths: into a texture of its own, read back as RGBA, when `target` is `None`.
    fn render_inner(
        &self,
        scene: &Scene,
        extras: &Extras,
        target: Option<&wgpu::TextureView>,
    ) -> Vec<u8> {
        let mut _p = zh_client_core::prof::scope("  r.targets+atlas+shroud upload");
        let (w, h) = (scene.width, scene.height);
        let color = target.is_none().then(|| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("color"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        });
        let depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("depth"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let terrain_gpu = self.terrain_gpu(scene);
        let sampler = self.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // Model textures repeat (`TextureFilterClass` addresses by repeat unless the file says
        // clamp); the water texture runs over many repeats.
        let repeat = self.device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // The matrix, then the shroud's uv offset and scale, then `params` (see `MODEL_SHADER`).
        let (shroud_rgba, shroud_w, shroud_h, shroud_uv) = match &extras.shroud {
            Some(s) => (s.rgba, s.width, s.height, [s.offset, s.scale]),
            None => (&[255u8; 4][..], 1, 1, [[0.0; 2]; 2]),
        };
        let mut uniform_bytes = matrix_bytes(&crate::view::d3d9_pixel_centers(
            &scene.view_proj,
            scene.width,
            scene.height,
        ));
        uniform_bytes.extend(f32s(&[
            shroud_uv[0][0],
            shroud_uv[0][1],
            shroud_uv[1][0],
            shroud_uv[1][1],
            if extras.shroud.is_some() { 1.0 } else { 0.0 },
            extras.fog_light,
            0.0,
            0.0,
            extras.shadow_color[0],
            extras.shadow_color[1],
            extras.shadow_color[2],
            1.0,
            extras.cloud_offset[0],
            extras.cloud_offset[1],
            if extras.light_map.is_some() { 1.0 } else { 0.0 },
            if extras.cloud_map.is_some() { 1.0 } else { 0.0 },
        ]));
        // `TerrainShaderPixelShader::set`: the light map is sampled point when minified and
        // linear when magnified, the cloud map linear; both repeat.
        let noise_view = |name: Option<&str>| {
            let key = name.map(|n| texture_key(&n.to_ascii_lowercase(), 0));
            self.texture_view(key.as_ref(), key.as_ref().and_then(|k| scene.textures.get(k)))
        };
        let light_view = noise_view(extras.light_map);
        let cloud_view = noise_view(extras.cloud_map);
        let light_samp = self.device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let cloud_samp = self.device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let noise_entries = [
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&light_view),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(&light_samp),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(&cloud_view),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::Sampler(&cloud_samp),
            },
        ];
        let uniform = self.buffer(&uniform_bytes, wgpu::BufferUsages::UNIFORM);
        let shroud_texture = self.device.create_texture_with_data(
            &self.queue,
            &wgpu::TextureDescriptor {
                label: Some("shroud"),
                size: wgpu::Extent3d {
                    width: shroud_w,
                    height: shroud_h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            shroud_rgba,
        );
        let shroud_view = shroud_texture.create_view(&Default::default());
        // `W3DShroud::ReAcquireResources`: clamped addressing, no mip maps, bilinear.
        let terrain_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.terrain_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&terrain_gpu.atlas_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&shroud_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                noise_entries[0].clone(),
                noise_entries[1].clone(),
                noise_entries[2].clone(),
                noise_entries[3].clone(),
            ],
        });
        let box_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.box_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });

        _p = zh_client_core::prof::scope("  r.terrain buffers");
        let (mut bv, mut bi) = (Vec::new(), Vec::<u32>::new());
        for b in scene.boxes {
            let (v, i) = box_vertices(b);
            let base = (bv.len() / 7) as u32;
            bv.extend_from_slice(&v);
            bi.extend(i.iter().map(|k| k + base));
        }
        let box_vb = self.buffer(&f32s(&bv), wgpu::BufferUsages::VERTEX);
        let box_ib = self.buffer(
            &bi.iter().flat_map(|i| i.to_le_bytes()).collect::<Vec<u8>>(),
            wgpu::BufferUsages::INDEX,
        );

        // Models: batches by blend and texture, the vertices each group uses.
        type Batch = (Vec<f32>, Vec<u32>);
        let mut batches: BTreeMap<(Blend, Option<TextureKey>), Batch> = BTreeMap::new();
        // The vertex a mesh's vertex became in the group's batch, `u32::MAX` for none yet; reset
        // after each group through the indices it touched.
        let mut remap: Vec<u32> = Vec::new();
        for obj in scene.objects {
            for mesh in &obj.meshes {
                for g in &mesh.groups {
                    let key = (
                        Blend::of_shader(g.shader),
                        g.texture.as_ref().map(|n| texture_key(n, obj.house_color)),
                    );
                    // A blended group whose shader culls back faces (`CULL_MODE_ENABLE`,
                    // `D3DCULL_CW`) loses the triangles that wind clockwise on screen: drawn,
                    // they would blend a second layer, as a light cone's far side did. Depth
                    // hides them for opaque groups.
                    let cull = shader::culls_backfaces(g.shader)
                        && !matches!(key.0, Blend::Opaque | Blend::AlphaTest);
                    let kept: Vec<u32>;
                    let indices: &[u32] = if cull {
                        kept = g
                            .indices
                            .chunks_exact(3)
                            .filter(|t| {
                                !back_facing(&scene.view_proj, [0, 1, 2].map(|k| mesh.vertices[t[k] as usize].pos))
                            })
                            .flatten()
                            .copied()
                            .collect();
                        &kept
                    } else {
                        &g.indices
                    };
                    let (verts, idx) = batches.entry(key).or_default();
                    if remap.len() < mesh.vertices.len() {
                        remap.resize(mesh.vertices.len(), u32::MAX);
                    }
                    for &i in indices {
                        let slot = &mut remap[i as usize];
                        if *slot == u32::MAX {
                            *slot = (verts.len() / 15) as u32;
                            let v = &mesh.vertices[i as usize];
                            verts.extend_from_slice(&v.pos);
                            verts.extend_from_slice(&v.normal);
                            verts.extend_from_slice(&v.uv);
                            verts.extend_from_slice(&v.color);
                            verts.extend_from_slice(&[
                                if obj.shrouded { 1.0 } else { 0.0 },
                                if obj.fogged { extras.fog_light } else { 1.0 },
                                match (obj.unlit, obj.terrain_noise) {
                                    (false, _) => 1.0,
                                    (true, false) => 0.0,
                                    (true, true) => 2.0,
                                },
                            ]);
                        }
                        idx.push(*slot);
                    }
                    for &i in &g.indices {
                        remap[i as usize] = u32::MAX;
                    }
                }
            }
        }
        _p = zh_client_core::prof::scope("  r.model textures+buffers");
        let mut groups: BTreeMap<Option<TextureKey>, wgpu::BindGroup> = BTreeMap::new();
        let mut model_draws = Vec::new();
        let (mut all_verts, mut all_idx) = (Vec::<u8>::new(), Vec::<u8>::new());
        for ((blend, tex), (verts, idx)) in &batches {
            if !groups.contains_key(tex) {
                let view = self.texture_view(tex.as_ref(), tex.as_ref().and_then(|k| scene.textures.get(k)));
                let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &self.terrain_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: uniform.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&repeat),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&shroud_view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::Sampler(&sampler),
                        },
                        noise_entries[0].clone(),
                        noise_entries[1].clone(),
                        noise_entries[2].clone(),
                        noise_entries[3].clone(),
                    ],
                });
                groups.insert(tex.clone(), group);
            }
            // One buffer pair for every batch: each draws its own index range, and its vertices
            // start at its own base vertex.
            let base_vertex = (all_verts.len() / 60) as i32;
            all_verts.reserve(verts.len() * 4);
            for v in verts {
                all_verts.extend_from_slice(&v.to_le_bytes());
            }
            let first = (all_idx.len() / 4) as u32;
            all_idx.reserve(idx.len() * 4);
            for i in idx {
                all_idx.extend_from_slice(&i.to_le_bytes());
            }
            model_draws.push((*blend, tex.clone(), first..first + idx.len() as u32, base_vertex));
        }
        let model_vb = self.buffer(&all_verts, wgpu::BufferUsages::VERTEX);
        let model_ib = self.buffer(&all_idx, wgpu::BufferUsages::INDEX);

        _p = zh_client_core::prof::scope("  r.volumes+particles");
        // The shoreline tiles: position, then (minimum opacity, 0, 0, t).
        let shore_vb = match (extras.water_min_opacity, extras.shoreline.is_empty()) {
            (Some(m), false) => {
                let flat: Vec<f32> = extras
                    .shoreline
                    .iter()
                    .flat_map(|v| [v[0], v[1], v[2], m, 0.0, 0.0, v[3]])
                    .collect();
                Some(self.buffer(&f32s(&flat), wgpu::BufferUsages::VERTEX))
            }
            _ => None,
        };
        let volume_vb = (!extras.shadow_volumes.is_empty()).then(|| {
            let flat: Vec<f32> = extras.shadow_volumes.iter().flatten().copied().collect();
            self.buffer(&f32s(&flat), wgpu::BufferUsages::VERTEX)
        });

        // Particles: their triangles in draw order, and a bind group a texture.
        let axes = CameraAxes::from_view_proj(&scene.view_proj);
        let particle_mesh = build_particle_mesh(extras.particles, &axes);
        let particle_vb = self.buffer(&f32s(&particle_mesh.vertices), wgpu::BufferUsages::VERTEX);
        let clamp = self.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let mut particle_groups: BTreeMap<String, wgpu::BindGroup> = BTreeMap::new();
        for run in &particle_mesh.runs {
            if particle_groups.contains_key(&run.texture) {
                continue;
            }
            let key = texture_key(&run.texture.to_ascii_lowercase(), 0);
            let view = self.texture_view(Some(&key), scene.textures.get(&key));
            let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.terrain_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&clamp),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&shroud_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                    noise_entries[0].clone(),
                    noise_entries[1].clone(),
                    noise_entries[2].clone(),
                    noise_entries[3].clone(),
                ],
            });
            particle_groups.insert(run.texture.clone(), group);
        }

        _p = zh_client_core::prof::scope("  r.encode pass");
        let bytes_per_row = (w * 4).div_ceil(256) * 256;
        let readback = color.as_ref().map(|_| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback"),
                size: u64::from(bytes_per_row) * u64::from(h),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            })
        });

        let own_view = color.as_ref().map(|c| c.create_view(&Default::default()));
        let target_view = target.or(own_view.as_ref()).expect("a target");
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let depth_view = depth.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: scene.clear[0],
                            g: scene.clear[1],
                            b: scene.clear[2],
                            a: extras.water_min_opacity.unwrap_or(1.0) as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Store,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if terrain_gpu.index_count > 0 {
                pass.set_pipeline(&self.terrain);
                pass.set_bind_group(0, &terrain_group, &[]);
                pass.set_vertex_buffer(0, terrain_gpu.vb.slice(..));
                pass.set_index_buffer(terrain_gpu.ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..terrain_gpu.index_count, 0, 0..1);
            }
            // After the base passes, the shoreline tiles write the destination alpha
            // (`renderShoreLinesSorted`); everything else writes colour only.
            if let Some(vb) = &shore_vb {
                pass.set_pipeline(&self.shoreline);
                pass.set_bind_group(0, &box_group, &[]);
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.draw(0..extras.shoreline.len() as u32, 0..1);
            }
            if let Some((vb, ib, extra_count)) = &terrain_gpu.extra {
                pass.set_pipeline(&self.terrain_extra);
                pass.set_bind_group(0, &terrain_group, &[]);
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..*extra_count, 0, 0..1);
            }
            if !bi.is_empty() {
                pass.set_pipeline(&self.boxes);
                pass.set_bind_group(0, &box_group, &[]);
                pass.set_vertex_buffer(0, box_vb.slice(..));
                pass.set_index_buffer(box_ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..bi.len() as u32, 0, 0..1);
            }
            // `batches` is ordered opaque, alpha tested, blended, additive.
            if !model_draws.is_empty() {
                pass.set_vertex_buffer(0, model_vb.slice(..));
                pass.set_index_buffer(model_ib.slice(..), wgpu::IndexFormat::Uint32);
                for (blend, tex, range, base_vertex) in &model_draws {
                    pass.set_pipeline(&self.models[blend]);
                    pass.set_bind_group(0, &groups[tex], &[]);
                    pass.draw_indexed(range.clone(), *base_vertex, 0..1);
                }
            }
            // The volume shadows (`W3DVolumetricShadowManager::renderShadows`), over the scene.
            if let Some(vb) = &volume_vb {
                pass.set_pipeline(&self.volume);
                pass.set_bind_group(0, &box_group, &[]);
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.draw(0..extras.shadow_volumes.len() as u32, 0..1);
                pass.set_pipeline(&self.shade);
                pass.set_bind_group(0, &box_group, &[]);
                pass.set_stencil_reference(0);
                pass.draw(0..3, 0..1);
            }
            // The particles come last (`DoParticles` from `WW3D::Flush`).
            if !particle_mesh.runs.is_empty() {
                pass.set_vertex_buffer(0, particle_vb.slice(..));
                for run in &particle_mesh.runs {
                    pass.set_pipeline(&self.particles[particle_slot(run.blend)]);
                    pass.set_bind_group(0, &particle_groups[&run.texture], &[]);
                    pass.draw(run.first..run.first + run.count, 0..1);
                }
            }
        }
        self.overlay.encode(
            &self.device,
            &self.queue,
            &mut encoder,
            target_view,
            (w, h),
            extras.overlay,
            extras.overlay_textures,
        );
        _p = zh_client_core::prof::scope("  r.submit+readback");
        let (Some(color), Some(readback)) = (color, readback) else {
            self.queue.submit(Some(encoder.finish()));
            return Vec::new();
        };
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let (tx, rx) = mpsc::channel();
        readback.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().expect("map callback").expect("map readback");
        let data = readback.slice(..).get_mapped_range().expect("mapped range");
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in data.chunks(bytes_per_row as usize).take(h as usize) {
            out.extend_from_slice(&row[..(w * 4) as usize]);
        }
        // The destination alpha is the water's, not the picture's: the image is opaque.
        for px in out.chunks_exact_mut(4) {
            px[3] = 255;
        }
        drop(data);
        readback.unmap();
        out
    }
}
