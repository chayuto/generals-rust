//! The 2D layer over the 3D frame: flat and textured quads in pixels, drawn last with alpha
//! blending and no depth (`W3DDisplay::drawFillRect`, `drawOpenRect`, `drawImage`, and the window
//! manager's gadgets). Health bars, the drag-select box and the control bar all come through here.
//!
//! A quad is a rectangle in screen pixels (origin top left), a texture rectangle (`uv`), a colour
//! that multiplies the texture and an optional texture, named by its position in the frame's
//! texture list. A quad without a texture is a plain colour.

use std::cell::RefCell;
use std::collections::BTreeMap;

use wgpu::util::DeviceExt;

use crate::atlas::Image;

const SHADER: &str = r#"
struct U { size: vec2<f32>, pad: vec2<f32> };
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var tex: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;
struct VsIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};
@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = vec4<f32>(v.pos.x / u.size.x * 2.0 - 1.0, 1.0 - v.pos.y / u.size.y * 2.0, 0.0, 1.0);
    o.uv = v.uv;
    o.color = v.color;
    return o;
}
@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, i.uv) * i.color;
}
"#;

/// One rectangle of the overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayQuad {
    /// Left, top, right and bottom, in pixels.
    pub rect: [f32; 4],
    /// Texture coordinates of the same corners (left, top, right, bottom), 0 to 1.
    pub uv: [f32; 4],
    /// Red, green, blue and alpha, 0 to 1; multiplies the texture.
    pub color: [f32; 4],
    /// The texture's `id` in the frame's [`OverlayTexture`] list, `None` for a plain colour.
    pub texture: Option<u64>,
    /// The texture rectangle is stored turned 90 degrees clockwise
    /// (`IMAGE_STATUS_ROTATED_90_CLOCKWISE` of a mapped image): the corners take their
    /// coordinates as `W3DDisplay::drawImage` gives them.
    pub rotated: bool,
}

impl OverlayQuad {
    /// A plain filled rectangle (`drawFillRect`).
    pub fn fill(x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) -> Self {
        Self {
            rect: [x, y, x + w, y + h],
            uv: [0.0; 4],
            color,
            texture: None,
            rotated: false,
        }
    }

    /// The four edges of a rectangle, `width` thick, inside it (`drawOpenRect`).
    pub fn open(x: f32, y: f32, w: f32, h: f32, width: f32, color: [f32; 4]) -> [Self; 4] {
        [
            Self::fill(x, y, w, width, color),
            Self::fill(x, y + h - width, w, width, color),
            Self::fill(x, y + width, width, h - 2.0 * width, color),
            Self::fill(x + w - width, y + width, width, h - 2.0 * width, color),
        ]
    }
}

/// Ids from here up name pictures that change from frame to frame (a playing movie): the pipeline
/// uploads them again each frame they are listed and drops them when they are not, where any other
/// id is uploaded once and kept.
pub const DYNAMIC_TEXTURE_BASE: u64 = 1 << 41;

/// A texture for the quads of a frame, named by a caller's stable `id`: the pipeline uploads it
/// the first time it sees the id and keeps it (unless the id is at least [`DYNAMIC_TEXTURE_BASE`]).
#[derive(Clone, Copy)]
pub struct OverlayTexture<'a> {
    pub id: u64,
    /// A number that changes when `image` does: the pipeline uploads it again then. Textures
    /// that never change use 0.
    pub version: u32,
    pub image: &'a Image,
}

/// Packs quads into vertices (two triangles each): position, uv and colour, in the order the
/// shader reads them. Quads with a texture the list does not hold are drawn as plain colour.
fn vertices(q: &OverlayQuad) -> [f32; 48] {
    let [l, t, r, b] = q.rect;
    let [u0, v0, u1, v1] = q.uv;
    let c = q.color;
    let p = |x: f32, y: f32, u: f32, v: f32| [x, y, u, v, c[0], c[1], c[2], c[3]];
    // A rotated image maps the top left corner to the texture's top right and the bottom right
    // to its bottom left.
    let (tl, tr, bl, br) = if q.rotated {
        (p(l, t, u1, v0), p(r, t, u1, v1), p(l, b, u0, v0), p(r, b, u0, v1))
    } else {
        (p(l, t, u0, v0), p(r, t, u1, v0), p(l, b, u0, v1), p(r, b, u1, v1))
    };
    let corners = [tl, tr, bl, tr, br, bl];
    let mut out = [0.0; 48];
    for (i, v) in corners.iter().enumerate() {
        out[i * 8..i * 8 + 8].copy_from_slice(v);
    }
    out
}

/// The overlay's pipeline and the textures it has uploaded.
pub(crate) struct OverlayPipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// The uploaded texture of each id (`WHITE` is the pixel of plain quads).
    views: RefCell<BTreeMap<u64, (u32, wgpu::TextureView)>>, // determinism-ok: GPU texture cache, presentation only
}

/// The id the pipeline keeps its white pixel under: callers use any other.
const WHITE: u64 = u64::MAX;

impl OverlayPipeline {
    pub(crate) fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("overlay"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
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
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("overlay"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("overlay"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("overlay"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 32,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attrs,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            pipeline,
            layout,
            sampler,
            views: RefCell::new(BTreeMap::new()),
        }
    }

    fn upload(device: &wgpu::Device, queue: &wgpu::Queue, image: &Image) -> wgpu::TextureView {
        device
            .create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: Some("overlay texture"),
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
    }

    fn group(
        &self,
        device: &wgpu::Device,
        uniform: &wgpu::Buffer,
        view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    /// Draws `quads` over `target` (`size` pixels) in one pass that keeps what is there.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn encode(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: (u32, u32),
        quads: &[OverlayQuad],
        textures: &[OverlayTexture],
    ) {
        if quads.is_empty() {
            return;
        }
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("overlay size"),
            contents: &[size.0 as f32, size.1 as f32, 0.0, 0.0]
                .iter()
                .flat_map(|f| f.to_le_bytes())
                .collect::<Vec<u8>>(),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        // The uploads are cached by id; the groups hold this frame's size, so they are rebuilt.
        let mut views = self.views.borrow_mut();
        views.entry(WHITE).or_insert_with(|| {
            let white = Image {
                width: 1,
                height: 1,
                rgba: vec![255; 4],
            };
            (0, Self::upload(device, queue, &white))
        });
        views.retain(|&id, _| id < DYNAMIC_TEXTURE_BASE || id == WHITE);
        for t in textures {
            let stale = views.get(&t.id).is_none_or(|(v, _)| *v != t.version);
            if stale {
                views.insert(t.id, (t.version, Self::upload(device, queue, t.image)));
            }
        }
        let groups: BTreeMap<u64, wgpu::BindGroup> = textures
            .iter()
            .map(|t| t.id)
            .chain([WHITE])
            .map(|id| (id, self.group(device, &uniform, &views[&id].1)))
            .collect();
        let mut verts: Vec<f32> = Vec::new();
        // Runs of consecutive quads of one texture are one draw.
        let mut runs: Vec<(u64, u32, u32)> = Vec::new();
        for q in quads {
            let id = q
                .texture
                .filter(|id| groups.contains_key(id))
                .unwrap_or(WHITE);
            verts.extend_from_slice(&vertices(q));
            match runs.last_mut() {
                Some(r) if r.0 == id => r.2 += 6,
                _ => runs.push((id, (verts.len() / 8 - 6) as u32, 6)),
            }
        }
        let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("overlay vertices"),
            contents: &verts
                .iter()
                .flat_map(|f| f.to_le_bytes())
                .collect::<Vec<u8>>(),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("overlay"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_vertex_buffer(0, vb.slice(..));
        for (id, first, count) in runs {
            pass.set_bind_group(0, &groups[&id], &[]);
            pass.draw(first..first + count, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quad_is_two_triangles_over_its_corners() {
        let q = OverlayQuad::fill(10.0, 20.0, 30.0, 40.0, [1.0, 0.5, 0.25, 1.0]);
        let v = vertices(&q);
        // The first triangle: top left, top right, bottom left.
        assert_eq!(&v[0..2], &[10.0, 20.0]);
        assert_eq!(&v[8..10], &[40.0, 20.0]);
        assert_eq!(&v[16..18], &[10.0, 60.0]);
        // The second: top right, bottom right, bottom left.
        assert_eq!(&v[32..34], &[40.0, 60.0]);
        assert_eq!(&v[4..8], &[1.0, 0.5, 0.25, 1.0][..]);
    }

    #[test]
    fn an_open_rect_is_four_edges_inside_it() {
        let edges = OverlayQuad::open(0.0, 0.0, 10.0, 6.0, 1.0, [1.0; 4]);
        assert_eq!(edges[0].rect, [0.0, 0.0, 10.0, 1.0]);
        assert_eq!(edges[1].rect, [0.0, 5.0, 10.0, 6.0]);
        assert_eq!(edges[2].rect, [0.0, 1.0, 1.0, 5.0]);
        assert_eq!(edges[3].rect, [9.0, 1.0, 10.0, 5.0]);
    }
}
