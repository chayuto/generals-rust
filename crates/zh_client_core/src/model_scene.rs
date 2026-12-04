//! A model at a pose as world-space triangles: what the renderer draws for one drawable.
//!
//! The HLod's highest level of detail (the last one in the file; the reference picks by
//! screen size, and no default state has more than one level), each sub-object on the
//! bone it is attached to, skinned meshes by their vertex bone links, the bones from
//! [`crate::pose`] at an animation frame. Hidden bones hide their sub-objects.
//! Meshes come as [`crate::mesh_prep::PreparedMesh`]; the house colour recolours the
//! `HOUSECOLOR` meshes here ([`crate::house_color`]) and the `ZHC` textures where the
//! texture is loaded (the group names its texture).
//!
//! CPU skinning, as `MeshClass::Render` does for skins before it draws them.
//!
//! Tests: the unit tests below (a synthetic skinned mesh).

use zh_assets::w3d::objects::HLod;
use zh_assets::wwmath::Matrix3D;

use crate::house_color::{is_colored, is_house_color_mesh, recolor_material};
use crate::mesh_prep::{shader, PreparedMesh};
use crate::model_assets::{ModelAssets, Plain};
use crate::pose::{AnimatedSkeleton, Pose, Skeleton};
use crate::w3d_emitter::{EmitterDef, EmitterInstance};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawVertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// Vertex colour (material diffuse, or the colour array), alpha last.
    pub color: [f32; 4],
}

/// The polygons of one mesh pass that share a texture and a shader.
#[derive(Clone, Debug)]
pub struct DrawGroup {
    /// Lower-case texture name of stage 0; `None` when the shader does not texture.
    pub texture: Option<String>,
    /// `ShaderClass::Get_Bits`.
    pub shader: u32,
    pub indices: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct MeshDraw {
    pub vertices: Vec<DrawVertex>,
    pub groups: Vec<DrawGroup>,
    /// Whether a volume shadow is built from these triangles: the first pass of a mesh that
    /// is neither alpha nor translucent, or is flagged `CAST_SHADOW` ([`casts_volume_shadow`]).
    pub casts_shadow: bool,
}

/// `W3DShadowGeometryManager::Load_Geom` (via `MeshClass::Is_Alpha`/`Is_Translucent` as
/// `MeshClass::Init` sets them from pass 0): a mesh casts unless one of its polygons is
/// alpha tested (translucent) or blended (`DSTBLEND != ZERO` or `SRCBLEND != ONE` without the
/// alpha test), and a mesh flagged `CAST_SHADOW` casts regardless.
pub fn casts_volume_shadow(mesh: &PreparedMesh) -> bool {
    if mesh.cast_shadow {
        return true;
    }
    let Some(pass) = mesh.passes.first() else {
        return true;
    };
    !pass.shaders.iter().any(|&bits| {
        shader::alpha_test(bits) || shader::dst_blend(bits) != 0 || shader::src_blend(bits) != 1
    })
}

/// One drawable's triangles and the colour it was made with.
#[derive(Clone, Debug, Default)]
pub struct ObjectDraw {
    pub meshes: Vec<MeshDraw>,
    /// `0xRRGGBB`, `0` for none; the textures named `ZHC...` take it.
    pub house_color: i32,
    /// Darkened by the shroud texture where it covers (`W3DShroudMaterialPass`): water, and
    /// drawables not entirely in clear cells.
    pub shrouded: bool,
    /// A fogged ghost: lit by the fogged light environment (`RTS3DScene::m_foggedLightEnv`).
    pub fogged: bool,
    /// Vertex colours only, no sun (terrain-lit decals such as roads and shadows).
    pub unlit: bool,
    /// Multiplied by the terrain's light map and cloud map, as `RoadShaderPixelShader` does
    /// (roads; only with `unlit`).
    pub terrain_noise: bool,
    /// The particle emitters of the model, at their bones (drawn by the particle pass).
    pub emitters: Vec<EmitterInstance>,
}

fn transform_point(m: &Matrix3D, p: [f32; 3]) -> [f32; 3] {
    let r = &m.0;
    [
        r[0][0] * p[0] + r[0][1] * p[1] + r[0][2] * p[2] + r[0][3],
        r[1][0] * p[0] + r[1][1] * p[1] + r[1][2] * p[2] + r[1][3],
        r[2][0] * p[0] + r[2][1] * p[1] + r[2][2] * p[2] + r[2][3],
    ]
}

fn rotate(m: &Matrix3D, n: [f32; 3]) -> [f32; 3] {
    let r = &m.0;
    [
        r[0][0] * n[0] + r[0][1] * n[1] + r[0][2] * n[2],
        r[1][0] * n[0] + r[1][1] * n[1] + r[1][2] * n[2],
        r[2][0] * n[0] + r[2][1] * n[1] + r[2][2] * n[2],
    ]
}

/// The root transform of an object at `position` turned `yaw` radians about z.
pub fn root_transform(position: [f32; 3], yaw: f32) -> Matrix3D {
    let (s, c) = (zh_common::math::gm_sinf(yaw), zh_common::math::gm_cosf(yaw));
    Matrix3D([
        [c, -s, 0.0, position[0]],
        [s, c, 0.0, position[1]],
        [0.0, 0.0, 1.0, position[2]],
    ])
}

/// Triangles of a prepared mesh with `bones` as the pose: a skin takes each vertex's
/// own bone, any other mesh sits on `bone`. `scale` is the template's asset scale.
pub fn draw_mesh(
    mesh: &PreparedMesh,
    bones: &[Pose],
    bone: usize,
    scale: f32,
    house_color: i32,
) -> Vec<MeshDraw> {
    let recolor = is_colored(house_color) && is_house_color_mesh(&mesh.name);
    let casts = casts_volume_shadow(mesh);
    let mut out = Vec::new();
    for (pass_index, pass) in mesh.passes.iter().enumerate() {
        let uv = pass.stages[0].uv.as_ref();
        let mut vertices = Vec::with_capacity(mesh.vertices.len());
        for (v, &p) in mesh.vertices.iter().enumerate() {
            let link = if mesh.skin {
                usize::from(mesh.bone_links.get(v).copied().unwrap_or(0))
            } else {
                bone
            };
            let Some(pose) = bones.get(link).or(bones.first()) else {
                return out;
            };
            let m = &pose.transform;
            let p = [p[0] * scale, p[1] * scale, p[2] * scale];
            let n = mesh.normals.get(v).copied().unwrap_or([0.0, 0.0, 1.0]);
            let mut material = mesh.materials[pass.vertex_material[v] as usize].clone();
            if recolor {
                recolor_material(&mut material, house_color);
            }
            let d = material.diffuse;
            let color = match mesh.dcg.as_ref().and_then(|c| c.get(v)) {
                // The colour array already holds the material's share (`Post_Load_Process`).
                Some(&c) if pass_index == 0 => [
                    ((c >> 16) & 255) as f32 / 255.0,
                    ((c >> 8) & 255) as f32 / 255.0,
                    (c & 255) as f32 / 255.0,
                    1.0,
                ],
                _ => [d[0], d[1], d[2], 1.0],
            };
            vertices.push(DrawVertex {
                pos: transform_point(m, p),
                normal: rotate(m, n),
                uv: uv.and_then(|u| u.get(v)).copied().unwrap_or([0.0, 0.0]),
                color,
            });
        }
        // Group the polygons by texture and shader.
        let mut groups: Vec<DrawGroup> = Vec::new();
        for (p, tri) in mesh.polygons.iter().enumerate() {
            let bits = pass.shaders.get(p).copied().unwrap_or(0);
            let texture = if shader::texturing(bits) {
                pass.stages[0]
                    .textures
                    .as_ref()
                    .and_then(|t| t.get(p).copied().flatten())
                    .and_then(|i| mesh.textures.get(i as usize))
                    .map(|n| n.to_ascii_lowercase())
            } else {
                None
            };
            let at = groups
                .iter()
                .position(|g| g.shader == bits && g.texture == texture)
                .unwrap_or_else(|| {
                    groups.push(DrawGroup {
                        texture: texture.clone(),
                        shader: bits,
                        indices: Vec::new(),
                    });
                    groups.len() - 1
                });
            groups[at].indices.extend_from_slice(tri);
        }
        out.push(MeshDraw {
            vertices,
            groups,
            casts_shadow: casts && pass_index == 0,
        });
    }
    out
}

/// The animation of a model at `frame`: its name as the state gives it.
pub struct Playing<'a> {
    pub name: &'a str,
    pub frame: f32,
}

/// A bone given a control transform (`Capture_Bone` and `Control_Bone`): the bone's name
/// in the model's hierarchy, and the matrix that goes onto its own transform.
#[derive(Clone, Debug)]
pub struct BoneControl {
    pub bone: String,
    pub transform: Matrix3D,
}

/// A model in the pose it is drawn in: its bones in the world, and the render object.
#[derive(Clone, Debug)]
pub struct ModelPose {
    /// The HLod, when the model is one; a plain mesh otherwise.
    pub hlod: Option<HLod>,
    /// The bones, the root first; a plain mesh has the root alone.
    pub bones: Vec<Pose>,
    /// The bone names, in bone order; empty for a plain mesh.
    pub bone_names: Vec<String>,
    /// Each bone's parent (`HTreeClass::Get_Parent_Index`, 0 for the root); empty for a plain mesh.
    pub bone_parents: Vec<usize>,
    /// The mesh of a model that is no HLod.
    plain: Option<std::sync::Arc<PreparedMesh>>,
    /// The emitter of a model that is no HLod but a lone particle emitter.
    emitter: Option<std::sync::Arc<EmitterDef>>,
}

impl ModelPose {
    /// The world transform of a bone by name (`Get_Bone_Index`, case-blind); `None` for the
    /// root and for a name the model does not have, as the reference answers 0 for both.
    pub fn bone_transform(&self, name: &str) -> Option<Matrix3D> {
        let i = self
            .bone_names
            .iter()
            .position(|b| b.eq_ignore_ascii_case(name))?;
        (i != 0).then(|| self.bones[i].transform)
    }
}

/// A model posed at `root`: the skeleton at the animation frame with the controlled bones
/// (`handleClientTurretPositioning`) on top. `None` when the model has no file.
pub fn pose_model(
    assets: &mut ModelAssets,
    model: &str,
    animation: Option<Playing>,
    root: &Matrix3D,
    scale: f32,
    controls: &[BoneControl],
) -> Option<ModelPose> {
    let hlod: Option<HLod> = assets.hlod(model).cloned();
    let Some(hlod) = hlod else {
        // A mesh with no skeleton, placed at the root.
        if let Some(Plain::Mesh(m)) = assets.plain(model).cloned() {
            return Some(ModelPose {
                hlod: None,
                bones: vec![Pose {
                    transform: *root,
                    visible: true,
                }],
                bone_names: Vec::new(),
                bone_parents: Vec::new(),
                plain: Some(m),
                emitter: None,
            });
        }
        // A lone emitter, placed at the root.
        if let Some(Plain::Emitter(e)) = assets.plain(model).cloned() {
            return Some(ModelPose {
                hlod: None,
                bones: vec![Pose {
                    transform: *root,
                    visible: true,
                }],
                bone_names: Vec::new(),
                bone_parents: Vec::new(),
                plain: None,
                emitter: Some(e),
            });
        }
        return None;
    };
    let tree = hlod.hierarchy_name.to_ascii_lowercase();
    let mut skeleton: Skeleton = Skeleton::new(assets.skeleton(&tree)?);
    if (scale - 1.0).abs() > 0.01 {
        skeleton.scale(scale);
    }
    let anim = animation
        .as_ref()
        .and_then(|a| assets.animation(a.name).map(|x| (x, a.frame)));
    let controlled: Vec<(usize, Matrix3D)> = controls
        .iter()
        .filter_map(|c| {
            // A bone the tree lacks answers 0, the root, which is never captured.
            let i = skeleton.bone_index(&c.bone);
            (i != 0).then_some((i, c.transform))
        })
        .collect();
    let bones = AnimatedSkeleton::new(&skeleton, anim.as_ref().map(|(a, _)| a.as_ref()))
        .evaluate_controlled(
            root,
            anim.as_ref().map_or(0.0, |(_, f)| *f),
            &controlled,
        );
    let bone_names = (0..skeleton.num_bones())
        .map(|i| skeleton.bone_name(i).to_string())
        .collect();
    let bone_parents = (0..skeleton.num_bones())
        .map(|i| skeleton.parent_index(i))
        .collect();
    Some(ModelPose {
        hlod: Some(hlod),
        bones,
        bone_names,
        bone_parents,
        plain: None,
        emitter: None,
    })
}

/// The triangles of a posed model.
pub fn draw_posed(
    assets: &mut ModelAssets,
    pose: &ModelPose,
    scale: f32,
    house_color: i32,
) -> ObjectDraw {
    draw_posed_hiding(assets, pose, scale, house_color, &[])
}

/// `RenderObjClass::Get_Sub_Object_By_Name`: the full name, or the part after the first `.`,
/// case-blind.
pub fn sub_object_name_matches(sub_name: &str, name: &str) -> bool {
    sub_name.eq_ignore_ascii_case(name)
        || sub_name
            .split_once('.')
            .is_some_and(|(_, suffix)| suffix.eq_ignore_ascii_case(name))
}

/// Which of the drawn sub-objects (the top level's models, then the aggregates', as
/// [`draw_posed_hiding`] walks them) the `Set_Hidden` calls `ops` leave hidden, in order:
/// `W3DModelDraw::doHideShowSubObjs` hides or shows the first sub-object of the name
/// (`Get_Sub_Object_By_Name`), then every sub-object on a bone below that one's bone
/// (`doHideShowBoneSubObjs`: the walk up the parents stops at the root, so a sub-object on the
/// root bone is no child of anything, and every other is a child of the root).
pub fn hidden_sub_objects(pose: &ModelPose, ops: &[(String, bool)]) -> Vec<bool> {
    let Some(hlod) = &pose.hlod else {
        return Vec::new();
    };
    let subs: Vec<_> = hlod
        .lods
        .last()
        .iter()
        .flat_map(|l| &l.models)
        .chain(hlod.aggregates.iter().flat_map(|a| &a.models))
        .collect();
    let mut hidden = vec![false; subs.len()];
    let parent = |b: usize| pose.bone_parents.get(b).copied().unwrap_or(0);
    for (name, hide) in ops {
        let Some(at) = subs.iter().position(|s| sub_object_name_matches(&s.name, name)) else {
            continue;
        };
        hidden[at] = *hide;
        let bone = subs[at].bone_index as usize;
        for (i, sub) in subs.iter().enumerate() {
            let mut b = sub.bone_index as usize;
            while b != 0 {
                b = parent(b);
                if b == bone {
                    hidden[i] = *hide;
                    break;
                }
            }
        }
    }
    hidden
}

/// [`draw_posed`] without the sub-objects named in `hidden` (`Set_Hidden` by
/// `W3DModelDraw::doHideShowSubObjs`).
pub fn draw_posed_hiding(
    assets: &mut ModelAssets,
    pose: &ModelPose,
    scale: f32,
    house_color: i32,
    hidden: &[String],
) -> ObjectDraw {
    let ops: Vec<(String, bool)> = hidden.iter().map(|h| (h.clone(), true)).collect();
    draw_posed_sub_objects(assets, pose, scale, house_color, &ops)
}

/// [`draw_posed`] after the `Set_Hidden` calls `ops` (see [`hidden_sub_objects`]).
pub fn draw_posed_sub_objects(
    assets: &mut ModelAssets,
    pose: &ModelPose,
    scale: f32,
    house_color: i32,
    ops: &[(String, bool)],
) -> ObjectDraw {
    let hidden = hidden_sub_objects(pose, ops);
    let mut draw = ObjectDraw {
        house_color,
        ..ObjectDraw::default()
    };
    let Some(hlod) = &pose.hlod else {
        if let Some(m) = &pose.plain {
            draw.meshes
                .extend(draw_mesh(m, &pose.bones, 0, scale, house_color));
        }
        if let Some(def) = &pose.emitter {
            draw.emitters.push(EmitterInstance {
                def: def.clone(),
                transform: pose.bones[0].transform,
                seed: 0,
            });
        }
        return draw;
    };
    let bones = &pose.bones;
    let level = hlod.lods.last();
    for (i, sub) in level
        .iter()
        .flat_map(|l| &l.models)
        .chain(hlod.aggregates.iter().flat_map(|a| &a.models))
        .enumerate()
    {
        let bone = sub.bone_index as usize;
        if bones.get(bone).is_some_and(|b| !b.visible) {
            continue;
        }
        if hidden.get(i).copied().unwrap_or(false) {
            continue;
        }
        match assets.sub_object(&sub.name.to_ascii_lowercase()) {
            Some(Plain::Mesh(m)) => draw
                .meshes
                .extend(draw_mesh(&m, bones, bone, scale, house_color)),
            Some(Plain::Emitter(def)) => {
                if let Some(b) = bones.get(bone) {
                    draw.emitters.push(EmitterInstance {
                        def,
                        transform: b.transform,
                        seed: sub.bone_index,
                    });
                }
            }
            _ => {}
        }
    }
    draw
}

/// A model drawn at `root`. `None` when the model has no file.
pub fn draw_model(
    assets: &mut ModelAssets,
    model: &str,
    animation: Option<Playing>,
    root: &Matrix3D,
    scale: f32,
    house_color: i32,
) -> Option<ObjectDraw> {
    let pose = pose_model(assets, model, animation, root, scale, &[])?;
    Some(draw_posed(assets, &pose, scale, house_color))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_prep::{Material, Pass, Stage};

    #[test]
    fn a_sub_object_is_found_by_its_full_name_or_the_part_after_the_dot() {
        assert!(sub_object_name_matches("ZBSUPPLYDK_B.SUP30", "SUP30"));
        assert!(sub_object_name_matches("ZBSUPPLYDK_B.SUP30", "zbsupplydk_b.sup30"));
        assert!(!sub_object_name_matches("ZBSUPPLYDK_B.SUP30", "SUP3"));
        assert!(sub_object_name_matches("Barrel", "barrel"));
    }

    fn bone(tx: f32, tz: f32) -> Pose {
        Pose {
            transform: Matrix3D([
                [1.0, 0.0, 0.0, tx],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, tz],
            ]),
            visible: true,
        }
    }

    /// A two-vertex skin: vertex 0 on bone 1, vertex 1 on bone 2, one triangle (degenerate
    /// third index repeats vertex 1), textured and house-coloured.
    fn skin() -> PreparedMesh {
        let shader_bits = (1 << 16) | (1 << 19);
        PreparedMesh {
            name: "tank.housecolor_stripe".into(),
            skin: true,
            vertices: vec![[1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 2],
            polygons: vec![[0, 1, 1]],
            bone_links: vec![1, 2],
            textures: vec!["Skin.TGA".into()],
            materials: vec![Material {
                ambient: [1.0; 3],
                diffuse: [1.0; 3],
                emissive: [0.0; 3],
                specular: [0.0; 3],
                shininess: 0.0,
                opacity: 1.0,
            }],
            passes: vec![Pass {
                vertex_material: vec![0, 0],
                shaders: vec![shader_bits],
                stages: [
                    Stage {
                        uv: Some(vec![[0.25, 0.5], [0.75, 0.5]]),
                        textures: Some(vec![Some(0)]),
                    },
                    Stage::default(),
                ],
            }],
            ..PreparedMesh::default()
        }
    }

    #[test]
    fn a_skin_moves_each_vertex_with_its_own_bone() {
        let bones = [bone(0.0, 0.0), bone(10.0, 0.0), bone(0.0, 5.0)];
        let parts = draw_mesh(&skin(), &bones, 0, 1.0, 0);
        assert_eq!(parts.len(), 1);
        let v = &parts[0].vertices;
        assert_eq!(v[0].pos, [11.0, 0.0, 0.0]);
        assert_eq!(v[1].pos, [2.0, 0.0, 5.0]);
        assert_eq!(v[0].uv, [0.25, 0.5]);
        let g = &parts[0].groups[0];
        assert_eq!(g.texture.as_deref(), Some("skin.tga"));
        assert_eq!(g.indices, vec![0, 1, 1]);
    }

    #[test]
    fn the_house_colour_tints_a_housecolor_mesh_only() {
        let bones = [bone(0.0, 0.0), bone(0.0, 0.0), bone(0.0, 0.0)];
        let tinted = draw_mesh(&skin(), &bones, 0, 1.0, 0x0000_80ff);
        let c = tinted[0].vertices[0].color;
        assert!(
            (c[0] - 0.0).abs() < 1e-6 && (c[2] - 1.0).abs() < 1e-6,
            "{c:?}"
        );
        let mut other = skin();
        other.name = "tank.body".into();
        let plain = draw_mesh(&other, &bones, 0, 1.0, 0x0000_80ff);
        assert_eq!(plain[0].vertices[0].color, [1.0, 1.0, 1.0, 1.0]);
    }

    #[test]
    fn the_root_transform_turns_about_z_and_moves() {
        let m = root_transform([10.0, 20.0, 3.0], std::f32::consts::FRAC_PI_2);
        let p = transform_point(&m, [1.0, 0.0, 0.0]);
        assert!((p[0] - 10.0).abs() < 1e-5 && (p[1] - 21.0).abs() < 1e-5 && p[2] == 3.0);
    }
}
