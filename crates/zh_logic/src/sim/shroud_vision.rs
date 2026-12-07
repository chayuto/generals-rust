//! Shroud, vision and spy-vision methods of `SimContext`.
//!
//! Declares and implements `ShroudView` / `ShroudApi`, this topic's part of `SimView` / `SimApi`.

use super::container_of;
use super::{ObjectShroud, SimContext, PRIVATE_STATUS_OFF_MAP};
use crate::arena::{FacetMask, ModuleSlot, ObjectSlot};
use crate::combat::damage::{PlayerMaskType, PLAYERMASK_ALL};
use crate::economy::MAX_PLAYER_COUNT;
use crate::modules::update::spy_vision_update::SpyVisionUpdate;
use crate::rules::kind_of::{KindOfMaskType, KindOfType};
use crate::rules::object_status_types::ObjectStatusType;
use crate::spatial::partition_shroud::CellShroudStatus;
use zh_common::math::Coord3D;
use zh_common::types::{
    Bool, Int, Real, Relationship, TeamId, UnsignedInt, UnsignedShort, FALSE, TRUE,
};
use crate::sim::prelude::*;

impl SimContext {
    /// Sets or clears `OFF_MAP` from the object's position: on the edge counts as off.
    pub(super) fn update_off_map(&mut self, owner: ObjectSlot) {
        let extent = *self.world.partition.world_extents();
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let pos = obj.thing.get_position();
        let inside = extent.lo.x < pos.x
            && pos.x < extent.hi.x
            && extent.lo.y < pos.y
            && pos.y < extent.hi.y;
        if inside {
            obj.private_status &= !PRIVATE_STATUS_OFF_MAP;
        } else {
            obj.private_status |= PRIVATE_STATUS_OFF_MAP;
        }
    }

    /// `Object::look`.
    pub(super) fn object_look(&mut self, owner: ObjectSlot) {
        let Some((
            team_id,
            last_invalid,
            destroyed,
            eff_dead,
            contained_by,
            pos,
            vision_spied_mask,
            under_construction,
            stealthed_and_not_detected,
            reveal_all_range,
        )) = self.world.objects.get(owner).map(|o| {
            let reveal_all_range = o
                .thing
                .template_override()
                .get_final(&self.rules.thing_factory)
                .map_or(0.0, |t| t.get_shroud_reveal_to_all_range());
            let stealthed = o.status.test(ObjectStatusType::Stealthed.as_i32()) != FALSE;
            let detected = o.status.test(ObjectStatusType::Detected.as_i32()) != FALSE;
            let disguised = o.status.test(ObjectStatusType::Disguised.as_i32()) != FALSE;
            (
                o.team_id,
                o.partition_last_look.is_invalid(),
                o.is_destroyed(),
                o.is_effectively_dead() != FALSE,
                o.container(|c| self.world.objects.generation(c)),
                *o.thing.get_position(),
                o.vision_spied_mask,
                o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE,
                stealthed && !detected && !disguised,
                reveal_all_range,
            )
        })
        else {
            return;
        };

        if !last_invalid {
            return;
        }
        if self.controlling_player_index(team_id).is_none() {
            return;
        }
        if destroyed || eff_dead {
            return;
        }
        if let Some(container) = contained_by {
            let has_contain = self
                .world
                .objects
                .get(container)
                .is_some_and(|c| c.contain_slot.is_some());
            if has_contain && self.contain_is_garrisonable(container) == FALSE {
                return;
            }
        }

        let player_count = self.partition_player_count();
        let shroud_clearing_range = self.object_shroud_clearing_range(owner);
        if shroud_clearing_range > 0.0 {
            let looking_mask = if self.object_is_kind_of(owner, KindOfType::RevealToAll) != FALSE {
                PLAYERMASK_ALL
            } else {
                let mut mask: PlayerMaskType = 0;
                for (&idx, &def_team) in self.world.player_default_teams.iter().rev() {
                    if !(0..MAX_PLAYER_COUNT as Int).contains(&idx) {
                        continue;
                    }
                    let target_player = self.player_index_for_team(def_team);
                    if self.team_relationship_to_player(team_id, target_player)
                        == Relationship::Allies
                    {
                        mask |= 1u16 << (idx as u32);
                    }
                }
                mask | vision_spied_mask
            };
            self.world.partition.do_shroud_reveal(
                pos.x,
                pos.y,
                shroud_clearing_range,
                looking_mask,
                player_count,
            );
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.partition_last_look.center = pos;
                obj.partition_last_look.for_whom = looking_mask;
                obj.partition_last_look.how_far = shroud_clearing_range;
            }
        }

        if reveal_all_range > 0.0 && !under_construction && !stealthed_and_not_detected {
            let the_players_mask =
                self.players_with_relationship(team_id, false, false, true, true);
            self.world.partition.do_shroud_reveal(
                pos.x,
                pos.y,
                reveal_all_range,
                the_players_mask,
                player_count,
            );
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.partition_reveal_all_last_look.center = pos;
                obj.partition_reveal_all_last_look.for_whom = the_players_mask;
                obj.partition_reveal_all_last_look.how_far = reveal_all_range;
            }
        }
    }

    /// `Object::unlook`.
    pub(super) fn object_unlook(&mut self, owner: ObjectSlot) {
        let Some((last_look, reveal_all)) = self.world.objects.get(owner).map(|o| {
            (
                o.partition_last_look.clone(),
                o.partition_reveal_all_last_look.clone(),
            )
        }) else {
            return;
        };
        if last_look.is_invalid() {
            return;
        }
        let frame = self.world.frame;
        let persist = self.rules.global_data.unlook_persist_duration;
        self.world.partition.queue_undo_shroud_reveal(
            last_look.center.x,
            last_look.center.y,
            last_look.how_far,
            last_look.for_whom,
            frame,
            persist,
        );
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.partition_last_look.reset();
        }
        if !reveal_all.is_invalid() {
            self.world.partition.queue_undo_shroud_reveal(
                reveal_all.center.x,
                reveal_all.center.y,
                reveal_all.how_far,
                reveal_all.for_whom,
                frame,
                persist,
            );
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.partition_reveal_all_last_look.reset();
            }
        }
    }

    /// `Object::shroud`.
    pub(super) fn object_shroud(&mut self, owner: ObjectSlot) {
        let Some((team_id, last_invalid, under_construction, eff_dead, shroud_range, pos)) =
            self.world.objects.get(owner).map(|o| {
                (
                    o.team_id,
                    o.partition_last_shroud.is_invalid(),
                    o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE,
                    o.is_effectively_dead() != FALSE,
                    o.shroud_range,
                    *o.thing.get_position(),
                )
            })
        else {
            return;
        };
        if !last_invalid {
            return;
        }
        if self.controlling_player_index(team_id).is_none() {
            return;
        }
        if !under_construction && !eff_dead && shroud_range > 0.0 {
            let mut shrouding_mask: PlayerMaskType = 0;
            for (&idx, &def_team) in self.world.player_default_teams.iter().rev() {
                if !(0..MAX_PLAYER_COUNT as Int).contains(&idx) {
                    continue;
                }
                let target_player = self.player_index_for_team(def_team);
                if self.team_relationship_to_player(team_id, target_player) != Relationship::Allies
                {
                    shrouding_mask |= 1u16 << (idx as u32);
                }
            }
            let player_count = self.partition_player_count();
            self.world.partition.do_shroud_cover(
                pos.x,
                pos.y,
                shroud_range,
                shrouding_mask,
                player_count,
            );
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.partition_last_shroud.center = pos;
                obj.partition_last_shroud.for_whom = shrouding_mask;
                obj.partition_last_shroud.how_far = shroud_range;
            }
        }
    }

    /// `Object::unshroud`.
    pub(super) fn object_unshroud(&mut self, owner: ObjectSlot) {
        let Some(last) = self
            .world
            .objects
            .get(owner)
            .map(|o| o.partition_last_shroud.clone())
        else {
            return;
        };
        if last.is_invalid() {
            return;
        }
        let player_count = self.partition_player_count();
        self.world.partition.undo_shroud_cover(
            last.center.x,
            last.center.y,
            last.how_far,
            last.for_whom,
            player_count,
        );
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.partition_last_shroud.reset();
        }
    }

    /// `Object::handleShroud`.
    pub(super) fn handle_shroud(&mut self, owner: ObjectSlot) {
        self.object_unlook(owner);
        self.object_unshroud(owner);
        self.object_shroud(owner);
        self.object_look(owner);
    }

    /// `PartitionManager::revealMapForPlayerPermanently`.
    pub fn reveal_map_for_player_permanently(&mut self, team_id: TeamId) {
        let idx = self.player_index_for_team(team_id);
        if (0..MAX_PLAYER_COUNT as Int).contains(&idx) {
            self.world
                .partition
                .reveal_map_for_player_permanently(idx as usize);
        }
    }

    /// `PartitionManager::undoRevealMapForPlayerPermanently`.
    pub fn undo_reveal_map_for_player_permanently(&mut self, team_id: TeamId) {
        let idx = self.player_index_for_team(team_id);
        if (0..MAX_PLAYER_COUNT as Int).contains(&idx) {
            let players = self.partition_player_count();
            self.world
                .partition
                .undo_reveal_map_for_player_permanently(idx as usize, players);
        }
    }

    /// `PartitionManager::shroudMapForPlayer`.
    pub fn shroud_map_for_player(&mut self, team_id: TeamId) {
        let idx = self.player_index_for_team(team_id);
        if (0..MAX_PLAYER_COUNT as Int).contains(&idx) {
            let players = self.partition_player_count();
            self.world
                .partition
                .shroud_map_for_player(idx as usize, players);
        }
    }
}

/// The `SimView` queries about shroud, vision and spy vision.
pub trait ShroudView {
    /// `owner->getShroudedStatus(player_index) == OBJECTSHROUD_CLEAR`.
    fn object_is_clear_of_shroud(&self, owner: ObjectSlot, player_index: Int) -> Bool;
    fn object_vision_range(&self, owner: ObjectSlot) -> Real;
    fn object_shroud_clearing_range(&self, owner: ObjectSlot) -> Real;
    fn object_shroud_range(&self, owner: ObjectSlot) -> Real;
    /// `owner->getShroudedStatus(player_index)`, as far as `ActionManager` tells
    /// the values apart.
    fn object_shroud_status(&self, owner: ObjectSlot, player_index: Int) -> ObjectShroud;
    /// `Object::isLogicallyVisible`, for the local player.
    fn object_is_logically_visible(&self, owner: ObjectSlot) -> Bool;
}

/// The `SimApi` calls about shroud, vision and spy vision.
pub trait ShroudApi {
    /// `PartitionManager::doShroudReveal` followed at once by `undoShroudReveal`.
    fn temporary_shroud_reveal(&mut self, pos: &Coord3D, radius: Real, mask: UnsignedShort);
    fn set_vision_range(&mut self, owner: ObjectSlot, range: Real);
    fn set_shroud_clearing_range(&mut self, owner: ObjectSlot, range: Real);
    fn set_shroud_range(&mut self, owner: ObjectSlot, range: Real);
    fn set_vision_spied(&mut self, owner: ObjectSlot, setting: Bool, by_whom: Int);
    fn handle_partition_cell_maintenance(&mut self, owner: ObjectSlot);
    fn set_enemy_units_vision_spied(
        &mut self,
        actor_team: TeamId,
        setting: Bool,
        which_units: &KindOfMaskType,
    );
    fn activate_spy_vision(&mut self, owner: ObjectSlot, duration: UnsignedInt);
    fn disable_internet_center_spy_vision(&mut self, victim: ObjectSlot, until_frame: UnsignedInt);
    fn reveal_map_for_player(&mut self, team_id: TeamId);
}

impl ShroudView for SimContext {
    fn object_is_clear_of_shroud(&self, owner: ObjectSlot, player_index: Int) -> Bool {
        if self.object_is_kind_of(owner, KindOfType::AlwaysVisible) != FALSE {
            return TRUE;
        }
        let Some(id) = self.world.objects.get(owner).map(|o| o.id) else {
            return FALSE;
        };
        let partition = &self.world.partition;
        // No `PartitionData`.
        if !partition.is_registered(id) {
            return TRUE;
        }
        let cells = partition.object_cells(id);
        let clear = |&cell: &usize| {
            partition
                .shroud_cell(cell)
                .is_some_and(|c| c.status(player_index as usize) == CellShroudStatus::Clear)
        };
        Bool::from(
            partition.updated_since_last_reset() && !cells.is_empty() && cells.iter().all(clear),
        )
    }
    fn object_vision_range(&self, owner: ObjectSlot) -> Real {
        self.world
            .objects
            .get(owner)
            .map_or(0.0, |o| o.vision_range)
    }
    fn object_shroud_clearing_range(&self, owner: ObjectSlot) -> Real {
        let Some(obj) = self.world.objects.get(owner) else {
            return 0.0;
        };
        if obj
            .status
            .test(ObjectStatusType::UnderConstruction.as_i32())
            != FALSE
        {
            obj.geometry.get_bounding_circle_radius()
        } else {
            obj.shroud_clearing_range
        }
    }
    fn object_shroud_range(&self, owner: ObjectSlot) -> Real {
        self.world
            .objects
            .get(owner)
            .map_or(0.0, |o| o.shroud_range)
    }
    fn object_shroud_status(
        &self,
        owner: ObjectSlot,
        player_index: Int,
    ) -> ObjectShroud {
        if self.object_is_kind_of(owner, KindOfType::AlwaysVisible) != FALSE {
            return ObjectShroud::Clear;
        }
        let Some(obj) = self.world.objects.get(owner) else {
            return ObjectShroud::Clear;
        };
        let partition = &self.world.partition;
        // Before the first update the status is invalid, which sorts below fogged.
        if !partition.is_registered(obj.id) || !partition.updated_since_last_reset() {
            return ObjectShroud::Clear;
        }
        let statuses: Vec<_> = partition
            .object_cells(obj.id)
            .iter()
            .filter_map(|&cell| partition.shroud_cell(cell))
            .map(|c| c.status(player_index as usize))
            .collect();
        if let Some(status) = ObjectShroud::from_cells(&statuses) {
            return status;
        }
        // Fogged cells: only a structure stays in sight under fog. A mine of
        // someone not neutral does not. The reference also asks that the player
        // has seen it, which is taken for granted here.
        let owner_player = self.player_index_for_team(obj.team_id);
        let neutral = owner_player != player_index
            && self
                .world
                .player_relation(player_index, owner_player)
                .unwrap_or(Relationship::Neutral)
                == Relationship::Neutral;
        if self.object_is_kind_of(owner, KindOfType::Immobile) == FALSE
            || (!neutral && self.object_is_kind_of(owner, KindOfType::Mine) != FALSE)
        {
            ObjectShroud::Shrouded
        } else {
            ObjectShroud::Fogged
        }
    }
    fn object_is_logically_visible(&self, owner: ObjectSlot) -> Bool {
        // `getOuterObject`.
        let mut outer = owner;
        while let Some(container) = container_of(self, outer) {
            outer = container;
        }
        if self.object_is_kind_of(outer, KindOfType::Disguiser) != FALSE {
            return TRUE;
        }
        let Some(obj) = self.world.objects.get(outer) else {
            return TRUE;
        };
        if obj.status.test(ObjectStatusType::Stealthed.as_i32()) == FALSE
            || obj.status.test(ObjectStatusType::Detected.as_i32()) != FALSE
        {
            return TRUE;
        }
        let local = self.world.local_player_index;
        let owner_player = self.player_index_for_team(obj.team_id);
        let relationship = if owner_player == local {
            Relationship::Allies
        } else {
            self.world
                .player_relation(local, owner_player)
                .unwrap_or(Relationship::Neutral)
        };
        let active = self
            .world
            .player_default_teams
            .get(&local)
            .is_none_or(|&team| self.player_is_active(team) != FALSE);
        Bool::from(!active || relationship == Relationship::Allies)
    }
}

impl ShroudApi for SimContext {
    fn temporary_shroud_reveal(
        &mut self,
        pos: &Coord3D,
        radius: Real,
        mask: UnsignedShort,
    ) {
        let count = self.partition_player_count();
        let partition = &mut self.world.partition;
        partition.do_shroud_reveal(pos.x, pos.y, radius, mask, count);
        partition.undo_shroud_reveal(pos.x, pos.y, radius, mask, count);
    }
    fn set_vision_range(&mut self, owner: ObjectSlot, range: Real) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.vision_range = range;
        }
    }
    fn set_shroud_clearing_range(&mut self, owner: ObjectSlot, range: Real) {
        let Some(pos) = self.world.objects.get_mut(owner).and_then(|obj| {
            if range == obj.shroud_clearing_range {
                None
            } else {
                obj.shroud_clearing_range = range;
                Some(*obj.thing.get_position())
            }
        }) else {
            return;
        };
        if pos.x != 0.0 || pos.y != 0.0 || pos.z != 0.0 {
            self.handle_partition_cell_maintenance(owner);
        }
    }
    fn set_shroud_range(&mut self, owner: ObjectSlot, range: Real) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.shroud_range = range;
        }
    }
    fn set_vision_spied(&mut self, owner: ObjectSlot, setting: Bool, by_whom: Int) {
        if !(0..MAX_PLAYER_COUNT as Int).contains(&by_whom) {
            return;
        }
        let idx = by_whom as usize;
        let need_refresh = {
            let Some(obj) = self.world.objects.get_mut(owner) else {
                return;
            };
            let refresh = if setting != FALSE {
                obj.vision_spied_by[idx] = obj.vision_spied_by[idx].wrapping_add(1);
                obj.vision_spied_by[idx] == 1
            } else {
                obj.vision_spied_by[idx] = obj.vision_spied_by[idx].wrapping_sub(1);
                obj.vision_spied_by[idx] == 0
            };
            if refresh {
                let mut working_mask: PlayerMaskType = 0;
                for (i, &count) in obj.vision_spied_by.iter().enumerate() {
                    if count > 0 {
                        working_mask |= 1u16 << (i as u32);
                    }
                }
                obj.vision_spied_mask = working_mask;
            }
            refresh
        };
        if need_refresh {
            self.handle_partition_cell_maintenance(owner);
        }
    }
    fn handle_partition_cell_maintenance(&mut self, owner: ObjectSlot) {
        self.handle_shroud(owner);
    }
    fn set_enemy_units_vision_spied(
        &mut self,
        actor_team: TeamId,
        setting: Bool,
        which_units: &KindOfMaskType,
    ) {
        if actor_team == TeamId::INVALID {
            return;
        }
        let actor_player_idx = self.player_index_for_team(actor_team);
        let actor_def_team = self.player_default_team(actor_team);
        let players: Vec<Int> = self.world.player_default_teams.keys().copied().collect();
        for target_idx in players {
            if self.team_relationship_to_player(actor_def_team, target_idx) == Relationship::Enemies
            {
                for slot in self.player_object_slots(target_idx) {
                    if self.world.objects.get(slot).is_some_and(|o| {
                        o.thing
                            .template_override()
                            .get_final(&self.rules.thing_factory)
                            .is_some_and(|t| t.is_any_kind_of(which_units) != FALSE)
                    }) {
                        self.set_vision_spied(slot, setting, actor_player_idx);
                    }
                }
            }
        }
    }
    fn activate_spy_vision(&mut self, owner: ObjectSlot, duration: UnsignedInt) {
        let Some(sv_key) = self.rules.name_keys.lookup_key("SpyVisionUpdate") else {
            return;
        };
        let slot = self.world.objects.get(owner).and_then(|obj| {
            obj.behaviors.iter().find_map(|&(ms, mask)| {
                if !mask.contains(FacetMask::UPDATE) {
                    return None;
                }
                let name_key = self.world.modules.payload(ms).map(|m| m.module_name_key());
                (name_key == Some(sv_key)).then_some(ms)
            })
        });
        if let Some(ms) = slot {
            let _ = self.dispatch_hook(Some("activateSpyVision"), ms, |m, sim, ctx| {
                if let Some(sv) = m
                    .as_any_mut()
                    .and_then(|a| a.downcast_mut::<SpyVisionUpdate>())
                {
                    sv.activate_spy_vision(sim, ctx, duration);
                }
            });
        }
    }
    fn disable_internet_center_spy_vision(
        &mut self,
        victim: ObjectSlot,
        until_frame: UnsignedInt,
    ) {
        let Some(victim_team) = self.world.objects.get(victim).map(|o| o.team_id) else {
            return;
        };
        if victim_team == TeamId::INVALID {
            return;
        }
        let victim_player_idx = self.player_index_for_team(victim_team);
        for slot in self.player_object_slots(victim_player_idx) {
            if self.object_is_kind_of(slot, KindOfType::FsInternetCenter) == FALSE {
                continue;
            }
            let beh_slots: Vec<ModuleSlot> =
                self.world.objects.get(slot).map_or_else(Vec::new, |o| {
                    o.behaviors.iter().map(|&(ms, _)| ms).collect()
                });
            for ms in beh_slots {
                if self.world.modules.is_alive(ms)
                    && self
                        .world
                        .modules
                        .payload(ms)
                        .and_then(|m| m.as_any())
                        .is_some_and(|a| a.is::<SpyVisionUpdate>())
                {
                    let _ = self.dispatch_hook(Some("setDisabledUntilFrame"), ms, |m, sim, ctx| {
                        if let Some(sv) = m
                            .as_any_mut()
                            .and_then(|a| a.downcast_mut::<SpyVisionUpdate>())
                        {
                            sv.set_disabled_until_frame(sim, ctx, until_frame);
                        }
                    });
                }
            }
        }
    }
    fn reveal_map_for_player(&mut self, team_id: TeamId) {
        let idx = self.player_index_for_team(team_id);
        if (0..MAX_PLAYER_COUNT as Int).contains(&idx) {
            self.world.partition.reveal_map_for_player(idx as usize);
        }
    }
}
