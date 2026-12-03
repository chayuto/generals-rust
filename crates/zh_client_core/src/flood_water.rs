//! The water a flood wave pushes over the ground: `TheTerrainVisual->addWaterVelocity` of
//! `WaveGuideUpdate::doWaterMotion` (`W3DTerrainVisual.cpp`, `W3DWater.cpp`'s water grid), as the
//! port shows it.
//!
//! The reference's water grid (`renderWaterMesh`) is a mesh of height cells that the wave's
//! velocity lifts towards the preferred height and that then settles. The port has no grid; each
//! cell the wave's front reaches is a square of water at the preferred height, drawn with the
//! water pass ([`crate::water::water_draw`]) over the terrain, so the water shows wherever the
//! ground is lower than the wave's height and the ground hides it where it is higher. A cell
//! drains away [`FLOOD_LIFETIME`] logic frames after the wave last reached it.
//!
//! Tests: the unit tests below.

use std::collections::BTreeMap;

use zh_common::types::UnsignedInt;

use crate::water::WaterPolygon;

/// The side of a flooded square, in world units.
pub const CELL: f32 = 20.0;
/// Logic frames a cell stays flooded after the wave's last visit (30 seconds).
pub const FLOOD_LIFETIME: UnsignedInt = 900;

/// The cells the wave has flooded.
#[derive(Debug, Clone, Default)]
pub struct FloodWater {
    /// The cell `(x, y)` in units of [`CELL`]: the water height and the frame it was last pushed.
    cells: BTreeMap<(i32, i32), (f32, UnsignedInt)>,
}

impl FloodWater {
    /// `addWaterVelocity`: the wave's front at `(x, y)` lifts the water there to `height`.
    pub fn add(&mut self, x: f32, y: f32, height: f32, frame: UnsignedInt) {
        let key = ((x / CELL).floor() as i32, (y / CELL).floor() as i32); // determinism-ok: client-only water cells, never reach the simulation
        self.cells.insert(key, (height, frame));
    }

    /// Drops the cells that have drained by `frame`.
    pub fn expire(&mut self, frame: UnsignedInt) {
        self.cells
            .retain(|_, (_, at)| frame.wrapping_sub(*at) <= FLOOD_LIFETIME);
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// The flooded cells as water polygons, each a square at its height (the corners run so the
    /// surface faces up, as a lake outline does).
    pub fn polygons(&self) -> Vec<WaterPolygon> {
        self.cells
            .iter()
            .map(|(&(cx, cy), &(height, _))| {
                let (x0, y0) = ((cx as f32 * CELL) as i32, (cy as f32 * CELL) as i32);
                let (x1, y1) = (x0 + CELL as i32, y0 + CELL as i32);
                let z = height as i32;
                WaterPolygon {
                    points: vec![[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]],
                    is_river: false,
                    river_start: 0,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_front_floods_cells_that_drain_later() {
        let mut f = FloodWater::default();
        f.add(5.0, 5.0, 100.0, 10);
        f.add(7.0, 9.0, 100.0, 11);
        assert_eq!(f.len(), 1, "one cell");
        f.add(25.0, 5.0, 100.0, 12);
        assert_eq!(f.len(), 2);
        let polys = f.polygons();
        assert_eq!(polys[0].points[0], [0, 0, 100]);
        assert_eq!(polys[0].points[2], [20, 20, 100]);
        f.expire(11 + FLOOD_LIFETIME + 1);
        assert_eq!(f.len(), 1, "the first cell drained");
        f.expire(12 + FLOOD_LIFETIME + 1);
        assert!(f.is_empty());
    }
}
