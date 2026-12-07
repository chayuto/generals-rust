//! `PKT-389`: `WorkerAIUpdate` (AI plan slice S16): construction, the frame
//! update, the machine choosing between the dozer and the supply truck behaviour,
//! orders, `xfer` and the module data.
//!
//! Packet doc: `packets/phase5/PKT-389_WorkerAIUpdate.md`. Golden tests:
//! `crates/zh_logic/tests/ai/golden_s16_dozer_worker.rs` (construction) and
//! `golden_s16_dozer_worker_frames.rs` (frames and orders).
//!
//! The module is an `AIUpdateInterface` with a [`DozerBrain`], whose behaviour is
//! in `dozer_ai_update.rs`, a supply truck machine and a machine choosing between
//! the two.
//!
//! The supply half is the [`SupplyTruckAi`] of `supply_truck_ai_update.rs`: the
//! same machine and interface, holding the worker's preferred dock, boxes and
//! forced wanting state. Nothing sets a worker's forced busy state. Golden test
//! of the supply half and the switch: `golden_s15_supply_gather.rs`.
//!
//! The reference's `onExit` of the two states of the choosing machine takes no
//! argument and so overrides nothing: neither brain is ever reset by a switch.

use std::any::Any;
use std::sync::Arc;

use crate::arena::ModuleContext;
use crate::modules::module::{BehaviorModule, CommandSourceType, ModuleData};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{audio, duration, duration_real, int, percent, real};
use crate::modules::update::ai_update::{
    self, AiCommandParms, AiCommandType, AiUpdate, AiUpdateModuleData, DerivedAi,
};
use crate::modules::update::dozer_ai_update::{
    self, xfer_machine, xfer_version_one, DozerBrain, DOZER_TASK_INVALID,
};
use crate::modules::update::supply_truck_ai_update::{
    self, SupplyTruckAIUpdateModuleData, SupplyTruckAi, ST_BUSY,
};
use crate::rules::combat_types::WeaponSetType;
use crate::sim::SimApi;
use zh_common::math::Coord3D;
use zh_common::types::{
    Int, ObjectId, Real, UnsignedInt, UpdateSleepTime, XferVersion, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError, XferMode};

module_data! {
    /// `WorkerAIUpdateModuleData`.
    WorkerAIUpdateModuleData = "WorkerAIUpdate";
    part ai: AiUpdateModuleData = AiUpdateModuleData::new;
    "MaxBoxes" => max_boxes: Int = 0, int;
    "RepairHealthPercentPerSecond" =>
        repair_health_percent_per_second: Real = 0.0, percent;
    "BoredTime" => bored_time: Real = 0.0, duration_real;
    "BoredRange" => bored_range: Real = 0.0, real;
    "SupplyCenterActionDelay" => center_delay: UnsignedInt = 0, duration;
    "SupplyWarehouseActionDelay" => warehouse_delay: UnsignedInt = 0, duration;
    "SupplyWarehouseScanDistance" => warehouse_scan_distance: Real = 100.0, real;
    "SuppliesDepletedVoice" => supplies_depleted_voice: String = String::new(), audio;
    "UpgradedSupplyBoost" => upgraded_supply_boost: Int = 0, int;
}

/// `AS_DOZER`.
pub const AS_DOZER: UnsignedInt = 0;
/// `AS_SUPPLY_TRUCK`.
pub const AS_SUPPLY_TRUCK: UnsignedInt = 1;

/// The members `WorkerAIUpdate` adds to its base.
#[derive(Debug, Clone)]
pub struct WorkerAi {
    pub data: Arc<WorkerAIUpdateModuleData>,
    pub brain: DozerBrain,
    /// The supply truck machine with `m_preferredDock`, `m_numberBoxes` and
    /// `m_forcePending`. The constructor never sets the preferred dock; the
    /// module's memory starts zeroed.
    pub supply: SupplyTruckAi,
    /// The current state of `WorkerStateMachine`.
    pub state: UnsignedInt,
}

impl WorkerAi {
    /// What `WorkerAIUpdate::xfer` writes after the base class. The states of the
    /// two machines here write nothing, and the machines' `crc` is empty.
    pub fn xfer(&mut self, xfer: &mut dyn Xfer, version: XferVersion) -> Result<(), XferError> {
        let crc = xfer.mode() == XferMode::Crc;
        let mut no_goal = (ObjectId::INVALID, Coord3D::default());
        self.brain.xfer(xfer, version)?;
        self.supply.xfer(xfer)?;
        if !crc {
            xfer_version_one(xfer)?;
            xfer_machine(xfer, AS_DOZER, &mut self.state, &mut no_goal, |_, _| Ok(()))?;
        }
        Ok(())
    }
}

fn worker(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut WorkerAi {
    match &mut ai_update::ai(sim, ctx).derived {
        DerivedAi::Worker(worker) => worker,
        _ => panic!("a module that is no worker"),
    }
}

/// `supplyTruckSubMachineWantsToEnter`.
fn wants_supply_truck(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    let docking = ai_update::ai(sim, ctx).machine.current_state_id()
        == crate::ai::ai_state_machine::state_id::DOCK;
    worker(sim, ctx).supply.force_pending != FALSE || docking
}

/// The transition conditions of the current state.
/// `supplyTruckSubMachineReadyToLeave` also asks for a busy supply truck machine.
fn check_conditions(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let wants = wants_supply_truck(sim, ctx);
    let worker = worker(sim, ctx);
    let (state, busy) = (worker.state, worker.supply.state == ST_BUSY);
    match state {
        AS_DOZER if wants => set_state(sim, ctx, AS_SUPPLY_TRUCK),
        AS_SUPPLY_TRUCK if !wants && busy => set_state(sim, ctx, AS_DOZER),
        _ => {}
    }
}

/// `setState` of the choosing machine: entering a state checks its conditions.
fn set_state(sim: &mut dyn SimApi, ctx: ModuleContext, state: UnsignedInt) {
    worker(sim, ctx).state = state;
    check_conditions(sim, ctx);
}

/// `m_preferredDock = INVALID_ID` of `newTask`.
pub(super) fn forget_preferred_dock(sim: &mut dyn SimApi, ctx: ModuleContext) {
    worker(sim, ctx).supply.preferred_dock = ObjectId::INVALID;
}

/// `exitingSupplyTruckState`, which `newTask` ends with.
pub fn exiting_supply_truck_state(sim: &mut dyn SimApi, ctx: ModuleContext) {
    if worker(sim, ctx).state != AS_SUPPLY_TRUCK {
        return;
    }
    let parms = AiCommandParms::new(AiCommandType::Idle, CommandSourceType::FromAi);
    ai_update::execute_command(sim, ctx, &parms);
    set_state(sim, ctx, AS_DOZER);
}

/// `WorkerAIUpdate::update`.
pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
    let _ = ai_update::update(sim, ctx);
    if sim
        .object(ctx.owner_slot)
        .is_none_or(|o| o.is_effectively_dead() != FALSE)
    {
        return UpdateSleepTime::NONE;
    }
    check_conditions(sim, ctx);
    if worker(sim, ctx).state == AS_DOZER {
        let task = worker(sim, ctx).brain.current_task;
        if task != DOZER_TASK_INVALID {
            dozer_ai_update::check_task(sim, ctx, task);
        }
        dozer_ai_update::update_machine(sim, ctx);
    } else {
        supply_truck_ai_update::update_machine(sim, ctx);
        sim.set_weapon_set_flag(ctx.owner_slot, WeaponSetType::MineClearingDetail, TRUE);
    }
    UpdateSleepTime::NONE
}

/// `WorkerAIUpdate::aiDoCommand`, with `privateDock`.
pub fn do_command(sim: &mut dyn SimApi, ctx: ModuleContext, parms: &AiCommandParms) {
    if !dozer_ai_update::takes_command(sim, ctx, parms) {
        return;
    }
    dozer_ai_update::command(sim, ctx, parms);
    if parms.cmd == AiCommandType::Dock && parms.source == CommandSourceType::FromPlayer {
        if let Some(dock) = parms.obj.filter(|&id| sim.find_object(id).is_some()) {
            worker(sim, ctx).supply.preferred_dock = dock;
        }
    }
    // Clearing mines drops what the worker carries.
    if dozer_ai_update::is_clearing_mines(sim, ctx.owner_slot)
        && worker(sim, ctx).supply.number_boxes > 0
    {
        worker(sim, ctx).supply.number_boxes = 0;
    }
}

pub fn create_worker_ai_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let data: &dyn Any = data.as_any();
    let typed = data
        .downcast_ref::<WorkerAIUpdateModuleData>()
        .expect("WorkerAIUpdate data type mismatch");
    let mut ai = AiUpdate::new(Arc::new(typed.ai.clone()));
    ai.derived = DerivedAi::Worker(Box::new(WorkerAi {
        data: Arc::new(typed.clone()),
        brain: DozerBrain::default(),
        supply: SupplyTruckAi::worker(
            Arc::new(SupplyTruckAIUpdateModuleData {
                tag_key: typed.tag_key,
                module_name_key: typed.module_name_key,
                ai: typed.ai.clone(),
                max_boxes: typed.max_boxes,
                center_delay: typed.center_delay,
                warehouse_delay: typed.warehouse_delay,
                warehouse_scan_distance: typed.warehouse_scan_distance,
                supplies_depleted_voice: typed.supplies_depleted_voice.clone(),
            }),
            typed.upgraded_supply_boost,
        ),
        state: AS_DOZER,
    }));
    Box::new(ai)
}
