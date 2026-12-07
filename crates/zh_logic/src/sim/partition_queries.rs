//! Partition, terrain and collision-query methods of `SimContext`.
//!
//! Declares and implements `PartitionView` / `PartitionApi`, this topic's part of `SimView` / `SimApi`.

use super::{
    partition_object, FindPositionOptions, SimContext, SimWorld,
    FPF_CLEAR_CELLS_ONLY, FPF_IGNORE_ALLY_OR_NEUTRAL_STRUCTURES, FPF_IGNORE_ALLY_OR_NEUTRAL_UNITS,
    FPF_IGNORE_ALL_OBJECTS, FPF_IGNORE_ENEMY_STRUCTURES, FPF_IGNORE_ENEMY_UNITS, FPF_IGNORE_WATER,
    FPF_USE_HIGHEST_LAYER, FPF_WATER_ONLY,
};
use crate::arena::ObjectSlot;
use crate::economy::MAX_PLAYER_COUNT;
use crate::modules::module::CollideFacet;
use crate::modules::update::ai_update::AiUpdate;
use crate::pathfinder::pathfind_cell::CellType as PathfindCellType;
use crate::pathfinder::pathfind_constants::PathfindLayerEnum;
use crate::rules::kind_of::KindOfType;
use crate::spatial::partition_collide::{geom_collides_with_geom, process_contacts, CollideInfo};
use crate::spatial::partition_grid::{PartitionGrid, PartitionObject};
use crate::spatial::partition_query::{
    measure_distance_squared, DistanceCalculationType, IterOrderType, QueryCenter,
};
use crate::spatial::partition_shroud::ShroudStatusStoreRestore;
use zh_common::math::geometry::{GeometryInfo, GeometryType};
use zh_common::math::{
    gm_cosf, gm_sinf, gm_sqrtf, real_to_int_ceil, real_to_int_floor, Coord3D, Region3D,
};
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, TeamId, FALSE, TRUE};
use crate::sim::prelude::*;

impl SimContext {
    /// Sets the map extent, rebuilds the partition grid with `cell_size` over it,
    /// preserves fogged and permanently revealed cells (`TerrainLogic::setActiveBoundary`),
    /// and re-registers every object in world list order (`friend_prepareForMapBoundaryAdjust`
    /// and `friend_notifyOfNewMapBoundary`).
    pub fn init_partition(&mut self, cell_size: Real, extent: Region3D) {
        let mut store = ShroudStatusStoreRestore::default();
        let players = self.partition_player_count();
        self.world
            .partition
            .process_all_pending_undo_shroud_reveals(players);
        self.world.partition.store_fogged_cells(&mut store, TRUE);

        let slots: Vec<ObjectSlot> = self.world.objects.world_iter().collect();
        for &slot in &slots {
            if let Some(id) = self.world.objects.id_of(slot) {
                self.world.partition.unregister(id);
            }
            if let Some(obj) = self.world.objects.get_mut(slot) {
                obj.partition_last_look.reset();
                obj.partition_reveal_all_last_look.reset();
                obj.partition_last_shroud.reset();
            }
        }

        self.world.partition.store_fogged_cells(&mut store, FALSE);
        self.world.map_extent_hi = extent.hi;
        self.world.partition = PartitionGrid::new(cell_size, extent);
        self.world
            .partition
            .cache_terrain_heights(self.terrain.as_ref());
        self.world.partition.restore_fogged_cells(&store, FALSE);

        for &slot in &slots {
            if let Some(id) = self.world.objects.id_of(slot) {
                self.world.partition.register(id);
            }
            self.handle_partition_cell_maintenance(slot);
            self.update_off_map(slot);
        }

        self.world.partition.restore_fogged_cells(&store, TRUE);
    }

    /// `PartitionManager::update`: re-files the dirty objects, refreshes shroud for any
    /// whose center cell changed (`Object::onPartitionCellChange`), runs the contacts, and
    /// drains due delayed unlooks (`processPendingUndoShroudRevealQueue`). Call it after
    /// [`Self::step_sleepy_updates`] and before [`Self::process_destroy_list`].
    pub fn update_partition(&mut self) {
        let changed = {
            let SimContext { rules, world, .. } = self;
            let SimWorld {
                partition, objects, ..
            } = world;
            partition.update(&|id| partition_object(objects, &rules.thing_factory, id))
        };
        for id in changed {
            if let Some(slot) = self.world.objects.slot_by_id(id) {
                self.handle_partition_cell_maintenance(slot);
            }
        }
        process_contacts(self);
        let frame = self.world.frame;
        let players = self.partition_player_count();
        self.world
            .partition
            .process_pending_undo_shroud_reveals(frame, players);
    }

    /// Number of active player slots derived from `player_default_teams` (`max_index + 1`).
    pub fn partition_player_count(&self) -> usize {
        self.world
            .player_default_teams
            .keys()
            .copied()
            .filter(|&p| (0..MAX_PLAYER_COUNT as Int).contains(&p))
            .max()
            .map_or(0, |m| (m + 1) as usize)
    }

    pub(crate) fn search_partition(
        &self,
        center: QueryCenter<'_>,
        radius: Real,
        rule: DistanceCalculationType,
    ) -> Vec<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        self.world
            .partition
            .iterate_objects_in_range(
                center,
                radius,
                rule,
                IterOrderType::Fastest,
                &|id| partition_object(objects, factory, id),
                &mut |_| true,
            )
            .into_iter()
            .filter_map(|(id, _)| objects.slot_by_id(id))
            .collect()
    }

    pub(super) fn search_partition_from_object(
        &self,
        owner: ObjectSlot,
        radius: Real,
        rule: DistanceCalculationType,
    ) -> Vec<ObjectSlot> {
        let Some(me) =
            self.world.objects.id_of(owner).and_then(|id| {
                partition_object(&self.world.objects, &self.rules.thing_factory, id)
            })
        else {
            return Vec::new();
        };
        self.search_partition(QueryCenter::Object(&me), radius, rule)
    }

    /// `clientSafeQuickDoesPathExist` from `from`; true without a pathfind map or
    /// an asking unit.
    pub(super) fn has_quick_path(&self, from: Option<(Coord3D, Int)>, to: &Coord3D) -> bool {
        let Some((from, surfaces)) = from else {
            return true;
        };
        self.world
            .pathfinder
            .as_ref()
            .is_none_or(|p| p.quick_path_exists(self.terrain.as_ref(), surfaces, &from, to))
    }

    pub(super) fn try_find_position(
        &self,
        center: &Coord3D,
        dist: Real,
        angle: Real,
        options: &FindPositionOptions,
    ) -> Option<Coord3D> {
        let mut pos = Coord3D::new(
            dist * gm_cosf(angle) + center.x,
            dist * gm_sinf(angle) + center.y,
            0.0,
        );
        let mut layer = PathfindLayerEnum::Ground;
        if (options.flags & FPF_USE_HIGHEST_LAYER) != 0 {
            pos.z = 99999.0;
            layer = self.terrain.get_highest_layer_for_destination(&pos, FALSE);
            pos.z = self
                .terrain
                .get_layer_height(pos.x, pos.y, layer, None, TRUE);
            if layer != PathfindLayerEnum::Ground {
                pos.z += 1.0;
            }
        } else {
            pos.z = self.terrain.get_ground_height(pos.x, pos.y, None);
        }

        if zh_common::math::gm_fabsf(pos.z - center.z) > options.max_z_delta {
            return None;
        }
        if layer == PathfindLayerEnum::Ground && self.terrain.is_cliff_cell(pos.x, pos.y) != FALSE {
            return None;
        }
        let cell_x = real_to_int_floor(pos.x / 10.0_f32);
        let cell_y = real_to_int_floor(pos.y / 10.0_f32);
        let ctype = self.pathfind_cell_type(layer, cell_x, cell_y);
        if ctype == PathfindCellType::Impassable {
            return None;
        }
        if (options.flags & FPF_CLEAR_CELLS_ONLY) != 0 && ctype != PathfindCellType::Clear {
            return None;
        }

        if (options.flags & FPF_IGNORE_WATER) == 0 {
            let underwater = self.terrain.is_underwater(pos.x, pos.y, None, None) != FALSE;
            if (options.flags & FPF_WATER_ONLY) != 0 {
                if !underwater || layer != PathfindLayerEnum::Ground {
                    return None;
                }
            } else if underwater && layer == PathfindLayerEnum::Ground {
                return None;
            }
        }

        if (options.flags & FPF_IGNORE_ALL_OBJECTS) == 0 {
            // `iteratePotentialCollisions` with a sphere of radius 5.
            let probe_geom = GeometryInfo::new(GeometryType::Sphere, TRUE, 5.0, 5.0, 5.0);
            let candidates = if self.world.partition.updated_since_last_reset() {
                PartitionView::find_potential_collisions(self, &pos, &probe_geom, angle, TRUE)
            } else {
                // Synthetic unit tests where `PartitionGrid` was never updated.
                let probe = CollideInfo {
                    pos,
                    geometry: probe_geom,
                    angle,
                };
                self.world_object_slots()
                    .into_iter()
                    .filter(|&other| {
                        let Some(o) = self.world.objects.get(other) else {
                            return false;
                        };
                        // Riders are taken to be out of the (never built) partition.
                        if o.contained_by.is_some() {
                            return false;
                        }
                        let opos = o.thing.get_position();
                        let dx = opos.x - pos.x;
                        let dy = opos.y - pos.y;
                        // Within 1.1 sphere radii of the other's bounding circle, and touching.
                        let gap =
                            gm_sqrtf(dx * dx + dy * dy) - o.geometry.get_bounding_circle_radius();
                        if gap >= 5.0_f32 * 1.1_f32 {
                            return false;
                        }
                        let shape = CollideInfo {
                            pos: *opos,
                            geometry: o.geometry.clone(),
                            angle: o.thing.get_orientation(),
                        };
                        geom_collides_with_geom(&probe, &shape)
                    })
                    .collect()
            };
            for other in candidates {
                if Some(other) == options.ignore_object
                    || Some(other) == options.source_to_path_to_dest
                {
                    continue;
                }
                // A rider of an enclosing container left the partition when it went in;
                // a parachute's rider did not, and blocks the spot (generated game g1_015).
                let Some(o) = self.world.objects.get(other) else {
                    continue;
                };
                if let Some(rel_slot) = options.relationship_object {
                    let rel = self.player_relationship(rel_slot, other);
                    let is_unit = o
                        .thing
                        .is_kind_of(&self.rules.thing_factory, KindOfType::Infantry)
                        != FALSE
                        || o.thing
                            .is_kind_of(&self.rules.thing_factory, KindOfType::Vehicle)
                            != FALSE;
                    let is_struct = o
                        .thing
                        .is_kind_of(&self.rules.thing_factory, KindOfType::Structure)
                        != FALSE;
                    if rel != Relationship::Enemies {
                        if (options.flags & FPF_IGNORE_ALLY_OR_NEUTRAL_UNITS) != 0 && is_unit {
                            continue;
                        }
                        if (options.flags & FPF_IGNORE_ALLY_OR_NEUTRAL_STRUCTURES) != 0 && is_struct
                        {
                            continue;
                        }
                    } else {
                        if (options.flags & FPF_IGNORE_ENEMY_UNITS) != 0 && is_unit {
                            continue;
                        }
                        if (options.flags & FPF_IGNORE_ENEMY_STRUCTURES) != 0 && is_struct {
                            continue;
                        }
                    }
                }
                return None;
            }
        }

        Some(pos)
    }
}

/// The `SimView` queries about partition, terrain and collision queries.
pub trait PartitionView {
    /// The terrain half of `PartitionFilterLineOfSight`; the whole filter is
    /// `ai_update::line_of_sight_filter`.
    fn is_clear_line_of_sight(&self, owner: ObjectSlot, other: ObjectSlot) -> Bool;
    /// `iterateObjectsInRange(center, radius, FROM_CENTER_2D, ITER_SORTED_NEAR_TO_FAR)`.
    fn find_objects_near_to_far(&self, center: &Coord3D, radius: Real) -> Vec<ObjectSlot>;
    /// `ThePartitionManager->getClosestObject(owner, radius, rule, filters)`; `filter`
    /// is the filter chain, `true` keeping an object.
    fn closest_object_from(&self, owner: ObjectSlot, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Option<ObjectSlot>;
    /// `iterateObjectsInRange(owner, radius, rule, filters, ITER_SORTED_NEAR_TO_FAR)`.
    fn objects_from_near_to_far(&self, owner: ObjectSlot, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Vec<ObjectSlot>;
    /// `iterateObjectsInRange(pos, radius, rule, filters, ITER_SORTED_NEAR_TO_FAR)`.
    fn objects_near_to_far_at(&self, pos: &Coord3D, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Vec<ObjectSlot>;
    /// `getClosestObject(pos, radius, rule, filters)`.
    fn closest_object_to_position(&self, pos: &Coord3D, radius: Real, rule: DistanceCalculationType, filter: &mut dyn FnMut(ObjectSlot) -> bool) -> Option<ObjectSlot>;
    /// `getClosestObject(center, FROM_CENTER_2D)` among the objects of `kind` that the player
    /// controlling `team_id` owns.
    fn find_closest_team_object_of_kind(&self, center: &Coord3D, radius: Real, kind: KindOfType, team_id: TeamId) -> Option<ObjectSlot>;
    /// `getClosestObject(owner, range, FROM_CENTER_3D)` over the objects that would ignite.
    fn closest_would_ignite_object(&self, owner: ObjectSlot, range: Real) -> Option<ObjectSlot>;
    fn object_is_above_terrain(&self, owner: ObjectSlot) -> Bool;
    /// `PartitionManager::iterateObjectsInRange(pos, radius, FROM_CENTER_2D)` with
    /// `ITER_FASTEST` and no filters; the caller applies its own. Only objects filed
    /// by the last [`SimContext::update_partition`] and strictly closer than `radius`.
    fn find_objects_in_range(&self, center: &Coord3D, radius: Real) -> Vec<ObjectSlot>;
    /// `PartitionManager::iteratePotentialCollisions`: the objects `geom` at `pos` would
    /// collide with.
    fn find_potential_collisions(
        &self,
        pos: &Coord3D,
        geom: &GeometryInfo,
        angle: Real,
        use_2d: Bool,
    ) -> Vec<ObjectSlot>;
    /// The same search from an object, which is never part of the result.
    fn find_objects_in_range_of(&self, owner: ObjectSlot, radius: Real) -> Vec<ObjectSlot>;
    /// The object form of the search under `FROM_BOUNDINGSPHERE_3D`.
    fn find_objects_in_range_bounding_sphere_3d(
        &self,
        owner: ObjectSlot,
        radius: Real,
    ) -> Vec<ObjectSlot>;
    /// The position form of the search under `FROM_BOUNDINGSPHERE_2D`.
    fn find_objects_in_range_bounding_sphere_2d_at(
        &self,
        pos: &Coord3D,
        radius: Real,
    ) -> Vec<ObjectSlot>;
    /// The position form of the search under `FROM_BOUNDINGSPHERE_3D`.
    fn find_objects_in_range_bounding_sphere_3d_at(
        &self,
        pos: &Coord3D,
        radius: Real,
    ) -> Vec<ObjectSlot>;
    fn object_is_significantly_above_terrain(&self, owner: ObjectSlot) -> Bool;
    /// `PartitionManager::getDistanceSquared` from `owner` to `other`, or to `pos`.
    fn partition_distance_squared(
        &self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
        pos: &Coord3D,
        rule: DistanceCalculationType,
    ) -> Real;
    /// `iterateObjectsInRange(pos, radius, FROM_BOUNDINGSPHERE_3D)` with squared distances.
    fn damage_candidates(&self, pos: &Coord3D, radius: Real) -> Vec<(ObjectSlot, Real)>;
    fn object_height_above_terrain(&self, owner: ObjectSlot) -> Real;
    fn valid_movement_terrain(&self, layer: PathfindLayerEnum, rider: ObjectSlot, pos: &Coord3D) -> Bool;
    fn pathfind_cell_type(
        &self,
        layer: PathfindLayerEnum,
        cell_x: Int,
        cell_y: Int,
    ) -> PathfindCellType;
    fn get_highest_layer_for_destination(
        &self,
        pos: &Coord3D,
        only_healthy_bridges: Bool,
    ) -> PathfindLayerEnum;
    /// `PartitionManager::estimateTerrainExtremesAlongLine`, the high extreme only. `None`
    /// when no cell of the line is on the map.
    fn estimate_highest_terrain_along_line(&self, start: &Coord3D, end: &Coord3D) -> Option<Real>;
    /// `PartitionManager::getClosestObject(pos, radius, FROM_CENTER_2D)` without filters.
    fn find_closest_object_to_position(&self, pos: &Coord3D, radius: Real) -> Option<ObjectSlot>;
    /// `CollideModuleInterface::wouldLikeToCollideWith` of any collide module of
    /// `crate_slot`.
    fn would_like_to_collide(&self, crate_slot: ObjectSlot, other: ObjectSlot) -> bool;
    /// The same for a collide module that `pick` also accepts.
    fn would_like_to_collide_as(
        &self,
        crate_slot: ObjectSlot,
        other: ObjectSlot,
        pick: fn(&dyn CollideFacet) -> Bool,
    ) -> bool;
}

/// The `SimApi` calls about partition, terrain and collision queries.
pub trait PartitionApi {
    /// `PartitionManager::registerObject` (`present`) or `unRegisterObject`. Both do
    /// nothing if the object is already in that state. A newly registered object is
    /// not seen by searches until the next [`SimContext::update_partition`].
    fn set_in_partition(&mut self, owner: ObjectSlot, present: Bool);
    #[cfg_attr(feature = "call-sites", track_caller)]
    fn find_position_around(
        &mut self,
        center: &Coord3D,
        options: &FindPositionOptions,
    ) -> Option<Coord3D>;
}

impl PartitionView for SimContext {
    fn is_clear_line_of_sight(&self, owner: ObjectSlot, other: ObjectSlot) -> Bool {
        let top = |slot| {
            self.world.objects.get(slot).map(|o| {
                let mut pos = *o.thing.get_position();
                pos.z += o.geometry.get_max_height_above_position();
                pos
            })
        };
        match (top(owner), top(other)) {
            (Some(a), Some(b)) => self.terrain.is_clear_line_of_sight(&a, &b),
            _ => FALSE,
        }
    }
    fn find_objects_near_to_far(
        &self,
        center: &Coord3D,
        radius: Real,
    ) -> Vec<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        self.world
            .partition
            .iterate_objects_in_range(
                QueryCenter::Position(*center),
                radius,
                DistanceCalculationType::FromCenter2d,
                IterOrderType::SortedNearToFar,
                &|id| partition_object(objects, factory, id),
                &mut |_| true,
            )
            .into_iter()
            .filter_map(|(id, _)| objects.slot_by_id(id))
            .collect()
    }
    fn closest_object_from(
        &self,
        owner: ObjectSlot,
        radius: Real,
        rule: DistanceCalculationType,
        filter: &mut dyn FnMut(ObjectSlot) -> bool,
    ) -> Option<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let lookup = |id| partition_object(objects, factory, id);
        let me = lookup(objects.id_of(owner)?)?;
        let mut allow = |id| objects.slot_by_id(id).is_some_and(&mut *filter);
        let found = self.world.partition.get_closest_object(
            QueryCenter::Object(&me),
            radius,
            rule,
            &lookup,
            &mut allow,
        );
        found.id.and_then(|id| objects.slot_by_id(id))
    }
    fn objects_from_near_to_far(
        &self,
        owner: ObjectSlot,
        radius: Real,
        rule: DistanceCalculationType,
        filter: &mut dyn FnMut(ObjectSlot) -> bool,
    ) -> Vec<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let lookup = |id| partition_object(objects, factory, id);
        let Some(me) = objects.id_of(owner).and_then(lookup) else {
            return Vec::new();
        };
        let mut allow = |id| objects.slot_by_id(id).is_some_and(&mut *filter);
        self.world
            .partition
            .iterate_objects_in_range(
                QueryCenter::Object(&me),
                radius,
                rule,
                IterOrderType::SortedNearToFar,
                &lookup,
                &mut allow,
            )
            .into_iter()
            .filter_map(|(id, _)| objects.slot_by_id(id))
            .collect()
    }
    fn objects_near_to_far_at(
        &self,
        pos: &Coord3D,
        radius: Real,
        rule: DistanceCalculationType,
        filter: &mut dyn FnMut(ObjectSlot) -> bool,
    ) -> Vec<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let lookup = |id| partition_object(objects, factory, id);
        let mut allow = |id| objects.slot_by_id(id).is_some_and(&mut *filter);
        self.world
            .partition
            .iterate_objects_in_range(
                QueryCenter::Position(*pos),
                radius,
                rule,
                IterOrderType::SortedNearToFar,
                &lookup,
                &mut allow,
            )
            .into_iter()
            .filter_map(|(id, _)| objects.slot_by_id(id))
            .collect()
    }
    fn closest_object_to_position(
        &self,
        pos: &Coord3D,
        radius: Real,
        rule: DistanceCalculationType,
        filter: &mut dyn FnMut(ObjectSlot) -> bool,
    ) -> Option<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let lookup = |id| partition_object(objects, factory, id);
        let mut allow = |id| objects.slot_by_id(id).is_some_and(&mut *filter);
        let found = self.world.partition.get_closest_object(
            QueryCenter::Position(*pos),
            radius,
            rule,
            &lookup,
            &mut allow,
        );
        found.id.and_then(|id| objects.slot_by_id(id))
    }
    fn find_closest_team_object_of_kind(
        &self,
        center: &Coord3D,
        radius: Real,
        kind: KindOfType,
        team_id: TeamId,
    ) -> Option<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let player = self.player_index_for_team(team_id);
        let closest = self.world.partition.get_closest_object(
            QueryCenter::Position(*center),
            radius,
            DistanceCalculationType::FromCenter2d,
            &|id| partition_object(objects, factory, id),
            &mut |id| {
                objects.slot_by_id(id).is_some_and(|s| {
                    self.object_is_kind_of(s, kind) != FALSE
                        && objects
                            .get(s)
                            .is_some_and(|o| self.player_index_for_team(o.team_id) == player)
                })
            },
        );
        closest.id.and_then(|id| objects.slot_by_id(id))
    }
    fn closest_would_ignite_object(
        &self,
        owner: ObjectSlot,
        range: Real,
    ) -> Option<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let me = objects
            .id_of(owner)
            .and_then(|id| partition_object(objects, factory, id))?;
        let found = self.world.partition.get_closest_object(
            QueryCenter::Object(&me),
            range,
            DistanceCalculationType::FromCenter3d,
            &|id| partition_object(objects, factory, id),
            &mut |id| {
                objects
                    .slot_by_id(id)
                    .is_some_and(|slot| self.object_would_ignite(slot) != FALSE)
            },
        );
        found.id.and_then(|id| objects.slot_by_id(id))
    }
    fn object_is_above_terrain(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .map_or(FALSE, |o| o.thing.is_above_terrain(self.terrain.as_ref()))
    }
    fn find_objects_in_range(&self, center: &Coord3D, radius: Real) -> Vec<ObjectSlot> {
        self.search_partition(
            QueryCenter::Position(*center),
            radius,
            DistanceCalculationType::FromCenter2d,
        )
    }
    fn find_potential_collisions(
        &self,
        pos: &Coord3D,
        geom: &GeometryInfo,
        angle: Real,
        use_2d: Bool,
    ) -> Vec<ObjectSlot> {
        let rule = if use_2d != FALSE {
            DistanceCalculationType::FromBoundingSphere2d
        } else {
            DistanceCalculationType::FromBoundingSphere3d
        };
        let probe = CollideInfo {
            pos: *pos,
            geometry: geom.clone(),
            angle,
        };
        // "just a little slop"
        let radius = geom.get_bounding_sphere_radius() * 1.1;
        let mut found = self.search_partition(QueryCenter::Position(*pos), radius, rule);
        found.retain(|&other| {
            self.world.objects.get(other).is_some_and(|o| {
                let them = CollideInfo {
                    pos: *o.thing.get_position(),
                    geometry: o.geometry.clone(),
                    angle: o.thing.get_orientation(),
                };
                geom_collides_with_geom(&probe, &them)
            })
        });
        found
    }
    fn find_objects_in_range_of(&self, owner: ObjectSlot, radius: Real) -> Vec<ObjectSlot> {
        self.search_partition_from_object(owner, radius, DistanceCalculationType::FromCenter2d)
    }
    fn find_objects_in_range_bounding_sphere_3d(
        &self,
        owner: ObjectSlot,
        radius: Real,
    ) -> Vec<ObjectSlot> {
        self.search_partition_from_object(
            owner,
            radius,
            DistanceCalculationType::FromBoundingSphere3d,
        )
    }
    fn find_objects_in_range_bounding_sphere_2d_at(
        &self,
        pos: &Coord3D,
        radius: Real,
    ) -> Vec<ObjectSlot> {
        self.search_partition(
            QueryCenter::Position(*pos),
            radius,
            DistanceCalculationType::FromBoundingSphere2d,
        )
    }
    fn find_objects_in_range_bounding_sphere_3d_at(
        &self,
        pos: &Coord3D,
        radius: Real,
    ) -> Vec<ObjectSlot> {
        self.search_partition(
            QueryCenter::Position(*pos),
            radius,
            DistanceCalculationType::FromBoundingSphere3d,
        )
    }
    fn object_is_significantly_above_terrain(&self, owner: ObjectSlot) -> Bool {
        self.world.objects.get(owner).map_or(FALSE, |o| {
            o.thing.is_significantly_above_terrain(
                self.terrain.as_ref(),
                self.rules.global_data.gravity,
            )
        })
    }
    fn partition_distance_squared(
        &self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
        pos: &Coord3D,
        rule: DistanceCalculationType,
    ) -> Real {
        let info = |slot| {
            let id = self.world.objects.id_of(slot)?;
            partition_object(&self.world.objects, &self.rules.thing_factory, id)
        };
        let Some(from) = info(owner) else { return 0.0 };
        match other.and_then(info) {
            Some(to) => measure_distance_squared(rule, &from.pos, Some(&from), &to),
            None => {
                // A bare position has no geometry.
                let point = PartitionObject {
                    id: ObjectId::INVALID,
                    pos: *pos,
                    angle: 0.0,
                    geometry: GeometryInfo::new(GeometryType::Sphere, TRUE, 0.0, 0.0, 0.0),
                    is_immobile: FALSE,
                    build_cost: 0,
                };
                measure_distance_squared(rule, &from.pos, Some(&from), &point)
            }
        }
    }
    fn damage_candidates(&self, pos: &Coord3D, radius: Real) -> Vec<(ObjectSlot, Real)> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        self.world
            .partition
            .iterate_objects_in_range(
                QueryCenter::Position(*pos),
                radius,
                DistanceCalculationType::FromBoundingSphere3d,
                IterOrderType::Fastest,
                &|id| partition_object(objects, factory, id),
                &mut |_| true,
            )
            .into_iter()
            .filter_map(|(id, d)| objects.slot_by_id(id).map(|s| (s, d)))
            .collect()
    }
    fn object_height_above_terrain(&self, owner: ObjectSlot) -> Real {
        // `Thing::getHeightAboveTerrain`: the cached `Object::calculateHeightAboveTerrain`,
        // which measures from the height of the object's layer (a bridge deck, a wall).
        let Some(obj) = self.world.objects.get(owner) else {
            return 0.0;
        };
        obj.thing.get_height_above_terrain(self.terrain.as_ref())
    }
    fn valid_movement_terrain(
        &self,
        layer: PathfindLayerEnum,
        rider: ObjectSlot,
        pos: &Coord3D,
    ) -> Bool {
        if let Some(ov) = self.world.valid_movement_terrain_override {
            return ov;
        }
        if let (Some(pathfinder), Some(loco)) = (self.pathfinder(), self.cur_locomotor(rider)) {
            return Bool::from(pathfinder.valid_movement_terrain(
                layer,
                loco.get_legal_surfaces(),
                pos,
            ));
        }
        // Without a map or a locomotor object: the cells scripted by a test.
        if pos.x < 0.0
            || pos.y < 0.0
            || pos.x > self.world.map_extent_hi.x
            || pos.y > self.world.map_extent_hi.y
        {
            return FALSE;
        }
        let cell_x = real_to_int_floor(pos.x / 10.0_f32);
        let cell_y = real_to_int_floor(pos.y / 10.0_f32);
        Bool::from(self.pathfind_cell_type(layer, cell_x, cell_y) != PathfindCellType::Impassable)
    }
    fn pathfind_cell_type(
        &self,
        layer: PathfindLayerEnum,
        cell_x: Int,
        cell_y: Int,
    ) -> PathfindCellType {
        if let Some(&ct) = self
            .world
            .blocked_pathfind_cells
            .get(&(layer as Int, cell_x, cell_y))
        {
            return ct;
        }
        let mapped = self.world.pathfinder.as_ref();
        if let Some(ct) = mapped.and_then(|p| p.cell_type(layer, cell_x, cell_y)) {
            return ct;
        }
        let max_cx = real_to_int_floor(self.world.map_extent_hi.x / 10.0_f32);
        let max_cy = real_to_int_floor(self.world.map_extent_hi.y / 10.0_f32);
        if cell_x < 0 || cell_y < 0 || cell_x >= max_cx || cell_y >= max_cy {
            PathfindCellType::Impassable
        } else {
            PathfindCellType::Clear
        }
    }
    fn get_highest_layer_for_destination(
        &self,
        pos: &Coord3D,
        only_healthy_bridges: Bool,
    ) -> PathfindLayerEnum {
        self.terrain
            .get_highest_layer_for_destination(pos, only_healthy_bridges)
    }
    fn estimate_highest_terrain_along_line(
        &self,
        start: &Coord3D,
        end: &Coord3D,
    ) -> Option<Real> {
        crate::spatial::terrain::estimate_highest_terrain_along_line(
            &self.world.partition,
            self.terrain.as_ref(),
            start,
            end,
        )
    }
    fn find_closest_object_to_position(
        &self,
        pos: &Coord3D,
        radius: Real,
    ) -> Option<ObjectSlot> {
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let found = self.world.partition.get_closest_object(
            QueryCenter::Position(*pos),
            radius,
            DistanceCalculationType::FromCenter2d,
            &|id| partition_object(objects, factory, id),
            &mut |_| true,
        );
        found.id.and_then(|id| objects.slot_by_id(id))
    }
    fn would_like_to_collide(&self, crate_slot: ObjectSlot, other: ObjectSlot) -> bool {
        let Some(obj) = self.world.objects.get(crate_slot) else {
            return false;
        };
        obj.behaviors.iter().any(|&(ms, _)| {
            let ctx = self.world.modules.meta(ms).context(ms);
            self.world
                .modules
                .payload(ms)
                .and_then(|m| m.as_collide())
                .is_some_and(|c| c.would_like_to_collide_with(self, ctx, other) != FALSE)
        })
    }
    fn would_like_to_collide_as(
        &self,
        crate_slot: ObjectSlot,
        other: ObjectSlot,
        pick: fn(&dyn CollideFacet) -> Bool,
    ) -> bool {
        let Some(obj) = self.world.objects.get(crate_slot) else {
            return false;
        };
        obj.behaviors.iter().any(|&(ms, _)| {
            let ctx = self.world.modules.meta(ms).context(ms);
            self.world
                .modules
                .payload(ms)
                .and_then(|m| m.as_collide())
                .is_some_and(|c| {
                    c.would_like_to_collide_with(self, ctx, other) != FALSE && pick(c) != FALSE
                })
        })
    }
}

impl PartitionApi for SimContext {
    fn set_in_partition(&mut self, owner: ObjectSlot, present: Bool) {
        let Some(id) = self.world.objects.id_of(owner) else {
            return;
        };
        if present != FALSE {
            self.world.partition.register(id);
        } else {
            self.world.partition.unregister(id);
        }
    }
    #[cfg_attr(feature = "call-sites", track_caller)]
    fn find_position_around(
        &mut self,
        center: &Coord3D,
        options: &FindPositionOptions,
    ) -> Option<Coord3D> {
        let extent_hi = self.world.map_extent_hi;
        if center.x < 0.0 || center.x > extent_hi.x || center.y < 0.0 || center.y > extent_hi.y {
            return Some(*center);
        }
        let two_pi = zh_common::math::TWO_PI;
        let start_angle = match options.start_angle {
            Some(a) => a,
            None => self.rng_logic_real(0.0, two_pi),
        };
        // `sourceToPathToDest`: only a spot its AI has a quick path to will do.
        let path_from = options.source_to_path_to_dest.and_then(|source| {
            let o = self.world.objects.get(source)?;
            let (from, ms) = (*o.thing.get_position(), o.ai_slot?);
            let ai = self.resident_state_mut(ms)?.downcast_mut::<AiUpdate>()?;
            Some((from, ai.locomotor_set.get_valid_surfaces()))
        });
        let ring_spacing = 5.0_f32;
        let mut dist = options.min_radius;
        while dist <= options.max_radius {
            let angle_spacing = if dist == options.min_radius {
                two_pi
            } else {
                (ring_spacing / (dist + 1.0_f32)) * (two_pi / 6.0_f32)
            };
            let samples = real_to_int_ceil((two_pi / angle_spacing) / 2.0_f32);
            for i in 0..samples {
                let angle_pos = start_angle + angle_spacing * (i as Real);
                if let Some(found) = self
                    .try_find_position(center, dist, angle_pos, options)
                    .filter(|found| self.has_quick_path(path_from, found))
                {
                    return Some(found);
                }
                if i != 0 {
                    let angle_neg = start_angle - angle_spacing * (i as Real);
                    if let Some(found) = self
                        .try_find_position(center, dist, angle_neg, options)
                        .filter(|found| self.has_quick_path(path_from, found))
                    {
                        return Some(found);
                    }
                }
            }
            dist += ring_spacing;
        }
        None
    }
}
