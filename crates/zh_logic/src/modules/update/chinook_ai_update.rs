//! `PKT-312`: `ChinookAIUpdate`: the module data, flight status, takeoff and
//! landing, the evacuation orders, the states `ChinookAIStateMachine` adds,
//! the frame update, orders and `xfer`.
//!
//! Packet doc: `packets/phase5/PKT-312_ChinookAIUpdate.md`. Golden test:
//! `tests/ai/golden_s15_supply_gather.rs`.
//!
//! The module is an `AIUpdateInterface` with [`DerivedAi::Chinook`], which holds
//! a [`SupplyTruckAi`]. Its states have the ids of [`state_id`]; their members
//! are in [`ChinookStates`] and in `MoveStates::chinook`.
//!
//! The combat drop (`ChinookCombatDropState`) takes its ropes from the
//! `RopeStart` and `RopeEnd` bones of the drawable's pristine state; without
//! them it fails on entering, as the reference does headless. The rope
//! drawables are the client's ([`crate::sim::ClientSink::on_rope_create`]); the
//! state keeps their ids for the save. Guard test: `tests/updates/chinook_drop_sim.rs`.
//!
//! Left out: the rotor wash (client random stream and particles).
//! `getBuildingToNotPathAround` is left to its seam. Healing at an airfield:
//! `chinook_airfield_heal_sim.rs`.
//!
//! The reference's passenger dumping is kept: an order to move and evacuate
//! always unloads, whether or not anyone asked to get out.

use std::any::Any;
use std::sync::Arc;

use crate::ai::ai_state_machine as machine;
use crate::ai::ai_states::movement;
use crate::ai::seams::AiActionQuery;
use crate::player::action_manager::ai_may_act_on;
use crate::arena::{ModuleContext, ModuleSlot, ObjectSlot};
use crate::modules::module::{BehaviorModule, CommandSourceType, ExitDoorType, ModuleData};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{
    angular_velocity, ascii, boolean, duration, int, real, rgb, uint, velocity,
};
use crate::modules::module_data::FieldText;
use crate::modules::module_factory::ModuleParseContext;
use crate::modules::update::ai_update::{
    self, ai, AiCommandParms, AiCommandType, AiUpdate, DerivedAi,
};
use crate::modules::update::hack_internet_ai_update;
use crate::modules::update::supply_truck_ai_update::{
    self, SupplyTruckAIUpdateModuleData, SupplyTruckAi,
};
use crate::pathfinder::pathfind_constants::PathfindLayerEnum;
use crate::rules::disabled_types::DisabledType;
use crate::rules::kind_of::KindOfType;
use crate::combat::locomotor_set::LocomotorSetType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{FindPositionOptions, SimApi, SimView};
use zh_common::core::state_machine::{StateId, StateReturnType};
use zh_common::ini::{IniError, IniReader};
use zh_common::ini::LOGICFRAMES_PER_SECOND;
use zh_common::math::{gm_fabsf, Coord3D, Matrix3D, RGBColor};
use zh_common::types::{
    Bool, DrawableId, Int, ObjectId, Real, UnsignedInt, UpdateSleepTime, XferVersion, FALSE,
    TRUE,
};
use zh_common::xfer::{Xfer, XferError, XferMode};

/// `m_rappelSpeed`. `None` when the data does not set it: the reference's default is
/// `|gravity| * LOGICFRAMES_PER_SECOND * 0.5`, from the gravity in force at parse time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RappelSpeed(pub Option<Real>);

impl RappelSpeed {
    pub fn value(self, gravity: Real) -> Real {
        self.0.unwrap_or(gravity.abs() * 30.0 * 0.5)
    }
}

impl FieldText for RappelSpeed {
    fn field_text(&self) -> String {
        self.0.map(|v| v.field_text()).unwrap_or_default()
    }

    fn field_text_at(&self, gravity: Real) -> String {
        self.value(gravity).field_text()
    }
}

fn rappel(
    v: &mut RappelSpeed,
    r: &mut IniReader<'_>,
    _: &ModuleParseContext<'_>,
) -> Result<(), IniError> {
    let mut speed = 0.0;
    r.parse_velocity_real(&mut speed)?;
    *v = RappelSpeed(Some(speed));
    Ok(())
}

module_data! {
    /// `ChinookAIUpdateModuleData`.
    ChinookAIUpdateModuleData = "ChinookAIUpdate";
    part supply: SupplyTruckAIUpdateModuleData = SupplyTruckAIUpdateModuleData::new;
    "RappelSpeed" => rappel_speed: RappelSpeed = RappelSpeed(None), rappel;
    "RopeDropSpeed" => rope_drop_speed: Real = 1e10, velocity;
    "RopeName" => rope_name: String = "GenericRope".to_owned(), ascii;
    "RopeFinalHeight" => rope_final_height: Real = 0.0, real;
    "RopeWidth" => rope_width: Real = 0.5, real;
    "RopeWobbleLen" => rope_wobble_len: Real = 10.0, real;
    "RopeWobbleAmplitude" => rope_wobble_amp: Real = 1.0, real;
    "RopeWobbleRate" => rope_wobble_rate: Real = 0.1, angular_velocity;
    "RopeColor" => rope_color: RGBColor = RGBColor { red: 0.9, green: 0.8, blue: 0.7 }, rgb;
    "NumRopes" => num_ropes: UnsignedInt = 4, uint;
    "PerRopeDelayMin" => per_rope_delay_min: UnsignedInt = 0x7fff_ffff, duration;
    "PerRopeDelayMax" => per_rope_delay_max: UnsignedInt = 0x7fff_ffff, duration;
    "MinDropHeight" => min_drop_height: Real = 30.0, real;
    "WaitForRopesToDrop" => wait_for_ropes_to_drop: Bool = TRUE, boolean;
    "RotorWashParticleSystem" => rotor_wash_particle_system: String = String::new(), ascii;
    "UpgradedSupplyBoost" => upgraded_supply_boost: Int = 0, int;
}

/// `ChinookFlightStatus`.
pub const TAKING_OFF_STATUS: Int = 0;
pub const FLYING: Int = 1;
pub const DOING_COMBAT_DROP: Int = 2;
pub const LANDING_STATUS: Int = 3;
pub const LANDED: Int = 4;

/// `ChinookAIStateType`.
pub mod state_id {
    use zh_common::core::state_machine::StateId;

    pub const TAKING_OFF: StateId = 1001;
    pub const LANDING: StateId = 1002;
    pub const MOVE_TO_AND_LAND: StateId = 1003;
    pub const MOVE_TO_AND_EVAC: StateId = 1004;
    pub const LAND_AND_EVAC: StateId = 1005;
    pub const EVAC_AND_TAKEOFF: StateId = 1006;
    pub const MOVE_TO_AND_EVAC_AND_EXIT: StateId = 1007;
    pub const LAND_AND_EVAC_AND_EXIT: StateId = 1008;
    pub const EVAC_AND_EXIT: StateId = 1009;
    pub const TAKEOFF_AND_EXIT: StateId = 1010;
    pub const HEAD_OFF_MAP: StateId = 1011;
    pub const MOVE_TO_COMBAT_DROP: StateId = 1012;
    pub const DO_COMBAT_DROP: StateId = 1013;
    pub const MOVE_TO_AND_EVAC_AND_EXIT_INIT: StateId = 1014;
}
use state_id as s;

/// How many state ids from `TAKING_OFF` on the machine adds.
pub const STATE_COUNT: usize = 14;

/// The slot of an added state's members.
pub fn state_index(id: StateId) -> Option<usize> {
    (s::TAKING_OFF..=s::MOVE_TO_AND_EVAC_AND_EXIT_INIT)
        .contains(&id)
        .then(|| (id - s::TAKING_OFF) as usize)
}

/// The success and failure targets `ChinookAIStateMachine` gives its states.
pub fn state_links(id: StateId) -> Option<(StateId, StateId)> {
    use crate::ai::ai_state_machine::state_id::IDLE;
    state_index(id)?;
    let success = match id {
        s::MOVE_TO_COMBAT_DROP => s::DO_COMBAT_DROP,
        s::MOVE_TO_AND_LAND => s::LANDING,
        s::MOVE_TO_AND_EVAC => s::LAND_AND_EVAC,
        s::LAND_AND_EVAC => s::EVAC_AND_TAKEOFF,
        s::EVAC_AND_TAKEOFF => s::TAKING_OFF,
        s::MOVE_TO_AND_EVAC_AND_EXIT_INIT => s::MOVE_TO_AND_EVAC_AND_EXIT,
        s::MOVE_TO_AND_EVAC_AND_EXIT => s::LAND_AND_EVAC_AND_EXIT,
        s::LAND_AND_EVAC_AND_EXIT => s::EVAC_AND_EXIT,
        s::EVAC_AND_EXIT => s::TAKEOFF_AND_EXIT,
        s::TAKEOFF_AND_EXIT => s::HEAD_OFF_MAP,
        _ => IDLE,
    };
    Some((success, IDLE))
}

/// What `initRopeParms` gives a rope drawable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RopeParms {
    pub length: Real,
    pub width: Real,
    pub color: RGBColor,
    pub wobble_len: Real,
    pub wobble_amp: Real,
    pub wobble_rate: Real,
}

/// `ChinookCombatDropState::RopeInfo`. The fields are in `xfer` order.
#[derive(Debug, Clone, PartialEq)]
pub struct RopeInfo {
    /// `ropeDrawable`: `None` when no drawable was made (no rope template). The id
    /// is the client's, or `INVALID` when it made none.
    pub rope_drawable: Option<DrawableId>,
    pub drop_start_mtx: Matrix3D,
    /// Left unset by the reference when there is no drawable; zero here.
    pub rope_speed: Real,
    pub rope_len: Real,
    pub rope_len_max: Real,
    pub next_drop_time: UnsignedInt,
    pub rappeller_ids: Vec<ObjectId>,
}

impl Default for RopeInfo {
    fn default() -> Self {
        Self {
            rope_drawable: None,
            drop_start_mtx: Matrix3D::identity(),
            rope_speed: 0.0,
            rope_len: 0.0,
            rope_len_max: 0.0,
            next_drop_time: 0,
            rappeller_ids: Vec::new(),
        }
    }
}

impl RopeInfo {
    fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        // A save always writes the drawable's id; a load finds the drawable by it.
        let mut id = self.rope_drawable.unwrap_or(DrawableId::INVALID);
        xfer.xfer_drawable_id(&mut id)?;
        xfer.xfer_matrix3d(&mut self.drop_start_mtx)?;
        xfer.xfer_real(&mut self.rope_speed)?;
        xfer.xfer_real(&mut self.rope_len)?;
        xfer.xfer_real(&mut self.rope_len_max)?;
        xfer.xfer_unsigned_int(&mut self.next_drop_time)?;
        xfer.xfer_stl_object_id_vec(&mut self.rappeller_ids)?;
        if xfer.mode() == XferMode::Load {
            self.rope_drawable = (id != DrawableId::INVALID).then_some(id);
        }
        Ok(())
    }
}

/// The members of the added state objects that do not move.
#[derive(Debug, Clone, Default)]
pub struct ChinookStates {
    /// `m_destLoc` of each takeoff or landing state.
    pub destinations: [Coord3D; STATE_COUNT],
    /// The members of `ChinookMoveToBldgState`.
    pub old_preferred_height: Real,
    pub new_preferred_height: Real,
    pub dest_z: Real,
    /// `m_ropes` of `ChinookCombatDropState`.
    pub ropes: Vec<RopeInfo>,
}

fn is_landing_state(id: StateId) -> bool {
    matches!(id, s::LANDING | s::LAND_AND_EVAC | s::LAND_AND_EVAC_AND_EXIT)
}

/// Whether the state is a plain `AIMoveToState`.
pub fn is_move_state(id: StateId) -> bool {
    matches!(
        id,
        s::MOVE_TO_AND_LAND | s::MOVE_TO_AND_EVAC | s::MOVE_TO_AND_EVAC_AND_EXIT
    )
}

impl ChinookStates {
    /// `State::xfer` of the added states that are not `AIMoveToState`.
    pub fn xfer(&mut self, id: StateId, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version: XferVersion = 1;
        match id {
            // Their `xfer` is empty.
            s::EVAC_AND_TAKEOFF | s::EVAC_AND_EXIT | s::HEAD_OFF_MAP => Ok(()),
            s::MOVE_TO_AND_EVAC_AND_EXIT_INIT => xfer.xfer_version(&mut version, 1),
            s::MOVE_TO_COMBAT_DROP => {
                xfer.xfer_version(&mut version, 1)?;
                xfer.xfer_real(&mut self.old_preferred_height)?;
                xfer.xfer_real(&mut self.new_preferred_height)?;
                xfer.xfer_real(&mut self.dest_z)
            }
            s::DO_COMBAT_DROP => {
                version = 2;
                xfer.xfer_version(&mut version, 2)?;
                let mut count = self.ropes.len() as Int;
                xfer.xfer_int(&mut count)?;
                if version >= 2 {
                    if xfer.mode() == XferMode::Load {
                        if !self.ropes.is_empty() {
                            return Err(XferError::InvalidData);
                        }
                        self.ropes = vec![RopeInfo::default(); count.max(0) as usize];
                    }
                    for rope in &mut self.ropes {
                        rope.xfer(xfer)?;
                    }
                }
                Ok(())
            }
            _ => {
                xfer.xfer_version(&mut version, 1)?;
                if let Some(index) = state_index(id) {
                    xfer.xfer_coord3d(&mut self.destinations[index])?;
                }
                let mut landing = Bool::from(is_landing_state(id));
                xfer.xfer_bool(&mut landing)
            }
        }
    }
}

/// The members `ChinookAIUpdate` adds to its base.
#[derive(Debug, Clone)]
pub struct ChinookAi {
    pub data: Arc<ChinookAIUpdateModuleData>,
    pub supply: SupplyTruckAi,
    /// `m_pendingCommand`, if `m_hasPendingCommand`.
    pub pending: Option<AiCommandParms>,
    pub flight_status: Int,
    pub airfield_for_healing: ObjectId,
    pub original_pos: Coord3D,
    /// The contain module's `hasObjectsWantingToEnterOrExit`, mirrored here by
    /// [`note_passengers_waiting`] so that `isIdle` can answer without the world.
    pub passengers_waiting: bool,
}

impl ChinookAi {
    /// What `ChinookAIUpdate::xfer` writes after the supply truck.
    pub fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        hack_internet_ai_update::xfer_pending_command(&mut self.pending, xfer)?;
        xfer.xfer_int(&mut self.flight_status)?;
        xfer.xfer_object_id(&mut self.airfield_for_healing)?;
        xfer.xfer_coord3d(&mut self.original_pos)
    }
}

fn chinook(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut ChinookAi {
    match &mut ai(sim, ctx).derived {
        DerivedAi::Chinook(chinook) => chinook,
        _ => panic!("a module without the chinook states"),
    }
}

fn status(sim: &mut dyn SimApi, ctx: ModuleContext) -> Int {
    chinook(sim, ctx).flight_status
}

/// What a contain module says after its list of wanters changed. Only a chinook
/// listens.
pub fn note_passengers_waiting(sim: &mut dyn SimApi, container: ObjectSlot, waiting: bool) {
    let Some(module) = sim.object(container).and_then(|o| o.ai_slot) else {
        return;
    };
    if let Some(DerivedAi::Chinook(chinook)) = sim
        .resident_state_mut(module)
        .and_then(|state| state.downcast_mut::<AiUpdate>())
        .map(|ai| &mut ai.derived)
    {
        chinook.passengers_waiting = waiting;
    }
}

/// `ChinookAIUpdate::isAvailableForSupplying`.
pub fn is_available_for_supplying(sim: &dyn SimView, ctx: ModuleContext) -> bool {
    available_for_supplying(sim, ctx.mod_slot, ctx.owner_slot)
}

/// [`is_available_for_supplying`] of the AI module `mod_slot` of `owner`.
pub fn available_for_supplying(sim: &dyn SimView, mod_slot: ModuleSlot, owner: ObjectSlot) -> bool {
    let waiting = match sim
        .resident_state(mod_slot)
        .and_then(|state| state.downcast_ref::<AiUpdate>())
        .map(|ai| &ai.derived)
    {
        Some(DerivedAi::Chinook(chinook)) => chinook.passengers_waiting,
        _ => panic!("a module without the chinook states"),
    };
    sim.object_has_contain(owner) != FALSE
        && !waiting
        && sim.contain_count(owner) == 0
        && sim.contain_is_special_overlord_style(owner) == FALSE
}

/// `setMyState`.
fn set_my_state(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    state: StateId,
    target: Option<ObjectId>,
    pos: Option<&Coord3D>,
    source: CommandSourceType,
) {
    machine::clear(sim, ctx);
    ai_update::set_goal_object(sim, ctx, target);
    if let Some(pos) = pos {
        ai_update::set_goal_position_clipped(sim, ctx, pos, source);
    }
    ai_update::set_command_source(sim, ctx, source);
    machine::set_state(sim, ctx, state);
}

fn position(sim: &dyn SimApi, ctx: ModuleContext) -> Coord3D {
    sim.object(ctx.owner_slot)
        .map(|o| *o.thing.get_position())
        .unwrap_or_default()
}

/// A free spot near `center`, within 100 bounding radii of `of`.
fn spot_near(sim: &mut dyn SimApi, of: Option<ObjectSlot>, center: &Coord3D) -> Option<Coord3D> {
    let radius = of
        .and_then(|slot| sim.object(slot))
        .map_or(0.0, |o| o.geometry.get_bounding_circle_radius());
    let options = FindPositionOptions {
        max_radius: radius * 100.0,
        ..FindPositionOptions::default()
    };
    sim.find_position_around(center, &options)
}

fn distance_squared(a: &Coord3D, b: &Coord3D) -> Real {
    let (x, y, z) = (a.x - b.x, a.y - b.y, a.z - b.z);
    x * x + y * y + z * z
}

/// `ChinookAIUpdate::aiDoCommand`, with the private orders it overrides.
pub fn do_command(sim: &mut dyn SimApi, ctx: ModuleContext, parms: &AiCommandParms) {
    use AiCommandType as C;
    let owner = ctx.owner_slot;
    if cfg!(feature = "retail-crc") || !matches!(parms.cmd, C::Evacuate | C::Exit) {
        set_airfield_for_healing(sim, ctx, ObjectId::INVALID);
    }
    if !ai_update::is_allowed_to_respond(sim, ctx, parms) {
        return;
    }
    let flight = status(sim, ctx);
    if matches!(flight, TAKING_OFF_STATUS | LANDING_STATUS | DOING_COMBAT_DROP) {
        chinook(sim, ctx).pending = Some(parms.clone());
        return;
    }
    // The state entered first, with the order held back until idle.
    let mut first = None;
    match parms.cmd {
        C::Idle | C::Busy | C::FollowExitProductionPath => {}
        C::Enter if cfg!(not(feature = "retail-crc")) => {
            if let Some(target) = parms.obj.filter(|&id| sim.find_object(id).is_some()) {
                if target == ctx.owner_id
                    || !ai_may_act_on(
                        sim,
                        AiActionQuery::Enter,
                        ctx.owner_id,
                        target,
                        parms.source,
                    )
                {
                    return;
                }
            }
        }
        C::MoveToPositionAndEvacuate | C::MoveToPositionAndEvacuateAndExit => {
            if distance_squared(&position(sim, ctx), &parms.pos) > 3.0 * 3.0 && flight == LANDED {
                first = Some(s::TAKING_OFF);
            } else {
                let next = if parms.cmd == C::MoveToPositionAndEvacuate {
                    s::MOVE_TO_AND_EVAC
                } else {
                    s::MOVE_TO_AND_EVAC_AND_EXIT_INIT
                };
                let from_ai = CommandSourceType::FromAi;
                set_my_state(sim, ctx, next, None, Some(&parms.pos), from_ai);
                return;
            }
        }
        C::Exit | C::Evacuate => {
            if flight != LANDED {
                first = Some(s::LANDING);
            }
        }
        _ => {
            if flight != FLYING {
                first = Some(s::TAKING_OFF);
            }
        }
    }
    if let Some(first) = first {
        chinook(sim, ctx).pending = Some(parms.clone());
        set_my_state(sim, ctx, first, None, None, CommandSourceType::FromAi);
        return;
    }
    chinook(sim, ctx).pending = None;
    let target = parms.obj.filter(|&id| sim.find_object(id).is_some());
    match parms.cmd {
        C::GetRepaired => get_repaired(sim, ctx, target, parms.source),
        C::CombatDrop => combat_drop(sim, ctx, target, &parms.pos, parms.source),
        C::AttackObject | C::ForceAttackObject | C::AttackPosition => {
            if sim.object_is_kind_of(owner, KindOfType::CanAttack) == FALSE {
                return;
            }
            order_passengers(sim, ctx, parms);
            ai_update::base_command(sim, ctx, parms);
        }
        C::Idle => {
            if let Some(rider) = rider(sim, ctx) {
                sim.ai_idle(rider, parms.source);
            }
            supply_truck_ai_update::do_command(sim, ctx, parms);
        }
        _ => supply_truck_ai_update::do_command(sim, ctx, parms),
    }
}

/// `privateGetRepaired`.
fn get_repaired(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    depot: Option<ObjectId>,
    source: CommandSourceType,
) {
    if matches!(status(sim, ctx), LANDING_STATUS | LANDED) {
        return;
    }
    let Some(depot) = depot else {
        return;
    };
    let query = AiActionQuery::GetRepairedAt;
    if !ai_may_act_on(sim, query, ctx.owner_id, depot, source) {
        return;
    }
    set_airfield_for_healing(sim, ctx, depot);
    let slot = sim.find_object(depot);
    let Some(mut pos) = slot
        .and_then(|s| sim.object(s))
        .map(|o| *o.thing.get_position())
    else {
        return;
    };
    if let Some(found) = spot_near(sim, slot, &pos) {
        pos = found;
    }
    set_my_state(sim, ctx, s::MOVE_TO_AND_LAND, None, Some(&pos), source);
}

/// `privateCombatDrop`.
fn combat_drop(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    target: Option<ObjectId>,
    pos: &Coord3D,
    source: CommandSourceType,
) {
    if let Some(target) = target {
        if source == CommandSourceType::FromPlayer
            && !ai_may_act_on(sim, AiActionQuery::CombatDropInto, ctx.owner_id, target, source)
        {
            return;
        }
    }
    let mut local = *pos;
    if target.is_none() {
        if let Some(found) = spot_near(sim, Some(ctx.owner_slot), &local) {
            local = found;
        }
    }
    set_my_state(sim, ctx, s::MOVE_TO_COMBAT_DROP, target, Some(&local), source);
}

/// `friend_getRider` of the contain module.
fn rider(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<ObjectSlot> {
    let mut rider = None;
    sim.with_contain(ctx.owner_slot, &mut |m, sim, _| {
        if let Some(contain) = m.as_contain() {
            rider = contain.get_rider_slot(sim);
        }
    });
    rider
}

fn is_hampered(sim: &dyn SimApi, slot: ObjectSlot) -> bool {
    sim.object(slot).is_some_and(|o| {
        [
            DisabledType::Hacked,
            DisabledType::Emp,
            DisabledType::Subdued,
            DisabledType::Paralyzed,
        ]
        .into_iter()
        .any(|t| o.is_disabled_by_type(t) != FALSE)
    })
}

/// What the three attack overrides do before the base's order: a player's or a
/// script's attack is also given to the infantry allowed to fire, then to a
/// portable structure riding on top.
fn order_passengers(sim: &mut dyn SimApi, ctx: ModuleContext, parms: &AiCommandParms) {
    let owner = ctx.owner_slot;
    if sim.object_has_contain(owner) == FALSE
        || !matches!(
            parms.source,
            CommandSourceType::FromPlayer | CommandSourceType::FromScript
        )
    {
        return;
    }
    let victim = parms.obj.and_then(|id| sim.find_object(id));
    for id in sim.contain_items(owner) {
        let Some(passenger) = sim.find_object(id) else {
            continue;
        };
        if sim.contain_is_passenger_allowed_to_fire(owner, id) == FALSE
            || sim.object_is_kind_of(passenger, KindOfType::Infantry) == FALSE
            || (sim.object_is_kind_of(passenger, KindOfType::PortableStructure) != FALSE
                && is_hampered(sim, passenger))
        {
            continue;
        }
        attack(sim, passenger, victim, parms);
    }
    if let Some(rider) = rider(sim, ctx) {
        if sim.object_is_kind_of(rider, KindOfType::PortableStructure) != FALSE
            && !is_hampered(sim, rider)
        {
            attack(sim, rider, victim, parms);
        }
    }
}

fn attack(
    sim: &mut dyn SimApi,
    unit: ObjectSlot,
    victim: Option<ObjectSlot>,
    parms: &AiCommandParms,
) {
    if sim.has_ai(unit) == FALSE {
        return;
    }
    let (shots, source) = (parms.int_value, parms.source);
    match (parms.cmd, victim) {
        (AiCommandType::AttackObject, Some(victim)) => {
            sim.ai_attack_object(unit, victim, shots, source);
        }
        (AiCommandType::ForceAttackObject, Some(victim)) => {
            sim.ai_force_attack_object(unit, victim, shots, source);
        }
        (AiCommandType::AttackPosition, _) => {
            sim.ai_attack_position(unit, &parms.pos, shots, source);
        }
        _ => {}
    }
}

/// While there is a victim, idle passengers are told to attack it too.
fn share_victim(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let owner = ctx.owner_slot;
    let victim = ai(sim, ctx).current_victim_id;
    let Some(victim) = sim.find_object(victim) else {
        return;
    };
    if sim.contain_is_passenger_allowed_to_fire(owner, ObjectId::INVALID) == FALSE {
        return;
    }
    let mut parms = AiCommandParms::new(AiCommandType::AttackObject, CommandSourceType::FromAi);
    parms.int_value = 999;
    for id in sim.contain_items(owner) {
        let Some(passenger) = sim.find_object(id) else {
            continue;
        };
        if sim.ai_current_victim(passenger).is_none() {
            attack(sim, passenger, Some(victim), &parms);
        }
    }
}

/// `getPP`: the airfield with this id while it lives, and the first of its
/// behaviours with a parking place interface (unlike the jet's, a sold airfield
/// still serves).
fn get_pp(sim: &dyn SimApi, id: ObjectId) -> Option<ObjectSlot> {
    let slot = sim.find_object(id)?;
    let airfield = sim.object(slot)?;
    if airfield.is_effectively_dead() != FALSE
        || sim.object_is_kind_of(slot, KindOfType::FsAirfield) == FALSE
    {
        return None;
    }
    airfield.parking_slot.map(|_| slot)
}

/// `pp->setHealee(getObject(), add)`.
fn set_healee(sim: &mut dyn SimApi, ctx: ModuleContext, airfield: ObjectSlot, add: Bool) {
    let owner = ctx.owner_slot;
    sim.with_parking_place(airfield, &mut |pp, sim, pctx| {
        pp.set_healee(sim, pctx, owner, add);
    });
}

/// `setAirfieldForHealing`: leaves the old airfield's healing list first.
fn set_airfield_for_healing(sim: &mut dyn SimApi, ctx: ModuleContext, id: ObjectId) {
    let old = chinook(sim, ctx).airfield_for_healing;
    if old != ObjectId::INVALID && old != id {
        if let Some(airfield) = get_pp(sim, old) {
            set_healee(sim, ctx, airfield, FALSE);
        }
    }
    chinook(sim, ctx).airfield_for_healing = id;
}

/// The healing part of `ChinookAIUpdate::update`: landed at the airfield it
/// heals, and once whole it takes off (and, outside a retail build, heads for
/// the airfield's rally point).
fn heal_at_airfield(sim: &mut dyn SimApi, ctx: ModuleContext, waiting: bool) {
    let airfield_id = chinook(sim, ctx).airfield_for_healing;
    let Some(airfield) = get_pp(sim, airfield_id) else {
        set_airfield_for_healing(sim, ctx, ObjectId::INVALID);
        return;
    };
    let owner = ctx.owner_slot;
    let landed = status(sim, ctx) == LANDED;
    let healed = landed
        && (cfg!(feature = "retail-crc") || !waiting)
        && chinook(sim, ctx).pending.is_none()
        && sim.object_health(owner) == sim.object_max_health(owner);
    if !healed {
        set_healee(sim, ctx, airfield, Bool::from(landed));
        return;
    }
    set_healee(sim, ctx, airfield, FALSE);
    set_my_state(sim, ctx, s::TAKING_OFF, None, None, CommandSourceType::FromAi);
    if !cfg!(feature = "retail-crc") {
        if let Some(rally) = sim.exit_rally_point(airfield) {
            let mut parms =
                AiCommandParms::new(AiCommandType::MoveToPosition, CommandSourceType::FromAi);
            parms.pos = rally;
            ai_update::execute_command(sim, ctx, &parms);
        }
    }
}

/// `ChinookAIUpdate::update`.
pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
    let has_contain = sim.object_has_contain(ctx.owner_slot) != FALSE;
    let waiting = has_contain && chinook(sim, ctx).passengers_waiting;
    heal_at_airfield(sim, ctx, waiting);
    if has_contain {
        // `SupplyTruckAIUpdate::isIdle`, which is the base's: the held back
        // order and the waiting passengers do not count.
        if ai(sim, ctx).is_base_idle() != FALSE {
            let flight = status(sim, ctx);
            if let Some(parms) = chinook(sim, ctx).pending.take() {
                ai_update::execute_command(sim, ctx, &parms);
            } else if waiting && flight != LANDED {
                set_my_state(sim, ctx, s::LANDING, None, None, CommandSourceType::FromAi);
            } else if !waiting
                && flight == LANDED
                && chinook(sim, ctx).airfield_for_healing == ObjectId::INVALID
            {
                set_my_state(sim, ctx, s::TAKING_OFF, None, None, CommandSourceType::FromAi);
            }
        }
        if sim.frame() % 10 == 1 {
            share_victim(sim, ctx);
        }
    }
    supply_truck_ai_update::update(sim, ctx)
}

/// `ChinookTakeoffOrLandingState::onEnter`.
fn flight_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    let owner = ctx.owner_slot;
    let landing = is_landing_state(id);
    let unit = chinook(sim, ctx);
    unit.flight_status = if landing {
        LANDING_STATUS
    } else {
        TAKING_OFF_STATUS
    };
    if landing && unit.supply.number_boxes > 0 {
        unit.supply.number_boxes = 0;
    }
    sim.physics_scrub_velocity_2d(owner, 0.0);
    ai_update::choose_locomotor_set(sim, ctx, LocomotorSetType::Normal);
    let mut height = 0.0;
    if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
        locomotor.set_use_precise_z_pos(TRUE);
        locomotor.set_ultra_accurate(TRUE);
        height = locomotor.get_preferred_height();
    }
    let mut dest = position(sim, ctx);
    let mut layer = sim.get_highest_layer_for_destination(&dest, TRUE);
    dest.z = sim.get_layer_height(dest.x, dest.y, layer);
    if landing {
        if let Some(found) = spot_near(sim, Some(owner), &dest) {
            dest = found;
            sim.pathfinder_adjust_to_landing_destination(owner, &mut dest);
        }
        // The spot found is on the ground; look again for a bridge over it.
        let mut probe = dest;
        probe.z = position(sim, ctx).z;
        layer = sim.get_highest_layer_for_destination(&probe, TRUE);
        dest.z = sim.get_layer_height(dest.x, dest.y, layer);
        sim.set_object_layer(owner, layer);
    } else {
        dest.z += height;
        sim.set_object_layer(owner, PathfindLayerEnum::Ground);
    }
    if let Some(index) = state_index(id) {
        ai(sim, ctx).machine.chinook_states.destinations[index] = dest;
    }
    StateReturnType::Continue
}

fn is_dead(sim: &dyn SimApi, ctx: ModuleContext) -> bool {
    sim.object(ctx.owner_slot)
        .is_some_and(|o| o.is_effectively_dead() != FALSE)
}

fn set_rider8(sim: &mut dyn SimApi, ctx: ModuleContext) {
    if let Some(o) = sim.object_mut(ctx.owner_slot) {
        o.status.set(ObjectStatusType::Rider8 as Int, 1);
    }
}

/// `MAX_BONES` of the combat drop.
const MAX_ROPE_BONES: usize = 32;

/// `getPotentialRappeller`: the first rider that can rappel.
fn potential_rappeller(sim: &dyn SimApi, owner: ObjectSlot) -> Option<ObjectSlot> {
    if sim.object_has_contain(owner) == FALSE {
        return None;
    }
    sim.contain_items(owner)
        .into_iter()
        .filter_map(|id| sim.find_object(id))
        .find(|&rider| sim.object_is_kind_of(rider, KindOfType::CanRappel) != FALSE)
}

/// `ChinookCombatDropState::onEnter`.
fn drop_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    if sim.object_has_drawable(owner) == FALSE {
        return StateReturnType::Failure;
    }
    let data = chinook(sim, ctx).data.clone();
    sim.set_disabled(owner, DisabledType::Held);
    let unit = chinook(sim, ctx);
    unit.flight_status = DOING_COMBAT_DROP;
    // `while (loseOneBox())`.
    if unit.supply.number_boxes > 0 {
        unit.supply.number_boxes = 0;
    }
    let now = sim.frame();
    let has_rope_template = !data.rope_name.is_empty()
        && sim.rules().thing_factory.find_template(&data.rope_name).is_some();

    let rope_pos: Vec<Coord3D> = sim
        .pristine_bone_transforms_indexed(owner, "RopeStart", 1, MAX_ROPE_BONES)
        .iter()
        .map(Matrix3D::get_translation)
        .collect();
    let drop_mtx = sim.pristine_bone_transforms_indexed(owner, "RopeEnd", 1, MAX_ROPE_BONES);

    let mut num_ropes = data.num_ropes as Int;
    if num_ropes > rope_pos.len() as Int {
        num_ropes = rope_pos.len() as Int;
    }
    if num_ropes > drop_mtx.len() as Int {
        num_ropes = drop_mtx.len() as Int;
    }
    if num_ropes <= 0 {
        return StateReturnType::Failure;
    }

    let mut ropes = Vec::with_capacity(num_ropes as usize);
    for i in 0..num_ropes as usize {
        let mut info = RopeInfo::default();
        let mut world_pos = rope_pos[i];
        if let Some(o) = sim.object(owner) {
            o.thing.convert_bone_pos_to_world_pos(
                None,
                Some(&drop_mtx[i]),
                None,
                Some(&mut info.drop_start_mtx),
            );
        }
        if has_rope_template {
            if let Some(o) = sim.object(owner) {
                o.thing.convert_bone_pos_to_world_pos(
                    Some(&rope_pos[i]),
                    None,
                    Some(&mut world_pos),
                    None,
                );
            }
            info.rope_speed = 0.0;
            info.rope_len = 1.0;
            // Dead bridges are ignored.
            let layer = sim.get_highest_layer_for_destination(&world_pos, TRUE);
            info.rope_len_max = world_pos.z
                - sim.get_layer_height(world_pos.x, world_pos.y, layer)
                - data.rope_final_height;
            let parms = RopeParms {
                length: info.rope_len_max,
                width: data.rope_width,
                color: data.rope_color,
                wobble_len: data.rope_wobble_len,
                wobble_amp: data.rope_wobble_amp,
                wobble_rate: data.rope_wobble_rate,
            };
            info.rope_drawable =
                Some(sim.client().on_rope_create(&data.rope_name, &world_pos, &parms));
        }
        // `GameLogicRandomValue` takes the unsigned delays as signed bounds.
        let delay =
            sim.rng_logic_int(data.per_rope_delay_min as Int, data.per_rope_delay_max as Int);
        info.next_drop_time = now
            .wrapping_add(delay as UnsignedInt)
            .wrapping_sub(data.per_rope_delay_min);
        ropes.push(info);
    }
    ai(sim, ctx).machine.chinook_states.ropes = ropes;
    StateReturnType::Continue
}

/// `removeDoneRappellers`.
fn remove_done_rappellers(sim: &dyn SimApi, ropes: &mut [RopeInfo]) {
    for rope in ropes {
        rope.rappeller_ids.retain(|&id| {
            let Some(slot) = sim.find_object(id) else {
                return false;
            };
            let Some(o) = sim.object(slot) else {
                return false;
            };
            let done =
                o.is_effectively_dead() != FALSE || sim.object_is_above_terrain(slot) == FALSE;
            #[cfg(not(feature = "retail-crc"))]
            let done = done || o.contained_by.is_some();
            !done
        });
    }
}

/// Puts a rider out of the door and onto a rope.
fn drop_rappeller(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    rappeller: ObjectSlot,
    rope: &RopeInfo,
) {
    let owner = ctx.owner_slot;
    #[cfg(feature = "retail-crc")]
    {
        let door = sim
            .object_template_id(rappeller)
            .map_or(ExitDoorType::DoorNoneAvailable, |t| sim.reserve_exit_door(owner, t));
        // The reference asserts when the rappeller is not free to exit.
        if door != ExitDoorType::DoorNoneAvailable {
            sim.exit_object_via_door(owner, rappeller, door);
        }
    }
    // Rappellers are always free to exit, so the door is not reserved.
    #[cfg(not(feature = "retail-crc"))]
    if sim.object_has_contain(owner) != FALSE {
        sim.exit_object_via_door(owner, rappeller, ExitDoorType::Door1);
    }
    sim.set_object_transform_matrix(rappeller, &rope.drop_start_mtx);
    if sim.has_ai(rappeller) != FALSE {
        let gravity = sim.rules().global_data.gravity;
        let speed = chinook(sim, ctx).data.rappel_speed.value(gravity);
        let machine = &ai(sim, ctx).machine;
        let (goal_id, goal_pos) = (machine.goal_object_id, machine.goal_position);
        let goal = sim.find_object(goal_id).map(|_| goal_id);
        sim.ai_set_desired_speed(rappeller, speed);
        sim.ai_rappel_into(rappeller, goal, &goal_pos, CommandSourceType::FromAi);
    }
}

/// `ChinookCombatDropState::update`.
fn drop_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    if is_dead(sim, ctx) {
        return StateReturnType::Failure;
    }
    let data = chinook(sim, ctx).data.clone();
    let mut ropes = std::mem::take(&mut ai(sim, ctx).machine.chinook_states.ropes);
    remove_done_rappellers(sim, &mut ropes);

    let now = sim.frame();
    let gravity = sim.rules().global_data.gravity;
    let mut ropes_in_use = 0;
    for rope in &mut ropes {
        if rope.rope_len < rope.rope_len_max {
            rope.rope_speed += gm_fabsf(gravity);
            if rope.rope_speed > data.rope_drop_speed {
                rope.rope_speed = data.rope_drop_speed;
            }
            rope.rope_len += rope.rope_speed;
            if let Some(id) = rope.rope_drawable {
                sim.client().on_rope_length(id, rope.rope_len);
            }
            if data.wait_for_ropes_to_drop != FALSE {
                // The rope is not used till it is down.
                rope.next_drop_time = rope.next_drop_time.wrapping_add(1);
                continue;
            }
        }

        if now >= rope.next_drop_time {
            if let Some(rappeller) = potential_rappeller(sim, owner) {
                drop_rappeller(sim, ctx, rappeller, rope);
                if let Some(o) = sim.object(rappeller) {
                    rope.rappeller_ids.push(o.id);
                }
                let delay = sim
                    .rng_logic_int(data.per_rope_delay_min as Int, data.per_rope_delay_max as Int);
                rope.next_drop_time = now.wrapping_add(delay as UnsignedInt);
            }
        }

        if !rope.rappeller_ids.is_empty() {
            ropes_in_use += 1;
        }
    }
    ai(sim, ctx).machine.chinook_states.ropes = ropes;

    if ropes_in_use == 0 && potential_rappeller(sim, owner).is_none() {
        return StateReturnType::Success;
    }
    StateReturnType::Continue
}

/// `ChinookCombatDropState::onExit`.
fn drop_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let owner = ctx.owner_slot;
    sim.clear_disabled(owner, DisabledType::Held);
    chinook(sim, ctx).flight_status = FLYING;
    let rope_drop_speed = chinook(sim, ctx).data.rope_drop_speed;
    let ropes = std::mem::take(&mut ai(sim, ctx).machine.chinook_states.ropes);

    if is_dead(sim, ctx) {
        // The rangers on the ropes are dropped.
        for rope in &ropes {
            for &id in &rope.rappeller_ids {
                if let Some(rappeller) = sim.find_object(id) {
                    if sim.has_ai(rappeller) != FALSE {
                        sim.ai_idle(rappeller, CommandSourceType::FromAi);
                    }
                }
            }
        }
    }

    const ROPE_EXPIRATION_TIME: UnsignedInt = LOGICFRAMES_PER_SECOND as UnsignedInt * 5;
    let now = sim.frame();
    let gravity = sim.rules().global_data.gravity;
    for rope in &ropes {
        if let Some(id) = rope.rope_drawable {
            // A little kick.
            let initial_speed = gravity * 30.0;
            sim.client().on_rope_release(
                id,
                initial_speed,
                rope_drop_speed,
                gravity,
                now.wrapping_add(ROPE_EXPIRATION_TIME),
            );
        }
    }
}

/// `ChinookMoveToBldgState::onEnter`.
fn building_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    let min_drop = chinook(sim, ctx).data.min_drop_height;
    let goal = ai(sim, ctx).machine.goal_object_id;
    let mut old = 0.0;
    if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
        locomotor.set_ultra_accurate(TRUE);
        old = locomotor.get_preferred_height();
    }
    let mut new = old;
    let building = sim.find_object(goal).filter(|&b| {
        sim.object(b)
            .is_some_and(|o| o.is_effectively_dead() == FALSE)
            && sim.object_is_kind_of(b, KindOfType::Structure) != FALSE
    });
    let dest = match building.and_then(|b| sim.object(b)) {
        Some(o) => {
            new = o.geometry.get_max_height_above_position() + min_drop;
            if new < old {
                new = old;
            }
            *o.thing.get_position()
        }
        None => ai(sim, ctx).machine.goal_position,
    };
    if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
        locomotor.set_preferred_height(new);
    }
    let z = sim.get_layer_height(dest.x, dest.y, PathfindLayerEnum::Ground) + new;
    let states = &mut ai(sim, ctx).machine.chinook_states;
    states.old_preferred_height = old;
    states.new_preferred_height = new;
    states.dest_z = z;
    movement::move_to_on_enter(sim, ctx, id)
}

pub fn state_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        s::MOVE_TO_COMBAT_DROP => building_on_enter(sim, ctx, id),
        s::DO_COMBAT_DROP => drop_on_enter(sim, ctx),
        s::EVAC_AND_TAKEOFF | s::EVAC_AND_EXIT => {
            if sim.object_has_contain(ctx.owner_slot) != FALSE {
                sim.contain_remove_all(ctx.owner_slot, FALSE);
            }
            // `obj->getTeam()->setActive()` (`ChinookAIUpdate.cpp:130`).
            sim.activate_object_team(ctx.owner_slot);
            StateReturnType::Success
        }
        s::MOVE_TO_AND_EVAC_AND_EXIT_INIT => {
            let pos = position(sim, ctx);
            chinook(sim, ctx).original_pos = pos;
            StateReturnType::Success
        }
        s::HEAD_OFF_MAP => {
            set_rider8(sim, ctx);
            // The order replaces this state at once, as in the reference.
            let mut parms =
                AiCommandParms::new(AiCommandType::MoveToPosition, CommandSourceType::FromAi);
            parms.pos = chinook(sim, ctx).original_pos;
            ai_update::execute_command(sim, ctx, &parms);
            if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
                locomotor.set_allow_invalid_position(TRUE);
            }
            StateReturnType::Continue
        }
        _ if is_move_state(id) => movement::move_to_on_enter(sim, ctx, id),
        _ => flight_on_enter(sim, ctx, id),
    }
}

pub fn state_update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        s::MOVE_TO_COMBAT_DROP => {
            let mut result = movement::move_to_update(sim, ctx, id);
            let dest_z = ai(sim, ctx).machine.chinook_states.dest_z;
            if result != StateReturnType::Continue && (position(sim, ctx).z - dest_z).abs() > 3.0 {
                result = StateReturnType::Continue;
            }
            result
        }
        s::DO_COMBAT_DROP => drop_update(sim, ctx),
        s::EVAC_AND_TAKEOFF | s::EVAC_AND_EXIT | s::MOVE_TO_AND_EVAC_AND_EXIT_INIT => {
            StateReturnType::Success
        }
        s::HEAD_OFF_MAP => {
            let pos = position(sim, ctx);
            let extent = sim
                .terrain()
                .terrain_logic()
                .map(|t| t.extent_including_border())
                .unwrap_or_else(|| sim.terrain_extent());
            let inside = extent.lo.x <= pos.x
                && pos.x <= extent.hi.x
                && extent.lo.y <= pos.y
                && pos.y <= extent.hi.y;
            if inside {
                return StateReturnType::Continue;
            }
            sim.destroy_object(ctx.owner_slot);
            StateReturnType::Success
        }
        _ if is_move_state(id) => movement::move_to_update(sim, ctx, id),
        _ => {
            if is_dead(sim, ctx) {
                return StateReturnType::Failure;
            }
            let Some(index) = state_index(id) else {
                return StateReturnType::Failure;
            };
            let dest = ai(sim, ctx).machine.chinook_states.destinations[index];
            ai(sim, ctx).set_goal_position_explicit(&dest);
            if distance_squared(&position(sim, ctx), &dest) <= 3.0 * 3.0 {
                StateReturnType::Success
            } else {
                StateReturnType::Continue
            }
        }
    }
}

pub fn state_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) {
    match id {
        s::MOVE_TO_COMBAT_DROP => {
            let old = ai(sim, ctx).machine.chinook_states.old_preferred_height;
            if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
                locomotor.set_preferred_height(old);
                locomotor.set_ultra_accurate(FALSE);
            }
            movement::internal_on_exit(sim, ctx, id);
        }
        s::DO_COMBAT_DROP => drop_on_exit(sim, ctx),
        // The head-off-map state declares `onExit()` without the argument, so it
        // overrides nothing: `OBJECT_STATUS_RIDER8` is never cleared.
        s::HEAD_OFF_MAP
        | s::EVAC_AND_TAKEOFF
        | s::EVAC_AND_EXIT
        | s::MOVE_TO_AND_EVAC_AND_EXIT_INIT => {}
        _ if is_move_state(id) => movement::internal_on_exit(sim, ctx, id),
        _ => {
            let landing = is_landing_state(id);
            chinook(sim, ctx).flight_status = if landing { LANDED } else { FLYING };
            let dead = is_dead(sim, ctx);
            if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
                locomotor.set_use_precise_z_pos(FALSE);
                locomotor.set_ultra_accurate(FALSE);
                if !dead {
                    locomotor.set_max_lift(99999.0);
                }
            }
            if landing {
                ai_update::choose_locomotor_set(sim, ctx, LocomotorSetType::Taxiing);
            } else {
                sim.set_object_layer(ctx.owner_slot, PathfindLayerEnum::Ground);
            }
        }
    }
}

pub fn create_chinook_ai_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let data: &dyn Any = data.as_any();
    let typed = data
        .downcast_ref::<ChinookAIUpdateModuleData>()
        .expect("ChinookAIUpdate data type mismatch");
    let mut ai = AiUpdate::new(Arc::new(typed.supply.ai.clone()));
    let mut supply = SupplyTruckAi::new(Arc::new(typed.supply.clone()));
    supply.shoe_boost = typed.upgraded_supply_boost;
    supply.boost_upgrade = "Upgrade_AmericaSupplyLines";
    ai.machine.is_chinook = TRUE;
    ai.derived = DerivedAi::Chinook(Box::new(ChinookAi {
        data: Arc::new(typed.clone()),
        supply,
        pending: None,
        flight_status: FLYING,
        airfield_for_healing: ObjectId::INVALID,
        original_pos: Coord3D::default(),
        passengers_waiting: false,
    }));
    Box::new(ai)
}
