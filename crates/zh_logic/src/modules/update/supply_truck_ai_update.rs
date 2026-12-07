//! `PKT-380`: `SupplyTruckAIUpdate`: the module data, the supply truck state
//! machine, the frame update, orders, `xfer` and the `SupplyTruckAIInterface`.
//! Packet doc: `packets/phase5/PKT-380_SupplyTruckAIUpdate.md`. Golden test:
//! `tests/ai/golden_s15_supply_gather.rs`.
//!
//! The module is an `AIUpdateInterface` with a [`SupplyTruckAi`]
//! ([`DerivedAi::SupplyTruck`]). The dock states are [`crate::ai::ai_dock`]. The
//! Worker holds a [`SupplyTruckAi`] too ([`DerivedAi::Worker`]), as does the
//! Chinook ([`DerivedAi::Chinook`], `chinook_ai_update.rs`).
//!
//! Left out: the supplies-depleted voice and the drawable's supply status. The
//! voice's warehouse search is made, as it drops dead warehouses from the list.

use std::any::Any;
use std::sync::Arc;

use crate::ai::ai_state_machine::state_id;
use crate::arena::{ModuleContext, ModuleSlot, ObjectSlot};
use crate::modules::module::{BehaviorModule, CommandSourceType, ModuleData, SupplyTruckAiFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{audio, duration, int, real};
use crate::modules::module_data::{DataOnly, DataPart, FieldList};
use crate::modules::module_factory::ModuleParseContext;
use crate::modules::update::ai_update::{
    self, ai, AiCommandParms, AiCommandType, AiUpdate, AiUpdateModuleData, DerivedAi,
};
use crate::modules::update::dozer_ai_update::{xfer_machine, xfer_version_one};
use crate::modules::update::{chinook_ai_update, worker_ai_update};
use crate::player::resource_gathering_manager::{
    find_best_supply_center, find_best_supply_warehouse, Gatherer,
};
use crate::rules::kind_of::KindOfType;
use crate::sim::{FindPositionOptions, SimApi, SimView};
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::core::state_machine::{StateReturnType, INVALID_STATE_ID};
use zh_common::ini::{IniError, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError, XferMode};

module_data! {
    /// `SupplyTruckAIUpdateModuleData`.
    SupplyTruckAIUpdateModuleData = "SupplyTruckAIUpdate";
    part ai: AiUpdateModuleData = AiUpdateModuleData::new;
    "MaxBoxes" => max_boxes: Int = 0, int;
    "SupplyCenterActionDelay" => center_delay: UnsignedInt = 0, duration;
    "SupplyWarehouseActionDelay" => warehouse_delay: UnsignedInt = 0, duration;
    "SupplyWarehouseScanDistance" => warehouse_scan_distance: Real = 100.0, real;
    "SuppliesDepletedVoice" => supplies_depleted_voice: String = String::new(), audio;
}

/// The base of `ChinookAIUpdateModuleData`; the last part.
impl DataPart for SupplyTruckAIUpdateModuleData {
    fn parse_part(
        &mut self,
        field: &str,
        reader: &mut IniReader<'_>,
        ctx: &ModuleParseContext<'_>,
    ) -> Option<Result<(), IniError>> {
        self.parse_field(field, reader, ctx)
    }

    fn part_fields(&self, gravity: Real, out: &mut FieldList) {
        self.fields(gravity, out);
    }
}

/// The states of `SupplyTruckStateMachine`. `ST_BUSY` is defined first, which
/// makes it the default.
pub const ST_IDLE: UnsignedInt = 0;
pub const ST_BUSY: UnsignedInt = 1;
pub const ST_WANTING: UnsignedInt = 2;
pub const ST_REGROUPING: UnsignedInt = 3;
pub const ST_DOCKING: UnsignedInt = 4;

const REGROUP_SUCCESS_DISTANCE_SQUARED: Real = 225.0;

/// The members `SupplyTruckAIUpdate` adds to its base.
#[derive(Debug, Clone)]
pub struct SupplyTruckAi {
    pub data: Arc<SupplyTruckAIUpdateModuleData>,
    /// The current state of `SupplyTruckStateMachine`.
    pub state: UnsignedInt,
    pub preferred_dock: ObjectId,
    pub number_boxes: Int,
    pub force_pending: Bool,
    /// Not saved.
    pub forced_busy_pending: Bool,
    /// `getUpgradedSupplyBoost` of a worker with the shoes upgrade; 0 for a
    /// supply truck.
    pub shoe_boost: Int,
    /// The upgrade that gives `shoe_boost`.
    pub boost_upgrade: &'static str,
    depth: u32,
}

impl SupplyTruckAi {
    pub fn new(data: Arc<SupplyTruckAIUpdateModuleData>) -> Self {
        Self {
            data,
            state: ST_BUSY,
            preferred_dock: ObjectId::INVALID,
            number_boxes: 0,
            force_pending: FALSE,
            forced_busy_pending: FALSE,
            shoe_boost: 0,
            boost_upgrade: "Upgrade_GLAWorkerShoes",
            depth: 0,
        }
    }

    /// The interface of a worker.
    pub fn worker(data: Arc<SupplyTruckAIUpdateModuleData>, shoe_boost: Int) -> Self {
        Self {
            shoe_boost,
            ..Self::new(data)
        }
    }

    /// `isCurrentlyFerryingSupplies`.
    pub fn is_ferrying(&self) -> bool {
        matches!(self.state, ST_WANTING | ST_DOCKING)
    }

    /// What `SupplyTruckAIUpdate::xfer` writes after the base class. The
    /// machine's `crc` is empty.
    pub fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        if xfer.mode() != XferMode::Crc {
            xfer_version_one(xfer)?;
            let mut no_goal = (ObjectId::INVALID, Coord3D::default());
            xfer_machine(xfer, ST_BUSY, &mut self.state, &mut no_goal, |x, state| {
                if matches!(state, ST_WANTING | ST_REGROUPING | ST_DOCKING) {
                    xfer_version_one(x)?;
                }
                Ok(())
            })?;
        }
        xfer.xfer_object_id(&mut self.preferred_dock)?;
        xfer.xfer_int(&mut self.number_boxes)?;
        xfer.xfer_bool(&mut self.force_pending)
    }
}

impl SupplyTruckAiFacet for SupplyTruckAi {
    fn number_boxes(&self) -> Int {
        self.number_boxes
    }

    fn max_boxes(&self) -> Int {
        self.data.max_boxes
    }

    fn upgraded_supply_boost(&self, sim: &dyn SimView, ctx: ModuleContext) -> Int {
        if self.shoe_boost == 0 {
            return 0;
        }
        let Some(team) = sim.object(ctx.owner_slot).map(|o| o.team_id) else {
            return 0;
        };
        let rules = sim.rules();
        let shoes = rules
            .upgrade_center
            .lookup_upgrade(self.boost_upgrade, &rules.name_keys);
        match shoes {
            Some(shoes) if sim.player_has_upgrade(team, shoes.upgrade_mask()) != FALSE => {
                self.shoe_boost
            }
            _ => 0,
        }
    }

    fn lose_one_box(&mut self, _sim: &mut dyn SimApi, _ctx: ModuleContext) -> Bool {
        if self.number_boxes == 0 {
            return FALSE;
        }
        self.number_boxes = self.number_boxes.wrapping_sub(1);
        TRUE
    }

    fn gain_one_box(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, remaining: Int) -> Bool {
        if self.number_boxes >= self.data.max_boxes {
            return FALSE;
        }
        self.number_boxes = self.number_boxes.wrapping_add(1);
        if remaining == 0 {
            let scan = self.data.warehouse_scan_distance;
            let who = Gatherer {
                unit: ctx.owner_slot,
                number_boxes: self.number_boxes,
                preferred_dock: self.preferred_dock,
                scan_distance: scan_distance(sim, ctx, scan),
            };
            let _ = find_best_supply_warehouse(sim, &who);
        }
        TRUE
    }

    fn set_force_wanting_state(&mut self, wanting: Bool) {
        self.force_pending = wanting;
    }
}

/// `getWarehouseScanDistance`: a computer player looks twice as far.
fn scan_distance(sim: &dyn SimApi, ctx: ModuleContext, data: Real) -> Real {
    let human = sim
        .object(ctx.owner_slot)
        .is_some_and(|o| sim.player_is_human(o.team_id) != FALSE);
    if human {
        data
    } else {
        2.0 * data
    }
}

/// The machine's owner as a supply truck, borrowed for one statement.
fn truck(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut SupplyTruckAi {
    match &mut ai(sim, ctx).derived {
        DerivedAi::SupplyTruck(truck) => truck,
        DerivedAi::Worker(worker) => &mut worker.supply,
        DerivedAi::Chinook(chinook) => &mut chinook.supply,
        _ => panic!("a module without a supply truck machine"),
    }
}

fn is_idle(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    ai(sim, ctx).is_idle() != FALSE
}

/// `isAvailableForSupplying`.
pub(crate) fn is_available(sim: &dyn SimView, ctx: ModuleContext) -> bool {
    available(sim, ctx.mod_slot, ctx.owner_slot)
}

/// [`is_available`] of the AI module `mod_slot` of `owner`.
pub fn available(sim: &dyn SimView, mod_slot: ModuleSlot, owner: ObjectSlot) -> bool {
    let chinook = sim
        .resident_state(mod_slot)
        .and_then(|state| state.downcast_ref::<AiUpdate>())
        .is_some_and(|ai| matches!(ai.derived, DerivedAi::Chinook(_)));
    !chinook || chinook_ai_update::available_for_supplying(sim, mod_slot, owner)
}

/// `getSupplyTruckAIInterface()->getNumberBoxes()` of the unit's AI, read only, with the
/// AI module's slot; `None` without a supply truck machine.
pub fn truck_boxes(sim: &dyn SimView, owner: ObjectSlot) -> Option<(Int, ModuleSlot)> {
    let slot = sim.object(owner)?.ai_slot?;
    let ai = sim.resident_state(slot)?.downcast_ref::<AiUpdate>()?;
    let boxes = match &ai.derived {
        DerivedAi::SupplyTruck(t) => t.number_boxes(),
        DerivedAi::Worker(w) => w.supply.number_boxes(),
        DerivedAi::Chinook(c) => c.supply.number_boxes(),
        _ => return None,
    };
    Some((boxes, slot))
}

fn gatherer(sim: &mut dyn SimApi, ctx: ModuleContext) -> Gatherer {
    let t = truck(sim, ctx);
    let (number_boxes, preferred_dock, scan) = (
        t.number_boxes,
        t.preferred_dock,
        t.data.warehouse_scan_distance,
    );
    Gatherer {
        unit: ctx.owner_slot,
        number_boxes,
        preferred_dock,
        scan_distance: scan_distance(sim, ctx, scan),
    }
}

/// `Player::findClosestByKindOf` of the unit's player.
fn closest_of_kind(sim: &dyn SimApi, ctx: ModuleContext, kind: KindOfType) -> Option<ObjectSlot> {
    let team = sim.object(ctx.owner_slot)?.team_id;
    let mut closest = None;
    let mut best = Real::MAX;
    for slot in sim.controlling_player_objects(team) {
        if sim.object_is_kind_of(slot, kind) == FALSE {
            continue;
        }
        let distance = sim.partition_distance_squared(
            ctx.owner_slot,
            Some(slot),
            &Coord3D::default(),
            DistanceCalculationType::FromCenter2d,
        );
        if distance < best {
            closest = Some(slot);
            best = distance;
        }
    }
    closest
}

/// `RegroupingState::onEnter`: go back to base.
fn regroup(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    ai(sim, ctx).ignore_obstacle_id = ObjectId::INVALID;
    let found = [
        KindOfType::CashGenerator,
        KindOfType::CommandCenter,
        KindOfType::Structure,
    ]
    .into_iter()
    .find_map(|kind| closest_of_kind(sim, ctx, kind));
    let Some(home) = found else {
        return StateReturnType::Failure;
    };
    let distance = sim.partition_distance_squared(
        ctx.owner_slot,
        Some(home),
        &Coord3D::default(),
        DistanceCalculationType::FromBoundingSphere2d,
    );
    if distance < REGROUP_SUCCESS_DISTANCE_SQUARED {
        return StateReturnType::Continue;
    }
    let Some(center) = sim.object(home).map(|o| *o.thing.get_position()) else {
        return StateReturnType::Failure;
    };
    let options = FindPositionOptions {
        max_radius: 100.0,
        ..FindPositionOptions::default()
    };
    let Some(destination) = sim.find_position_around(&center, &options) else {
        return StateReturnType::Failure;
    };
    let mut parms = AiCommandParms::new(AiCommandType::MoveToPosition, CommandSourceType::FromAi);
    parms.pos = destination;
    ai_update::execute_command(sim, ctx, &parms);
    StateReturnType::Continue
}

fn on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, state: UnsignedInt) -> StateReturnType {
    match state {
        // `WorkerAIInterface::exitingSupplyTruckState`.
        ST_IDLE if matches!(ai(sim, ctx).derived, DerivedAi::Worker(_)) => {
            worker_ai_update::exiting_supply_truck_state(sim, ctx);
        }
        ST_BUSY => truck(sim, ctx).forced_busy_pending = FALSE,
        ST_WANTING | ST_DOCKING => truck(sim, ctx).force_pending = FALSE,
        ST_REGROUPING => return regroup(sim, ctx),
        _ => {}
    }
    StateReturnType::Continue
}

/// `SupplyTruckWantsToPickUpOrDeliverBoxesState::update`.
fn wanting(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    if !is_available(sim, ctx) {
        return StateReturnType::Failure;
    }
    let who = gatherer(sim, ctx);
    let best = if who.number_boxes > 0 {
        find_best_supply_center(sim, &who)
    } else {
        find_best_supply_warehouse(sim, &who)
    };
    let Some(dock) = best else {
        return StateReturnType::Failure;
    };
    let mut parms = AiCommandParms::new(AiCommandType::Dock, CommandSourceType::FromAi);
    parms.obj = Some(dock);
    ai_update::execute_command(sim, ctx, &parms);
    StateReturnType::Success
}

fn state_update(sim: &mut dyn SimApi, ctx: ModuleContext, state: UnsignedInt) -> StateReturnType {
    match state {
        ST_WANTING => wanting(sim, ctx),
        ST_REGROUPING if is_idle(sim, ctx) => StateReturnType::Success,
        _ => StateReturnType::Continue,
    }
}

/// The transition conditions of `state`, in their order.
fn condition(sim: &mut dyn SimApi, ctx: ModuleContext, state: UnsignedInt) -> Option<UnsignedInt> {
    let docking = ai(sim, ctx).machine.current_state_id() == state_id::DOCK;
    let idle = is_idle(sim, ctx);
    let neither = !idle && !docking;
    let forced_busy = truck(sim, ctx).forced_busy_pending != FALSE;
    let forced_wanting = truck(sim, ctx).force_pending != FALSE;
    let player = ai(sim, ctx).last_command_source == CommandSourceType::FromPlayer;
    // `ownerAvailableForSupplying`, asked of a docking unit only.
    let available = state == ST_DOCKING && is_available(sim, ctx) && idle;
    let list: &[(bool, UnsignedInt)] = match state {
        ST_BUSY => &[(idle, ST_IDLE), (docking, ST_DOCKING)],
        ST_IDLE => &[
            (forced_busy, ST_BUSY),
            (forced_wanting, ST_WANTING),
            (docking, ST_DOCKING),
            (neither, ST_BUSY),
        ],
        ST_WANTING => &[(docking, ST_DOCKING), (neither, ST_BUSY)],
        ST_REGROUPING => &[(player, ST_BUSY)],
        _ => &[(forced_busy, ST_BUSY), (available, ST_WANTING), (neither, ST_BUSY)],
    };
    list.iter().find(|c| c.0).map(|c| c.1)
}

/// `internalSetState`.
fn set_state(sim: &mut dyn SimApi, ctx: ModuleContext, state: UnsignedInt) -> StateReturnType {
    truck(sim, ctx).state = state;
    let status = on_enter(sim, ctx, state);
    finish(sim, ctx, state, status)
}

/// `friend_checkForTransitions`.
fn finish(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    ran: UnsignedInt,
    mut status: StateReturnType,
) -> StateReturnType {
    let t = truck(sim, ctx);
    let state = t.state;
    if state != ran {
        status = StateReturnType::Continue;
    }
    t.depth = t.depth.wrapping_add(1);
    let result = if t.depth >= 20 {
        StateReturnType::Failure
    } else {
        let next = match status {
            StateReturnType::Success if state == ST_REGROUPING => Some(ST_WANTING),
            StateReturnType::Failure if state == ST_WANTING => Some(ST_REGROUPING),
            StateReturnType::Success | StateReturnType::Failure => Some(ST_BUSY),
            StateReturnType::Continue => condition(sim, ctx, state),
            _ => None,
        };
        match next {
            Some(next) => set_state(sim, ctx, next),
            None => status,
        }
    };
    let t = truck(sim, ctx);
    t.depth = t.depth.saturating_sub(1);
    result
}

/// `StateMachine::updateStateMachine` of the supply truck machine.
pub fn update_machine(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let state = truck(sim, ctx).state;
    if state == INVALID_STATE_ID {
        return;
    }
    let status = state_update(sim, ctx, state);
    let _ = finish(sim, ctx, state, status);
}

/// `SupplyTruckAIUpdate::update`: the supply machine, then the base. No state of
/// the machine sleeps, so the module wakes every frame.
pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
    update_machine(sim, ctx);
    let _ = ai_update::update(sim, ctx);
    UpdateSleepTime::NONE
}

/// `privateIdle` and `privateDock`.
pub fn do_command(sim: &mut dyn SimApi, ctx: ModuleContext, parms: &AiCommandParms) {
    if !ai_update::is_allowed_to_respond(sim, ctx, parms) {
        return;
    }
    let player = parms.source == CommandSourceType::FromPlayer;
    if parms.cmd == AiCommandType::Idle && player {
        truck(sim, ctx).forced_busy_pending = TRUE;
    }
    ai_update::base_command(sim, ctx, parms);
    if parms.cmd == AiCommandType::Dock && player {
        if let Some(dock) = parms.obj.filter(|&id| sim.find_object(id).is_some()) {
            truck(sim, ctx).preferred_dock = dock;
        }
    }
}

pub fn create_supply_truck_ai_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let data: &dyn Any = data.as_any();
    let typed = data
        .downcast_ref::<SupplyTruckAIUpdateModuleData>()
        .expect("SupplyTruckAIUpdate data type mismatch");
    let mut ai = AiUpdate::new(Arc::new(typed.ai.clone()));
    ai.derived = DerivedAi::SupplyTruck(Box::new(SupplyTruckAi::new(Arc::new(typed.clone()))));
    Box::new(ai)
}
