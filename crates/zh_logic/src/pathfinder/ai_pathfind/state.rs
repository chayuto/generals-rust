//! The pathfinder's cells, zones and layers as bytes, for the port's extra save block.
//!
//! The reference file holds none of this: a load makes the map again over the loaded
//! objects, so the zone numbers, which of two overlapping obstacles a cell names and the
//! cells units hold are whatever the rebuild gives, not what the running game had. A
//! game that goes on from a load must see the state it was saved with.

use zh_common::math::ICoord2D;
use zh_common::types::{Int, ObjectId};

use super::Pathfinder;
use crate::pathfinder::pathfind_cell::{CellFlags, CellType};
use crate::pathfinder::pathfind_cell_info::CellIdx;
use crate::pathfinder::pathfind_constants::PathfindLayerEnum;
use crate::pathfinder::zone_block::{ZoneBlock, ZoneStorageType};

struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn i32(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn zones(&mut self, v: &[ZoneStorageType]) {
        self.i32(v.len() as i32);
        for &z in v {
            self.u16(z);
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, tail) = self.0.split_at(n);
        self.0 = tail;
        Some(head)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn i32(&mut self) -> Option<i32> {
        self.take(4).map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn zones(&mut self) -> Option<Vec<ZoneStorageType>> {
        let n = usize::try_from(self.i32()?).ok()?;
        (0..n).map(|_| self.u16()).collect()
    }
}

struct InfoRec {
    goal: i32,
    pos_unit: i32,
    air: i32,
    obstacle: i32,
    bits: u8,
    pos: ICoord2D,
}

struct CellRec {
    cell_type: CellType,
    flags: CellFlags,
    bits: u8,
    connects: PathfindLayerEnum,
    layer: PathfindLayerEnum,
    zone: u16,
    obstacle: i32,
    info: Option<InfoRec>,
}

fn flush(w: &mut Writer, run: &mut Option<(u32, Vec<u8>)>) {
    if let Some((n, rec)) = run.take() {
        w.i32(n as i32);
        w.0.extend_from_slice(&rec);
    }
}

impl Pathfinder {
    /// Every cell, the zone tables and the layers, for [`Self::load_state`]. Cells run
    /// in counted runs of equal records.
    pub fn save_state(&self) -> Vec<u8> {
        let grid = self.map.grid();
        let mut w = Writer(Vec::new());
        w.i32(grid.len() as i32);
        let mut run: Option<(u32, Vec<u8>)> = None;
        for i in 0..grid.len() {
            let c = grid.cell(CellIdx(i));
            let mut r = Writer(Vec::new());
            r.u8(c.cell_type.as_i32() as u8);
            r.u8(c.flags.as_i32() as u8);
            r.u8(u8::from(c.blocked_by_ally)
                | u8::from(c.obstacle_is_fence) << 1
                | u8::from(c.obstacle_is_transparent) << 2
                | u8::from(c.aircraft_goal) << 3
                | u8::from(c.pinched) << 4);
            r.u8(c.connects_to_layer.as_i32() as u8);
            r.u8(c.layer.as_i32() as u8);
            r.u16(c.zone);
            r.i32(c.obstacle_id.0);
            match c.info_idx.and_then(|ii| grid.pool().get(ii)) {
                Some(f) => {
                    r.u8(1);
                    r.i32(f.goal_unit_id.0);
                    r.i32(f.pos_unit_id.0);
                    r.i32(f.goal_aircraft_id.0);
                    r.i32(f.obstacle_id.0);
                    r.u8(u8::from(f.blocked_by_ally)
                        | u8::from(f.obstacle_is_fence) << 1
                        | u8::from(f.obstacle_is_transparent) << 2);
                    r.i32(f.pos.x);
                    r.i32(f.pos.y);
                }
                None => r.u8(0),
            }
            match &mut run {
                Some((n, rec)) if *rec == r.0 => *n += 1,
                _ => {
                    flush(&mut w, &mut run);
                    run = Some((1, r.0));
                }
            }
        }
        flush(&mut w, &mut run);

        let z = &self.zones;
        w.u16(z.max_zone);
        w.i32(z.next_frame_to_calculate_zones as i32);
        w.u16(z.zones_allocated);
        w.i32(z.zone_block_extent.x);
        w.i32(z.zone_block_extent.y);
        for t in [
            &z.ground_cliff_zones,
            &z.ground_water_zones,
            &z.ground_rubble_zones,
            &z.terrain_zones,
            &z.crusher_zones,
            &z.hierarchical_zones,
        ] {
            w.zones(t);
        }
        w.i32(z.zone_blocks.len() as i32);
        for b in &z.zone_blocks {
            w.i32(b.cell_origin.x);
            w.i32(b.cell_origin.y);
            w.u16(b.first_zone);
            w.u16(b.num_zones);
            w.u16(b.zones_allocated);
            for t in [
                &b.ground_cliff_zones,
                &b.ground_water_zones,
                &b.ground_rubble_zones,
                &b.crusher_zones,
            ] {
                w.zones(t);
            }
            w.u8(u8::from(b.interacts_with_bridge) | u8::from(b.marked_passable) << 1);
        }
        w.i32(self.layers.len() as i32);
        for l in &self.layers {
            w.i32(l.zone());
            w.u8(u8::from(l.is_destroyed()));
        }
        w.u8(u8::from(self.is_tunneling));
        w.i32(self.ignore_obstacle_id.0);
        w.0
    }

    /// Puts back what [`Self::save_state`] wrote over the map a load made again; false,
    /// with the map as it was, when the bytes do not fit it.
    pub fn load_state(&mut self, bytes: &[u8]) -> bool {
        self.load_state_inner(bytes).is_some()
    }

    fn load_state_inner(&mut self, bytes: &[u8]) -> Option<()> {
        let mut r = Reader(bytes);
        let len = usize::try_from(r.i32()?).ok()?;
        if len != self.map.grid().len() {
            return None;
        }
        // Read everything before touching the map.
        let mut recs: Vec<(usize, CellRec)> = Vec::new();
        let mut done = 0;
        while done < len {
            let n = usize::try_from(r.i32()?).ok()?;
            let cell_type = CellType::from_i32(Int::from(r.u8()?))?;
            let flags = CellFlags::from_i32(Int::from(r.u8()?))?;
            let bits = r.u8()?;
            let connects = PathfindLayerEnum::from_i32(Int::from(r.u8()?))?;
            let layer = PathfindLayerEnum::from_i32(Int::from(r.u8()?))?;
            let zone = r.u16()?;
            let obstacle = r.i32()?;
            let info = if r.u8()? == 1 {
                Some(InfoRec {
                    goal: r.i32()?,
                    pos_unit: r.i32()?,
                    air: r.i32()?,
                    obstacle: r.i32()?,
                    bits: r.u8()?,
                    pos: ICoord2D::new(r.i32()?, r.i32()?),
                })
            } else {
                None
            };
            if n == 0 || done + n > len {
                return None;
            }
            recs.push((n, CellRec { cell_type, flags, bits, connects, layer, zone, obstacle, info }));
            done += n;
        }
        let max_zone = r.u16()?;
        let next_frame = r.i32()? as u32;
        let zones_allocated = r.u16()?;
        let extent = ICoord2D::new(r.i32()?, r.i32()?);
        let tables = [r.zones()?, r.zones()?, r.zones()?, r.zones()?, r.zones()?, r.zones()?];
        let block_count = usize::try_from(r.i32()?).ok()?;
        let mut blocks = Vec::new();
        for _ in 0..block_count {
            let cell_origin = ICoord2D::new(r.i32()?, r.i32()?);
            let first_zone = r.u16()?;
            let num_zones = r.u16()?;
            let allocated = r.u16()?;
            let ground_cliff_zones = r.zones()?;
            let ground_water_zones = r.zones()?;
            let ground_rubble_zones = r.zones()?;
            let crusher_zones = r.zones()?;
            let bits = r.u8()?;
            blocks.push(ZoneBlock {
                cell_origin,
                first_zone,
                num_zones,
                zones_allocated: allocated,
                ground_cliff_zones,
                ground_water_zones,
                ground_rubble_zones,
                crusher_zones,
                interacts_with_bridge: bits & 1 != 0,
                marked_passable: bits & 2 != 0,
            });
        }
        let layer_count = usize::try_from(r.i32()?).ok()?;
        if layer_count != self.layers.len() {
            return None;
        }
        let mut layers = Vec::new();
        for _ in 0..layer_count {
            layers.push((r.i32()?, r.u8()? != 0));
        }
        let tunneling = r.u8()? != 0;
        let ignore = r.i32()?;

        // The map. Every info goes back first so no cell keeps one it should not.
        let grid = self.map.grid_mut();
        for i in 0..len {
            if let Some(ii) = grid.cell_mut(CellIdx(i)).info_idx.take() {
                grid.pool_mut().release_a_cell_info(ii);
            }
        }
        let mut at = 0;
        for (n, rec) in &recs {
            for i in at..at + n {
                let idx = CellIdx(i);
                if let Some(info) = &rec.info {
                    if !grid.allocate_info(idx, info.pos) {
                        return None;
                    }
                    if let Some(f) = grid
                        .cell(idx)
                        .info_idx
                        .and_then(|ii| grid.pool_mut().get_mut(ii))
                    {
                        f.goal_unit_id = ObjectId(info.goal);
                        f.pos_unit_id = ObjectId(info.pos_unit);
                        f.goal_aircraft_id = ObjectId(info.air);
                        f.obstacle_id = ObjectId(info.obstacle);
                        f.blocked_by_ally = info.bits & 1 != 0;
                        f.obstacle_is_fence = info.bits & 2 != 0;
                        f.obstacle_is_transparent = info.bits & 4 != 0;
                    }
                }
                let c = grid.cell_mut(idx);
                c.cell_type = rec.cell_type;
                c.flags = rec.flags;
                c.blocked_by_ally = rec.bits & 1 != 0;
                c.obstacle_is_fence = rec.bits & 2 != 0;
                c.obstacle_is_transparent = rec.bits & 4 != 0;
                c.aircraft_goal = rec.bits & 8 != 0;
                c.pinched = rec.bits & 16 != 0;
                c.connects_to_layer = rec.connects;
                c.layer = rec.layer;
                c.zone = rec.zone;
                c.obstacle_id = ObjectId(rec.obstacle);
            }
            at += n;
        }
        let z = &mut self.zones;
        z.max_zone = max_zone;
        z.next_frame_to_calculate_zones = next_frame;
        z.zones_allocated = zones_allocated;
        z.zone_block_extent = extent;
        let [cliff, water, rubble, terrain, crusher, hier] = tables;
        z.ground_cliff_zones = cliff;
        z.ground_water_zones = water;
        z.ground_rubble_zones = rubble;
        z.terrain_zones = terrain;
        z.crusher_zones = crusher;
        z.hierarchical_zones = hier;
        z.zone_blocks = blocks;
        for (layer, (zone, destroyed)) in self.layers.iter_mut().zip(layers) {
            layer.restore_state(zone, destroyed);
        }
        self.is_tunneling = tunneling;
        self.ignore_obstacle_id = ObjectId(ignore);
        Some(())
    }
}
