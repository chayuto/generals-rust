//! Inherent methods of `ObjectRecord`.
//!
//! Moved out of `sim/mod.rs` without change.

use super::{
    all_weapon_fire_flags, ObjectRecord, CONSTRUCTION_COMPLETE, PRIVATE_STATUS_EFFECTIVELY_DEAD,
    PRIVATE_STATUS_UNDETECTED_DEFECTOR,
};
use crate::arena::ThingTemplateId;
use crate::combat::damage::PlayerMaskType;
use crate::combat::locomotor_set::LocomotorSetType;
use crate::economy::MAX_PLAYER_COUNT;
use crate::gamelogic::global_data::WeaponBonusConditionType;
use crate::modules::{AttitudeType, CommandSourceType};
use crate::object::experience_tracker::ExperienceTrackerState;
use crate::object::thing::Thing;
use crate::object::weapon_set::{
    WeaponSet, WeaponSetConditionType, WeaponSlotType, WEAPONSLOT_COUNT,
};
use crate::pathfinder::pathfind_constants::PathfindLayerEnum;
use crate::rules::combat_types::{ArmorSetFlags, WeaponSetFlags};
use crate::rules::disabled_types::{DisabledMaskType, DisabledType, DISABLED_COUNT};
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::rules::object_status_types::{ObjectStatusMaskType, ObjectStatusType};
use crate::rules::upgrade::UpgradeMaskType;
use crate::spatial::partition_shroud::SightingInfo;
use std::collections::BTreeSet;
use zh_common::math::geometry::GeometryInfo;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, ObjectId, TeamId, UnsignedInt, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

impl ObjectRecord {
    pub fn new(
        id: ObjectId,
        template_id: ThingTemplateId,
        team_id: TeamId,
        geometry: GeometryInfo,
    ) -> Self {
        Self {
            id,
            thing: Thing::new(template_id),
            team_id,
            status: ObjectStatusMaskType::new(),
            private_status: 0,
            script_status: 0,
            trigger_state: Default::default(),
            selectable: None,
            safe_occlusion_frame: 0,
            geometry,
            disabled_mask: DisabledMaskType::new(),
            disabled_till_frame: [0; DISABLED_COUNT],
            upgrades_completed: UpgradeMaskType::new(),
            model_condition: ModelConditionFlags::new(),
            special_model_condition_until: 0,
            weapon_bonus_condition: 0,
            is_receiving_difficulty_bonus: FALSE,
            indicator_color: 0,
            single_use_command_used: FALSE,
            original_team_name: None,
            experience_tracker: ExperienceTrackerState::default(),
            weapon_set: WeaponSet::new(),
            weapon_barrel_count: [0; WEAPONSLOT_COUNT],
            armor_set_flags: ArmorSetFlags::new(),
            layer: PathfindLayerEnum::Ground,
            destination_layer: PathfindLayerEnum::Invalid,
            contained_by: None,
            contained_by_frame: 0,
            ai_group: None,
            formation_id: crate::ai::ai_group::NO_FORMATION_ID,
            formation_offset: zh_common::math::Coord2D::default(),
            ai_last_command_source: CommandSourceType::FromAi,
            producer_id: ObjectId::INVALID,
            builder_id: ObjectId::INVALID,
            sole_healing_benefactor_id: ObjectId::INVALID,
            sole_healing_benefactor_expiration_frame: 0,
            last_weapon_condition: [WeaponSetConditionType::Invalid; WEAPONSLOT_COUNT],
            behaviors: Vec::new(),
            body_slot: None,
            contain_slot: None,
            contain_passes_weapon_bonus: FALSE,
            stealth_slot: None,
            ai_slot: None,
            physics_slot: None,
            bridge_slot: None,
            bridge_tower_slot: None,
            bridge_scaffold_slot: None,
            parking_slot: None,
            spawn_slot: None,
            projectile_slot: None,
            countermeasures_slot: None,
            exit_slot: None,
            rebuild_hole_slot: None,
            overcharge_slot: None,
            land_mine_slot: None,
            cave_slot: None,
            slaved_slot: None,
            smc_helper_slot: None,
            status_damage_helper_slot: None,
            subdual_damage_helper_slot: None,
            repulsor_helper_slot: None,
            defection_helper_slot: None,
            weapon_status_helper_slot: None,
            firing_tracker_slot: None,
            temp_weapon_bonus_helper_slot: None,
            command_set_override: String::new(),
            weapon_set_flags: WeaponSetFlags::new(),
            cur_locomotor_set: LocomotorSetType::Normal,
            partition_last_look: SightingInfo::default(),
            partition_reveal_all_last_look: SightingInfo::default(),
            partition_last_shroud: SightingInfo::default(),
            vision_spied_by: [0; MAX_PLAYER_COUNT],
            vision_spied_mask: 0,
            vision_range: 0.0,
            shroud_clearing_range: 0.0,
            shroud_range: 0.0,
            passengers_allowed_to_fire: FALSE,
            sub_objects_shown: BTreeSet::new(),
            sub_objects_hidden: BTreeSet::new(),
            ai_goal_object: None,
            ai_dead: FALSE,
            ai_enter_target: None,
            physics: None,
            railroad: None,
            ai_attitude: AttitudeType::Normal,
            ai_free_to_exit: TRUE,
            ai_current_victim: None,
            ai_current_victim_pos: None,
            ai_has_locomotor: FALSE,
            loco_max_lift: 1e10,
            loco_max_turn_rate: 1e10,
            loco_max_braking: 1e10,
            loco_ultra_accurate: FALSE,
            loco_close_enough_dist: 1.0,
            loco_close_enough_dist_3d: FALSE,
            ai_locomotor_set: None,
            ai_locomotor: None,
            ai_state_machine_ready: FALSE,
            health_box_offset: Coord3D::default(),
            construction_percent: CONSTRUCTION_COMPLETE,
            body_last_damage_type: None,
        }
    }

    #[inline]
    pub fn is_destroyed(&self) -> bool {
        self.status.test(ObjectStatusType::Destroyed.as_i32()) != FALSE
    }

    #[inline]
    pub fn is_effectively_dead(&self) -> Bool {
        if (self.private_status & PRIVATE_STATUS_EFFECTIVELY_DEAD) != 0 {
            TRUE
        } else {
            FALSE
        }
    }

    #[inline]
    pub fn set_effectively_dead(&mut self, dead: Bool) {
        if dead != FALSE {
            self.private_status |= PRIVATE_STATUS_EFFECTIVELY_DEAD;
        } else {
            self.private_status &= !PRIVATE_STATUS_EFFECTIVELY_DEAD;
        }
    }

    #[inline]
    pub fn is_undetected_defector(&self) -> Bool {
        if (self.private_status & PRIVATE_STATUS_UNDETECTED_DEFECTOR) != 0 {
            TRUE
        } else {
            FALSE
        }
    }

    /// Serializes the vision, shroud, and sighting fields of `Object::xfer`
    /// (`Object.cpp:4228-4257`) in exact wire order.
    pub fn xfer_vision_and_shroud(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer.xfer_snapshot(&mut self.partition_last_look)?;
        xfer.xfer_snapshot(&mut self.partition_reveal_all_last_look)?;
        xfer.xfer_snapshot(&mut self.partition_last_shroud)?;

        let mut spied_bytes = [0u8; 4 * MAX_PLAYER_COUNT];
        for (val, chunk) in self
            .vision_spied_by
            .iter()
            .zip(spied_bytes.chunks_exact_mut(4))
        {
            chunk.copy_from_slice(&val.to_le_bytes());
        }
        xfer.xfer_user(&mut spied_bytes)?;
        for (val, chunk) in self
            .vision_spied_by
            .iter_mut()
            .zip(spied_bytes.chunks_exact(4))
        {
            *val = Int::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }

        let mut mask_bytes = self.vision_spied_mask.to_le_bytes();
        xfer.xfer_user(&mut mask_bytes)?;
        self.vision_spied_mask = PlayerMaskType::from_le_bytes(mask_bytes);

        xfer.xfer_real(&mut self.vision_range)?;
        xfer.xfer_real(&mut self.shroud_clearing_range)?;
        xfer.xfer_real(&mut self.shroud_range)
    }

    #[inline]
    pub fn set_undetected_defector(&mut self, status: Bool) {
        if status != FALSE {
            self.private_status |= PRIVATE_STATUS_UNDETECTED_DEFECTOR;
        } else {
            self.private_status &= !PRIVATE_STATUS_UNDETECTED_DEFECTOR;
        }
    }

    #[inline]
    pub fn is_disabled(&self) -> Bool {
        if self.disabled_mask.any() != FALSE {
            TRUE
        } else {
            FALSE
        }
    }

    #[inline]
    pub fn is_disabled_by_type(&self, dt: DisabledType) -> Bool {
        self.disabled_mask.test(dt.as_i32())
    }

    #[inline]
    pub fn set_model_condition_state(&mut self, flag: ModelConditionFlagType) {
        if flag != ModelConditionFlagType::Invalid {
            self.model_condition.set(flag.as_i32(), 1);
        }
    }

    #[inline]
    pub fn clear_model_condition_state(&mut self, flag: ModelConditionFlagType) {
        if flag != ModelConditionFlagType::Invalid {
            self.model_condition.set(flag.as_i32(), 0);
        }
    }

    #[inline]
    pub fn clear_and_set_model_condition_flags(
        &mut self,
        clear: &ModelConditionFlags,
        set: &ModelConditionFlags,
    ) {
        self.model_condition.clear_and_set(clear, set);
    }

    #[inline]
    pub fn clear_special_model_condition_states(&mut self) {
        self.model_condition
            .set(ModelConditionFlagType::SpecialCheering.as_i32(), 0);
        self.special_model_condition_until = 0;
    }

    #[inline]
    pub fn set_weapon_bonus_condition(&mut self, cond: WeaponBonusConditionType) {
        let idx = cond.as_i32();
        if (0..32).contains(&idx) {
            self.weapon_bonus_condition |= 1u32 << idx;
        }
    }

    #[inline]
    pub fn clear_weapon_bonus_condition(&mut self, cond: WeaponBonusConditionType) {
        let idx = cond.as_i32();
        if (0..32).contains(&idx) {
            self.weapon_bonus_condition &= !(1u32 << idx);
        }
    }

    /// Updates [`Self::model_condition`] for active weapon firing/reloading/preattack status
    /// (`Object::adjustModelConditionForWeaponStatus`, `Object.cpp:4883-4962`).
    pub fn adjust_model_condition_for_weapon_status(&mut self, now: UnsignedInt) {
        let is_attacking = self.status.test(ObjectStatusType::IsAttacking.as_i32()) != FALSE;
        let is_aiming = self.status.test(ObjectStatusType::IsAimingWeapon.as_i32()) != FALSE;
        let is_firing = self.status.test(ObjectStatusType::IsFiringWeapon.as_i32()) != FALSE;
        let cur_slot = self.weapon_set.get_cur_weapon_slot();

        for i in 0..WEAPONSLOT_COUNT {
            let slot = WeaponSlotType::from_i32(i as Int).unwrap_or(WeaponSlotType::Primary);
            let Some(w) = self.weapon_set.get_weapon_in_weapon_slot_mut(slot) else {
                self.last_weapon_condition[i] = WeaponSetConditionType::None;
                continue;
            };
            // The drawable's clip display asks every weapon its remaining ammo,
            // so each one's status is brought up to date and stored.
            let current_status = w.get_status(now);

            let condition_to_set = if slot != cur_slot {
                WeaponSetConditionType::None
            } else if w.last_fire_frame == now {
                WeaponSetConditionType::Firing
            } else if !is_attacking {
                WeaponSetConditionType::None
            } else {
                let status = current_status;
                let base = match status {
                    crate::rules::combat_types::WeaponStatus::ReadyToFire
                    | crate::rules::combat_types::WeaponStatus::OutOfAmmo
                    | crate::rules::combat_types::WeaponStatus::Count => {
                        WeaponSetConditionType::None
                    }
                    crate::rules::combat_types::WeaponStatus::BetweenFiringShots => {
                        WeaponSetConditionType::Between
                    }
                    crate::rules::combat_types::WeaponStatus::ReloadingClip => {
                        WeaponSetConditionType::Reloading
                    }
                    crate::rules::combat_types::WeaponStatus::PreAttack => {
                        WeaponSetConditionType::Preattack
                    }
                };
                if matches!(
                    status,
                    crate::rules::combat_types::WeaponStatus::ReadyToFire
                ) && base == WeaponSetConditionType::None
                    && (is_aiming || is_firing)
                {
                    WeaponSetConditionType::Between
                } else {
                    base
                }
            };

            if condition_to_set != WeaponSetConditionType::Invalid
                && condition_to_set != self.last_weapon_condition[i]
            {
                self.last_weapon_condition[i] = condition_to_set;
                let clr = all_weapon_fire_flags(slot);
                let set = WeaponSet::get_model_condition_for_weapon_slot(slot, condition_to_set);
                self.model_condition.clear_and_set(&clr, &set);
            }
        }
    }
}
