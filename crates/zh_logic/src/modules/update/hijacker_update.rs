//! `PKT-335`: `HijackerUpdateModuleData` and `HijackerUpdate` (`HijackerUpdate.h`,
//! `HijackerUpdate.cpp`). Hiding and showing the drawable is client state and is not here.
//!
//! Packet: `packets/phase5/PKT-335_HijackerUpdate.md`.
//! Golden test: `crates/zh_logic/tests/updates/golden_hijacker_update.rs`.

use std::any::Any;

use zh_common::math::Coord3D;
use zh_common::types::{Bool, NameKeyType, ObjectId, UpdateSleepTime, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::behavior::behavior_module::UpdateScheduleTracker;
use crate::modules::module::{BehaviorModule, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::ascii;
use crate::modules::module::CommandSourceType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView};

module_data! {
    /// `HijackerUpdateModuleData`.
    HijackerUpdateModuleData = "HijackerUpdate";
    "AttachToTargetBone" => attach_to_bone: String = String::new(), ascii;
    "ParachuteName" => parachute_name: String = String::new(), ascii;
}

/// `HijackerUpdate`: keeps the hijacker, hidden, with the vehicle it took.
#[derive(Clone)]
pub struct HijackerUpdate {
    pub data: HijackerUpdateModuleData,
    pub schedule: UpdateScheduleTracker,
    pub target_id: ObjectId,
    pub eject_pos: Coord3D,
    pub update_flag: Bool,
    pub is_in_vehicle: Bool,
    pub was_target_airborne: Bool,
}

impl HijackerUpdate {
    pub fn new(data: HijackerUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            target_id: ObjectId::INVALID,
            eject_pos: Coord3D::new(0.0, 0.0, 0.0),
            update_flag: FALSE,
            is_in_vehicle: FALSE,
            was_target_airborne: FALSE,
        }
    }

    /// `setTargetObject`.
    pub fn set_target_object(&mut self, target: Option<ObjectId>) {
        self.target_id = target.unwrap_or(ObjectId::INVALID);
    }

    /// `getTargetObject`.
    fn target(&self, sim: &dyn SimView) -> Option<ObjectSlot> {
        if self.target_id == ObjectId::INVALID {
            return None;
        }
        sim.find_object(self.target_id)
    }

    /// Ride along with the vehicle and share the higher veterancy level.
    fn follow(&mut self, sim: &mut dyn SimApi, me: ObjectSlot, target: ObjectSlot) {
        let Some(pos) = sim.object(target).map(|o| *o.thing.get_position()) else {
            return;
        };
        sim.set_object_position(me, &pos);
        self.was_target_airborne = sim.object_is_significantly_above_terrain(target);
        if let Some(pos) = sim.object(target).map(|o| *o.thing.get_position()) {
            self.eject_pos = pos;
        }
        let theirs = sim.object_veterancy_level(target);
        let mine = sim.object_veterancy_level(me);
        let highest = if theirs.as_i32() > mine.as_i32() {
            theirs
        } else {
            mine
        };
        sim.set_veterancy_level(me, highest, FALSE, TRUE);
        sim.set_veterancy_level(target, highest, FALSE, TRUE);
    }

    /// The vehicle is gone: the hijacker is on foot again.
    fn eject(&mut self, sim: &mut dyn SimApi, me: ObjectSlot) {
        sim.set_in_partition(me, TRUE);
        for status in [
            ObjectStatusType::NoCollisions,
            ObjectStatusType::Masked,
            ObjectStatusType::Unselectable,
        ] {
            sim.clear_status(me, status);
        }
        if sim.object_has_ai(me) != FALSE {
            sim.ai_idle(me, CommandSourceType::FromAi);
        }
        if self.was_target_airborne == FALSE {
            return;
        }
        let Some(team) = sim.object(me).map(|o| o.team_id) else {
            return;
        };
        let Some(container) = sim.new_object_from_template(&self.data.parachute_name, team) else {
            return;
        };
        sim.set_object_position(container, &self.eject_pos);
        if sim.is_valid_container_for(container, me, TRUE) != FALSE {
            sim.contain_add(container, me);
        }
    }
}

impl UpdateFacet for HijackerUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let me = ctx.owner_slot;
        if self.update_flag == FALSE {
            return UpdateSleepTime::NONE;
        }
        if self.is_in_vehicle == FALSE {
            self.was_target_airborne = FALSE;
            return UpdateSleepTime::NONE;
        }
        if let Some(target) = self.target(sim) {
            self.follow(sim, me, target);
        } else {
            self.eject(sim, me);
            self.set_target_object(None);
            self.is_in_vehicle = FALSE;
            self.update_flag = FALSE;
            self.was_target_airborne = FALSE;
        }
        UpdateSleepTime::NONE
    }
}

impl BehaviorModule for HijackerUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_object_created(&mut self, _sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let mut version: u8 = 1;
        xfer.xfer_version(&mut version, 1)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        xfer.xfer_object_id(&mut self.target_id)?;
        xfer.xfer_coord3d(&mut self.eject_pos)?;
        xfer.xfer_bool(&mut self.update_flag)?;
        xfer.xfer_bool(&mut self.is_in_vehicle)?;
        xfer.xfer_bool(&mut self.was_target_airborne)
    }

    fn load_post_process(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.load_post_process(sim, ctx);
        let found = sim.find_object(self.target_id).map(|_| self.target_id);
        self.set_target_object(found);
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

pub fn create_hijacker_update(
    data: &dyn crate::modules::module::ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<HijackerUpdateModuleData>()
        .expect("HijackerUpdate data type mismatch")
        .clone();
    Box::new(HijackerUpdate::new(typed))
}
