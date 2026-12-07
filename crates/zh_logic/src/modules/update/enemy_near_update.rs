//! `PKT-325`: `EnemyNearUpdateModuleData` and `EnemyNearUpdate` (`EnemyNearUpdate.h`,
//! `EnemyNearUpdate.cpp`). The `ENEMYNEAR` model condition is set on the drawable only, so
//! it is client state and is not here.
//!
//! Packet: `packets/phase5/PKT-325_EnemyNearUpdate.md`.
//! Golden test: `crates/zh_logic/tests/updates/golden_enemy_near_update.rs`.

use std::any::Any;

use zh_common::types::{Bool, Int, NameKeyType, UnsignedInt, UpdateSleepTime, FALSE};
use zh_common::xfer::{Xfer, XferError};

use crate::arena::ModuleContext;
use crate::modules::behavior::behavior_module::UpdateScheduleTracker;
use crate::modules::module::{BehaviorModule, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::duration;
use crate::modules::update::ai_update::mood_target::closest_visible_enemy;
use crate::sim::{SimApi, SimView};

module_data! {
    /// `EnemyNearUpdateModuleData`.
    EnemyNearUpdateModuleData = "EnemyNearUpdate";
    "ScanDelayTime" => enemy_scan_delay_time: UnsignedInt = 30, duration;
}

/// `EnemyNearUpdate`: notes whether an enemy is in sight.
#[derive(Clone)]
pub struct EnemyNearUpdate {
    pub data: EnemyNearUpdateModuleData,
    pub schedule: UpdateScheduleTracker,
    pub enemy_scan_delay: UnsignedInt,
    pub enemy_near: Bool,
}

impl EnemyNearUpdate {
    pub fn new(data: EnemyNearUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            enemy_scan_delay: 0,
            enemy_near: FALSE,
        }
    }

    /// `checkForEnemies`.
    fn check_for_enemies(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        if self.enemy_scan_delay != 0 {
            self.enemy_scan_delay -= 1;
            return;
        }
        self.enemy_scan_delay = self.data.enemy_scan_delay_time;
        let me = ctx.owner_slot;
        let range = sim.object_vision_range(me);
        self.enemy_near = Bool::from(closest_visible_enemy(sim, me, range).is_some());
    }
}

impl UpdateFacet for EnemyNearUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        self.check_for_enemies(sim, ctx);
        UpdateSleepTime::NONE
    }
}

impl BehaviorModule for EnemyNearUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    /// The constructor staggers the first scan with a logic draw.
    fn on_construct(&mut self, sim: &mut dyn SimApi, _ctx: ModuleContext) {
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
        let mut version: u8 = 1;
        xfer.xfer_version(&mut version, 1)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        xfer.xfer_unsigned_int(&mut self.enemy_scan_delay)?;
        xfer.xfer_bool(&mut self.enemy_near)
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

pub fn create_enemy_near_update(
    data: &dyn crate::modules::module::ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<EnemyNearUpdateModuleData>()
        .expect("EnemyNearUpdate data type mismatch")
        .clone();
    Box::new(EnemyNearUpdate::new(typed))
}
