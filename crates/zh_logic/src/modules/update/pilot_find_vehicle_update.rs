//! `PKT-349`: `PilotFindVehicleUpdateModuleData` and `PilotFindVehicleUpdate`
//! (`PilotFindVehicleUpdate.h`, `PilotFindVehicleUpdate.cpp`).
//!
//! Packet: `packets/phase5/PKT-349_PilotFindVehicleUpdate.md`.
//! Golden test: `crates/zh_logic/tests/updates/golden_pilot_find_vehicle_update.rs`.

use std::any::Any;

use zh_common::types::{Bool, NameKeyType, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::behavior::behavior_module::UpdateScheduleTracker;
use crate::modules::module::{BehaviorModule, CommandSourceType, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{duration, real};
use crate::rules::kind_of::KindOfType;
use crate::sim::{SimApi, SimView, PRIVATE_STATUS_OFF_MAP};

module_data! {
    /// `PilotFindVehicleUpdateModuleData`.
    PilotFindVehicleUpdateModuleData = "PilotFindVehicleUpdate";
    "ScanRate" => scan_frames: UnsignedInt = 0, duration;
    "ScanRange" => scan_range: Real = 0.0, real;
    "MinHealth" => min_health: Real = 0.5, real;
}

/// `PilotFindVehicleUpdate`: an AI player's pilot looks for a vehicle to board, and
/// goes to the base once when there is none.
#[derive(Clone)]
pub struct PilotFindVehicleUpdate {
    pub data: PilotFindVehicleUpdateModuleData,
    pub schedule: UpdateScheduleTracker,
    pub did_move_to_base: Bool,
}

impl PilotFindVehicleUpdate {
    pub fn new(data: PilotFindVehicleUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            did_move_to_base: FALSE,
        }
    }

    /// `scanClosestTarget`: the nearest healthy enough vehicle of the same player that
    /// one of the owner's collide modules wants.
    fn scan_closest_target(&self, sim: &dyn SimApi, me: ObjectSlot) -> Option<ObjectSlot> {
        let mine = sim.object(me)?;
        let position = *mine.thing.get_position();
        let player = sim.player_index(mine.team_id);
        let off_map = mine.private_status & PRIVATE_STATUS_OFF_MAP;
        sim.find_objects_near_to_far(&position, self.data.scan_range)
            .into_iter()
            .find(|&other| {
                if sim.object_is_kind_of(other, KindOfType::Vehicle) == FALSE {
                    return false;
                }
                let Some(object) = sim.object(other) else {
                    return false;
                };
                object.is_effectively_dead() == FALSE
                    && sim.player_index(object.team_id) == player
                    && object.private_status & PRIVATE_STATUS_OFF_MAP == off_map
                    && object.body_slot.is_some()
                    && !(sim.object_health(other)
                        < sim.object_max_health(other) * self.data.min_health)
                    && sim.would_like_to_collide(me, other)
            })
    }
}

impl UpdateFacet for PilotFindVehicleUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let me = ctx.owner_slot;
        let Some((team, has_ai)) = sim.object(me).map(|o| (o.team_id, o.ai_slot.is_some())) else {
            return UpdateSleepTime::FOREVER;
        };
        if sim.player_is_human(team) != FALSE || !has_ai {
            return UpdateSleepTime::FOREVER;
        }
        if sim.ai_is_idle(me) == FALSE {
            return UpdateSleepTime(self.data.scan_frames);
        }
        if let Some(vehicle) = self.scan_closest_target(sim, me) {
            sim.ai_enter(me, vehicle, CommandSourceType::FromAi);
            self.did_move_to_base = FALSE;
        } else if self.did_move_to_base == FALSE {
            if let Some(base) = sim.player_ai_base_center(team) {
                sim.ai_move_to_position(me, &base, CommandSourceType::FromAi);
                self.did_move_to_base = TRUE;
            }
        }
        UpdateSleepTime(self.data.scan_frames)
    }
}

impl BehaviorModule for PilotFindVehicleUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_construct(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        sim.set_wake_frame(ctx.mod_slot, UpdateSleepTime::NONE);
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
        xfer.xfer_bool(&mut self.did_move_to_base)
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

pub fn create_pilot_find_vehicle_update(
    data: &dyn crate::modules::module::ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<PilotFindVehicleUpdateModuleData>()
        .expect("PilotFindVehicleUpdate data type mismatch")
        .clone();
    Box::new(PilotFindVehicleUpdate::new(typed))
}
