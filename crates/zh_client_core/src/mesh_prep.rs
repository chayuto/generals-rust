//! A mesh as the reference prepares it for drawing: `MeshModelClass::Load_W3D` and
//! `MeshMatDescClass::Post_Load_Process` (`WW3D2/meshmdlio.cpp`, `meshmatdesc.cpp`).
//!
//! What the loader makes of the chunks: the texture V coordinate flipped, the shader
//! records converted to `ShaderClass` bits (`W3dUtilityClass::Convert_Shader`), the
//! material ids and texture ids spread to every vertex or polygon, a default material
//! for a pass without one, the vertex colour arrays modulated by the materials, and
//! backface culling cleared on a two-sided mesh. What it leaves out: the prelit chunks
//! (no retail mesh has them), per-face texture coordinate ids (the reference skips them
//! too), the alternate material description, and the post-process that depends on the
//! device (fog, static sorting, overbright).
//!
//! Golden test: `tests/golden_model_mesh_retail.rs` (the prepared data of every retail
//! model a template's default state uses, against `gen_model_mesh_retail.cpp`).

use zh_assets::w3d::mesh::Mesh;

/// `MAX_TEX_STAGES`.
pub const MAX_TEX_STAGES: usize = 2;

const SHIFT_DEPTHMASK: u32 = 3;
const SHIFT_COLORMASK: u32 = 4;
const SHIFT_DSTBLEND: u32 = 5;
const SHIFT_PRIGRADIENT: u32 = 10;
const SHIFT_SECGRADIENT: u32 = 13;
const SHIFT_SRCBLEND: u32 = 14;
const SHIFT_TEXTURING: u32 = 16;
const SHIFT_ALPHATEST: u32 = 18;
/// `MASK_CULLMODE`; `CULL_MODE_ENABLE` is the bit set.
pub const MASK_CULLMODE: u32 = 1 << 19;
const SHIFT_POSTDETAILCOLORFUNC: u32 = 20;
const SHIFT_POSTDETAILALPHAFUNC: u32 = 24;

/// The `ShaderClass` bits of a `W3dShaderStruct`: a `ShaderClass` after `Reset()`, then
/// `W3dUtilityClass::Convert_Shader`.
pub fn shader_bits(s: &[u8; 16]) -> u32 {
    let b = |i: usize| u32::from(s[i]);
    // Reset(): depth compare LEQUAL, cull mode enabled; the rest is set below.
    b(0) | (b(1) << SHIFT_DEPTHMASK)
        | (1 << SHIFT_COLORMASK)
        | (b(3) << SHIFT_DSTBLEND)
        | (b(5) << SHIFT_PRIGRADIENT)
        | (b(6) << SHIFT_SECGRADIENT)
        | (b(7) << SHIFT_SRCBLEND)
        | (b(8) << SHIFT_TEXTURING)
        | (b(12) << SHIFT_ALPHATEST)
        | MASK_CULLMODE
        | (b(9) << SHIFT_POSTDETAILCOLORFUNC)
        | (b(10) << SHIFT_POSTDETAILALPHAFUNC)
}

/// Fields of a `ShaderClass` the drawing needs.
pub mod shader {
    pub fn depth_compare(bits: u32) -> u32 {
        bits & 7
    }
    pub fn depth_write(bits: u32) -> bool {
        bits & (1 << 3) != 0
    }
    /// `DSTBLEND_ZERO`, `ONE`, `SRC_COLOR`, `ONE_MINUS_SRC_COLOR`, `SRC_ALPHA`,
    /// `ONE_MINUS_SRC_ALPHA`, ...
    pub fn dst_blend(bits: u32) -> u32 {
        (bits >> 5) & 7
    }
    /// `SRCBLEND_ZERO`, `ONE`, `SRC_ALPHA`, `ONE_MINUS_SRC_ALPHA`.
    pub fn src_blend(bits: u32) -> u32 {
        (bits >> 14) & 3
    }
    pub fn texturing(bits: u32) -> bool {
        bits & (1 << 16) != 0
    }
    pub fn alpha_test(bits: u32) -> bool {
        bits & (1 << 18) != 0
    }
    pub fn culls_backfaces(bits: u32) -> bool {
        bits & super::MASK_CULLMODE != 0
    }
    /// `GRADIENT_DISABLE`, `MODULATE`, `ADD`, `BUMPENVMAP`, ...
    pub fn primary_gradient(bits: u32) -> u32 {
        (bits >> 10) & 7
    }
}

/// A `VertexMaterialClass` as far as the loader sets it.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub ambient: [f32; 3],
    pub diffuse: [f32; 3],
    pub emissive: [f32; 3],
    pub specular: [f32; 3],
    pub shininess: f32,
    pub opacity: f32,
}

impl Material {
    /// `VertexMaterialClass()` as `Post_Load_Process` makes it for a pass without one.
    fn default_material() -> Material {
        Material {
            ambient: [1.0; 3],
            diffuse: [1.0; 3],
            emissive: [0.0; 3],
            specular: [0.0; 3],
            shininess: 0.0,
            opacity: 0.0,
        }
    }
}

/// One texture stage of a pass.
#[derive(Clone, Debug, Default)]
pub struct Stage {
    /// `Get_UV_Array(pass, stage)`: one per vertex, V flipped.
    pub uv: Option<Vec<[f32; 2]>>,
    /// The texture of each polygon, an index into [`PreparedMesh::textures`].
    pub textures: Option<Vec<Option<u32>>>,
}

#[derive(Clone, Debug, Default)]
pub struct Pass {
    /// The material of each vertex, an index into [`PreparedMesh::materials`].
    pub vertex_material: Vec<u32>,
    /// `Get_Shader(polygon, pass).Get_Bits()`.
    pub shaders: Vec<u32>,
    pub stages: [Stage; MAX_TEX_STAGES],
}

#[derive(Clone, Debug, Default)]
pub struct PreparedMesh {
    /// `Container.Mesh`.
    pub name: String,
    pub skin: bool,
    pub two_sided: bool,
    pub cast_shadow: bool,
    pub vertices: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub polygons: Vec<[u32; 3]>,
    /// The bone of each vertex of a skin; empty otherwise.
    pub bone_links: Vec<u16>,
    /// Texture names as stored (not lower-cased).
    pub textures: Vec<String>,
    pub materials: Vec<Material>,
    pub passes: Vec<Pass>,
    /// `ColorArray[0]` and `[1]` of the material description, as ARGB.
    pub dcg: Option<Vec<u32>>,
    pub dig: Option<Vec<u32>>,
}

const FLAG_TWO_SIDED: u32 = 0x0000_2000;
const FLAG_CAST_SHADOW: u32 = 0x0000_8000;

/// `DX8Wrapper::Convert_Color(unsigned)`.
fn argb_to_float(c: u32) -> [f32; 4] {
    [
        ((c & 0x00ff_0000) >> 16) as f32 / 255.0,
        ((c & 0x0000_ff00) >> 8) as f32 / 255.0,
        (c & 0xff) as f32 / 255.0,
        ((c & 0xff00_0000) >> 24) as f32 / 255.0,
    ]
}

/// `DX8Wrapper::Convert_Color(const Vector4&)`: each channel scaled by 255 and truncated.
fn float_to_argb(c: [f32; 4]) -> u32 {
    let q = |v: f32| (v * 255.0) as u32 & 0xff;
    (q(c[3]) << 24) | (q(c[0]) << 16) | (q(c[1]) << 8) | q(c[2])
}

fn rgb(c: [u8; 4]) -> [f32; 3] {
    [
        f32::from(c[0]) / 255.0,
        f32::from(c[1]) / 255.0,
        f32::from(c[2]) / 255.0,
    ]
}

/// What `Load_W3D` and `Post_Load_Process` make of a mesh chunk.
pub fn prepare(mesh: &Mesh) -> PreparedMesh {
    let nv = mesh.vertices.len();
    let np = mesh.triangles.len();
    let mut out = PreparedMesh {
        name: mesh.name(),
        skin: mesh.is_skin(),
        two_sided: mesh.header.attributes & FLAG_TWO_SIDED != 0,
        cast_shadow: mesh.header.attributes & FLAG_CAST_SHADOW != 0,
        vertices: mesh.vertices.clone(),
        normals: mesh.normals.clone(),
        polygons: mesh.triangles.iter().map(|t| t.vertices).collect(),
        textures: mesh.textures.iter().map(|t| t.name.clone()).collect(),
        ..PreparedMesh::default()
    };
    if out.skin {
        // `get_bone_links(create)` makes a zeroed array when the file has none.
        out.bone_links = if mesh.bone_links.len() == nv {
            mesh.bone_links.clone()
        } else {
            vec![0; nv]
        };
        if mesh.header.version < version(3, 0) {
            for l in &mut out.bone_links {
                *l += 1;
            }
        }
    }
    out.materials = mesh
        .vertex_materials
        .iter()
        .map(|m| match &m.info {
            Some(i) => Material {
                ambient: rgb(i.colors[0]),
                diffuse: rgb(i.colors[1]),
                specular: rgb(i.colors[2]),
                emissive: rgb(i.colors[3]),
                shininess: i.shininess,
                opacity: i.opacity,
            },
            None => Material::default_material(),
        })
        .collect();
    let file_materials = out.materials.len() as u32;
    let pass_count = match mesh.material_info {
        Some(info) => info[0] as usize,
        None => mesh.passes.len(),
    };
    for pass_index in 0..pass_count {
        let file = mesh.passes.get(pass_index);
        let mut pass = Pass::default();
        // Materials: one id for the whole mesh, one per vertex, or the default material.
        let ids = file
            .map(|p| p.vertex_material_ids.as_slice())
            .unwrap_or(&[]);
        pass.vertex_material = match ids.len() {
            0 => {
                out.materials.push(Material::default_material());
                vec![out.materials.len() as u32 - 1; nv]
            }
            1 => vec![ids[0].min(file_materials.saturating_sub(1)); nv],
            _ => (0..nv).map(|v| ids.get(v).copied().unwrap_or(0)).collect(),
        };
        // Shaders: none (bits 0), one for the whole mesh, or one per polygon.
        let sids = file.map(|p| p.shader_ids.as_slice()).unwrap_or(&[]);
        let shader_of = |id: u32| mesh.shaders.get(id as usize).map(shader_bits).unwrap_or(0);
        let two_sided = out.two_sided;
        let fix = move |bits: u32| {
            if two_sided {
                bits & !MASK_CULLMODE
            } else {
                bits
            }
        };
        pass.shaders = match sids.len() {
            0 => vec![0; np],
            1 => vec![fix(shader_of(sids[0])); np],
            _ => (0..np)
                .map(|p| fix(sids.get(p).map(|&i| shader_of(i)).unwrap_or(0)))
                .collect(),
        };
        if let Some(file) = file {
            for (s, stage) in file.stages.iter().take(MAX_TEX_STAGES).enumerate() {
                let dst = &mut pass.stages[s];
                if !stage.texcoords.is_empty() {
                    dst.uv = Some(stage.texcoords.iter().map(|t| [t[0], 1.0 - t[1]]).collect());
                }
                dst.textures = match stage.texture_ids.len() {
                    0 => None,
                    1 => Some(vec![Some(stage.texture_ids[0]); np]),
                    _ => Some(
                        (0..np)
                            .map(|p| stage.texture_ids.get(p).copied().filter(|&t| t != u32::MAX))
                            .collect(),
                    ),
                };
            }
            // `read_dcg` and `read_dig`: the first pass with one makes the array.
            if out.dcg.is_none() && !file.dcg.is_empty() {
                out.dcg = Some(file.dcg.iter().map(|c| float_to_argb(rgba(*c))).collect());
            }
            if out.dig.is_none() && !file.dig.is_empty() {
                out.dig = Some(file.dig.iter().map(|c| float_to_argb(rgba(*c))).collect());
            }
        }
        out.passes.push(pass);
    }
    modulate_colors(mesh, &mut out);
    out
}

fn rgba(c: [u8; 4]) -> [f32; 4] {
    [
        f32::from(c[0]) / 255.0,
        f32::from(c[1]) / 255.0,
        f32::from(c[2]) / 255.0,
        f32::from(c[3]) / 255.0,
    ]
}

/// `W3D_MAKE_VERSION`.
pub const fn version(major: u32, minor: u32) -> u32 {
    (major << 16) | minor
}

/// The colour part of `MeshMatDescClass::Post_Load_Process`, for each pass that has a
/// DCG chunk (its source is then `COLOR1` rather than the material).
fn modulate_colors(mesh: &Mesh, out: &mut PreparedMesh) {
    let Some(dcg) = out.dcg.as_mut() else {
        return;
    };
    let nv = out.vertices.len();
    let mut dig = out.dig.take();
    for (pass_index, pass) in out.passes.iter().enumerate() {
        let file = &mesh.passes[pass_index];
        let dcg_from_color = !file.dcg.is_empty();
        let dig_from_color = !file.dig.is_empty();
        let used = |f: fn(&Material) -> [f32; 3]| {
            pass.vertex_material
                .iter()
                .any(|&m| f(&out.materials[m as usize]).iter().any(|&c| c != 0.0))
        };
        let diffuse_used = used(|m| m.diffuse);
        let ambient_used = used(|m| m.ambient);
        let emissive_used = used(|m| m.emissive);
        if dcg_from_color {
            if let (true, Some(dig)) = (dig_from_color, dig.as_ref()) {
                for v in 0..nv {
                    let mut d = argb_to_float(dcg[v]);
                    let e = argb_to_float(dig[v]);
                    d[0] *= e[0];
                    d[1] *= e[1];
                    d[2] *= e[2];
                    dcg[v] = float_to_argb(d);
                }
            }
            for v in 0..nv {
                let m = &out.materials[pass.vertex_material[v] as usize];
                let mut d = argb_to_float(dcg[v]);
                let mut factor = None;
                if diffuse_used && !ambient_used && !emissive_used {
                    factor = Some(m.diffuse);
                }
                if diffuse_used && ambient_used && !emissive_used {
                    factor = Some(m.diffuse);
                }
                if !diffuse_used && ambient_used && !emissive_used {
                    factor = Some(m.ambient);
                }
                if !diffuse_used && !ambient_used && emissive_used {
                    factor = Some(m.emissive);
                }
                if let Some(f) = factor {
                    d[0] *= f[0];
                    d[1] *= f[1];
                    d[2] *= f[2];
                    d[3] *= m.opacity;
                    dcg[v] = float_to_argb(d);
                }
            }
        }
    }
    out.dig = dig.take();
}

/// The lines `gen_model_mesh_retail.cpp` writes for one mesh, as `(field, value)`.
pub fn digest_lines(m: &PreparedMesh) -> Vec<(&'static str, String)> {
    use std::fmt::Write;
    let r = |v: f32| format!("{:08x}", v.to_bits());
    let nv = m.vertices.len();
    let mut lines = Vec::new();
    let mut s = format!(
        "{},{},{},{},{};",
        nv,
        m.polygons.len(),
        u8::from(m.skin),
        u8::from(m.two_sided),
        u8::from(m.cast_shadow)
    );
    for v in &m.vertices {
        let _ = write!(s, "{},{},{};", r(v[0]), r(v[1]), r(v[2]));
    }
    for p in &m.polygons {
        let _ = write!(s, "{},{},{};", p[0], p[1], p[2]);
    }
    lines.push(("geometry", s));
    let mut s = String::new();
    for v in &m.normals {
        let _ = write!(s, "{},{},{};", r(v[0]), r(v[1]), r(v[2]));
    }
    lines.push(("normals", s));
    let mut s = String::from("-");
    if m.skin {
        s.clear();
        for l in &m.bone_links {
            let _ = write!(s, "{l},");
        }
    }
    lines.push(("bones", s));
    let mut s = format!("{};", m.passes.len());
    for (p, pass) in m.passes.iter().enumerate() {
        for (k, stage) in pass.stages.iter().enumerate() {
            let Some(uv) = &stage.uv else { continue };
            let _ = write!(s, "{p}.{k}:");
            for t in uv.iter().take(nv) {
                let _ = write!(s, "{},{};", r(t[0]), r(t[1]));
            }
        }
    }
    lines.push(("uvs", s));
    // Materials are numbered in the order the vertices meet them.
    let mut order: Vec<u32> = Vec::new();
    let mut s = format!("{};", m.passes.len());
    for (p, pass) in m.passes.iter().enumerate() {
        let _ = write!(s, "p{p}:");
        for &id in &pass.vertex_material {
            let n = order.iter().position(|&o| o == id).unwrap_or_else(|| {
                order.push(id);
                order.len() - 1
            });
            let _ = write!(s, "{n},");
        }
        s.push(';');
    }
    for &id in &order {
        let mt = &m.materials[id as usize];
        let c = |a: [f32; 3]| format!("{}{}{}", r(a[0]), r(a[1]), r(a[2]));
        let _ = write!(
            s,
            "m:{},{},{},{},{},{};",
            c(mt.ambient),
            c(mt.diffuse),
            c(mt.emissive),
            c(mt.specular),
            r(mt.shininess),
            r(mt.opacity)
        );
    }
    lines.push(("materials", s));
    let mut s = String::new();
    for (p, pass) in m.passes.iter().enumerate() {
        let _ = write!(s, "p{p}:");
        for bits in &pass.shaders {
            let _ = write!(s, "{bits:x},");
        }
        s.push(';');
    }
    lines.push(("shaders", s));
    let mut s = String::new();
    for (p, pass) in m.passes.iter().enumerate() {
        for (k, stage) in pass.stages.iter().enumerate() {
            let Some(tex) = &stage.textures else { continue };
            let _ = write!(s, "{p}.{k}:");
            for t in tex {
                match t.and_then(|i| m.textures.get(i as usize)) {
                    Some(name) => {
                        let _ = write!(s, "{},", name.to_ascii_lowercase());
                    }
                    None => s.push_str("-,"),
                }
            }
            s.push(';');
        }
    }
    lines.push(("textures", s));
    let mut s = String::new();
    for (a, arr) in [&m.dcg, &m.dig].into_iter().enumerate() {
        if let Some(arr) = arr {
            let _ = write!(s, "{a}:");
            for c in arr {
                let _ = write!(s, "{c:x},");
            }
            s.push(';');
        }
    }
    if !s.is_empty() {
        lines.push(("colors", s));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_assets::w3d::mesh::{MaterialPass, TextureRef, TextureStage, Triangle};

    fn quad() -> Mesh {
        let mut m = Mesh::default();
        m.vertices = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        m.normals = vec![[0.0, 0.0, 1.0]; 4];
        m.triangles = vec![
            Triangle {
                vertices: [0, 1, 2],
                surface_type: 0,
                normal: [0.0, 0.0, 1.0],
                distance: 0.0,
            },
            Triangle {
                vertices: [0, 2, 3],
                surface_type: 0,
                normal: [0.0, 0.0, 1.0],
                distance: 0.0,
            },
        ];
        m.material_info = Some([1, 0, 1, 1]);
        m.textures = vec![TextureRef {
            name: "Tex.TGA".into(),
            info: None,
        }];
        let mut shader = [0u8; 16];
        shader[0] = 3; // depth compare LEQUAL
        shader[1] = 1; // depth write
        shader[8] = 1; // texturing
        shader[12] = 1; // alpha test
        m.shaders = vec![shader];
        m.passes = vec![MaterialPass {
            shader_ids: vec![0],
            stages: vec![TextureStage {
                texture_ids: vec![0],
                texcoords: vec![[0.0, 0.25], [1.0, 0.25], [1.0, 1.0], [0.0, 1.0]],
                ..TextureStage::default()
            }],
            ..MaterialPass::default()
        }];
        m
    }

    #[test]
    fn the_shader_record_becomes_shader_class_bits() {
        let mut s = [0u8; 16];
        s[0] = 3;
        s[1] = 1;
        s[3] = 5; // dest blend
        s[5] = 1; // primary gradient
        s[7] = 1; // source blend
        s[8] = 1;
        s[12] = 1;
        let bits = shader_bits(&s);
        assert_eq!(shader::depth_compare(bits), 3);
        assert!(shader::depth_write(bits));
        assert_eq!(shader::dst_blend(bits), 5);
        assert_eq!(shader::src_blend(bits), 1);
        assert_eq!(shader::primary_gradient(bits), 1);
        assert!(shader::texturing(bits) && shader::alpha_test(bits));
        // `ShaderClass::Reset` leaves backface culling on.
        assert!(shader::culls_backfaces(bits));
    }

    #[test]
    fn texture_v_is_flipped_and_a_pass_without_a_material_gets_the_default() {
        let p = prepare(&quad());
        let stage = &p.passes[0].stages[0];
        assert_eq!(stage.uv.as_ref().unwrap()[0], [0.0, 0.75]);
        assert_eq!(stage.textures.as_ref().unwrap(), &vec![Some(0), Some(0)]);
        assert_eq!(p.materials.len(), 1);
        assert_eq!(p.passes[0].vertex_material, vec![0; 4]);
        assert_eq!(p.materials[0].diffuse, [1.0; 3]);
        assert_eq!(p.passes[0].shaders.len(), 2);
    }

    #[test]
    fn a_two_sided_mesh_draws_without_backface_culling() {
        let mut m = quad();
        m.header.attributes |= FLAG_TWO_SIDED;
        let p = prepare(&m);
        assert!(p.two_sided);
        assert!(!shader::culls_backfaces(p.passes[0].shaders[0]));
        assert!(shader::culls_backfaces(
            prepare(&quad()).passes[0].shaders[0]
        ));
    }

    #[test]
    fn digest_lines_name_every_field_of_a_mesh() {
        let lines = digest_lines(&prepare(&quad()));
        let fields: Vec<_> = lines.iter().map(|l| l.0).collect();
        assert_eq!(
            fields,
            [
                "geometry",
                "normals",
                "bones",
                "uvs",
                "materials",
                "shaders",
                "textures"
            ]
        );
        assert!(lines[6].1.starts_with("0.0:tex.tga,tex.tga,"));
    }
}
