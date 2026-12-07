//! The client's shroud and fog of war (slice R7 of `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! No packet: device code, checked by `docs/golden_vectors/ShroudTexture.json` (oracle
//! `tests/cpp_harness/gen_shroud_texture.cpp`, golden test `tests/golden_shroud_texture.rs`).
//!
//! - [`ShroudTexture`] is `W3DShroud`: one 16 bit pixel per partition cell (`m_shroudData`, RGB 5-6-5),
//!   written by `setShroudLevel` and copied by `W3DShroud::render` into the middle of a power of two
//!   texture whose first row and column, and everything beyond the map, hold the border level.
//!   The reference samples it bilinearly, clamped, by a world position
//!   (`ShroudTextureShader::set`), which is the edge smoothing between cells.
//! - [`status_level`] is `W3DDisplay::setShroudLevel`: the alpha of a shrouded, fogged or clear cell.
//! - [`ShroudTexture::from_sim`] reads one player's cells from the partition
//!   (`PartitionManager::refreshShroudForLocalPlayer`); read-only.
//! - [`ShroudTracker`] decides how each drawable is shown to the local player, as
//!   `GameClient::update` and `RTS3DScene::renderOneObject` do: hidden under shroud, drawn plainly
//!   when clear, drawn with the shroud pass when part of it is not clear, and a fogged structure as a
//!   ghost lit by the fog. A drawable that was clear in the last two seconds (five when dead) stays
//!   drawn.
//!
//! Not ported: `DO_FOG_INTERPOLATION` is undefined in the reference, so cells change at once, and the
//! debug-only `m_fogOfWarOn` 4-4-4-4 format is not built.

use std::collections::BTreeMap;

use zh_common::types::{Int, ObjectId, Real, UnsignedByte, UnsignedInt};
use zh_logic::gamelogic::global_data::GlobalData;
use zh_logic::sim::{prelude::*, ObjectShroud, SimContext};
use zh_logic::spatial::partition_manager::CellShroudStatus;

/// `LOGICFRAMES_PER_SECOND`.
const LOGIC_FPS: UnsignedInt = 30;

/// The `GlobalData` values the shroud uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShroudSettings {
    /// `m_shroudAlpha`: the level of a shrouded cell, and the lowest any level is raised to.
    pub shroud_alpha: UnsignedByte,
    /// `m_fogAlpha`.
    pub fog_alpha: UnsignedByte,
    /// `m_clearAlpha`.
    pub clear_alpha: UnsignedByte,
    /// `m_shroudColor.getAsInt()`, `0xRRGGBB`.
    pub color: u32,
}

impl Default for ShroudSettings {
    /// The `GlobalData` constructor.
    fn default() -> Self {
        Self {
            shroud_alpha: 0,
            fog_alpha: 127,
            clear_alpha: 255,
            color: 0x00FF_FFFF,
        }
    }
}

impl ShroudSettings {
    pub fn from_global(g: &GlobalData) -> Self {
        Self {
            shroud_alpha: g.shroud_alpha,
            fog_alpha: g.fog_alpha,
            clear_alpha: g.clear_alpha,
            color: g.shroud_color.get_as_int() as u32 & 0x00FF_FFFF,
        }
    }

    /// `foggedLightFrac` of `RTS3DScene::Flush`: how much of its light a fogged ghost gets.
    pub fn fogged_light_fraction(&self) -> f32 {
        self.fog_alpha as f32 / self.clear_alpha as f32
    }
}

/// The 5-6-5 pixel `W3DShroud::setShroudLevel` stores for `level` (after raising it to
/// `shroud_alpha`).
pub fn level_pixel(level: UnsignedByte, s: &ShroudSettings) -> u16 {
    let level = level.max(s.shroud_alpha);
    let channel = |c: u32| (level as f32 * (c as f32 / 255.0)) as u32;
    let (mut blue, mut green, mut red) = (
        channel(s.color & 0xff),
        channel((s.color & 0xff00) >> 8),
        channel((s.color & 0xff0000) >> 16),
    );
    if level == 255 {
        // Unshrouded pixels are fully lit.
        (red, green, blue) = (255, 255, 255);
    }
    (((blue & 0xf8) >> 3) | ((green & 0xfc) << 3) | ((red & 0xf8) << 8)) as u16
}

/// `W3DShroud::getShroudLevel` of a pixel: the green channel (the most precise) back to 0..255.
pub fn pixel_level(pixel: u16) -> UnsignedByte {
    ((((pixel >> 5) & 0x3f) as f32) / 63.0 * 255.0) as UnsignedByte
}

/// The level `W3DDisplay::setShroudLevel` gives a cell of this status.
pub fn status_level(status: CellShroudStatus, s: &ShroudSettings) -> UnsignedByte {
    match status {
        CellShroudStatus::Shrouded => s.shroud_alpha,
        CellShroudStatus::Fogged => s.fog_alpha,
        CellShroudStatus::Clear => s.clear_alpha,
    }
}

/// `TextureLoader::Validate_Texture_Size` for a device without a size limit: the next power of two.
pub fn validate_texture_size(n: u32) -> u32 {
    let mut p = 1;
    while p < n {
        p <<= 1;
    }
    p
}

/// One 5-6-5 pixel as the 8 bit channels a GPU reads (each channel's maximum is 255).
pub fn pixel_rgba(pixel: u16) -> [u8; 4] {
    let r = ((pixel >> 11) & 0x1f) as u32;
    let g = ((pixel >> 5) & 0x3f) as u32;
    let b = (pixel & 0x1f) as u32;
    [
        ((r * 255 + 15) / 31) as u8,
        ((g * 255 + 31) / 63) as u8,
        ((b * 255 + 15) / 31) as u8,
        255,
    ]
}

/// `W3DShroud`.
#[derive(Clone, Debug)]
pub struct ShroudTexture {
    pub settings: ShroudSettings,
    pub num_cells_x: Int,
    pub num_cells_y: Int,
    pub cell_width: Real,
    pub cell_height: Real,
    pub texture_width: u32,
    pub texture_height: u32,
    /// `m_shroudData`.
    pub data: Vec<u16>,
    /// `m_boderShroudLevel`.
    pub border_level: UnsignedByte,
}

impl ShroudTexture {
    /// `W3DShroud::init` for a map of `num_cells_x` by `num_cells_y` cells: the texture holds the
    /// cells plus a border pixel on each side, rounded up to a power of two; the data starts black.
    pub fn new(
        num_cells_x: Int,
        num_cells_y: Int,
        cell_width: Real,
        cell_height: Real,
        settings: ShroudSettings,
    ) -> Self {
        Self {
            settings,
            num_cells_x,
            num_cells_y,
            cell_width,
            cell_height,
            texture_width: validate_texture_size((num_cells_x + 2) as u32),
            texture_height: validate_texture_size((num_cells_y + 2) as u32),
            data: vec![0; (num_cells_x * num_cells_y).max(0) as usize],
            border_level: settings.shroud_alpha,
        }
    }

    /// `W3DShroud::setShroudLevel` (cells outside the map are ignored).
    pub fn set_level(&mut self, x: Int, y: Int, level: UnsignedByte) {
        if x >= 0 && y >= 0 && x < self.num_cells_x && y < self.num_cells_y {
            self.data[(x + y * self.num_cells_x) as usize] = level_pixel(level, &self.settings);
        }
    }

    /// `W3DShroud::getShroudLevel`.
    pub fn level(&self, x: Int, y: Int) -> UnsignedByte {
        if x >= 0 && y >= 0 && x < self.num_cells_x && y < self.num_cells_y {
            pixel_level(self.data[(x + y * self.num_cells_x) as usize])
        } else {
            0
        }
    }

    /// `W3DDisplay::setShroudLevel`.
    pub fn set_status(&mut self, x: Int, y: Int, status: CellShroudStatus) {
        self.set_level(x, y, status_level(status, &self.settings));
    }

    /// `W3DShroud::fillShroudData`.
    pub fn fill(&mut self, level: UnsignedByte) {
        let pixel = level_pixel(level, &self.settings);
        self.data.iter_mut().for_each(|p| *p = pixel);
    }

    /// `W3DShroud::setBorderShroudLevel`.
    pub fn set_border_level(&mut self, level: UnsignedByte) {
        self.border_level = level;
    }

    /// The video memory texture after `W3DShroud::render`: `fillBorderShroudData` fills all of it,
    /// then the cells are copied to pixel (1, 1). Row-major, `texture_width * texture_height`.
    pub fn render(&self) -> Vec<u16> {
        let (tw, th) = (self.texture_width as i32, self.texture_height as i32);
        let mut out = vec![level_pixel(self.border_level, &self.settings); (tw * th) as usize];
        let copy_w = self.num_cells_x.min(tw - 1);
        let copy_h = self.num_cells_y.min(th - 1);
        for row in 0..copy_h.max(0) {
            for col in 0..copy_w.max(0) {
                out[((row + 1) * tw + col + 1) as usize] =
                    self.data[(row * self.num_cells_x + col) as usize];
            }
        }
        out
    }

    /// [`render`](Self::render) as RGBA bytes for a GPU texture.
    pub fn render_rgba(&self) -> Vec<u8> {
        self.render()
            .into_iter()
            .flat_map(pixel_rgba)
            .collect::<Vec<u8>>()
    }

    /// The texture coordinate of a world position, as the transform `ShroudTextureShader::set`
    /// builds: the origin is the map's data origin shifted by one cell for the border pixel, one
    /// texture spans `cell * texture size` world units. The draw origin is zero ("do it all").
    /// Returns `(offset, scale)` with `uv = world_xy * scale + offset`.
    pub fn uv_transform(&self) -> ([f32; 2], [f32; 2]) {
        let sx = 1.0 / (self.cell_width * self.texture_width as f32);
        let sy = 1.0 / (self.cell_height * self.texture_height as f32);
        ([self.cell_width * sx, self.cell_height * sy], [sx, sy])
    }

    /// The partition's cells, every one clear, with the black border: what an observer who sees
    /// the whole map is drawn with.
    pub fn all_clear(sim: &SimContext, settings: ShroudSettings) -> Self {
        let grid = &sim.world.partition;
        let size = grid.cell_size();
        let mut tex = Self::new(
            grid.cell_count_x(),
            grid.cell_count_y(),
            size,
            size,
            settings,
        );
        tex.fill(settings.clear_alpha);
        tex
    }

    /// The cells of `player` from the partition (`refreshShroudForLocalPlayer`).
    pub fn from_sim(sim: &SimContext, player: Int, settings: ShroudSettings) -> Self {
        let grid = &sim.world.partition;
        let size = grid.cell_size();
        let mut tex = Self::new(
            grid.cell_count_x(),
            grid.cell_count_y(),
            size,
            size,
            settings,
        );
        for y in 0..tex.num_cells_y {
            for x in 0..tex.num_cells_x {
                let status = grid.shroud_status(player, x, y);
                tex.set_status(x, y, status);
            }
        }
        tex
    }
}

/// How one drawable is shown to the local player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawShroud {
    /// Not drawn: shrouded, or fogged and not a structure.
    Hidden,
    /// Drawn plainly: every cell it covers is clear.
    Clear,
    /// Drawn, and darkened by the shroud texture where it is not clear (`OBJECTSHROUD_PARTIAL_CLEAR`).
    Partial,
    /// A fogged structure: drawn with the fogged light, without the shroud pass (`W3DGhostObject`).
    Ghost,
}

/// `Drawable::m_shroudClearFrame`, per object.
#[derive(Clone, Debug, Default)]
pub struct ShroudTracker {
    clear_frame: BTreeMap<ObjectId, UnsignedInt>,
}

impl ShroudTracker {
    /// `RTS3DScene::renderOneObject`'s status for object `id` as player `player` sees it at `frame`.
    /// Call [`observe`](Self::observe) every frame so the two second grace has its start.
    pub fn status(
        &self,
        sim: &SimContext,
        id: ObjectId,
        player: Int,
        frame: UnsignedInt,
    ) -> DrawShroud {
        let world = &sim.world;
        let Some(slot) = world.objects.slot_by_id(id) else {
            return DrawShroud::Hidden;
        };
        match sim.object_shroud_status(slot, player) {
            ObjectShroud::Clear | ObjectShroud::PartialClear => {
                let grid = &world.partition;
                let all_clear = world.objects.get(slot).is_none_or(|rec| {
                    grid.object_cells(rec.id)
                        .iter()
                        .filter_map(|&c| grid.shroud_cell(c))
                        .all(|c| c.status(player as usize) == CellShroudStatus::Clear)
                });
                if all_clear {
                    DrawShroud::Clear
                } else {
                    DrawShroud::Partial
                }
            }
            other => {
                // An object seen clear in the last two seconds (five if dead) stays in view.
                let dead = world
                    .objects
                    .get(slot)
                    .is_some_and(|r| r.is_effectively_dead() != zh_common::types::FALSE);
                let limit = 2 * LOGIC_FPS + if dead { 3 * LOGIC_FPS } else { 0 };
                if self
                    .clear_frame
                    .get(&id)
                    .is_some_and(|&seen| frame < seen + limit)
                {
                    DrawShroud::Partial
                } else if other == ObjectShroud::Fogged {
                    DrawShroud::Ghost
                } else {
                    DrawShroud::Hidden
                }
            }
        }
    }

    /// Notes every object that is clear to `player` at `frame`.
    pub fn observe(&mut self, sim: &SimContext, player: Int, frame: UnsignedInt) {
        let world = &sim.world;
        let mut alive = Vec::new();
        for raw in 1..world.next_object_id {
            let id = ObjectId(raw);
            let Some(slot) = world.objects.slot_by_id(id) else {
                continue;
            };
            alive.push(id);
            if matches!(
                sim.object_shroud_status(slot, player),
                ObjectShroud::Clear | ObjectShroud::PartialClear
            ) {
                self.clear_frame.insert(id, frame);
            }
        }
        self.clear_frame.retain(|id, _| alive.contains(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_become_pixels_as_the_reference_does() {
        let s = ShroudSettings::default();
        assert_eq!(level_pixel(255, &s), 0xffff);
        assert_eq!(level_pixel(0, &s), 0);
        // 127 -> channels 127: red 0x78>>3 = 15, green 0x7c>>2 = 31, blue 15.
        assert_eq!(level_pixel(127, &s), (15 << 11) | (31 << 5) | 15);
        // A level below the shroud alpha is raised to it.
        let raised = ShroudSettings {
            shroud_alpha: 50,
            ..s
        };
        assert_eq!(level_pixel(10, &raised), level_pixel(50, &raised));
    }

    #[test]
    fn the_texture_has_a_border_and_a_power_of_two_size() {
        let mut t = ShroudTexture::new(5, 3, 40.0, 40.0, ShroudSettings::default());
        assert_eq!((t.texture_width, t.texture_height), (8, 8));
        t.fill(255);
        t.set_status(0, 0, CellShroudStatus::Fogged);
        let r = t.render();
        assert_eq!(r.len(), 64);
        assert_eq!(r[0], 0, "the corner is border");
        assert_eq!(r[8 + 1], level_pixel(127, &t.settings));
        assert_eq!(r[8 + 2], 0xffff);
        assert_eq!(r[3 * 8 + 5], 0xffff);
        assert_eq!(r[4 * 8 + 1], 0, "below the map is border");
        assert_eq!(t.level(1, 0), 255);
        assert_eq!(t.level(9, 9), 0);
    }

    #[test]
    fn world_positions_land_on_the_cell_pixels() {
        let t = ShroudTexture::new(30, 14, 40.0, 40.0, ShroudSettings::default());
        let (off, scale) = t.uv_transform();
        // The middle of cell (3, 2) is the middle of pixel (4, 3) of a 32x16 texture.
        let u = (3.5 * 40.0) * scale[0] + off[0];
        let v = (2.5 * 40.0) * scale[1] + off[1];
        assert!((u - 4.5 / 32.0).abs() < 1e-6 && (v - 3.5 / 16.0).abs() < 1e-6);
    }
}
