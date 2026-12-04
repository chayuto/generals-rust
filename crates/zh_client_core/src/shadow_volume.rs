//! Volume shadows (slice R5 of `docs/CLIENT_ARCHITECTURE_PLAN.md`): the shadow volume a model with
//! `Shadow = SHADOW_VOLUME` casts from the sun, as `W3DVolumetricShadow` builds it.
//!
//! No packet: device code, unit tests below. Reference:
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngineDevice/Source/W3DDevice/GameClient/Shadow/W3DVolumetricShadow.cpp`
//! (`buildSilhouette`, `constructVolume`, `updateMeshVolume`) and `W3DShadow.cpp`
//! (`W3DShadowManager::setTimeOfDay`, the light is `-lightPos` normalised, `SUN_DISTANCE_FROM_GROUND`
//! away).
//!
//! A polygon is lit when the vector from the light to its first vertex has a negative dot with its
//! normal (`POLY_VISIBLE`). A silhouette edge joins a lit polygon to an unlit one, or belongs to a lit
//! polygon alone (`addNeighborlessEdges`). Each edge is extruded away from the light into a
//! quadrilateral of two triangles, `vertex + (vertex - light) * scale`. The scale takes the point to
//! the floor under the model (`vectorScale`: `|(z - floorZ) / lightRay.z|` over the ray's length); the
//! reference uses one scale for the whole model (the longest of its bounding box corners) where each
//! vertex here reaches the floor exactly, which is the same on the ground and shorter above it.
//! `zh_render` counts the volume's front and back faces in the stencil buffer and darkens the pixels
//! that end up inside.
//!
//! Not ported: the neighbour test of `buildPolygonNeighbors` drops edges between polygons whose
//! normals are opposite (a fold), vertices are welded by position rather than by the mesh's own
//! vertex indices, skins are posed as the draw already has them, `updateOptimalExtrusionPadding`
//! (the floor is the lowest terrain height of the map, as for airborne units) and the update budget.

use std::collections::BTreeMap;

use zh_common::math::{gm_floorf, gm_sqrtf};

use crate::mesh_prep::shader;
use crate::model_scene::ObjectDraw;

/// `SUN_DISTANCE_FROM_GROUND` of `W3DShadow.cpp`.
pub const SUN_DISTANCE_FROM_GROUND: f32 = 10000.0;
/// `SHADOW_EXTRUSION_BUFFER`: how far past the floor a volume reaches.
pub const SHADOW_EXTRUSION_BUFFER: f32 = 0.1;

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The light's position in the world: `W3DShadowManager::setTimeOfDay` normalises `-lightPos` (the
/// direction the sun's rays travel is `lightPos`) and puts the light that far from the origin.
pub fn light_position(light_pos: V3) -> V3 {
    let ray = [-light_pos[0], -light_pos[1], -light_pos[2]];
    let len = gm_sqrtf(dot(ray, ray));
    if len < 1e-6 {
        return [0.0, 0.0, SUN_DISTANCE_FROM_GROUND];
    }
    [
        ray[0] / len * SUN_DISTANCE_FROM_GROUND,
        ray[1] / len * SUN_DISTANCE_FROM_GROUND,
        ray[2] / len * SUN_DISTANCE_FROM_GROUND,
    ]
}

/// The triangles of a model that cast: those drawn opaque or alpha tested (`initFromHLOD` leaves
/// out alpha and translucent meshes unless they are flagged to cast).
pub fn caster_triangles(draw: &ObjectDraw) -> Vec<[V3; 3]> {
    let mut out = Vec::new();
    for mesh in &draw.meshes {
        for g in &mesh.groups {
            if shader::dst_blend(g.shader) != 0 {
                continue;
            }
            for t in g.indices.chunks_exact(3) {
                let p = |i: u32| mesh.vertices[i as usize].pos;
                out.push([p(t[0]), p(t[1]), p(t[2])]);
            }
        }
    }
    out
}

fn weld_key(p: V3) -> (i32, i32, i32) {
    // A thousandth of a unit: the same corner of two polygons.
    (
        gm_floorf(p[0] * 1000.0 + 0.5) as i32,
        gm_floorf(p[1] * 1000.0 + 0.5) as i32,
        gm_floorf(p[2] * 1000.0 + 0.5) as i32,
    )
}

/// `buildSilhouette`: the edges between polygons the light reaches and polygons it does not, and
/// the open edges of lit polygons.
pub fn silhouette_edges(tris: &[[V3; 3]], light: V3) -> Vec<(V3, V3)> {
    let mut ids: BTreeMap<(i32, i32, i32), u32> = BTreeMap::new();
    let mut points: Vec<V3> = Vec::new();
    let mut id_of = |p: V3| -> u32 {
        *ids.entry(weld_key(p)).or_insert_with(|| {
            points.push(p);
            (points.len() - 1) as u32
        })
    };
    // An edge by its ordered corner ids: how many lit and unlit polygons use it.
    let mut edges: BTreeMap<(u32, u32), (u32, u32)> = BTreeMap::new();
    for t in tris {
        let n = cross(sub(t[1], t[0]), sub(t[2], t[0]));
        if dot(n, n) < 1e-12 {
            continue;
        }
        let lit = dot(sub(t[0], light), n) < 0.0;
        let c = [id_of(t[0]), id_of(t[1]), id_of(t[2])];
        for k in 0..3 {
            let (a, b) = (c[k], c[(k + 1) % 3]);
            if a == b {
                continue;
            }
            let e = edges.entry((a.min(b), a.max(b))).or_default();
            if lit {
                e.0 += 1;
            } else {
                e.1 += 1;
            }
        }
    }
    edges
        .into_iter()
        .filter(|&(_, (lit, unlit))| lit > 0 && (unlit > 0 || lit == 1))
        .map(|((a, b), _)| (points[a as usize], points[b as usize]))
        .collect()
}

/// `constructVolume`: the silhouette edges extruded away from the light down to `floor_z`, as
/// triangles (three vertices each).
pub fn extrude_edges(edges: &[(V3, V3)], light: V3, floor_z: f32) -> Vec<V3> {
    let far = |p: V3| -> V3 {
        // Where the ray from the light through `p` reaches the floor (or a long way on when the
        // point is already under it).
        let drop = light[2] - p[2];
        let scale = if drop > 1e-3 {
            ((p[2] - floor_z).max(0.0) + SHADOW_EXTRUSION_BUFFER) / drop // determinism-ok: client drawing, not logic; a literal bound
        } else {
            0.0
        };
        let v = sub(p, light);
        [
            p[0] + v[0] * scale,
            p[1] + v[1] * scale,
            p[2] + v[2] * scale,
        ]
    };
    let mut out = Vec::with_capacity(edges.len() * 6);
    for &(p, q) in edges {
        let (fp, fq) = (far(p), far(q));
        out.extend_from_slice(&[p, fp, fq, p, fq, q]);
    }
    out
}

/// The shadow volume of a drawn model: triangles of the sides, open at the top and bottom.
pub fn object_volume(draw: &ObjectDraw, light: V3, floor_z: f32) -> Vec<V3> {
    let tris = caster_triangles(draw);
    extrude_edges(&silhouette_edges(&tris, light), light, floor_z)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model_scene::{DrawGroup, DrawVertex, MeshDraw};

    /// A unit cube from (0,0,0) to (1,1,1), outward counter-clockwise faces.
    fn cube() -> Vec<[V3; 3]> {
        let p = |x: f32, y: f32, z: f32| [x, y, z];
        let quad = |a: V3, b: V3, c: V3, d: V3| [[a, b, c], [a, c, d]];
        let faces = [
            quad(p(0., 0., 0.), p(0., 1., 0.), p(1., 1., 0.), p(1., 0., 0.)), // bottom
            quad(p(0., 0., 1.), p(1., 0., 1.), p(1., 1., 1.), p(0., 1., 1.)), // top
            quad(p(0., 0., 0.), p(1., 0., 0.), p(1., 0., 1.), p(0., 0., 1.)), // y = 0
            quad(p(0., 1., 0.), p(0., 1., 1.), p(1., 1., 1.), p(1., 1., 0.)), // y = 1
            quad(p(0., 0., 0.), p(0., 0., 1.), p(0., 1., 1.), p(0., 1., 0.)), // x = 0
            quad(p(1., 0., 0.), p(1., 1., 0.), p(1., 1., 1.), p(1., 0., 1.)), // x = 1
        ];
        faces.iter().flatten().copied().collect()
    }

    #[test]
    fn the_light_stands_opposite_the_ray_it_shines_along() {
        let l = light_position([0.0, 0.0, -2.0]);
        assert_eq!(l, [0.0, 0.0, SUN_DISTANCE_FROM_GROUND]);
        let l = light_position([-3.0, 0.0, -4.0]);
        assert!(
            (l[0] - 6000.0).abs() < 1.0 && (l[2] - 8000.0).abs() < 1.0,
            "{l:?}"
        );
    }

    #[test]
    fn a_cube_lit_from_above_has_its_top_outline_as_the_silhouette() {
        let edges = silhouette_edges(&cube(), [0.5, 0.5, 10_000.0]);
        // Four edges around the top face (the two triangles' diagonal is not one).
        assert_eq!(edges.len(), 4, "{edges:?}");
        assert!(edges.iter().all(|(a, b)| a[2] == 1.0 && b[2] == 1.0));
    }

    #[test]
    fn a_slanted_sun_makes_a_six_edge_outline() {
        // From the +x, +y, +z corner side: the lit faces are the top, x = 1 and y = 1; the
        // outline runs through six edges.
        let edges = silhouette_edges(&cube(), [10_000.0, 10_000.0, 10_000.0]);
        assert_eq!(edges.len(), 6, "{edges:?}");
    }

    #[test]
    fn an_open_edge_of_a_lit_polygon_is_a_silhouette_edge() {
        let one = [[[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]];
        // The light is on the side the normal (+z) faces.
        assert_eq!(silhouette_edges(&one, [0.0, 0.0, 100.0]).len(), 3);
        // Seen from behind it casts nothing (the polygon is not lit).
        assert!(silhouette_edges(&one, [0.0, 0.0, -100.0]).is_empty());
    }

    #[test]
    fn a_volume_reaches_the_floor_along_the_light_ray() {
        let light = [0.0, 0.0, 1000.0];
        let edges = [([10.0, 0.0, 5.0], [10.0, 4.0, 5.0])];
        let tris = extrude_edges(&edges, light, 0.0);
        assert_eq!(tris.len(), 6);
        // The extruded points lie 0.1 below the floor on the ray from the light.
        let far = tris[1];
        assert!((far[2] + 0.1).abs() < 1e-3, "{far:?}");
        // The ray from the light (0,0,1000) through (10,0,5) heads towards +x.
        assert!(far[0] > 10.0 && far[1].abs() < 1e-3, "{far:?}");
        // And it is on the line: (far - light) is parallel to (p - light).
        let (u, v) = (sub(far, light), sub(edges[0].0, light));
        let c = cross(u, v);
        assert!(dot(c, c) < 1e-2 * dot(u, u), "{c:?}");
    }

    #[test]
    fn only_opaque_groups_cast() {
        let verts: Vec<DrawVertex> = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]]
            .iter()
            .map(|&pos| DrawVertex {
                pos,
                normal: [0.0, 0.0, 1.0],
                uv: [0.0; 2],
                color: [1.0; 4],
            })
            .collect();
        let group = |shader: u32| DrawGroup {
            texture: None,
            shader,
            indices: vec![0, 1, 2],
        };
        let draw = |shader: u32| ObjectDraw {
            meshes: vec![MeshDraw {
                vertices: verts.clone(),
                groups: vec![group(shader)],
            }],
            ..ObjectDraw::default()
        };
        let additive = crate::shadow::ADDITIVE_SHADER_BITS;
        assert_eq!(caster_triangles(&draw(0)).len(), 1);
        assert!(caster_triangles(&draw(additive)).is_empty());
    }
}
