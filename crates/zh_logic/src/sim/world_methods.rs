//! Inherent methods of `SimWorld`.
//!
//! Moved out of `sim/mod.rs` without change.

use super::{SimWorld, DEFAULT_PARTITION_CELL_SIZE};
use crate::arena::{
    FacetMask, ModuleArena, ModuleDataId, ModuleMeta, ModuleSlot, ObjectArena, ObjectSlot,
};
use crate::modules::BehaviorModule;
use crate::object::weapon_effects::WeaponStoreState;
use crate::player::player_list::PlayerList;
use crate::scheduler::{SleepyUpdateHeap, SleepyUpdatePhase};
use crate::spatial::cave_system::CaveSystem;
use crate::spatial::partition_grid::PartitionGrid;
use std::collections::{BTreeMap, BTreeSet};
use zh_common::math::{Coord3D, Region3D};
use zh_common::random_value::PrngState;
use zh_common::types::{NameKeyType, ObjectId, TeamId, FALSE, TRUE};

impl SimWorld {
    pub fn new() -> Self {
        Self {
            frame: 1,
            rng: PrngState::new(),
            objects: ObjectArena::new(),
            modules: ModuleArena::new(),
            sleepy_updates: SleepyUpdateHeap::new(),
            objects_to_destroy: Vec::new(),
            next_object_id: 1,
            counter_after_loaded_object: None,
            ai_groups: Default::default(),
            players: PlayerList::default(),
            team_players: BTreeMap::new(),
            team_overrides: BTreeMap::new(),
            team_members: BTreeMap::new(),
            team_waypoints: BTreeMap::new(),
            player_team_prototypes: BTreeMap::new(),
            kills_scored: Vec::new(),
            upgrades_recorded: Vec::new(),
            spawned_ocls: Vec::new(),
            delivered_payloads: Vec::new(),
            transferred_object_names: Vec::new(),
            damage_watch: None,
            triggered_fx_lists: Vec::new(),
            scorches: Vec::new(),
            triggered_damage_fx: Vec::new(),
            team_is_neutral: BTreeMap::new(),
            team_attitudes: BTreeMap::new(),
            team_attack_priorities: BTreeMap::new(),
            ai_players: BTreeMap::new(),
            special_power_uses_delay: TRUE,
            attack_priorities: Vec::new(),
            script_topple_directions: BTreeMap::new(),
            bone_fx_stops: Vec::new(),
            floating_money_texts: Vec::new(),
            auto_deposit_boost_upgrade: None,
            car_bombed_objects: Vec::new(),
            hijacked_objects: Vec::new(),
            dam_break_events: Vec::new(),
            rebuild_hole_events: Vec::new(),
            special_power_triggered_events: Vec::new(),
            special_power_completed_events: Vec::new(),
            public_timer_events: Vec::new(),
            weapon_fires: Vec::new(),
            crate_spawns: Vec::new(),
            special_ability_events: Vec::new(),
            cleanup_area_events: Vec::new(),
            baikonur_launch_events: Vec::new(),
            stealth_granted: BTreeSet::new(),
            player_inactive: BTreeSet::new(),
            demoralized_events: Vec::new(),
            supply_dropzone_resets: Vec::new(),
            neutral_team_id: TeamId(0),
            tunnel_trackers: BTreeMap::new(),
            cave_system: CaveSystem::new(),
            bridge_passable: BTreeMap::new(),
            mine_detonations: Vec::new(),
            projectile_launches: Vec::new(),
            countermeasure_reports: Vec::new(),
            parking_reservations: BTreeMap::new(),
            passenger_orders: Vec::new(),
            slow_death_scale: 1.0,
            hulk_max_lifetime_override: -1,
            rank_level_limit: 1000,
            single_player_game: FALSE,
            objects_should_receive_difficulty_bonus: TRUE,
            team_sightings: BTreeMap::new(),
            deselected_objects: Vec::new(),
            sell_list: Vec::new(),
            player_squads: BTreeMap::new(),
            stealth_detected_events: Vec::new(),
            pathfinder: None,
            pathfind_walls: BTreeSet::new(),
            projectile_detonations: Vec::new(),
            weapon_templates_stubbed: false,
            weapon_store_state: WeaponStoreState::default(),
            slaved_die_notifications: Vec::new(),
            ai_exit_orders: Vec::new(),
            ai_commands: Vec::new(),
            draw_icon_ui: TRUE,
            selected_objects: Vec::new(),
            attack_abilities: BTreeMap::new(),
            exit_path_orders: Vec::new(),
            pending_jet_exit: None,
            pristine_bones: BTreeMap::new(),
            attach_bone_offsets: Default::default(),
            pathfind_map_objects: BTreeSet::new(),
            pathfind_goals: BTreeMap::new(),
            blocked_pathfind_cells: BTreeMap::new(),
            valid_movement_terrain_override: None,
            map_extent_hi: Coord3D::new(1000.0, 1000.0, 100.0),
            radar: crate::player::radar::Radar::new(),
            partition: PartitionGrid::new(
                DEFAULT_PARTITION_CELL_SIZE,
                Region3D {
                    lo: Coord3D::new(0.0, 0.0, 0.0),
                    hi: Coord3D::new(1000.0, 1000.0, 100.0),
                },
            ),
            local_player_index: 0,
            pending_retaliation_mode: None,
            player_default_teams: BTreeMap::new(),
            victory_conditions: Default::default(),
            team_common_targets: BTreeMap::new(),
            team_guard_targets: BTreeMap::new(),
            action_permissions: None,
            control_bar_overrides: BTreeMap::new(),
            skill_points_awarded: BTreeMap::new(),
            buildable_overrides: BTreeMap::new(),
            superweapon_restriction: 0,
            global_difficulty: 1,
            scoring_enabled: TRUE,
            completed_upgrades: Vec::new(),
            object_count_changed_frame: 0,
            trigger_areas_changed_frame: 0,
            exact_load: false,
            units_produced: Vec::new(),
            pending_team_member_moves: Vec::new(),
            pending_team_activations: Vec::new(),
            detached_team_members: Vec::new(),
            teams_entered_exited: Vec::new(),
            drawable_captions: BTreeMap::new(),
            hidden_beacons: BTreeSet::new(),
            beacon_events: Vec::new(),
            radar_feedback: Vec::new(),
            pending_structures_produced: Vec::new(),
            pending_team_actions: Vec::new(),
            refused_dispatches: BTreeMap::new(),
            dispatch_stack: Vec::new(),
        }
    }

    pub fn allocate_object_id(&mut self) -> ObjectId {
        let id = ObjectId(self.next_object_id);
        self.next_object_id = self.next_object_id.wrapping_add(1);
        if self.next_object_id <= 0 {
            self.next_object_id = 1;
        }
        if let Some(next) = self.counter_after_loaded_object.take() {
            self.next_object_id = next;
        }
        id
    }

    /// Allocates `module` into [`Self::modules`], links it to `obj_slot`, and pushes any
    /// `UPDATE` facet into [`Self::sleepy_updates`] if the object is linked in the world list.
    pub fn attach_module(
        &mut self,
        obj_slot: ObjectSlot,
        tag_key: NameKeyType,
        data_id: ModuleDataId,
        facet_mask: FacetMask,
        phase: SleepyUpdatePhase,
        module: Box<dyn BehaviorModule>,
    ) -> ModuleSlot {
        let initial_sidecar = module.sync_sidecar();
        let passes_weapon_bonus = module
            .as_contain()
            .map_or(FALSE, |c| c.is_weapon_bonus_passed_to_passengers());
        let owner_id = self.objects.id_of(obj_slot).unwrap_or(ObjectId::INVALID);
        let mut meta = ModuleMeta::new(obj_slot, owner_id, tag_key, data_id, facet_mask, phase);
        meta.sidecar = initial_sidecar;
        let mod_slot = self.modules.allocate(meta, module);

        if let Some(obj) = self.objects.get_mut(obj_slot) {
            obj.behaviors.push((mod_slot, facet_mask));
            if facet_mask.contains(FacetMask::BODY) && obj.body_slot.is_none() {
                obj.body_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::CONTAIN) && obj.contain_slot.is_none() {
                obj.contain_slot = Some(mod_slot);
                obj.contain_passes_weapon_bonus = passes_weapon_bonus;
            }
            if facet_mask.contains(FacetMask::STEALTH_UPDATE) && obj.stealth_slot.is_none() {
                obj.stealth_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::AI_UPDATE) && obj.ai_slot.is_none() {
                obj.ai_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::PHYSICS_UPDATE) && obj.physics_slot.is_none() {
                obj.physics_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::BRIDGE_BEHAVIOR) && obj.bridge_slot.is_none() {
                obj.bridge_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::BRIDGE_TOWER) && obj.bridge_tower_slot.is_none() {
                obj.bridge_tower_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::BRIDGE_SCAFFOLD) && obj.bridge_scaffold_slot.is_none()
            {
                obj.bridge_scaffold_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::PARKING_PLACE) && obj.parking_slot.is_none() {
                obj.parking_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::SPAWN_BEHAVIOR) && obj.spawn_slot.is_none() {
                obj.spawn_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::PROJECTILE_UPDATE) && obj.projectile_slot.is_none() {
                obj.projectile_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::COUNTERMEASURES) && obj.countermeasures_slot.is_none()
            {
                obj.countermeasures_slot = Some(mod_slot);
            }
            // `getObjectExitInterface` asks the update modules first; a container's exit
            // is reached through `contain_slot` when there is none.
            if facet_mask.contains(FacetMask::EXIT_INTERFACE)
                && !facet_mask.contains(FacetMask::CONTAIN)
                && obj.exit_slot.is_none()
            {
                obj.exit_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::REBUILD_HOLE) && obj.rebuild_hole_slot.is_none() {
                obj.rebuild_hole_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::OVERCHARGE) && obj.overcharge_slot.is_none() {
                obj.overcharge_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::LAND_MINE) && obj.land_mine_slot.is_none() {
                obj.land_mine_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::CAVE_INTERFACE) && obj.cave_slot.is_none() {
                obj.cave_slot = Some(mod_slot);
            }
            if facet_mask.contains(FacetMask::SLAVED_UPDATE) && obj.slaved_slot.is_none() {
                obj.slaved_slot = Some(mod_slot);
            }
        }

        if facet_mask.contains(FacetMask::UPDATE) && self.objects.is_in_world_list(obj_slot) {
            self.sleepy_updates
                .register_update_module(&mut self.modules, mod_slot, self.frame);
        }

        mod_slot
    }

    /// Enqueues `(slot, generation)` for Step 15a destruction (`GameLogic::m_objectsToDestroy`).
    pub fn enqueue_destroy(&mut self, slot: ObjectSlot) {
        if let Some(gen_id) = self.objects.generation(slot) {
            if !self
                .objects_to_destroy
                .iter()
                .any(|&(s, g)| s == slot && g == gen_id)
            {
                self.objects_to_destroy.push((slot, gen_id));
            }
        }
    }

    /// Prepends `slot` to `team`'s member list (`Team::prependTo_TeamMemberList`).
    pub fn team_member_prepend(&mut self, team: TeamId, slot: ObjectSlot) {
        let list = self.team_members.entry(team).or_default();
        list.retain(|&s| s != slot);
        list.insert(0, slot);
    }

    /// Removes `slot` from `team`'s member list (`Team::removeFrom_TeamMemberList`).
    pub fn team_member_remove(&mut self, team: TeamId, slot: ObjectSlot) {
        if let Some(list) = self.team_members.get_mut(&team) {
            list.retain(|&s| s != slot);
        }
    }
}
