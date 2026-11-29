//! `PKT-311`: `CheckpointUpdate`, the gate that opens for allies and closes for enemies.
//!
//! Packet: `packets/phase5/PKT-311_CheckpointUpdate.md`. Golden test:
//! `golden_checkpoint_update`.

use std::any::Any;

use crate::ai::ai::{find_closest_ally, find_closest_enemy};
use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::behavior::behavior_module::{xfer_module_version, UpdateScheduleTracker};
use crate::modules::module::{BehaviorModule, ModuleData, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::duration;
use crate::modules::update::ai_update::mood_target::SimTargeting;
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::sim::{SimApi, SimView};
use zh_common::math::geometry::GeometryInfo;
use zh_common::types::{Bool, Int, NameKeyType, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

module_data! {
    /// `CheckpointUpdateModuleData`.
    CheckpointUpdateModuleData = "CheckpointUpdate";
    "ScanDelayTime" => enemy_scan_delay_time: UnsignedInt = 30, duration;
}

/// How far the gate's minor radius moves each frame.
const GATE_STEP: Real = 0.333;

pub struct CheckpointUpdate {
    data: CheckpointUpdateModuleData,
    schedule: UpdateScheduleTracker,
    enemy_near: Bool,
    ally_near: Bool,
    max_minor_radius: Real,
    enemy_scan_delay: UnsignedInt,
}

fn geometry(sim: &dyn SimView, owner: ObjectSlot) -> Option<GeometryInfo> {
    sim.object(owner).map(|o| o.geometry.clone())
}

impl CheckpointUpdate {
    pub fn new(data: CheckpointUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            enemy_near: FALSE,
            ally_near: FALSE,
            max_minor_radius: 0.0,
            enemy_scan_delay: 0,
        }
    }

    /// `checkForAlliesAndEnemies`. The delay test is `|| TRUE`, so every call scans, with
    /// the minor radius at its full size so that the open gate sees as far as the closed one.
    fn check_for_allies_and_enemies(&mut self, sim: &mut dyn SimApi, owner: ObjectSlot) {
        self.enemy_scan_delay = self.data.enemy_scan_delay_time;
        let Some(mut geom) = geometry(&*sim, owner) else {
            return;
        };
        let restore = geom.get_minor_radius();
        geom.set_minor_radius(self.max_minor_radius);
        sim.set_geometry_info(owner, &geom);

        let range = sim.object_vision_range(owner);
        let view: &dyn SimView = sim;
        let mut seams = SimTargeting::default();
        let ai_data = &view.rules().ai_data;
        let enemy = find_closest_enemy(view, &mut seams, ai_data, owner, range, 0, None, None);
        self.enemy_near = Bool::from(enemy.is_some());
        let ally = find_closest_ally(view, &mut seams, owner, range, 0);
        self.ally_near = Bool::from(ally.is_some());

        geom.set_minor_radius(restore);
        sim.set_geometry_info(owner, &geom);
    }
}

impl UpdateFacet for CheckpointUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let owner = ctx.owner_slot;
        let was_ally = self.ally_near;
        let was_enemy = self.enemy_near;
        self.check_for_allies_and_enemies(sim, owner);

        let change = was_ally != self.ally_near || was_enemy != self.enemy_near;
        let open = self.enemy_near == FALSE && self.ally_near != FALSE;
        // The gate only moves on an object that has a drawable.
        if sim.object_has_drawable(owner) == FALSE {
            return UpdateSleepTime::NONE;
        }
        if change {
            let (from, to) = if open {
                (
                    ModelConditionFlagType::Door1Closing,
                    ModelConditionFlagType::Door1Opening,
                )
            } else {
                (
                    ModelConditionFlagType::Door1Opening,
                    ModelConditionFlagType::Door1Closing,
                )
            };
            let mut clear = ModelConditionFlags::new();
            let mut set = ModelConditionFlags::new();
            clear.set(from as Int, TRUE as Int);
            set.set(to as Int, TRUE as Int);
            sim.clear_and_set_model_condition_flags(owner, &clear, &set);
        }
        if let Some(mut geom) = geometry(&*sim, owner) {
            let radius = geom.get_minor_radius();
            if open {
                if radius > 0.0 {
                    geom.set_minor_radius(radius - GATE_STEP);
                }
            } else if radius < self.max_minor_radius {
                geom.set_minor_radius(radius + GATE_STEP);
            }
            sim.set_geometry_info(owner, &geom);
        }
        UpdateSleepTime::NONE
    }
}

impl BehaviorModule for CheckpointUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    /// The constructor takes the closed gate's radius and a logic draw.
    fn on_construct(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.max_minor_radius =
            geometry(&*sim, ctx.owner_slot).map_or(0.0, |g| g.get_minor_radius());
        let drawn = sim.rng_logic_int(0, self.data.enemy_scan_delay_time as Int);
        self.enemy_scan_delay = self.enemy_scan_delay.wrapping_add(drawn as UnsignedInt);
    }

    fn on_object_created(&mut self, _sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let _ = xfer_module_version(xfer, 1)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        xfer.xfer_bool(&mut self.enemy_near)?;
        xfer.xfer_bool(&mut self.ally_near)?;
        xfer.xfer_real(&mut self.max_minor_radius)?;
        xfer.xfer_unsigned_int(&mut self.enemy_scan_delay)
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

pub fn create_checkpoint_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<CheckpointUpdateModuleData>()
        .expect("CheckpointUpdate data type mismatch")
        .clone();
    Box::new(CheckpointUpdate::new(typed))
}
