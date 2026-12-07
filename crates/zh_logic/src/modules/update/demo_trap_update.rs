//! `PKT-318`: `DemoTrapUpdateModuleData` and `DemoTrapUpdate` (`DemoTrapUpdate.h`,
//! `DemoTrapUpdate.cpp`).
//!
//! Packet: `packets/phase5/PKT-318_DemoTrapUpdate.md`.
//! Golden test: `crates/zh_logic/tests/updates/golden_demo_trap_update.rs`.

use std::any::Any;

use zh_common::math::Coord3D;
use zh_common::types::{
    Bool, Int, NameKeyType, Real, Relationship, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError};

use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::behavior::behavior_module::{lend_self, UpdateScheduleTracker};
use crate::modules::contain::open_contain::kill_object;
use crate::modules::module::{BehaviorModule, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{boolean, duration, kind_of, real, weapon, weapon_slot};
use crate::object::weapon_fire;
use crate::object::weapon_set::{WeaponLockType, WeaponSlotType};
use crate::rules::combat_types::{DamageType, DeathType, WeaponSetType};
use crate::rules::kind_of::{KindOfMaskType, KindOfType};
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView};
use crate::spatial::partition_query::DistanceCalculationType;

module_data! {
    /// `DemoTrapUpdateModuleData`.
    DemoTrapUpdateModuleData = "DemoTrapUpdate";
    "DefaultProximityMode" => defaults_to_proximity_mode: Bool = FALSE, boolean;
    "DetonationWeaponSlot" => detonation_weapon_slot: Int = 0, weapon_slot;
    "ProximityModeWeaponSlot" => proximity_mode_weapon_slot: Int = 0, weapon_slot;
    "ManualModeWeaponSlot" => manual_mode_weapon_slot: Int = 0, weapon_slot;
    "TriggerDetonationRange" => trigger_detonation_range: Real = 0.0, real;
    "IgnoreTargetTypes" => ignore_kind_of: KindOfMaskType = KindOfMaskType::new(), kind_of;
    "ScanRate" => scan_frames: UnsignedInt = 0, duration;
    "AutoDetonationWithFriendsInvolved" => friendly_detonation: Bool = FALSE, boolean;
    "DetonationWeapon" => detonation_weapon: Option<String> = None, weapon;
    "DetonateWhenKilled" => detonate_when_killed: Bool = FALSE, boolean;
}

/// `DemoTrapUpdate`.
#[derive(Clone)]
pub struct DemoTrapUpdate {
    pub data: DemoTrapUpdateModuleData,
    pub schedule: UpdateScheduleTracker,
    pub next_scan_frames: Int,
    pub detonated: Bool,
}

fn has_status(sim: &dyn SimView, slot: ObjectSlot, status: ObjectStatusType) -> bool {
    sim.object(slot)
        .is_some_and(|o| o.status.test(status.as_i32()) != FALSE)
}

/// `STATUS_UNDER_CONSTRUCTION` or `STATUS_SOLD`.
fn is_not_in_service(sim: &dyn SimView, slot: ObjectSlot) -> bool {
    has_status(sim, slot, ObjectStatusType::UnderConstruction)
        || has_status(sim, slot, ObjectStatusType::Sold)
}

fn is_effectively_dead(sim: &dyn SimView, slot: ObjectSlot) -> bool {
    sim.object(slot)
        .is_some_and(|o| o.is_effectively_dead() != FALSE)
}

fn is_any_kind_of(sim: &dyn SimApi, slot: ObjectSlot, mask: &KindOfMaskType) -> bool {
    sim.object_template_id(slot)
        .and_then(|id| {
            sim.rules()
                .thing_factory
                .find_by_template_id_final(id.0 as u16)
        })
        .is_some_and(|t| t.is_any_kind_of(mask) != FALSE)
}

/// A dozer that is busy disarming does not set the trap off.
fn is_disarming_dozer(sim: &dyn SimView, slot: ObjectSlot) -> bool {
    sim.object_is_kind_of(slot, KindOfType::Dozer) != FALSE
        && sim.object(slot).is_some_and(|o| {
            let set = &o.weapon_set;
            set.weapons[set.get_cur_weapon_slot() as usize]
                .as_ref()
                .is_some_and(|w| w.template.damage_type == DamageType::Disarm)
        })
        && has_status(sim, slot, ObjectStatusType::IsAttacking)
}

fn slot_of(value: Int) -> WeaponSlotType {
    match value {
        1 => WeaponSlotType::Secondary,
        2 => WeaponSlotType::Tertiary,
        _ => WeaponSlotType::Primary,
    }
}

fn position_of(sim: &dyn SimView, slot: ObjectSlot) -> Option<Coord3D> {
    sim.object(slot).map(|o| *o.thing.get_position())
}

impl DemoTrapUpdate {
    pub fn new(data: DemoTrapUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            next_scan_frames: 0,
            detonated: FALSE,
        }
    }

    /// `detonate`.
    fn detonate(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let me = ctx.owner_slot;
        let weapon = self.data.detonation_weapon.clone();
        // The blast and the kill reach back to the trap.
        lend_self(self, sim, ctx, |sim| {
            if !is_not_in_service(sim, me) {
                if let (Some(name), Some(pos)) = (weapon.as_deref(), position_of(sim, me)) {
                    weapon_fire::create_and_fire_temp_weapon(sim, me, name, &pos);
                }
            }
            kill_object(sim, me, DamageType::Unresistable, DeathType::Normal);
        });
        self.detonated = TRUE;
    }

    /// The proximity scan: `true` if the trap shall detonate.
    fn scan(&self, sim: &dyn SimApi, me: ObjectSlot) -> bool {
        let Some(pos) = position_of(sim, me) else {
            return false;
        };
        let range: Real = self.data.trigger_detonation_range;
        let mut shall_detonate = false;
        for other in sim.find_objects_in_range(&pos, range) {
            if is_any_kind_of(sim, other, &self.data.ignore_kind_of)
                || is_effectively_dead(sim, other)
                || is_disarming_dozer(sim, other)
            {
                continue;
            }
            if sim.player_relationship(me, other) != Relationship::Enemies {
                if self.data.friendly_detonation == FALSE {
                    return false;
                }
                continue;
            }
            if sim.object_is_above_terrain(other) != FALSE {
                continue;
            }
            let distance = sim.partition_distance_squared(
                me,
                Some(other),
                &pos,
                DistanceCalculationType::FromCenter2d,
            );
            if distance <= range * range {
                shall_detonate = true;
                if self.data.friendly_detonation != FALSE {
                    break;
                }
            }
        }
        shall_detonate
    }
}

impl UpdateFacet for DemoTrapUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let me = ctx.owner_slot;
        if self.detonated != FALSE || is_not_in_service(sim, me) {
            return UpdateSleepTime::NONE;
        }
        if is_effectively_dead(sim, me) {
            if self.data.detonate_when_killed != FALSE {
                self.detonate(sim, ctx);
            }
            return UpdateSleepTime::NONE;
        }
        // The reference dereferences a missing current weapon.
        let Some(slot) = sim
            .object(me)
            .map(|o| o.weapon_set.get_cur_weapon_slot() as Int)
        else {
            return UpdateSleepTime::NONE;
        };
        if slot == self.data.detonation_weapon_slot {
            self.detonate(sim, ctx);
            return UpdateSleepTime::NONE;
        }
        if self.next_scan_frames > 0 {
            self.next_scan_frames -= 1;
            return UpdateSleepTime::NONE;
        }
        if slot == self.data.manual_mode_weapon_slot {
            return UpdateSleepTime::NONE;
        }
        self.next_scan_frames = self.data.scan_frames as Int;
        if self.scan(sim, me) {
            self.detonate(sim, ctx);
        }
        UpdateSleepTime::NONE
    }
}

impl BehaviorModule for DemoTrapUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_object_created(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
        let me = ctx.owner_slot;
        sim.set_weapon_set_flag(me, WeaponSetType::Veteran, TRUE);
        let slot = if self.data.defaults_to_proximity_mode != FALSE {
            self.data.proximity_mode_weapon_slot
        } else {
            self.data.manual_mode_weapon_slot
        };
        if let Some(o) = sim.object_mut(me) {
            o.weapon_set
                .set_weapon_lock(slot_of(slot), WeaponLockType::LockedTemporarily);
        }
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let mut version: u8 = 1;
        xfer.xfer_version(&mut version, 1)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        xfer.xfer_int(&mut self.next_scan_frames)?;
        xfer.xfer_bool(&mut self.detonated)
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

pub fn create_demo_trap_update(
    data: &dyn crate::modules::module::ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<DemoTrapUpdateModuleData>()
        .expect("DemoTrapUpdate data type mismatch")
        .clone();
    Box::new(DemoTrapUpdate::new(typed))
}
