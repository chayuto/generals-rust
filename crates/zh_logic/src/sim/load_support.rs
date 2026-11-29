//! What loading a saved game changes in the world (`PKT-440`, see
//! `gamelogic::load_logic`).

use zh_common::math::Coord3D;
use zh_common::types::{ObjectId, TeamId, FALSE, TRUE};

use crate::arena::{FacetMask, ModuleSlot, ObjectSlot};
use crate::pathfinder::ai_pathfind::{Footprint, PathWorld};
use crate::sim::SimContext;

/// The wall pieces of the started map, which are on it for the pathfinder's first
/// `newMap` and are destroyed before the saved objects load.
struct MapWalls(Vec<Footprint>);

impl PathWorld for MapWalls {
    fn find_object(&self, id: ObjectId) -> Option<Footprint> {
        self.0.iter().find(|wall| wall.id == id).cloned()
    }

    fn objects_on_wall_layer(&self) -> Vec<(ObjectId, Coord3D)> {
        Vec::new()
    }
}

impl SimContext {
    /// `GameLogic::prepareLogicForObjectLoad`: the started game is emptied of its
    /// objects, and the pathfinder is made as the reference's loader has it. (The
    /// reference resets the engine and starts the saved map without its objects.)
    pub fn remove_all_objects_for_load(&mut self) {
        let listed: Vec<ObjectId> = self
            .world
            .pathfinder
            .as_ref()
            .map_or_else(Vec::new, |p| p.wall_pieces().to_vec());
        // In object list order, which is the order they are destroyed in.
        let walls = self
            .world
            .objects
            .world_iter()
            .filter(|&slot| {
                let id = self.world.objects.id_of(slot);
                id.is_some_and(|id| listed.contains(&id))
            })
            .filter_map(|slot| self.footprint(slot))
            .collect();
        for _ in 0..8 {
            let slots: Vec<ObjectSlot> = self.world.objects.world_iter().collect();
            if slots.is_empty() {
                break;
            }
            for slot in slots {
                self.destroy_object_now(slot);
            }
            self.process_destroy_list();
        }
        self.world.pending_team_member_moves.clear();
        self.new_pathfinder_for_load(&listed, &MapWalls(walls));
    }

    /// `Pathfinder::reset`, the bridges `TerrainLogic::newMap` adds, and the first
    /// of the two `Pathfinder::newMap` calls of a load (`AIPathfind.cpp` 865 to
    /// 866), which allocates the cells. Nothing the started game left in the
    /// pathfinder survives.
    fn new_pathfinder_for_load(&mut self, listed: &[ObjectId], walls: &MapWalls) {
        let Some(extent) = self
            .terrain
            .terrain_logic()
            .map(|t| t.maximum_pathfind_extent())
        else {
            return;
        };
        let Some(mut pathfinder) = self.world.pathfinder.take() else {
            return;
        };
        let wall_height = self.rules.ai_data.wall_height;
        pathfinder.reset(wall_height);
        if let Some(terrain) = self.terrain.terrain_logic_mut() {
            // The list's head is the bridge added last.
            let mut bridges: Vec<_> = terrain.bridges_mut().iter_mut().collect();
            bridges.reverse();
            for bridge in bridges {
                bridge.layer = pathfinder.add_bridge(bridge.geometry, bridge.object_id);
            }
        }
        for &wall in listed {
            pathfinder.add_wall_piece(wall);
        }
        let frame = self.world.frame;
        pathfinder.new_map(
            self.terrain.as_ref(),
            &extent,
            wall_height,
            &[],
            walls,
            frame,
        );
        for wall in &walls.0 {
            pathfinder.remove_wall_piece(wall.id);
        }
        self.world.pathfinder = Some(pathfinder);
    }

    /// `Object::setOrRestoreTeam` with `restoring`: the member lists and the power
    /// move, and nothing else happens.
    pub fn restore_object_team(&mut self, slot: ObjectSlot, team: TeamId) {
        let Some(old) = self.world.objects.get(slot).map(|o| o.team_id) else {
            return;
        };
        if old == team {
            return;
        }
        self.world.team_member_remove(old, slot);
        self.adjust_team_power(slot, old, FALSE);
        if let Some(object) = self.world.objects.get_mut(slot) {
            object.team_id = team;
        }
        self.world.team_member_prepend(team, slot);
        self.adjust_team_power(slot, team, TRUE);
    }

    /// The end of `GameLogic::loadPostProcess`: the sleepy update heap is made
    /// again from the object list.
    pub fn rebuild_sleepy_updates_after_load(&mut self) {
        let now = self.world.frame.max(1);
        let mut updates: Vec<ModuleSlot> = Vec::new();
        for slot in self.world.objects.world_iter() {
            if let Some(object) = self.world.objects.get(slot) {
                updates.extend(
                    object
                        .behaviors
                        .iter()
                        .filter(|(_, mask)| mask.contains(FacetMask::UPDATE))
                        .map(|&(ms, _)| ms),
                );
            }
        }
        let world = &mut self.world;
        world.sleepy_updates.clear(&mut world.modules);
        for ms in updates {
            if !world.modules.is_alive(ms) {
                continue;
            }
            let schedule = &mut world.modules.meta_mut(ms).schedule;
            if schedule.next_call_frame() == 0 {
                schedule.set_next_call_frame(now);
            }
            world
                .sleepy_updates
                .push_raw_for_load(&mut world.modules, ms);
        }
        world.sleepy_updates.remake(&mut world.modules);
    }
}
