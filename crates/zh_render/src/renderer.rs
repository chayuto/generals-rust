//! The offscreen device and the two pipelines: terrain (base and blend layers from the atlas,
//! lit by the baked vertex colour) and plain boxes.

use std::sync::mpsc;

use wgpu::util::DeviceExt;
use zh_client_core::terrain_mesh::TerrainMesh;

use crate::atlas::Image;
use crate::exec::block_on;

const TERRAIN_SHADER: &str = r#"
struct Uniforms { view_proj: mat4x4<f32> };
@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var samp: sampler;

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
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    o.clip = u.view_proj * vec4<f32>(v.pos, 1.0);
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
    return vec4<f32>(mix(base, blend, i.weight) * i.light, 1.0);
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
    /// Row-major world-to-clip matrix (see [`crate::view_projection`]).
    pub view_proj: [[f32; 4]; 4],
    pub width: u32,
    pub height: u32,
    pub clear: [f64; 3],
}

/// A device without a surface.
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    terrain: wgpu::RenderPipeline,
    boxes: wgpu::RenderPipeline,
    terrain_layout: wgpu::BindGroupLayout,
    box_layout: wgpu::BindGroupLayout,
    /// The adapter's name, for logs.
    pub adapter_name: String,
}

const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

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

        let uniform_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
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
                    attrs: &[wgpu::VertexAttribute]| {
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
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(COLOR_FORMAT.into())],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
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
        );
        let boxes = make(
            "boxes",
            BOX_SHADER,
            &box_layout,
            28,
            &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
        );
        Some(Renderer {
            device,
            queue,
            terrain,
            boxes,
            terrain_layout,
            box_layout,
            adapter_name,
        })
    }

    fn buffer(&self, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: if bytes.is_empty() { &[0u8; 4] } else { bytes },
                usage,
            })
    }

    /// Renders `scene` and returns `width * height * 4` RGBA bytes, top row first.
    pub fn render(&self, scene: &Scene) -> Vec<u8> {
        let (w, h) = (scene.width, scene.height);
        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("color"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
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
            &scene.atlas.rgba,
        );
        let sampler = self.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = self.buffer(&matrix_bytes(&scene.view_proj), wgpu::BufferUsages::UNIFORM);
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
                    resource: wgpu::BindingResource::TextureView(
                        &atlas.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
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

        // Terrain geometry: 32 byte vertices (position, 0xAARRGGBB, two texture coordinates).
        let mut vbytes = Vec::with_capacity(scene.mesh.vertices.len() * 32);
        for v in &scene.mesh.vertices {
            vbytes.extend_from_slice(&f32s(&[v.x, v.y, v.z]));
            vbytes.extend_from_slice(&v.diffuse.to_le_bytes());
            vbytes.extend_from_slice(&f32s(&[v.u1, v.v1, v.u2, v.v2]));
        }
        let terrain_indices = scene.mesh.indices();
        let terrain_vb = self.buffer(&vbytes, wgpu::BufferUsages::VERTEX);
        let terrain_ib = self.buffer(
            &terrain_indices
                .iter()
                .flat_map(|i| i.to_le_bytes())
                .collect::<Vec<u8>>(),
            wgpu::BufferUsages::INDEX,
        );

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

        let bytes_per_row = (w * 4).div_ceil(256) * 256;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(bytes_per_row) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let color_view = color.create_view(&Default::default());
            let depth_view = depth.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: scene.clear[0],
                            g: scene.clear[1],
                            b: scene.clear[2],
                            a: 1.0,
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
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !terrain_indices.is_empty() {
                pass.set_pipeline(&self.terrain);
                pass.set_bind_group(0, &terrain_group, &[]);
                pass.set_vertex_buffer(0, terrain_vb.slice(..));
                pass.set_index_buffer(terrain_ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..terrain_indices.len() as u32, 0, 0..1);
            }
            if !bi.is_empty() {
                pass.set_pipeline(&self.boxes);
                pass.set_bind_group(0, &box_group, &[]);
                pass.set_vertex_buffer(0, box_vb.slice(..));
                pass.set_index_buffer(box_ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..bi.len() as u32, 0, 0..1);
            }
        }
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
        drop(data);
        readback.unmap();
        out
    }
}
