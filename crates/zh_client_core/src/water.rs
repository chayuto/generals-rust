//! The water areas of a map as triangles: `WaterRenderObjClass::renderWater` for the
//! polygon triggers marked as water (`W3DWater.cpp`): `drawTrapezoidWater` for a lake and
//! `drawRiverWater` for a river.
//!
//! A lake polygon is cut into trapezoids (the first point, two points further along the
//! outline, and the next), each a grid of about eight map cells a side, flat at the heights of
//! its corner points, with texture coordinates from the world position over 150 units plus a
//! small wobble (`m_riverVOrigin` moves it; the reference adds 0.002 a logic frame). A river
//! is a strip over the two banks of the outline, the texture running along it. Both take the
//! diffuse colour of `drawTrapezoidWater`: the standing water colour, or, when the INI leaves it at
//! white, the terrain's ambient and light mixed and then tinted by the time of day's
//! `DiffuseColor` (with the reference's byte order: it reads the red share from the low byte,
//! which is blue), and the alpha of `DiffuseColor`. Drawn with the alpha preset shader (the
//! additive one when `AdditiveBlending` is set) from `StandingWaterTexture`.
//!
//! The soft shore edge (`ShowSoftWaterEdge`): the shoreline tiles of the terrain
//! ([`shoreline_vertices`], `updateShorelineTile`) write an opacity into the destination alpha,
//! which the clear sets to `TransparentWaterMinOpacity` elsewhere, and a lake blends by it
//! (`SRCBLEND = DESTALPHA`, [`DEST_ALPHA_BIT`]). Rivers keep the plain alpha blend.
//!
//! Not here: the pixel shader's sparkle and noise stages, reflections, the shroud's tint, the deforming water grid
//! (`renderWaterMesh`) and the sea of the pixel shader water type, `featherWater` (zero in the
//! retail data) and the river's alpha edge texture.
//!
//! Tests: the unit tests below.

use zh_common::math::{gm_cosf, gm_floorf, gm_sinf, gm_sqrtf};

use crate::model_scene::{DrawGroup, DrawVertex, MeshDraw, ObjectDraw};

/// `MAP_XY_FACTOR`.
const MAP_XY_FACTOR: f32 = 10.0;
/// `waterFactor` of `drawTrapezoidWater`: world units per texture repeat.
const WATER_FACTOR: f32 = 150.0;
/// `ShaderClass::_PresetAlphaShader` bits as `ShaderClass::Get_Bits` reads them: source alpha,
/// destination one minus source alpha, texturing.
pub const ALPHA_SHADER_BITS: u32 = (2 << 14) | (5 << 5) | (1 << 16);
/// `ShaderClass::_PresetAdditiveShader`: one and one, texturing.
pub const ADDITIVE_SHADER_BITS: u32 = (1 << 14) | (1 << 5) | (1 << 16);

/// Not a `ShaderClass` bit: the water's soft edge, `SRCBLEND = D3DBLEND_DESTALPHA` and
/// `DESTBLEND = D3DBLEND_INVDESTALPHA` (`ONE` with additive water), set beside the shader by
/// `drawTrapezoidWater` when the edge is soft.
pub const DEST_ALPHA_BIT: u32 = 1 << 31;

/// `TheWaterTransparency`'s soft edge: `TransparentWaterDepth` and `TransparentWaterMinOpacity`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoftEdge {
    pub depth: f32,
    pub min_opacity: f32,
}

impl SoftEdge {
    /// The edge is soft with `m_showSoftWaterEdge` and a nonzero depth (the reference also
    /// needs an `A8R8G8B8` back buffer, which the retail setup has).
    pub fn of(show: bool, depth: f32, min_opacity: f32) -> Option<SoftEdge> {
        (show && depth != 0.0).then_some(SoftEdge { depth, min_opacity })
    }
}

/// `WaterRenderObjClass::getWaterHeight`: the height of the highest water area (its first
/// point's) that holds the point rounded to whole units, 0 outside every one.
pub fn water_height_at(polygons: &[WaterPolygon], x: f32, y: f32) -> f32 {
    let px = gm_floorf(x + 0.5) as i32;
    let py = gm_floorf(y + 0.5) as i32;
    let mut water_z = 0.0f32;
    for poly in polygons {
        if poly.points.is_empty() || !point_in_polygon(&poly.points, px, py) {
            continue;
        }
        let z = poly.points[0][2] as f32;
        if z >= water_z {
            water_z = z;
        }
    }
    water_z
}

/// `PolygonTrigger::pointInTrigger`: the bounds, then the ray cast of the reference.
fn point_in_polygon(points: &[[i32; 3]], x: i32, y: i32) -> bool {
    let (mut lo, mut hi) = ([i32::MAX; 2], [i32::MIN; 2]);
    for p in points {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    if x < lo[0] || y < lo[1] || x > hi[0] || y > hi[1] {
        return false;
    }
    let mut inside = false;
    let n = points.len();
    for i in 0..n {
        let p1 = points[i];
        let p2 = points[(i + 1) % n];
        if p1[1] == p2[1]
            || (p1[1] < y && p2[1] < y)
            || (p1[1] >= y && p2[1] >= y)
            || (p1[0] < x && p2[0] < x)
        {
            continue;
        }
        let dy = p2[1].wrapping_sub(p1[1]);
        let dx = p2[0].wrapping_sub(p1[0]);
        let ix = p1[0] as f32 + (dx.wrapping_mul(y.wrapping_sub(p1[1])) as f32) / dy as f32;
        if ix >= x as f32 {
            inside = !inside;
        }
    }
    inside
}

/// The shoreline tiles (`updateShorelineTile` over the map, `renderShoreLinesSorted`): every
/// cell with a corner under water and none outside the water areas, kept when a corner is above
/// the water or less than `depth * min_opacity` under it. Each is two triangles (split as the
/// terrain cell, `flip`) of `(position on the terrain, t)` with
/// `t = (water - terrain) / (depth * min_opacity)`; the destination alpha written there is
/// `t` clamped to `0..=min_opacity` (`m_destAlphaTexture`, `initDestAlphaLUT`).
/// `height(i, j)` is the map's height sample in world units, `border` its border cells.
pub fn shoreline_vertices(
    polygons: &[WaterPolygon],
    edge: SoftEdge,
    cells: (i32, i32),
    border: i32,
    height: impl Fn(i32, i32) -> f32,
    flip: impl Fn(i32, i32) -> bool,
) -> Vec<([f32; 3], f32)> {
    let mut out = Vec::new();
    if polygons.is_empty() {
        return out;
    }
    let transparent_depth = edge.depth * edge.min_opacity;
    let scale = 1.0 / transparent_depth;
    for j in 0..cells.1 {
        for i in 0..cells.0 {
            let x0 = (i - border) as f32 * MAP_XY_FACTOR;
            let y0 = (j - border) as f32 * MAP_XY_FACTOR;
            let x1 = (i - border + 1) as f32 * MAP_XY_FACTOR;
            let y1 = (j - border + 1) as f32 * MAP_XY_FACTOR;
            let corners = [
                (x0, y0, height(i, j)),
                (x1, y0, height(i + 1, j)),
                (x1, y1, height(i + 1, j + 1)),
                (x0, y1, height(i, j + 1)),
            ];
            let water = corners.map(|(x, y, _)| water_height_at(polygons, x, y));
            let mut side = 0;
            for k in 0..4 {
                if water[k] > corners[k].2 {
                    side |= 1 << k;
                }
            }
            if side == 0 || water[0] * water[1] * water[2] * water[3] <= 0.0 {
                continue;
            }
            if side == 0xf && (0..4).all(|k| water[k] - corners[k].2 >= transparent_depth) {
                continue;
            }
            let v = |k: usize| {
                let (x, y, z) = corners[k];
                ([x, y, z], (water[k] - z) * scale)
            };
            let order: [usize; 6] = if flip(i, j) {
                [1, 3, 0, 1, 2, 3]
            } else {
                [0, 2, 3, 0, 1, 2]
            };
            out.extend(order.iter().map(|&k| v(k)));
        }
    }
    out
}

/// A `PolygonTrigger` that `isWaterArea`.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterPolygon {
    /// The outline, in world units (the trigger's integer points).
    pub points: Vec<[i32; 3]>,
    pub is_river: bool,
    /// `getRiverStart`.
    pub river_start: i32,
}

/// What the INI and the map's lighting give the water.
#[derive(Clone, Debug, PartialEq)]
pub struct WaterStyle {
    /// `StandingWaterTexture`, as the file name.
    pub texture: String,
    /// `AdditiveBlending`.
    pub additive: bool,
    /// `StandingWaterColor`; white means "take the terrain light".
    pub standing_color: [f32; 3],
    /// `DiffuseColor` of the time of day's `WaterSet`: red, green, blue and alpha, 0 to 255.
    pub water_diffuse: [u32; 4],
    /// `m_terrainAmbient[0]`.
    pub ambient: [f32; 3],
    /// The first `m_numGlobalLights` lights: diffuse colour and the negated z of the position.
    pub lights: Vec<([f32; 3], f32)>,
}

impl WaterStyle {
    /// The vertex colour of the water, 0 to 1 per channel, alpha last
    /// (`drawTrapezoidWater` and `drawRiverWater` compute the same value).
    pub fn diffuse(&self) -> [f32; 4] {
        let s = self.standing_color;
        let (mut r, mut g, mut b);
        if s == [1.0, 1.0, 1.0] {
            let mut shade = self.ambient;
            for (diffuse, neg_z) in &self.lights {
                if *neg_z > 0.0 {
                    for c in 0..3 {
                        shade[c] += neg_z * diffuse[c];
                    }
                }
            }
            // `waterDiffuse & 0xff` is the blue byte, so the "red" share comes from blue.
            let [wr, wg, wb, _] = self.water_diffuse;
            r = shade[0] * (wb & 255) as f32 / 255.0 * 255.0;
            g = shade[1] * (wg & 255) as f32 / 255.0 * 255.0;
            b = shade[2] * (wr & 255) as f32 / 255.0 * 255.0;
        } else {
            r = s[0] * 255.0;
            g = s[1] * 255.0;
            b = s[2] * 255.0;
            if r == 0.0 && g == 0.0 && b == 0.0 {
                (r, g, b) = (255.0, 255.0, 255.0);
            }
        }
        // `REAL_TO_INT`.
        let q = |v: f32| (v as i32).clamp(0, 255) as f32 / 255.0;
        [
            q(r),
            q(g),
            q(b),
            (self.water_diffuse[3] & 255) as f32 / 255.0,
        ]
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn length(a: [f32; 3]) -> f32 {
    gm_sqrtf(a[0] * a[0] + a[1] * a[1] + a[2] * a[2])
}

fn point(p: &[i32; 3]) -> [f32; 3] {
    [p[0] as f32, p[1] as f32, p[2] as f32]
}

/// `drawTrapezoidWater`: one trapezoid of corner points `points` as a grid.
fn trapezoid(
    points: [[f32; 3]; 4],
    color: [f32; 4],
    v_origin: f32,
    out: &mut MeshDraw,
    indices: &mut Vec<u32>,
) {
    let origin = points[0];
    let u_vec1 = sub(points[1], origin);
    let v_vec1 = sub(points[3], origin);
    let u_vec2 = sub(points[2], points[3]);
    let v_vec2 = sub(points[2], points[1]);
    let count = |a: [f32; 3], b: [f32; 3]| {
        ((((length(a) + length(b)) / (8.0 * MAP_XY_FACTOR)) as i32).max(1)).min(50) as usize
    };
    let u_count = count(u_vec1, u_vec2);
    let v_count = count(v_vec1, v_vec2);
    let const_a = 0.02 * gm_cosf(11.0 * v_origin);
    let const_b = 0.02 * gm_cosf(5.0 * v_origin);
    let const_c = 25.0 * v_origin;
    let const_d = std::f32::consts::PI / (4.0 * MAP_XY_FACTOR);
    let base = out.vertices.len() as u32;
    for j in 0..=v_count {
        let dv = j as f32 / v_count as f32;
        for i in 0..=u_count {
            let du = i as f32 / u_count as f32;
            let mut v = origin;
            for c in 0..3 {
                v[c] += u_vec1[c] * du + v_vec1[c] * dv + dv * du * (v_vec2[c] - v_vec1[c]);
            }
            out.vertices.push(DrawVertex {
                pos: v,
                normal: [0.0, 0.0, 1.0],
                uv: [
                    v[0] / WATER_FACTOR + const_a * gm_sinf(const_c + v[0] * const_d),
                    v[1] / WATER_FACTOR + const_b * gm_sinf(const_c + v[1] * const_d),
                ],
                color,
            });
        }
    }
    let row = (u_count + 1) as u32;
    for j in 0..v_count as u32 {
        for i in 0..u_count as u32 {
            let a = base + j * row + i;
            indices.extend_from_slice(&[a, a + row + 1, a + row, a, a + 1, a + row + 1]);
        }
    }
}

/// `drawRiverWater`: the strip between the two banks of the outline.
fn river(
    poly: &WaterPolygon,
    color: [f32; 4],
    v_origin: f32,
    out: &mut MeshDraw,
    indices: &mut Vec<u32>,
) {
    let n = poly.points.len() as i32;
    let rectangles = n / 2 - 1;
    if rectangles < 1 || poly.river_start >= n - 1 || poly.river_start < 0 {
        return;
    }
    let (mut inner, mut outer) = (poly.river_start, poly.river_start + 1);
    let (mut end_len, mut total_len) = (0.0f32, 0.0f32);
    for i in 0..n - 1 {
        let (a, b) = (&poly.points[i as usize], &poly.points[i as usize + 1]);
        let (dx, dy) = ((a[0] - b[0]) as f32, (a[1] - b[1]) as f32);
        let len = gm_sqrtf(dx * dx + dy * dy);
        total_len += len;
        if i == poly.river_start {
            end_len = len;
        }
    }
    let river_len = total_len / 2.0 - end_len;
    let repeat = if end_len > 0.0 {
        river_len / end_len
    } else {
        0.0
    };
    let v_scale = repeat / rectangles as f32;
    let const_a = 3.0 * v_origin;
    let base = out.vertices.len() as u32;
    for i in 0..n / 2 {
        let inner_pt = point(&poly.points[outer as usize]);
        let outer_pt = point(&poly.points[inner as usize]);
        outer += 1;
        inner -= 1;
        if inner < 0 {
            inner = n - 1;
        }
        if outer >= n {
            outer = 0;
        }
        let wobble = -v_origin
            + v_scale * i as f32
            + gm_sinf(2.0 * std::f32::consts::PI * (v_scale * i as f32) - const_a) / 22.0;
        for (pos, u) in [(inner_pt, 0.5), (outer_pt, 0.0)] {
            out.vertices.push(DrawVertex {
                pos,
                normal: [0.0, 0.0, 1.0],
                uv: [u, wobble],
                color,
            });
        }
    }
    for i in 0..rectangles as u32 {
        let a = base + i * 2;
        indices.extend_from_slice(&[a, a + 1, a + 3, a, a + 3, a + 2]);
    }
}

/// `renderWater`: every water polygon of more than two points, as one draw with the standing
/// water texture. `v_origin` is `m_riverVOrigin`.
pub fn water_draw(polygons: &[WaterPolygon], style: &WaterStyle, v_origin: f32) -> ObjectDraw {
    water_draw_soft(polygons, style, v_origin, false)
}

/// [`water_draw`], the lakes blending by the destination alpha when `soft` (the soft shore
/// edge, [`DEST_ALPHA_BIT`]); rivers never do (`drawRiverWater`).
pub fn water_draw_soft(
    polygons: &[WaterPolygon],
    style: &WaterStyle,
    v_origin: f32,
    soft: bool,
) -> ObjectDraw {
    let color = style.diffuse();
    let mut mesh = MeshDraw::default();
    let mut indices = Vec::new();
    let mut river_indices = Vec::new();
    for poly in polygons {
        let n = poly.points.len();
        if n <= 2 {
            continue;
        }
        if poly.is_river {
            river(poly, color, v_origin, &mut mesh, &mut river_indices);
            continue;
        }
        let mut k = 1;
        while k < n - 1 {
            let pt3 = &poly.points[0];
            let pt2 = &poly.points[k];
            let pt1 = &poly.points[k + 1];
            let pt0 = if k + 2 < n { &poly.points[k + 2] } else { pt1 };
            trapezoid(
                [point(pt0), point(pt1), point(pt2), point(pt3)],
                color,
                v_origin,
                &mut mesh,
                &mut indices,
            );
            k += 2;
        }
    }
    let shader = if style.additive {
        ADDITIVE_SHADER_BITS
    } else {
        ALPHA_SHADER_BITS
    };
    for (indices, bits) in [
        (indices, if soft { shader | DEST_ALPHA_BIT } else { shader }),
        (river_indices, shader),
    ] {
        if !indices.is_empty() {
            mesh.groups.push(DrawGroup {
                texture: Some(style.texture.to_ascii_lowercase()),
                shader: bits,
                indices,
            });
        }
    }
    ObjectDraw {
        meshes: if mesh.vertices.is_empty() {
            Vec::new()
        } else {
            vec![mesh]
        },
        house_color: 0,
        // The shroud pass darkens water as it does terrain (`W3DWater` stage 3 and the river vertices).
        shrouded: true,
        ..ObjectDraw::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style() -> WaterStyle {
        WaterStyle {
            texture: "TWWater01.tga".into(),
            additive: false,
            standing_color: [1.0, 1.0, 1.0],
            water_diffuse: [255, 128, 0, 200],
            ambient: [0.5, 0.5, 0.5],
            lights: vec![([1.0, 1.0, 1.0], 0.5), ([1.0, 1.0, 1.0], -0.5)],
        }
    }

    #[test]
    fn shoreline_tiles_take_the_depth_over_the_transparent_depth() {
        // A lake at height 20 over the whole grid; the ground slopes up along x (its height is x).
        let lake = WaterPolygon {
            points: vec![[-100, -100, 20], [100, -100, 20], [100, 100, 20], [-100, 100, 20]],
            is_river: false,
            river_start: 0,
        };
        assert_eq!(water_height_at(std::slice::from_ref(&lake), 10.0, 10.0), 20.0);
        assert_eq!(water_height_at(std::slice::from_ref(&lake), 500.0, 10.0), 0.0);
        let edge = SoftEdge { depth: 10.0, min_opacity: 0.5 };
        let v = shoreline_vertices(
            std::slice::from_ref(&lake),
            edge,
            (4, 4),
            0,
            |i, _| i as f32 * 10.0,
            |_, _| false,
        );
        // x 0..10 is 20..10 under, deeper than 10 * 0.5 everywhere: no tile. x 10..20 has a
        // corner at the water line (not under): a tile. From x 20 on nothing is under water.
        assert_eq!(v.len(), 4 * 6);
        let at = |x: f32, y: f32| v.iter().find(|(p, _)| p[0] == x && p[1] == y).unwrap().1;
        assert_eq!(at(10.0, 10.0), 2.0);
        assert_eq!(at(20.0, 20.0), 0.0);
        assert!(SoftEdge::of(true, 0.0, 0.5).is_none());
        assert!(SoftEdge::of(false, 3.0, 0.5).is_none());
    }

    #[test]
    fn a_soft_edge_marks_the_lakes_only() {
        let lake = WaterPolygon {
            points: vec![[0, 0, 5], [100, 0, 5], [100, 100, 5], [0, 100, 5]],
            is_river: false,
            river_start: 0,
        };
        let d = water_draw_soft(std::slice::from_ref(&lake), &style(), 0.0, true);
        assert_eq!(d.meshes[0].groups.len(), 1);
        assert_eq!(d.meshes[0].groups[0].shader, ALPHA_SHADER_BITS | DEST_ALPHA_BIT);
    }

    #[test]
    fn the_terrain_light_tints_the_water_with_the_reference_byte_order() {
        // ambient 0.5 plus 0.5 of the first light only (the second points up): 1.0 per channel.
        // The red share is scaled by the blue byte (0), blue by the red byte (255).
        let c = style().diffuse();
        assert_eq!(c[0], 0.0);
        assert!((c[1] - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(c[2], 1.0);
        assert!((c[3] - 200.0 / 255.0).abs() < 1e-6);
        // A standing colour of its own is used as given, and black means white.
        let mut s = style();
        s.standing_color = [0.0, 0.5, 0.25];
        assert_eq!(s.diffuse()[0..3], [0.0, 127.0 / 255.0, 63.0 / 255.0]);
        s.standing_color = [0.0, 0.0, 0.0];
        assert_eq!(s.diffuse()[0..3], [1.0, 1.0, 1.0]);
    }

    #[test]
    fn a_square_lake_is_one_flat_grid_of_squares_of_eight_map_cells() {
        // 160 by 160 units: the quad (0,0) (160,0) (160,160) (0,160) is one trapezoid for the
        // first fan step, and its two opposite sides sum to 320 units: 4 squares of 80 a side.
        let lake = WaterPolygon {
            points: vec![[0, 0, 7], [160, 0, 7], [160, 160, 7], [0, 160, 7]],
            is_river: false,
            river_start: 0,
        };
        let d = water_draw(&[lake], &style(), 0.0);
        let m = &d.meshes[0];
        // k = 1: pt0 = point(3), pt1 = point(2), pt2 = point(1), pt3 = point(0).
        assert_eq!(m.vertices.len(), 5 * 5);
        assert_eq!(m.groups[0].indices.len(), 4 * 4 * 6);
        assert!(m.vertices.iter().all(|v| v.pos[2] == 7.0));
        assert_eq!(m.groups[0].shader, ALPHA_SHADER_BITS);
        assert_eq!(m.groups[0].texture.as_deref(), Some("twwater01.tga"));
        // The texture runs by the world position over 150 units, and wobbles a little.
        let v = m.vertices.iter().find(|v| v.pos[0] == 160.0).unwrap();
        assert!((v.uv[0] - 160.0 / 150.0).abs() < 0.021);
    }

    #[test]
    fn a_river_is_a_strip_of_two_triangles_per_bank_pair() {
        // Banks: points 0..2 go along one side and 3..5 come back on the other.
        let river = WaterPolygon {
            points: vec![
                [0, 0, 1],
                [100, 0, 1],
                [200, 0, 1],
                [200, 50, 1],
                [100, 50, 1],
                [0, 50, 1],
            ],
            is_river: true,
            river_start: 2,
        };
        let d = water_draw(&[river], &style(), 0.0);
        let m = &d.meshes[0];
        assert_eq!(m.vertices.len(), 6);
        assert_eq!(m.groups[0].indices.len(), 2 * 6);
        // One bank is u = 0.5, the other u = 0.
        assert!(m.vertices.iter().any(|v| v.uv[0] == 0.5));
        assert!(m.vertices.iter().any(|v| v.uv[0] == 0.0));
    }

    #[test]
    fn a_polygon_of_two_points_draws_nothing() {
        let line = WaterPolygon {
            points: vec![[0, 0, 0], [10, 0, 0]],
            is_river: false,
            river_start: 0,
        };
        assert!(water_draw(&[line], &style(), 0.0).meshes.is_empty());
    }
}
