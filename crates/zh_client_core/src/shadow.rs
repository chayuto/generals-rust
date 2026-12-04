//! Decal shadows (slice R5 of `docs/CLIENT_ARCHITECTURE_PLAN.md`): the flat textured quad under a
//! unit that `W3DProjectedShadowManager::queueSimpleDecal` draws for `SHADOW_DECAL` templates.
//!
//! No packet: device code, unit tests below. The quad is `ShadowSizeX` by `ShadowSizeY` centred on
//! the object, its u axis the object's x axis turned flat onto the ground plane, lifted one unit
//! along the ground normal, blended as `flushDecals` picks (`SHADOW_ALPHA_DECAL` alpha,
//! `SHADOW_ADDITIVE_DECAL` additive, otherwise multiplicative).
//!
//! Not ported: volume shadows (`W3DVolumetricShadow`), projected shadows (`W3DProjectedShadow`
//! render-to-texture and the sun-direction projection), decal offsets, the terrain-conforming mesh
//! of `queueDecal` for large decals (a flat quad is drawn), shadow colour and opacity fades, and
//! the ground normal of the exact `getHeightMapHeight` (the cell's two triangles are used).

use zh_assets::map::HeightMapData;
use zh_common::io::map_object::MAP_HEIGHT_SCALE;
use zh_common::math::gamemath::{gm_cosf, gm_sinf};
use zh_common::math::{gm_floorf, gm_sqrtf};
use zh_logic::object::thing_template::{SHADOW_ADDITIVE_DECAL, SHADOW_ALPHA_DECAL, SHADOW_DECAL};

use crate::model_scene::{DrawGroup, DrawVertex, MeshDraw, ObjectDraw};
use crate::roads::MapTerrain;
use crate::terrain_mesh::MAP_XY_FACTOR;
use crate::water::ALPHA_SHADER_BITS;

/// `_PresetMultiplicativeShader`: source zero, destination source colour, texturing.
pub const MULTIPLICATIVE_SHADER_BITS: u32 = (2 << 5) | (1 << 16);
/// `_PresetAdditiveShader`: source alpha, destination one, texturing.
pub const ADDITIVE_SHADER_BITS: u32 = (2 << 14) | (1 << 5) | (1 << 16);

/// How a decal blends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecalKind {
    Multiplicative,
    Alpha,
    Additive,
}

/// The decal a template's `m_shadowType` asks for, if any.
pub fn decal_kind(shadow_type: i32) -> Option<DecalKind> {
    if shadow_type & SHADOW_DECAL == 0 {
        None
    } else if shadow_type & SHADOW_ALPHA_DECAL != 0 {
        Some(DecalKind::Alpha)
    } else if shadow_type & SHADOW_ADDITIVE_DECAL != 0 {
        Some(DecalKind::Additive)
    } else {
        Some(DecalKind::Multiplicative)
    }
}

/// The ground under a decal.
pub trait Ground {
    /// `getHeightMapHeight`: the height and the unit normal at a world position.
    fn height_and_normal(&self, x: f32, y: f32) -> (f32, [f32; 3]);
}

fn height_at(hm: &HeightMapData, ix: i32, iy: i32) -> f32 {
    let x = ix.clamp(0, hm.width - 1);
    let y = iy.clamp(0, hm.height - 1);
    f32::from(hm.get_height(x, y)) * MAP_HEIGHT_SCALE
}

impl Ground for MapTerrain<'_> {
    fn height_and_normal(&self, x: f32, y: f32) -> (f32, [f32; 3]) {
        let hm = self.height_map;
        let b = hm.border_size as f32;
        let (gx, gy) = (x / MAP_XY_FACTOR + b, y / MAP_XY_FACTOR + b);
        let (ix, iy) = (gm_floorf(gx) as i32, gm_floorf(gy) as i32);
        let (fx, fy) = (gx - ix as f32, gy - iy as f32);
        let z0 = height_at(hm, ix, iy);
        let z1 = height_at(hm, ix + 1, iy);
        let z2 = height_at(hm, ix + 1, iy + 1);
        let z3 = height_at(hm, ix, iy + 1);
        // The cell is two triangles, 0-1-2 below the diagonal 0-2 and 0-2-3 above it.
        let (z, dzdx, dzdy) = if fx >= fy {
            (z0 + (z1 - z0) * fx + (z2 - z1) * fy, z1 - z0, z2 - z1)
        } else {
            (z0 + (z2 - z3) * fx + (z3 - z0) * fy, z2 - z3, z3 - z0)
        };
        let n = [-dzdx / MAP_XY_FACTOR, -dzdy / MAP_XY_FACTOR];
        let l = gm_sqrtf(n[0] * n[0] + n[1] * n[1] + 1.0);
        (z, [n[0] / l, n[1] / l, 1.0 / l])
    }
}

/// One shadow to draw.
#[derive(Clone, Debug)]
pub struct Decal {
    pub position: [f32; 2],
    /// The object's turn about z.
    pub yaw: f32,
    /// `ShadowSizeX`, `ShadowSizeY`.
    pub size: [f32; 2],
    /// `ShadowTexture`.
    pub texture: String,
    pub kind: DecalKind,
}

/// `queueSimpleDecal`: the four corners and the quad of two triangles.
pub fn decal_draw(d: &Decal, ground: &dyn Ground) -> ObjectDraw {
    let (z, n) = ground.height_and_normal(d.position[0], d.position[1]);
    let x_axis = [gm_cosf(d.yaw), gm_sinf(d.yaw), 0.0];
    let along = x_axis[0] * n[0] + x_axis[1] * n[1] + x_axis[2] * n[2];
    let mut u = [
        x_axis[0] - along * n[0],
        x_axis[1] - along * n[1],
        x_axis[2] - along * n[2],
    ];
    let ul = gm_sqrtf(u[0] * u[0] + u[1] * u[1] + u[2] * u[2]);
    if ul != 0.0 {
        u = [u[0] / ul, u[1] / ul, u[2] / ul];
    }
    let v = [
        u[1] * n[2] - u[2] * n[1],
        u[2] * n[0] - u[0] * n[2],
        u[0] * n[1] - u[1] * n[0],
    ];
    // Lifted one unit along the normal to keep clear of the terrain.
    let centre = [d.position[0] + n[0], d.position[1] + n[1], z + n[2]];
    let at = |su: f32, sv: f32| {
        [0, 1, 2].map(|k| centre[k] + v[k] * d.size[1] * sv + u[k] * d.size[0] * su)
    };
    // Top-left, bottom-left, bottom-right, top-right as the reference lists them.
    let corners = [
        (at(-0.5, -0.5), [0.0, 0.0]),
        (at(-0.5, 0.5), [0.0, 1.0]),
        (at(0.5, 0.5), [1.0, 1.0]),
        (at(0.5, -0.5), [1.0, 0.0]),
    ];
    let vertices = corners
        .iter()
        .map(|&(pos, uv)| DrawVertex {
            pos,
            normal: [0.0, 0.0, 1.0],
            uv,
            color: [1.0; 4],
        })
        .collect();
    let shader = match d.kind {
        DecalKind::Multiplicative => MULTIPLICATIVE_SHADER_BITS,
        DecalKind::Alpha => ALPHA_SHADER_BITS,
        DecalKind::Additive => ADDITIVE_SHADER_BITS,
    };
    ObjectDraw {
        meshes: vec![MeshDraw {
            casts_shadow: false,
            vertices,
            groups: vec![DrawGroup {
                texture: Some(d.texture.to_ascii_lowercase()),
                shader,
                indices: vec![0, 1, 2, 0, 2, 3],
            }],
        }],
        house_color: 0,
        shrouded: true,
        unlit: true,
        ..ObjectDraw::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Flat(f32);
    impl Ground for Flat {
        fn height_and_normal(&self, _: f32, _: f32) -> (f32, [f32; 3]) {
            (self.0, [0.0, 0.0, 1.0])
        }
    }

    fn span(v: &[f32]) -> f32 {
        v.iter().cloned().fold(f32::MIN, f32::max) - v.iter().cloned().fold(f32::MAX, f32::min)
    }

    #[test]
    fn the_blend_follows_the_shadow_type_flags() {
        assert_eq!(decal_kind(0), None);
        assert_eq!(decal_kind(SHADOW_DECAL), Some(DecalKind::Multiplicative));
        assert_eq!(
            decal_kind(SHADOW_DECAL | SHADOW_ALPHA_DECAL),
            Some(DecalKind::Alpha)
        );
        assert_eq!(
            decal_kind(SHADOW_DECAL | SHADOW_ADDITIVE_DECAL),
            Some(DecalKind::Additive)
        );
    }

    #[test]
    fn a_decal_is_a_sized_quad_one_unit_over_flat_ground_turned_with_the_object() {
        let d = Decal {
            position: [100.0, 50.0],
            yaw: std::f32::consts::FRAC_PI_2,
            size: [20.0, 10.0],
            texture: "ShadowI.tga".into(),
            kind: DecalKind::Multiplicative,
        };
        let draw = decal_draw(&d, &Flat(7.0));
        let m = &draw.meshes[0];
        assert_eq!(m.vertices.len(), 4);
        assert!(m.vertices.iter().all(|v| (v.pos[2] - 8.0).abs() < 1e-5));
        // Turned a quarter, the 20 long u axis runs along y.
        let ys: Vec<f32> = m.vertices.iter().map(|v| v.pos[1]).collect();
        let xs: Vec<f32> = m.vertices.iter().map(|v| v.pos[0]).collect();
        assert!((span(&ys) - 20.0).abs() < 1e-3 && (span(&xs) - 10.0).abs() < 1e-3);
        assert_eq!(m.groups[0].shader, MULTIPLICATIVE_SHADER_BITS);
        assert_eq!(m.groups[0].texture.as_deref(), Some("shadowi.tga"));
    }

    #[test]
    fn a_slope_tilts_the_quad_onto_the_ground() {
        struct Slope;
        impl Ground for Slope {
            fn height_and_normal(&self, x: f32, _: f32) -> (f32, [f32; 3]) {
                // Rising one unit per unit of x.
                let l = gm_sqrtf(2.0);
                (x, [-1.0 / l, 0.0, 1.0 / l])
            }
        }
        let d = Decal {
            position: [0.0, 0.0],
            yaw: 0.0,
            size: [10.0, 10.0],
            texture: "s".into(),
            kind: DecalKind::Alpha,
        };
        let m = &decal_draw(&d, &Slope).meshes[0];
        let zs: Vec<f32> = m.vertices.iter().map(|v| v.pos[2]).collect();
        assert!(span(&zs) > 6.0, "{zs:?}");
    }
}
