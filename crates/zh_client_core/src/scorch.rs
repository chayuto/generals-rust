//! Scorch marks (slice R5 of `docs/CLIENT_ARCHITECTURE_PLAN.md`): the burns an explosion leaves on
//! the ground, `TerrainScorchFXNugget` into `W3DScorch`.
//!
//! No packet: device code, unit tests below. Reference:
//! `GameEngineDevice/Source/W3DDevice/GameClient/W3DScorch.cpp` (`addScorch`, `isDuplicate`,
//! `writeScorchToBuffer`, `drawScorches`) and `TerrainTex.cpp` (`ScorchTextureClass`:
//! `EXScorch01.tga`, nine marks in a three by three sheet).
//!
//! A mark is the terrain grid over its square (`radius` either side of its centre), the vertices
//! floated `MAP_HEIGHT_SCALE / 10` above the ground, with texture coordinates that put the sheet's
//! cell for its kind over the square; alpha blended, lit by the average of the terrain's ambient
//! and diffuse light. The dynamic list keeps 500 marks, drops the oldest, and drops a mark that
//! repeats one already there within a quarter of its radius.
//!
//! Not ported: the static list of scorches the map's scripts add (no deduplication) and the
//! vertex and index buffer budget (`MAX_SCORCH_VERTEX`).

use std::collections::VecDeque;

use zh_assets::map::HeightMapData;
use zh_common::math::gm_floorf;

use crate::model_scene::{DrawGroup, DrawVertex, MeshDraw, ObjectDraw};
use crate::terrain_mesh::{MAP_HEIGHT_SCALE, MAP_XY_FACTOR};
use crate::water::ALPHA_SHADER_BITS;

/// `MAX_SCORCH_MARKS`.
pub const MAX_SCORCH_MARKS: usize = 500;
/// `SCORCH_MARKS_IN_TEXTURE`.
pub const SCORCH_MARKS_IN_TEXTURE: i32 = 9;
/// `SCORCH_PER_ROW`.
pub const SCORCH_PER_ROW: i32 = 3;
/// The texture of the sheet.
pub const SCORCH_TEXTURE: &str = "exscorch01.tga";

/// `TScorch`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScorchMark {
    pub location: [f32; 3],
    pub radius: f32,
    pub kind: i32,
}

/// The dynamic scorch list of `W3DScorch(true)`.
#[derive(Clone, Debug, Default)]
pub struct Scorches {
    marks: VecDeque<ScorchMark>,
}

impl Scorches {
    pub fn marks(&self) -> impl Iterator<Item = &ScorchMark> {
        self.marks.iter()
    }

    pub fn len(&self) -> usize {
        self.marks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    /// `W3DScorch::addScorch` with deduplication: a mark of another kind range falls back to the
    /// first, an equal one (same kind, centre and radius within a quarter radius) is dropped, and
    /// the oldest goes when the list is full.
    pub fn add(&mut self, location: [f32; 3], radius: f32, kind: i32) {
        let kind = if (0..SCORCH_MARKS_IN_TEXTURE).contains(&kind) {
            kind
        } else {
            0
        };
        let new = ScorchMark {
            location,
            radius,
            kind,
        };
        let limit = radius / 4.0;
        let duplicate = self.marks.iter().any(|m| {
            m.kind == kind
                && (location[0] - m.location[0]).abs() < limit
                && (location[1] - m.location[1]).abs() < limit
                && (radius - m.radius).abs() < limit
        });
        if duplicate {
            return;
        }
        if self.marks.len() >= MAX_SCORCH_MARKS {
            self.marks.pop_front();
        }
        self.marks.push_back(new);
    }
}

/// The vertices and indices of one mark over the height map, appended to `out`
/// (`writeScorchToBuffer`). `flip(x, y)` is the cell's triangle order of the terrain mesh
/// (`getFlipState`, in height map indices).
pub fn write_mark(
    m: &ScorchMark,
    hm: &HeightMapData,
    shade: [f32; 3],
    flip: &dyn Fn(i32, i32) -> bool,
    vertices: &mut Vec<DrawVertex>,
    indices: &mut Vec<u32>,
) {
    let border = hm.border_size;
    let (loc, radius) = (m.location, m.radius);
    let amount_to_float = MAP_HEIGHT_SCALE / 10.0;
    let min_x = (gm_floorf((loc[0] - radius) / MAP_XY_FACTOR) as i32).max(-border);
    let min_y = (gm_floorf((loc[1] - radius) / MAP_XY_FACTOR) as i32).max(-border);
    let ceil = |v: f32| -gm_floorf(-v) as i32;
    let max_x = (ceil((loc[0] + radius) / MAP_XY_FACTOR) + 1).min(hm.width - border);
    let max_y = (ceil((loc[1] + radius) / MAP_XY_FACTOR) + 1).min(hm.height - border);
    let (nx, ny) = (max_x - min_x, max_y - min_y);
    if nx <= 0 || ny <= 0 {
        return;
    }
    let start = vertices.len() as u32;
    let kind = m.kind;
    let u_offset = (kind % SCORCH_PER_ROW) as f32 * 1.5;
    let v_offset = (kind / SCORCH_PER_ROW) as f32 * 1.5;
    for j in min_y..max_y {
        for i in min_x..max_x {
            let (x, y) = (i * MAP_XY_FACTOR as i32, j * MAP_XY_FACTOR as i32);
            let (hx, hy) = (
                (i + border).clamp(0, hm.width - 1),
                (j + border).clamp(0, hm.height - 1),
            );
            let z = amount_to_float
                + f32::from(hm.data[(hx + hy * hm.width) as usize]) * MAP_HEIGHT_SCALE;
            let (x, y) = (x as f32, y as f32);
            vertices.push(DrawVertex {
                pos: [x, y, z],
                normal: [0.0, 0.0, 1.0],
                uv: [
                    (u_offset + 0.5 + (x - loc[0]) / (2.0 * radius)) / (SCORCH_PER_ROW + 1) as f32,
                    (v_offset + 0.5 + (y - loc[1]) / (2.0 * radius)) / (SCORCH_PER_ROW + 1) as f32,
                ],
                color: [shade[0], shade[1], shade[2], 1.0],
            });
        }
    }
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let (x_ndx, y_ndx) = (i + min_x + border, j + min_y + border);
            let a = start + (j * nx + i) as u32;
            let n = nx as u32;
            if flip(x_ndx, y_ndx) {
                indices.extend_from_slice(&[a + 1, a + n, a, a + 1, a + 1 + n, a + n]);
            } else {
                indices.extend_from_slice(&[a, a + 1 + n, a + n, a, a + 1, a + 1 + n]);
            }
        }
    }
}

/// All the marks as one alpha blended, unlit draw (the newest first, as the reference writes them
/// so the last added fit in its buffers). `None` when there are none.
pub fn scorch_draw(
    scorches: &Scorches,
    hm: &HeightMapData,
    shade: [f32; 3],
    flip: &dyn Fn(i32, i32) -> bool,
) -> Option<ObjectDraw> {
    if scorches.is_empty() {
        return None;
    }
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for m in scorches.marks.iter().rev() {
        write_mark(m, hm, shade, flip, &mut vertices, &mut indices);
    }
    if indices.is_empty() {
        return None;
    }
    Some(ObjectDraw {
        meshes: vec![MeshDraw {
            casts_shadow: false,
            vertices,
            groups: vec![DrawGroup {
                texture: Some(SCORCH_TEXTURE.into()),
                shader: ALPHA_SHADER_BITS,
                indices,
            }],
        }],
        unlit: true,
        ..ObjectDraw::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(width: i32, height: i32) -> HeightMapData {
        HeightMapData {
            version: 4,
            width,
            height,
            border_size: 0,
            boundaries: Vec::new(),
            data_size: width * height,
            data: vec![16; (width * height) as usize],
        }
    }

    #[test]
    fn a_repeated_mark_is_dropped_and_the_oldest_goes_at_the_limit() {
        let mut s = Scorches::default();
        s.add([100.0, 100.0, 0.0], 20.0, 1);
        // Within a quarter radius (5) of the first, same kind and size.
        s.add([102.0, 98.0, 0.0], 21.0, 1);
        assert_eq!(s.len(), 1);
        // Another kind, or further away, is a new mark.
        s.add([102.0, 98.0, 0.0], 21.0, 2);
        s.add([140.0, 100.0, 0.0], 20.0, 1);
        assert_eq!(s.len(), 3);
        // A kind outside the sheet falls back to the first.
        s.add([300.0, 300.0, 0.0], 20.0, 77);
        assert_eq!(s.marks().last().unwrap().kind, 0);
        for k in 0..MAX_SCORCH_MARKS {
            s.add([1000.0 + 50.0 * k as f32, 0.0, 0.0], 10.0, 3);
        }
        assert_eq!(s.len(), MAX_SCORCH_MARKS);
        assert!(s.marks().all(|m| m.location[0] != 100.0), "the oldest left");
    }

    #[test]
    fn a_mark_is_the_terrain_grid_over_its_square_floated_above_the_ground() {
        let hm = flat(20, 20);
        let mark = ScorchMark {
            location: [100.0, 100.0, 0.0],
            radius: 20.0,
            kind: 4,
        };
        let (mut v, mut i) = (Vec::new(), Vec::new());
        write_mark(&mark, &hm, [0.5; 3], &|_, _| false, &mut v, &mut i);
        // Cells 8..=12 (floor(80/10) to ceil(120/10) + 1 exclusive): five vertices a side.
        assert_eq!(v.len(), 5 * 5);
        assert_eq!(i.len(), 6 * 4 * 4);
        let ground = 16.0 * MAP_HEIGHT_SCALE;
        assert!(v
            .iter()
            .all(|p| (p.pos[2] - ground - MAP_HEIGHT_SCALE / 10.0).abs() < 1e-5));
        // The sheet cell of kind 4 (column 1, row 1): the mark's centre is the middle of it.
        let centre = v
            .iter()
            .find(|p| p.pos[0] == 100.0 && p.pos[1] == 100.0)
            .unwrap();
        assert!((centre.uv[0] - (1.5 + 0.5) / 4.0).abs() < 1e-6);
        assert!((centre.uv[1] - (1.5 + 0.5) / 4.0).abs() < 1e-6);
        // The edge of the square is half a sheet cell away: the mark covers its whole cell.
        let edge = v
            .iter()
            .find(|p| p.pos[0] == 80.0 && p.pos[1] == 100.0)
            .unwrap();
        assert!((centre.uv[0] - edge.uv[0] - 0.5 / 4.0).abs() < 1e-6);
        assert!(i.iter().all(|&k| (k as usize) < v.len()));
    }

    #[test]
    fn a_flipped_cell_swaps_its_diagonal_and_the_map_edge_clips_the_mark() {
        let hm = flat(12, 12);
        let mark = ScorchMark {
            location: [5.0, 5.0, 0.0],
            radius: 30.0,
            kind: 0,
        };
        let (mut a, mut ia) = (Vec::new(), Vec::new());
        let (mut b, mut ib) = (Vec::new(), Vec::new());
        write_mark(&mark, &hm, [1.0; 3], &|_, _| false, &mut a, &mut ia);
        write_mark(&mark, &hm, [1.0; 3], &|_, _| true, &mut b, &mut ib);
        assert_eq!(ia.len(), ib.len());
        assert_ne!(ia, ib);
        // Clipped at the low corner of the map: no vertex before cell 0.
        assert!(a.iter().all(|p| p.pos[0] >= 0.0 && p.pos[1] >= 0.0));
        assert!(scorch_draw(&Scorches::default(), &hm, [1.0; 3], &|_, _| false).is_none());
    }
}
