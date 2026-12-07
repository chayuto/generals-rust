//! `PKT-313`: `CleanupHazardUpdateModuleData` and `CleanupHazardUpdate`
//! (`CleanupHazardUpdate.h`, `CleanupHazardUpdate.cpp`).
//!
//! Packet: `packets/phase5/PKT-313_CleanupHazardUpdate.md`.
//! Golden test: `crates/zh_logic/tests/updates/golden_cleanup_hazard_update.rs`.
//!
//! `m_weaponTemplate` is not saved. Without a weapon in the configured slot the C++
//! dereferences null once it has a target; this port never reports such a target in range.

use std::any::Any;

use crate::arena::{ModuleContext, ObjectSlot};
use crate::gamelogic::global_data::WeaponBonus;
use crate::modules::behavior::behavior_module::{xfer_module_version, UpdateScheduleTracker};
use crate::modules::module::{BehaviorModule, ModuleData, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{duration, real, weapon_slot};
use crate::modules::CommandSourceType;
use crate::object::weapon::{WeaponTemplate, NO_MAX_SHOTS_LIMIT};
use crate::object::weapon_set::{WeaponLockType, WeaponSlotType};
use crate::rules::combat_types::WeaponSetType;
use crate::rules::kind_of::KindOfType;
use crate::sim::{SimApi, SimView, PRIVATE_STATUS_OFF_MAP};
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::math::{gm_sqrtf, Coord3D};
use zh_common::types::{
    Bool, Int, NameKeyType, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError};

module_data! {
    /// `CleanupHazardUpdateModuleData`.
    CleanupHazardUpdateModuleData = "CleanupHazardUpdate";
    "WeaponSlot" => weapon_slot_index: Int = 0, weapon_slot;
    "ScanRate" => scan_frames: UnsignedInt = 0, duration;
    "ScanRange" => scan_range: Real = 0.0, real;
}

/// A cleanup area closer than this counts as reached.
const AREA_REACHED: Real = 25.0;

/// Runtime instance of `CleanupHazardUpdate`.
pub struct CleanupHazardUpdate {
    data: CleanupHazardUpdateModuleData,
    schedule: UpdateScheduleTracker,
    best_target_id: ObjectId,
    in_range: Bool,
    next_scan_frames: Int,
    next_shot_available_in_frames: Int,
    weapon_template: Option<WeaponTemplate>,
    pos: Coord3D,
    move_range: Real,
}

impl CleanupHazardUpdate {
    pub fn new(data: CleanupHazardUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            best_target_id: ObjectId::INVALID,
            in_range: FALSE,
            next_scan_frames: 0,
            next_shot_available_in_frames: 0,
            weapon_template: None,
            pos: Coord3D::default(),
            move_range: 0.0,
        }
    }

    fn weapon_slot(&self) -> WeaponSlotType {
        WeaponSlotType::from_i32(self.data.weapon_slot_index).unwrap_or(WeaponSlotType::Primary)
    }

    /// `setCleanupAreaParameters`: clean around `pos` until nothing is left.
    pub fn set_cleanup_area_parameters(
        &mut self,
        sim: &mut dyn SimApi,
        owner: ObjectSlot,
        pos: &Coord3D,
        range: Real,
    ) {
        self.move_range = range;
        self.pos = *pos;
        if sim.has_ai(owner) != FALSE {
            sim.ai_move_to_position(owner, pos, CommandSourceType::FromAi);
        }
    }

    /// `scanClosestTarget`.
    fn scan_closest_target(&mut self, sim: &dyn SimView, owner: ObjectSlot) -> Option<ObjectSlot> {
        self.best_target_id = ObjectId::INVALID;
        let off_map = |slot: ObjectSlot| {
            sim.object(slot)
                .map(|o| o.private_status & PRIVATE_STATUS_OFF_MAP != 0)
        };
        let my_map = off_map(owner);
        let mut filter = |other: ObjectSlot| {
            sim.object(other).is_some_and(|o| {
                o.thing
                    .is_kind_of(&sim.rules().thing_factory, KindOfType::CleanupHazard)
                    != FALSE
            }) && off_map(other) == my_map
        };
        let (centre, radius) = if self.move_range > 0.0 {
            (self.pos, self.data.scan_range + self.move_range)
        } else {
            let centre = *sim.object(owner)?.thing.get_position();
            (centre, self.data.scan_range)
        };
        let best = sim.closest_object_to_position(
            &centre,
            radius,
            DistanceCalculationType::FromCenter2d,
            &mut filter,
        );
        if let Some(id) = best.and_then(|slot| sim.object(slot)).map(|o| o.id) {
            self.best_target_id = id;
        }
        best
    }

    fn fire_when_ready(&mut self, sim: &mut dyn SimApi, owner: ObjectSlot) {
        let mut target = sim.find_object(self.best_target_id);
        if let Some(victim) = target.filter(|_| self.move_range == 0.0) {
            let fire_range = self
                .weapon_template
                .as_ref()
                .map(|w| w.get_attack_range(&WeaponBonus::default()));
            let there = sim.object(victim).map(|o| *o.thing.get_position());
            if let (Some(fire_range), Some(there)) = (fire_range, there) {
                let distance = gm_sqrtf(sim.partition_distance_squared(
                    owner,
                    Some(victim),
                    &there,
                    DistanceCalculationType::FromCenter2d,
                ));
                if distance < fire_range {
                    self.in_range = TRUE;
                } else if self.in_range != FALSE {
                    // `m_inRange` stays set, so every later miss rolls again.
                    self.next_scan_frames = sim.rng_logic_int(0, 3);
                    self.best_target_id = ObjectId::INVALID;
                    if self.next_scan_frames == 0 {
                        self.scan_closest_target(&*sim, owner);
                        self.next_scan_frames = self.data.scan_frames as Int;
                        target = None;
                    }
                }
            }
        }
        if self.next_shot_available_in_frames > 0 {
            self.next_shot_available_in_frames -= 1;
            return;
        }
        let Some(victim) = target else {
            return;
        };
        if sim.has_ai(owner) != FALSE
            && (sim.ai_is_idle(owner) != FALSE || sim.ai_is_busy(owner) != FALSE)
        {
            let slot = self.weapon_slot();
            sim.lock_weapon_slot(owner, slot, WeaponLockType::LockedTemporarily);
            sim.ai_attack_object(owner, victim, NO_MAX_SHOTS_LIMIT, CommandSourceType::FromAi);
        }
    }
}

impl UpdateFacet for CleanupHazardUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let owner = ctx.owner_slot;
        if self.move_range > 0.0 && sim.has_ai(owner) != FALSE {
            if sim.ai_is_idle(owner) != FALSE {
                sim.ai_busy(owner, CommandSourceType::FromAi);
            } else if sim.ai_last_command_source(owner) != CommandSourceType::FromAi {
                self.move_range = 0.0;
                return UpdateSleepTime::NONE;
            }
        }
        if self.next_scan_frames > 0 {
            self.next_scan_frames -= 1;
            self.fire_when_ready(sim, owner);
            return UpdateSleepTime::NONE;
        }
        self.next_scan_frames = self.data.scan_frames as Int;
        if self.scan_closest_target(&*sim, owner).is_some() {
            self.fire_when_ready(sim, owner);
        } else if self.move_range != 0.0
            && sim.has_ai(owner) != FALSE
            && (sim.ai_is_idle(owner) != FALSE || sim.ai_is_busy(owner) != FALSE)
        {
            let distance = gm_sqrtf(sim.partition_distance_squared(
                owner,
                None,
                &self.pos,
                DistanceCalculationType::FromCenter2d,
            ));
            if distance < AREA_REACHED {
                self.move_range = 0.0;
            } else {
                let pos = self.pos;
                sim.ai_move_to_position(owner, &pos, CommandSourceType::FromAi);
            }
        }
        UpdateSleepTime::NONE
    }
}

impl BehaviorModule for CleanupHazardUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_construct(&mut self, _sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
    }

    fn on_object_created(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        sim.set_weapon_set_flag(ctx.owner_slot, WeaponSetType::Veteran, TRUE);
        let slot = self.weapon_slot();
        self.weapon_template = sim
            .object(ctx.owner_slot)
            .and_then(|o| o.weapon_set.get_weapon_in_weapon_slot(slot))
            .map(|w| w.template.clone());
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let _ = xfer_module_version(xfer, 1)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        xfer.xfer_object_id(&mut self.best_target_id)?;
        xfer.xfer_bool(&mut self.in_range)?;
        xfer.xfer_int(&mut self.next_scan_frames)?;
        xfer.xfer_int(&mut self.next_shot_available_in_frames)?;
        xfer.xfer_coord3d(&mut self.pos)?;
        xfer.xfer_real(&mut self.move_range)
    }

    fn load_post_process(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.load_post_process(sim, ctx);
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }

    fn as_update(&self) -> Option<&dyn UpdateFacet> {
        Some(self)
    }

    fn as_update_mut(&mut self) -> Option<&mut dyn UpdateFacet> {
        Some(self)
    }
}

pub fn create_cleanup_hazard_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<CleanupHazardUpdateModuleData>()
        .expect("CleanupHazardUpdate data type mismatch")
        .clone();
    Box::new(CleanupHazardUpdate::new(typed))
}
