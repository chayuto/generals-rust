//! `PKT-326`: `FireOCLAfterWeaponCooldownUpdateModuleData` and
//! `FireOCLAfterWeaponCooldownUpdate` (`FireOCLAfterWeaponCooldownUpdate.h`,
//! `FireOCLAfterWeaponCooldownUpdate.cpp`).
//!
//! Packet: `packets/phase5/PKT-326_FireOCLAfterWeaponCooldownUpdate.md`.
//! Golden test: `crates/zh_logic/tests/updates/golden_fire_ocl_after_weapon_cooldown_update.rs`.
//!
//! The module has an upgrade mux but no upgrade interface, so it is never upgraded: only the
//! mux's conditions are read, against the player's and the object's completed upgrades.

use std::any::Any;

use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::behavior::behavior_module::{xfer_module_version, UpdateScheduleTracker};
use crate::modules::module::{BehaviorModule, ModuleData, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{duration, ocl, uint, weapon_slot};
use crate::modules::upgrade::upgrade_module::{UpgradeMux, UpgradeMuxData};
use crate::object::ocl_runtime::OclCreateArgs;
use crate::object::weapon_set::WeaponSlotType;
use crate::sim::{SimApi, SimView};
use zh_common::types::{Bool, Int, NameKeyType, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

module_data! {
    /// `FireOCLAfterWeaponCooldownUpdateModuleData`.
    FireOCLAfterWeaponCooldownUpdateModuleData = "FireOCLAfterWeaponCooldownUpdate";
    part upgrade_mux: UpgradeMuxData = |_, _| UpgradeMuxData::new();
    "WeaponSlot" => weapon_slot_index: Int = 0, weapon_slot;
    "OCL" => ocl_name: Option<String> = None, ocl;
    "MinShotsToCreateOCL" => min_shots_required: UnsignedInt = 1, uint;
    "OCLLifetimePerSecond" => ocl_lifetime_per_second: UnsignedInt = 1000, uint;
    "OCLLifetimeMaxCap" => ocl_max_frames: UnsignedInt = 1000, duration;
}

const FRAMES_PER_SECOND: Real = 30.0;
const SECONDS_PER_FRAME: Real = 1.0 / FRAMES_PER_SECOND;

/// The shot frames of a weapon: `(last shot, possible next shot)`.
type ShotFrames = (UnsignedInt, UnsignedInt);

/// Runtime instance of `FireOCLAfterWeaponCooldownUpdate`.
pub struct FireOclAfterWeaponCooldownUpdate {
    data: FireOCLAfterWeaponCooldownUpdateModuleData,
    schedule: UpdateScheduleTracker,
    upgrade: UpgradeMux,
    valid: Bool,
    consecutive_shots: UnsignedInt,
    start_frame: UnsignedInt,
}

impl FireOclAfterWeaponCooldownUpdate {
    pub fn new(data: FireOCLAfterWeaponCooldownUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            upgrade: UpgradeMux::new(),
            valid: FALSE,
            consecutive_shots: 0,
            start_frame: 0,
        }
    }

    fn reset_stats(&mut self) {
        self.consecutive_shots = 0;
        self.start_frame = 0;
    }

    fn fire_ocl(&mut self, sim: &mut dyn SimApi, owner: ObjectSlot) {
        let frames = sim.frame().wrapping_sub(self.start_frame);
        let mut seconds = frames as Real * SECONDS_PER_FRAME;
        seconds *= self.data.ocl_lifetime_per_second as Real * 0.001;
        let lifetime = ((seconds * FRAMES_PER_SECOND) as UnsignedInt).min(self.data.ocl_max_frames);
        if let Some(name) = &self.data.ocl_name {
            sim.create_ocl(
                name,
                OclCreateArgs::object_with_lifetime(owner, Some(owner), lifetime),
            );
        }
        self.reset_stats();
    }
}

impl UpdateFacet for FireOclAfterWeaponCooldownUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let owner = ctx.owner_slot;
        let wanted = WeaponSlotType::from_i32(self.data.weapon_slot_index)
            .unwrap_or(WeaponSlotType::Primary);
        let Some(object) = sim.object(owner) else {
            return UpdateSleepTime::NONE;
        };
        let set = &object.weapon_set;
        // The current weapon, when it is the configured one.
        let current: Option<ShotFrames> = (set.has_any_weapon() != FALSE)
            .then(|| set.get_weapon_in_weapon_slot(set.get_cur_weapon_slot()))
            .flatten()
            .filter(|w| w.get_weapon_slot() == wanted)
            .map(|w| (w.last_fire_frame, w.when_we_can_fire_again));
        let has_wanted = set.get_weapon_in_weapon_slot(wanted).is_some();
        let mut mask = sim.player_completed_upgrades(object.team_id);
        mask.set_flags(&object.upgrades_completed);

        let mut valid_this_frame = current.is_some();
        let mut valid_to_fire = true;
        if valid_this_frame
            && self
                .upgrade
                .test_upgrade_conditions(sim.rules(), &self.data.upgrade_mux, &mask)
                == FALSE
        {
            valid_this_frame = false;
            valid_to_fire = false;
        }
        let now = sim.frame();
        match current.filter(|_| valid_this_frame) {
            Some((last_shot, next_shot)) => {
                if last_shot == now.wrapping_sub(1) {
                    self.consecutive_shots = self.consecutive_shots.wrapping_add(1);
                    if self.consecutive_shots == 1 {
                        self.start_frame = now;
                    }
                } else if next_shot < now && self.data.min_shots_required <= self.consecutive_shots {
                    self.fire_ocl(sim, owner);
                }
            }
            None => {
                if valid_to_fire
                    && has_wanted
                    && self.data.min_shots_required <= self.consecutive_shots
                {
                    self.fire_ocl(sim, owner);
                }
            }
        }
        let valid = if valid_this_frame { TRUE } else { FALSE };
        if valid != self.valid {
            self.valid = valid;
            self.reset_stats();
        }
        UpdateSleepTime::NONE
    }
}

impl BehaviorModule for FireOclAfterWeaponCooldownUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_construct(&mut self, _sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
        self.upgrade.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let _ = xfer_module_version(xfer, 1)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        self.upgrade.xfer(xfer)?;
        xfer.xfer_bool(&mut self.valid)?;
        xfer.xfer_unsigned_int(&mut self.consecutive_shots)?;
        xfer.xfer_unsigned_int(&mut self.start_frame)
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

pub fn create_fire_ocl_after_weapon_cooldown_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<FireOCLAfterWeaponCooldownUpdateModuleData>()
        .expect("FireOCLAfterWeaponCooldownUpdate data type mismatch")
        .clone();
    Box::new(FireOclAfterWeaponCooldownUpdate::new(typed))
}
