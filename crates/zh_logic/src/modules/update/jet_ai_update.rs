//! `PKT-337`: `JetAIUpdate`, the parts of a jet's life at its airfield.
//! Packet: `packets/phase5/PKT-337_JetAIUpdate.md`. Golden test:
//! `crates/zh_logic/tests/ai/golden_s17_jet_ai.rs`.
//!
//! The module is an `AIUpdateInterface` with [`DerivedAi::Jet`]; its machine is
//! a `JetAIStateMachine` ([`JetStates`] on the base machine).
//!
//! Ported: module data, save and checksum, parked and idle, taxiing, takeoff,
//! orders flown from a parking space, the return to base, landing, parking and
//! reloading.
//!
//! Part two (`docs/AI_PORT_PLAN.md` S17): attack runs (the attack deferral is
//! here, the lock-on cursor and the targeting offset are not), the helipad
//! takeoff and landing states, aircraft carriers, the search for another
//! airfield when the producer is gone (`findSuitableAirfield`), and
//! `RETURN_TO_DEAD_AIRFIELD` (`JetOrHeliReturningToDeadAirfieldState`) and
//! `CIRCLING_DEAD_AIRFIELD` (`JetOrHeliCirclingDeadAirfieldState`, with the
//! periodic search and the out of ammo damage). Every state of the machine is
//! ported. The one divergence: `PartitionFilterHasParkingPlace` reserves a space
//! as a side effect of every airfield it tests, here only the airfields tried
//! before the first one that accepts the jet are reserved.
//!
//! Drawable only effects (minimum height offset, sounds) are left out.

use std::any::Any;
use std::sync::Arc;

use crate::ai::ai_state_machine as machine;
use crate::ai::ai_states::{errand, movement};
use crate::ai::seams::{ai_seams, AiActionQuery};
use crate::player::action_manager::ai_may_act_on;
use crate::arena::{ModuleContext, ObjectSlot};
use crate::combat::locomotor_set::LocomotorSetType;
use crate::modules::module::{
    BehaviorModule, CommandSourceType, ModuleData, ParkingPlaceFacet, ParkingPlaceInfo,
    RunwayReservationType,
};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{
    angle, ascii, boolean, duration, locomotor_set, percent, real,
};
use crate::modules::update::ai_update::{
    self, ai, AiCommandParms, AiCommandType, AiUpdate, AiUpdateModuleData, DerivedAi,
};
use crate::modules::update::{hack_internet_ai_update, physics_update};
use crate::object::weapon::{Weapon, WeaponReloadType};
use crate::object::weapon_fire;
use crate::object::weapon_set::WeaponSlotType;
use crate::pathfinder::path::Path;
use crate::pathfinder::pathfind_constants::PathfindLayerEnum;
use crate::rules::combat_types::WeaponStatus;
use crate::rules::kind_of::KindOfType;
use crate::rules::model_state::ModelConditionFlagType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::combat::damage::DamageInfo;
use crate::rules::combat_types::{DamageType, DeathType};
use crate::sim::{FindPositionOptions, SimApi, PRIVATE_STATUS_OFF_MAP};
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::core::state_machine::{StateId, StateReturnType};
use zh_common::ini::SECONDS_PER_LOGICFRAME_REAL;
use zh_common::math::{gm_atan2f, gm_cosf, gm_fabsf, gm_sinf, gm_sqrtf, Coord3D, PI};
use zh_common::types::{
    Bool, Int, ObjectId, Real, Relationship, UnsignedInt, UpdateSleepTime, XferVersion, FALSE,
    TRUE,
};
use zh_common::xfer::{Xfer, XferError};

module_data! {
    /// `JetAIUpdateModuleData`.
    JetAIUpdateModuleData = "JetAIUpdate";
    part ai: AiUpdateModuleData = AiUpdateModuleData::new;
    "OutOfAmmoDamagePerSecond" => out_of_ammo_damage_per_second: Real = 0.0, percent;
    "NeedsRunway" => needs_runway: Bool = TRUE, boolean;
    "KeepsParkingSpaceWhenAirborne" =>
        keeps_parking_space_when_airborne: Bool = TRUE, boolean;
    "TakeoffDistForMaxLift" => takeoff_dist_for_max_lift: Real = 0.0, percent;
    "TakeoffPause" => takeoff_pause: UnsignedInt = 0, duration;
    "MinHeight" => min_height: Real = 0.0, real;
    "ParkingOffset" => parking_offset: Real = 0.0, real;
    "SneakyOffsetWhenAttacking" => sneaky_offset_when_attacking: Real = 0.0, real;
    "AttackLocomotorType" => attacking_loco: Int = 0, locomotor_set;
    "AttackLocomotorPersistTime" => attack_loco_persist_time: UnsignedInt = 0, duration;
    "AttackersMissPersistTime" => attackers_miss_persist_time: UnsignedInt = 0, duration;
    "ReturnForAmmoLocomotorType" => returning_loco: Int = 0, locomotor_set;
    "LockonTime" => lockon_time: UnsignedInt = 0, duration;
    "LockonCursor" => lockon_cursor: String = String::new(), ascii;
    "LockonInitialDist" => lockon_initial_dist: Real = 100.0, real;
    "LockonFreq" => lockon_freq: Real = 0.5, real;
    /// The default is 720 as written, not converted to radians.
    "LockonAngleSpin" => lockon_angle_spin: Real = 720.0, angle;
    "LockonBlinky" => lockon_blinky: Bool = FALSE, boolean;
    "ReturnToBaseIdleTime" => return_to_base_idle_time: UnsignedInt = 0, duration;
}

/// `JetAIStateType`.
pub mod state_id {
    use zh_common::core::state_machine::StateId;
    pub const TAXI_FROM_HANGAR: StateId = 1001;
    pub const TAKING_OFF_AWAIT_CLEARANCE: StateId = 1002;
    pub const TAXI_TO_TAKEOFF: StateId = 1003;
    pub const PAUSE_BEFORE_TAKEOFF: StateId = 1004;
    pub const TAKING_OFF: StateId = 1005;
    pub const LANDING_AWAIT_CLEARANCE: StateId = 1006;
    pub const LANDING: StateId = 1007;
    pub const TAXI_FROM_LANDING: StateId = 1008;
    pub const ORIENT_FOR_PARKING_PLACE: StateId = 1009;
    pub const RELOAD_AMMO: StateId = 1010;
    pub const RETURNING_FOR_LANDING: StateId = 1011;
    pub const RETURN_TO_DEAD_AIRFIELD: StateId = 1012;
    pub const CIRCLING_DEAD_AIRFIELD: StateId = 1013;
}
use state_id as s;

/// How many state ids from `TAXI_FROM_HANGAR` on the machine adds.
pub const STATE_COUNT: usize = 13;

/// The slot of an added state's members.
pub fn state_index(id: StateId) -> Option<usize> {
    (s::TAXI_FROM_HANGAR..=s::CIRCLING_DEAD_AIRFIELD)
        .contains(&id)
        .then(|| (id - s::TAXI_FROM_HANGAR) as usize)
}

/// Whether the state is an `AIFollowPathState`.
pub fn is_follow_state(id: StateId) -> bool {
    matches!(id, s::TAKING_OFF | s::LANDING)
}

/// Whether the state is an `AIMoveOutOfTheWayState`.
pub fn is_taxi_state(id: StateId) -> bool {
    matches!(
        id,
        s::TAXI_FROM_HANGAR | s::TAXI_TO_TAKEOFF | s::TAXI_FROM_LANDING
    )
}

/// The success and failure targets of the states `JetAIStateMachine`, or without
/// a runway `HeliAIStateMachine`, adds.
pub fn state_links(id: StateId, needs_runway: bool) -> Option<(StateId, StateId)> {
    use crate::ai::ai_state_machine::state_id::IDLE;
    state_index(id)?;
    let dead = (s::CIRCLING_DEAD_AIRFIELD, s::RETURN_TO_DEAD_AIRFIELD);
    Some(match id {
        s::RETURNING_FOR_LANDING => (s::LANDING_AWAIT_CLEARANCE, s::RETURN_TO_DEAD_AIRFIELD),
        s::RETURN_TO_DEAD_AIRFIELD => dead,
        s::CIRCLING_DEAD_AIRFIELD => (IDLE, IDLE),
        _ if needs_runway => {
            let success = match id {
                s::TAKING_OFF_AWAIT_CLEARANCE => s::TAXI_TO_TAKEOFF,
                s::TAXI_TO_TAKEOFF => s::PAUSE_BEFORE_TAKEOFF,
                s::PAUSE_BEFORE_TAKEOFF => s::TAKING_OFF,
                s::LANDING_AWAIT_CLEARANCE => s::LANDING,
                s::LANDING => s::TAXI_FROM_LANDING,
                s::TAXI_FROM_LANDING | s::TAXI_FROM_HANGAR => s::ORIENT_FOR_PARKING_PLACE,
                s::ORIENT_FOR_PARKING_PLACE => s::RELOAD_AMMO,
                _ => IDLE,
            };
            (success, IDLE)
        }
        s::TAKING_OFF_AWAIT_CLEARANCE => (s::TAKING_OFF, IDLE),
        s::LANDING_AWAIT_CLEARANCE => (s::ORIENT_FOR_PARKING_PLACE, IDLE),
        s::ORIENT_FOR_PARKING_PLACE => (s::LANDING, IDLE),
        // Without the retail checksum a helicopter whose airfield is gone takes off.
        s::LANDING | s::RELOAD_AMMO => {
            let success = if id == s::LANDING {
                s::RELOAD_AMMO
            } else {
                IDLE
            };
            let failure = if cfg!(feature = "retail-crc") {
                IDLE
            } else {
                s::TAKING_OFF
            };
            (success, failure)
        }
        s::TAKING_OFF | s::TAXI_FROM_HANGAR => (IDLE, IDLE),
        _ => return None,
    })
}

/// The members of the added state objects that do not move.
#[derive(Debug, Clone, Copy, Default)]
pub struct JetStates {
    pub needs_runway: bool,
    /// Whether the save being written is the retail layout.
    pub retail_save: bool,
    /// `m_maxLift` of the takeoff and of the landing state.
    pub max_lift: [Real; 2],
    /// `JetPauseBeforeTakeoffState`.
    pub when_takeoff: UnsignedInt,
    pub when_transfer: UnsignedInt,
    pub waited_for_taxi: ObjectId,
    pub reset_timer: Bool,
    pub afterburners: Bool,
    /// `AIFaceState::m_canTurnInPlace` of the pause state.
    pub face_turns: Bool,
    /// `JetOrHeliReloadAmmoState`.
    pub reload_time: UnsignedInt,
    pub reload_done_frame: UnsignedInt,
    /// `JetOrHeliCirclingDeadAirfieldState::m_checkAirfield`, not saved.
    pub check_airfield: Int,
}

impl JetStates {
    /// `State::xfer` of the added states that are not movement states.
    pub fn xfer(&mut self, id: StateId, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version: XferVersion = 1;
        match id {
            s::PAUSE_BEFORE_TAKEOFF => {
                let retail = self.retail_save
                    || cfg!(any(feature = "retail-crc", feature = "retail-xfer-save"));
                let current = if retail { 1 } else { 2 };
                version = current;
                xfer.xfer_version(&mut version, current)?;
                xfer.xfer_unsigned_int(&mut self.when_takeoff)?;
                xfer.xfer_unsigned_int(&mut self.when_transfer)?;
                if version <= 1 {
                    xfer.xfer_bool(&mut self.afterburners)?;
                    xfer.xfer_bool(&mut self.reset_timer)?;
                }
                xfer.xfer_object_id(&mut self.waited_for_taxi)
            }
            s::RELOAD_AMMO => {
                xfer.xfer_version(&mut version, 1)?;
                xfer.xfer_unsigned_int(&mut self.reload_time)?;
                xfer.xfer_unsigned_int(&mut self.reload_done_frame)
            }
            _ => xfer.xfer_version(&mut version, 1),
        }
    }
}

/// `FlagType`.
pub const HAS_PENDING_COMMAND: Int = 0;
pub const ALLOW_AIR_LOCO: Int = 1;
pub const HAS_PRODUCER_LOCATION: Int = 2;
pub const TAKEOFF_IN_PROGRESS: Int = 3;
pub const LANDING_IN_PROGRESS: Int = 4;
pub const USE_SPECIAL_RETURN_LOCO: Int = 5;
pub const ALLOW_CIRCLING: Int = 6;
pub const ALLOW_INTERRUPT_AND_RESUME: Int = 7;
pub const TAXI_IN_PROGRESS: Int = 8;

/// The members `JetAIUpdate` adds to its base.
#[derive(Debug, Clone)]
pub struct JetAi {
    pub data: Arc<JetAIUpdateModuleData>,
    /// The base constructor chooses its locomotors before the jet's override
    /// exists.
    pub constructed: bool,
    pub producer_location: Coord3D,
    pub most_recent_command: AiCommandParms,
    pub attack_loco_expire_frame: UnsignedInt,
    pub attackers_miss_expire_frame: UnsignedInt,
    pub return_to_base_frame: UnsignedInt,
    pub targeted_by: Vec<ObjectId>,
    pub untargetable_expire_frame: UnsignedInt,
    pub flags: Int,
    pub landing_pos_for_helipad: Coord3D,
    pub engines_on: Bool,
}

impl JetAi {
    pub fn flag(&self, flag: Int) -> bool {
        self.flags & (1 << flag) != 0
    }

    pub fn set_flag(&mut self, flag: Int, value: bool) {
        if value {
            self.flags |= 1 << flag;
        } else {
            self.flags &= !(1 << flag);
        }
    }

    pub fn is_takeoff_or_landing(&self) -> bool {
        self.flag(TAKEOFF_IN_PROGRESS) || self.flag(LANDING_IN_PROGRESS)
    }

    /// The locomotor set `chooseLocomotorSet` passes to the base.
    pub fn locomotor_set(&self, wanted: LocomotorSetType) -> LocomotorSetType {
        let own = |set: Int| LocomotorSetType::from_i32(set).unwrap_or(wanted);
        if !self.constructed {
            wanted
        } else if !self.flag(ALLOW_AIR_LOCO) {
            LocomotorSetType::Taxiing
        } else if self.attack_loco_expire_frame != 0 {
            own(self.data.attacking_loco)
        } else if self.flag(USE_SPECIAL_RETURN_LOCO) {
            own(self.data.returning_loco)
        } else {
            wanted
        }
    }

    /// What `JetAIUpdate::xfer` writes after its base.
    pub fn xfer(&mut self, xfer: &mut dyn Xfer, version: XferVersion) -> Result<(), XferError> {
        xfer.xfer_coord3d(&mut self.producer_location)?;
        hack_internet_ai_update::xfer_command(&mut self.most_recent_command, xfer)?;
        xfer.xfer_unsigned_int(&mut self.attack_loco_expire_frame)?;
        xfer.xfer_unsigned_int(&mut self.attackers_miss_expire_frame)?;
        xfer.xfer_unsigned_int(&mut self.return_to_base_frame)?;
        xfer.xfer_stl_object_id_vec(&mut self.targeted_by)?;
        xfer.xfer_unsigned_int(&mut self.untargetable_expire_frame)?;
        // The lock-on drawable is not ported: no name.
        xfer.xfer_ascii_string(&mut String::new())?;
        xfer.xfer_int(&mut self.flags)?;
        xfer.xfer_bool(&mut self.engines_on)?;
        if version >= 3 {
            xfer.xfer_coord3d(&mut self.landing_pos_for_helipad)?;
        }
        Ok(())
    }
}

/// The jet members of an AI module.
fn jet(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut JetAi {
    match &mut ai(sim, ctx).derived {
        DerivedAi::Jet(jet) => jet,
        _ => panic!("a module without the jet states"),
    }
}

fn set_flag(sim: &mut dyn SimApi, ctx: ModuleContext, flag: Int, value: bool) {
    jet(sim, ctx).set_flag(flag, value);
}

fn flag(sim: &mut dyn SimApi, ctx: ModuleContext, flag: Int) -> bool {
    jet(sim, ctx).flag(flag)
}

fn set_progress(sim: &mut dyn SimApi, ctx: ModuleContext, takeoff: bool, landing: bool) {
    set_flag(sim, ctx, TAKEOFF_IN_PROGRESS, takeoff);
    set_flag(sim, ctx, LANDING_IN_PROGRESS, landing);
}

fn set_allow_air_loco(sim: &mut dyn SimApi, ctx: ModuleContext, allow: bool) {
    set_flag(sim, ctx, ALLOW_AIR_LOCO, allow);
}

fn choose(sim: &mut dyn SimApi, ctx: ModuleContext, set: LocomotorSetType) {
    ai_update::choose_locomotor_set(sim, ctx, set);
}

fn set_state(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) {
    machine::set_state(sim, ctx, id);
}

fn current_state(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateId {
    ai(sim, ctx).machine.current_state_id()
}

fn position(sim: &dyn SimApi, slot: ObjectSlot) -> Coord3D {
    sim.object(slot)
        .map_or_else(Coord3D::default, |o| *o.thing.get_position())
}

fn is_dead(sim: &dyn SimApi, slot: ObjectSlot) -> bool {
    sim.object(slot)
        .is_some_and(|o| o.is_effectively_dead() != FALSE)
}

fn has_status(sim: &dyn SimApi, slot: ObjectSlot, status: ObjectStatusType) -> bool {
    sim.object(slot)
        .is_some_and(|o| o.status.test(status.as_i32()) != FALSE)
}

fn producer(sim: &dyn SimApi, slot: ObjectSlot) -> ObjectId {
    sim.object(slot)
        .map_or(ObjectId::INVALID, |o| o.producer_id)
}

fn is_helipad_aircraft(sim: &dyn SimApi, slot: ObjectSlot) -> bool {
    sim.object_is_kind_of(slot, KindOfType::ProducedAtHelipad) != FALSE
}

/// `getPP`: the airfield with this id, if it still serves.
fn get_pp(sim: &dyn SimApi, id: ObjectId) -> Option<ObjectSlot> {
    let slot = sim.find_object(id)?;
    if is_dead(sim, slot)
        || sim.object_is_kind_of(slot, KindOfType::FsAirfield) == FALSE
        || has_status(sim, slot, ObjectStatusType::Sold)
    {
        return None;
    }
    sim.object(slot)?.parking_slot.map(|_| slot)
}

/// Asks the airfield's parking place; `None` when it cannot be asked.
fn with_pp<R>(
    sim: &mut dyn SimApi,
    airfield: ObjectSlot,
    f: impl FnOnce(&mut dyn ParkingPlaceFacet, &mut dyn SimApi, ModuleContext) -> R,
) -> Option<R> {
    let mut f = Some(f);
    let mut out = None;
    sim.with_parking_place(airfield, &mut |pp, sim, ctx| {
        if let Some(f) = f.take() {
            out = Some(f(pp, sim, ctx));
        }
    });
    out
}

/// `pp->reserveSpace` for this jet.
fn reserve_space(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    airfield: ObjectSlot,
) -> Option<ParkingPlaceInfo> {
    let offset = jet(sim, ctx).data.parking_offset;
    let id = ctx.owner_id;
    let mut info = ParkingPlaceInfo::default();
    let reserved = with_pp(sim, airfield, |pp, sim, pc| {
        pp.reserve_space(sim, pc, id, offset, Some(&mut info))
    });
    (reserved == Some(TRUE)).then_some(info)
}

fn reserve_runway(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    airfield: ObjectSlot,
    landing: bool,
) -> bool {
    let id = ctx.owner_id;
    with_pp(sim, airfield, |pp, sim, pc| {
        pp.reserve_runway(sim, pc, id, Bool::from(landing))
    }) == Some(TRUE)
}

fn transfer_runway(sim: &mut dyn SimApi, ctx: ModuleContext, airfield: ObjectSlot) {
    let id = ctx.owner_id;
    with_pp(sim, airfield, |pp, sim, pc| {
        pp.transfer_runway_reservation_to_next_in_line_for_takeoff(sim, pc, id);
    });
}

fn set_healee(sim: &mut dyn SimApi, ctx: ModuleContext, airfield: ObjectSlot, add: bool) {
    let owner = ctx.owner_slot;
    with_pp(sim, airfield, |pp, sim, pc| {
        pp.set_healee(sim, pc, owner, Bool::from(add));
    });
}

const SLOTS: [WeaponSlotType; 3] = [
    WeaponSlotType::Primary,
    WeaponSlotType::Secondary,
    WeaponSlotType::Tertiary,
];

fn weapon_mut(
    sim: &mut dyn SimApi,
    owner: ObjectSlot,
    slot: WeaponSlotType,
) -> Option<&mut Weapon> {
    sim.object_mut(owner)?
        .weapon_set
        .get_weapon_in_weapon_slot_mut(slot)
}

/// `isOutOfSpecialReloadAmmo`: every weapon that reloads at base is empty, and
/// there is one.
pub fn is_out_of_special_reload_ammo(sim: &mut dyn SimApi, owner: ObjectSlot) -> bool {
    let now = sim.frame();
    let (mut specials, mut out) = (0, 0);
    for slot in SLOTS {
        let Some(weapon) = weapon_mut(sim, owner, slot) else {
            continue;
        };
        if weapon.template.reload_type != WeaponReloadType::ReturnToBase {
            continue;
        }
        specials += 1;
        if weapon.get_status(now) == WeaponStatus::OutOfAmmo {
            out += 1;
        }
    }
    specials > 0 && out == specials
}

/// `getProducerLocation`: remembers where the jet came from, and whether it starts
/// parked or flying.
fn get_producer_location(sim: &mut dyn SimApi, ctx: ModuleContext) {
    if flag(sim, ctx, HAS_PRODUCER_LOCATION) {
        return;
    }
    let owner = ctx.owner_slot;
    let producer_id = producer(sim, owner);
    let airfield = sim.find_object(producer_id);
    let location = position(sim, airfield.unwrap_or(owner));
    jet(sim, ctx).producer_location = location;
    let id = ctx.owner_id;
    let reserved = get_pp(sim, producer_id)
        .and_then(|a| with_pp(sim, a, |pp, _, _| pp.has_reserved_space(id)))
        == Some(TRUE);
    set_allow_air_loco(sim, ctx, !reserved);
    let set = if reserved {
        LocomotorSetType::Taxiing
    } else {
        LocomotorSetType::Normal
    };
    choose(sim, ctx, set);
    set_flag(sim, ctx, HAS_PRODUCER_LOCATION, true);
}

/// `JetAIUpdate::onObjectCreated`, after the base's.
pub fn on_object_created(sim: &mut dyn SimApi, ctx: ModuleContext) {
    set_allow_air_loco(sim, ctx, false);
    choose(sim, ctx, LocomotorSetType::Taxiing);
}

/// `JetAIUpdate::onDelete`, after the base's.
pub fn on_delete(sim: &mut dyn SimApi, owner: ObjectSlot, id: ObjectId) {
    if let Some(airfield) = get_pp(sim, producer(sim, owner)) {
        sim.release_parking_space(airfield, id);
    }
}

/// `setLocomotorGoalNone`: during a takeoff or landing the jet flies on.
pub fn keeps_flying_straight(jet: &JetAi) -> bool {
    jet.is_takeoff_or_landing() && jet.flag(ALLOW_AIR_LOCO) && !jet.flag(ALLOW_CIRCLING)
}

/// `isParkedAt`.
fn is_parked_at(sim: &mut dyn SimApi, ctx: ModuleContext, object: Option<ObjectId>) -> bool {
    let owner = ctx.owner_slot;
    if flag(sim, ctx, ALLOW_AIR_LOCO) || is_helipad_aircraft(sim, owner) {
        return false;
    }
    let Some(object) = object.and_then(|id| sim.find_object(id)) else {
        return false;
    };
    get_pp(sim, producer(sim, owner)) == Some(object)
}

/// `JetAIUpdate::aiDoCommand`.
pub fn do_command(sim: &mut dyn SimApi, ctx: ModuleContext, parms: &AiCommandParms) {
    use AiCommandType as C;
    // Also here, since an order may arrive before the first update.
    get_producer_location(sim, ctx);
    if !ai_update::is_allowed_to_respond(sim, ctx, parms) {
        return;
    }
    // Stored even when nothing will be pending.
    jet(sim, ctx).most_recent_command = parms.clone();
    let owner = ctx.owner_slot;
    if jet(sim, ctx).is_takeoff_or_landing() {
        set_flag(sim, ctx, HAS_PENDING_COMMAND, true);
        return;
    } else if parms.cmd == C::Idle && current_state(sim, ctx) == s::RELOAD_AMMO {
        set_flag(sim, ctx, HAS_PENDING_COMMAND, true);
        return;
    } else if parms.cmd == C::Idle
        && has_status(sim, owner, ObjectStatusType::AirborneTarget)
        && !is_helipad_aircraft(sim, owner)
    {
        machine::clear(sim, ctx);
        ai_update::set_command_source(sim, ctx, CommandSourceType::FromAi);
        set_state(sim, ctx, s::RETURNING_FOR_LANDING);
        return;
    } else if !flag(sim, ctx, ALLOW_AIR_LOCO) {
        match parms.cmd {
            // No need to take off for these.
            C::Idle | C::Busy | C::FollowExitProductionPath => {}
            cmd => {
                // A parked jet defers an attack while it has no ammunition.
                let offensive = matches!(
                    cmd,
                    C::AttackMoveToPosition
                        | C::AttackArea
                        | C::AttackObject
                        | C::AttackPosition
                        | C::AttackTeam
                        | C::ForceAttackObject
                        | C::GuardArea
                        | C::GuardObject
                        | C::GuardPosition
                        | C::GuardRetaliate
                        | C::Hunt
                );
                if !cfg!(feature = "retail-crc")
                    && offensive
                    && is_out_of_special_reload_ammo(sim, owner)
                {
                    set_flag(sim, ctx, HAS_PENDING_COMMAND, true);
                    return;
                }
                let deferred = offensive && !cfg!(feature = "retail-crc");
                if (deferred || matches!(cmd, C::Enter | C::GetRepaired))
                    && is_parked_at(sim, ctx, parms.obj)
                {
                    return;
                }
                set_flag(sim, ctx, HAS_PENDING_COMMAND, true);
                machine::clear(sim, ctx);
                ai_update::set_command_source(sim, ctx, CommandSourceType::FromAi);
                set_state(sim, ctx, s::TAKING_OFF_AWAIT_CLEARANCE);
                return;
            }
        }
    }
    let resume = matches!(
        parms.cmd,
        C::GuardPosition | C::GuardObject | C::GuardArea | C::Hunt | C::GuardRetaliate
    );
    set_flag(sim, ctx, ALLOW_INTERRUPT_AND_RESUME, resume);
    set_flag(sim, ctx, HAS_PENDING_COMMAND, false);
    ai_update::base_command(sim, ctx, parms);
}

/// `JetAIUpdate::privateFollowPath` of a path out of production.
pub fn follow_exit_production(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    ignore: Option<ObjectId>,
    source: CommandSourceType,
) {
    machine::clear(sim, ctx);
    if let Some(id) = ignore {
        ai(sim, ctx).ignore_obstacle_id = id;
    }
    ai_update::set_command_source(sim, ctx, source);
    let state = if is_helipad_aircraft(sim, ctx.owner_slot) {
        s::TAKING_OFF_AWAIT_CLEARANCE
    } else {
        s::TAXI_FROM_HANGAR
    };
    set_state(sim, ctx, state);
}

/// `privateEnter` and `privateGetRepaired`: both land at the airfield.
pub fn enter_or_repair(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    query: AiActionQuery,
    airfield: Option<ObjectId>,
    source: CommandSourceType,
) {
    if flag(sim, ctx, LANDING_IN_PROGRESS) {
        return;
    }
    let Some(id) = airfield else {
        return;
    };
    if !ai_may_act_on(sim, query, ctx.owner_id, id, source) {
        return;
    }
    // Looked up again: a seam may have removed it.
    if let Some(slot) = sim.find_object(id) {
        landing_command(sim, ctx, slot, source);
    }
}

/// `doLandingCommand`.
fn landing_command(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    airfield: ObjectSlot,
    source: CommandSourceType,
) {
    let owner = ctx.owner_slot;
    let helipad = is_helipad_aircraft(sim, owner);
    if helipad {
        let center = position(sim, airfield);
        let radius = sim
            .object(airfield)
            .map_or(0.0, |o| o.geometry.get_bounding_circle_radius());
        let options = FindPositionOptions {
            max_radius: radius * 10.0,
            ..Default::default()
        };
        let spot = sim.find_position_around(&center, &options);
        jet(sim, ctx).landing_pos_for_helipad = spot.unwrap_or(center);
    }
    if sim.object(airfield).and_then(|o| o.parking_slot).is_none() {
        return;
    }
    if !helipad && reserve_space(sim, ctx, airfield).is_none() {
        return;
    }
    // Give up a space held at another airfield.
    if let Some(old) = get_pp(sim, producer(sim, owner)) {
        if old != airfield {
            let id = ctx.owner_id;
            with_pp(sim, old, |pp, sim, pc| pp.release_space(sim, pc, id));
        }
    }
    let airfield_id = sim.object(airfield).map_or(ObjectId::INVALID, |o| o.id);
    if let Some(o) = sim.object_mut(owner) {
        o.producer_id = airfield_id;
    }
    set_flag(sim, ctx, USE_SPECIAL_RETURN_LOCO, false);
    set_flag(sim, ctx, ALLOW_INTERRUPT_AND_RESUME, false);
    ai_update::set_command_source(sim, ctx, source);
    set_state(sim, ctx, s::RETURNING_FOR_LANDING);
}

fn return_to_base(sim: &mut dyn SimApi, ctx: ModuleContext, special_loco: bool) {
    set_flag(sim, ctx, USE_SPECIAL_RETURN_LOCO, special_loco);
    ai_update::set_command_source(sim, ctx, CommandSourceType::FromAi);
    set_state(sim, ctx, s::RETURNING_FOR_LANDING);
}

/// What `update` does while the jet is idle or reloading.
fn idle_update(sim: &mut dyn SimApi, ctx: ModuleContext, now: UnsignedInt) {
    let owner = ctx.owner_slot;
    if let Some(airfield) = get_pp(sim, producer(sim, owner)) {
        if !flag(sim, ctx, ALLOW_AIR_LOCO)
            && !flag(sim, ctx, HAS_PENDING_COMMAND)
            && is_helipad_aircraft(sim, owner)
            && sim.object_health(owner) == sim.object_max_health(owner)
        {
            // Healed: take off again. The move to the rally point is part two.
            set_healee(sim, ctx, airfield, false);
            set_allow_air_loco(sim, ctx, true);
            machine::clear(sim, ctx);
            ai_update::set_command_source(sim, ctx, CommandSourceType::FromAi);
            set_state(sim, ctx, s::TAKING_OFF_AWAIT_CLEARANCE);
        } else {
            let parked = !flag(sim, ctx, ALLOW_AIR_LOCO);
            set_healee(sim, ctx, airfield, parked);
        }
    }
    if is_out_of_special_reload_ammo(sim, owner) && flag(sim, ctx, ALLOW_AIR_LOCO) {
        jet(sim, ctx).return_to_base_frame = 0;
        prune_dead_targeters(sim, ctx);
        return_to_base(sim, ctx, true);
    } else if flag(sim, ctx, HAS_PENDING_COMMAND) && current_state(sim, ctx) != s::RELOAD_AMMO {
        jet(sim, ctx).return_to_base_frame = 0;
        let parms = jet(sim, ctx).most_recent_command.clone();
        set_flag(sim, ctx, HAS_PENDING_COMMAND, false);
        do_command(sim, ctx, &parms);
    } else {
        let air = flag(sim, ctx, ALLOW_AIR_LOCO);
        let frame = jet(sim, ctx).return_to_base_frame;
        let idle_time = jet(sim, ctx).data.return_to_base_idle_time;
        if frame != 0 && now >= frame && air {
            jet(sim, ctx).return_to_base_frame = 0;
            return_to_base(sim, ctx, false);
        } else if frame == 0 && idle_time > 0 && air {
            jet(sim, ctx).return_to_base_frame = now.wrapping_add(idle_time);
        }
    }
}

/// The jet members of another unit's AI, unless that module is dispatching.
fn jet_of(sim: &mut dyn SimApi, object: ObjectSlot) -> Option<&mut JetAi> {
    let module = sim.object(object)?.ai_slot?;
    match &mut sim
        .resident_state_mut(module)?
        .downcast_mut::<AiUpdate>()?
        .derived
    {
        DerivedAi::Jet(jet) => Some(jet),
        _ => None,
    }
}

/// `notifyVictimIsDead`: only a jet that needs a runway goes home at once.
pub fn notify_victim_is_dead(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let now = sim.frame();
    if let DerivedAi::Jet(jet) = &mut ai(sim, ctx).derived {
        if jet.data.needs_runway != FALSE {
            jet.return_to_base_frame = now;
        }
    }
}

/// `addTargeter`: only a jet with a lock-on time keeps the list. The first
/// targeter starts the time during which aiming at the jet does not succeed. The
/// lock-on cursor is a drawable and is not made.
pub fn add_targeter(sim: &mut dyn SimApi, target: ObjectSlot, targeter: ObjectId, add: bool) {
    let now = sim.frame();
    let Some(jet) = jet_of(sim, target) else {
        return;
    };
    let lockon = jet.data.lockon_time;
    if lockon == 0 {
        return;
    }
    let found = jet.targeted_by.iter().position(|&id| id == targeter);
    match (add, found) {
        (true, None) => {
            jet.targeted_by.push(targeter);
            if jet.untargetable_expire_frame == 0 && jet.targeted_by.len() == 1 {
                jet.untargetable_expire_frame = now.wrapping_add(lockon);
            }
        }
        (false, Some(index)) => {
            jet.targeted_by.remove(index);
            if jet.targeted_by.is_empty() {
                jet.untargetable_expire_frame = 0;
            }
        }
        _ => {}
    }
}

/// `isTemporarilyPreventingAimSuccess`.
pub fn is_temporarily_preventing_aim_success(sim: &mut dyn SimApi, target: ObjectSlot) -> bool {
    let now = sim.frame();
    jet_of(sim, target).is_some_and(|jet| {
        jet.untargetable_expire_frame != 0 && now < jet.untargetable_expire_frame
    })
}

/// `getSneakyTargetingOffset`: where shots at a jet go while it is dodging. Any
/// other unit is left to the seam.
pub fn sneaky_targeting_offset(sim: &mut dyn SimApi, victim: ObjectSlot) -> Option<Coord3D> {
    let (id, has_ai, direction) = {
        let o = sim.object(victim)?;
        let direction = o.thing.get_unit_direction_vector_2d();
        (o.id, o.ai_slot.is_some(), direction)
    };
    if !has_ai {
        return None;
    }
    let now = sim.frame();
    if let Some(jet) = jet_of(sim, victim) {
        let expire = jet.attackers_miss_expire_frame;
        if expire == 0 || now >= expire {
            return None;
        }
        let offset = jet.data.sneaky_offset_when_attacking;
        return Some(Coord3D::new(direction.x * offset, direction.y * offset, 0.0));
    }
    ai_seams(sim).sneaky_targeting_offset(id)
}

fn prune_dead_targeters(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let mut list = std::mem::take(&mut jet(sim, ctx).targeted_by);
    list.retain(|&id| sim.find_object(id).is_some());
    jet(sim, ctx).targeted_by = list;
}

/// `JetAIUpdate::update`: never sleeps.
pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
    get_producer_location(sim, ctx);
    let owner = ctx.owner_slot;
    let airfield = get_pp(sim, producer(sim, owner));
    let now = sim.frame();
    // The base's `isIdle`: the override never admits it with an order pending.
    // Reloading counts, so that the jet is healed meanwhile.
    if ai(sim, ctx).is_base_idle() != FALSE || current_state(sim, ctx) == s::RELOAD_AMMO {
        idle_update(sim, ctx, now);
    } else {
        if let Some(airfield) = airfield {
            set_healee(sim, ctx, airfield, false);
        }
        jet(sim, ctx).return_to_base_frame = 0;
        if flag(sim, ctx, ALLOW_INTERRUPT_AND_RESUME)
            && is_out_of_special_reload_ammo(sim, owner)
            && flag(sim, ctx, ALLOW_AIR_LOCO)
        {
            set_flag(sim, ctx, HAS_PENDING_COMMAND, true);
            set_flag(sim, ctx, ALLOW_INTERRUPT_AND_RESUME, false);
            return_to_base(sim, ctx, true);
        }
    }

    if physics_update::velocity_magnitude(&*sim, owner) > 0.0 && flag(sim, ctx, ALLOW_AIR_LOCO) {
        sim.set_model_condition_state(owner, ModelConditionFlagType::JetExhaust);
    } else {
        sim.clear_model_condition_state(owner, ModelConditionFlagType::JetExhaust);
    }

    if has_status(sim, owner, ObjectStatusType::IsAttacking) {
        let state = jet(sim, ctx);
        state.attack_loco_expire_frame = now.wrapping_add(state.data.attack_loco_persist_time);
        state.attackers_miss_expire_frame =
            now.wrapping_add(state.data.attackers_miss_persist_time);
    } else {
        let expire = jet(sim, ctx).attack_loco_expire_frame;
        if expire != 0 && now >= expire {
            jet(sim, ctx).attack_loco_expire_frame = 0;
            if !cfg!(feature = "retail-crc") {
                choose(sim, ctx, LocomotorSetType::Normal);
            }
        }
        let state = jet(sim, ctx);
        if state.attackers_miss_expire_frame != 0 && now >= state.attackers_miss_expire_frame {
            state.attackers_miss_expire_frame = 0;
        }
    }
    let state = jet(sim, ctx);
    if state.untargetable_expire_frame != 0 && now >= state.untargetable_expire_frame {
        state.untargetable_expire_frame = 0;
    }

    let own = |set: Int| LocomotorSetType::from_i32(set).unwrap_or(LocomotorSetType::Normal);
    if jet(sim, ctx).attack_loco_expire_frame != 0 {
        let set = own(jet(sim, ctx).data.attacking_loco);
        choose(sim, ctx, set);
    } else if flag(sim, ctx, USE_SPECIAL_RETURN_LOCO) {
        let set = own(jet(sim, ctx).data.returning_loco);
        choose(sim, ctx, set);
    }

    // The engine sound's switch is saved.
    if !is_helipad_aircraft(sim, owner) {
        let busy = jet(sim, ctx).is_takeoff_or_landing()
            || sim.object_is_significantly_above_terrain(owner) != FALSE
            || ai(sim, ctx).is_moving() != FALSE
            || ai(sim, ctx).waiting_for_path != FALSE;
        jet(sim, ctx).engines_on = Bool::from(busy);
    }

    let _ = ai_update::update(sim, ctx);
    UpdateSleepTime::NONE
}

/// `friend_enableAfterburners`, without the sound.
fn enable_afterburners(sim: &mut dyn SimApi, ctx: ModuleContext, on: bool) {
    let flag = ModelConditionFlagType::JetAfterburner;
    if on {
        sim.set_model_condition_state(ctx.owner_slot, flag);
    } else {
        sim.clear_model_condition_state(ctx.owner_slot, flag);
    }
}

// -----------------------------------------------------------------------------
// The states
// -----------------------------------------------------------------------------

/// Whether the state of a jet machine is ported here.
pub fn is_ported_state(id: StateId, needs_runway: bool) -> bool {
    match id {
        s::TAKING_OFF | s::LANDING => needs_runway,
        _ => state_index(id).is_some(),
    }
}

fn set_precise(sim: &mut dyn SimApi, ctx: ModuleContext, precise: bool) {
    if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
        locomotor.set_use_precise_z_pos(Bool::from(precise));
        locomotor.set_ultra_accurate(Bool::from(precise));
    }
}

/// `JetAwaitingRunwayState::update`.
fn await_update(sim: &mut dyn SimApi, ctx: ModuleContext, landing: bool) -> StateReturnType {
    let owner = ctx.owner_slot;
    if is_dead(sim, owner) {
        return StateReturnType::Failure;
    }
    let Some(airfield) = get_pp(sim, producer(sim, owner)) else {
        return no_airfield();
    };
    // A space is needed to reserve a runway.
    if reserve_space(sim, ctx, airfield).is_none() {
        return StateReturnType::Failure;
    }
    if reserve_runway(sim, ctx, airfield, landing) {
        return StateReturnType::Success;
    }
    ai_update::set_locomotor_goal_none(sim, ctx);
    StateReturnType::Continue
}

/// What a state without an airfield to work on returns.
fn no_airfield() -> StateReturnType {
    if cfg!(feature = "retail-crc") {
        StateReturnType::Success
    } else {
        StateReturnType::Failure
    }
}

/// `intersectInfiniteLine2D`.
fn intersect(
    (ax, ay, ao): (Real, Real, Real),
    (cx, cy, co): (Real, Real, Real),
) -> Option<(Real, Real)> {
    let bx = ax + gm_cosf(ao);
    let by = ay + gm_sinf(ao);
    let dx = cx + gm_cosf(co);
    let dy = cy + gm_sinf(co);
    let denom = (bx - ax) * (dy - cy) - (by - ay) * (dx - cx);
    if denom == 0.0 {
        return None;
    }
    let r = ((ay - cy) * (dx - cx) - (ax - cx) * (dy - cy)) / denom;
    Some((ax + r * (bx - ax), ay + r * (by - ay)))
}

/// `JetOrHeliTaxiState::onEnter`.
fn taxi_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    let owner = ctx.owner_slot;
    let to_parking = id == s::TAXI_FROM_LANDING;
    ai(sim, ctx).set_can_path_through_units(TRUE);
    set_progress(sim, ctx, !to_parking, to_parking);
    set_flag(sim, ctx, TAXI_IN_PROGRESS, true);
    if to_parking {
        // Instantly reload flares.
        sim.reload_countermeasures(owner);
    }
    set_allow_air_loco(sim, ctx, false);
    choose(sim, ctx, LocomotorSetType::Taxiing);
    let producer_id = producer(sim, owner);
    let Some(airfield) = get_pp(sim, producer_id) else {
        return no_airfield();
    };
    let Some(info) = reserve_space(sim, ctx, airfield) else {
        return StateReturnType::Failure;
    };
    let (parking, prep) = (info.parking_space, info.runway_prep);
    let mut intermediate = None;
    let orient = gm_atan2f(prep.y - parking.y, prep.x - parking.x);
    if gm_fabsf(normalize_angle(orient - info.parking_orientation)) > PI / 128.0 {
        intermediate = intersect(
            (parking.x, parking.y, info.parking_orientation),
            (prep.x, prep.y, info.parking_orientation + PI / 2.0),
        )
        .map(|(x, y)| Coord3D::new(x, y, (parking.z + prep.z) * 0.5));
    }
    ai_update::destroy_path(sim, ctx);
    let mut path = Path::new();
    let layer = PathfindLayerEnum::Ground;
    path.prepend_node(&position(sim, owner), layer);
    path.mark_optimized();
    match id {
        s::TAXI_FROM_LANDING => {
            path.append_node(&prep, layer);
            if let Some(point) = intermediate {
                path.append_node(&point, layer);
            }
            path.append_node(&parking, layer);
        }
        s::TAXI_TO_TAKEOFF => {
            if let Some(point) = intermediate {
                path.append_node(&point, layer);
            }
            path.append_node(&prep, layer);
            path.append_node(&info.runway_start, layer);
        }
        _ => path.append_node(&parking, layer),
    }
    ai_update::set_path(sim, ctx, Some(path));
    if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
        locomotor.set_use_precise_z_pos(TRUE);
        locomotor.set_ultra_accurate(TRUE);
        locomotor.set_allow_invalid_position(TRUE);
    }
    ai(sim, ctx).ignore_obstacle_id = producer_id;
    // The base state turns destination adjusting back on.
    movement::move_out_of_way_on_enter(sim, ctx, id)
}

fn normalize_angle(angle: Real) -> Real {
    crate::combat::turret_ai::normalize_angle_cpp(angle)
}

fn taxi_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) {
    if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
        locomotor.set_use_precise_z_pos(FALSE);
        locomotor.set_ultra_accurate(FALSE);
        locomotor.set_allow_invalid_position(FALSE);
    }
    set_progress(sim, ctx, false, false);
    set_flag(sim, ctx, TAXI_IN_PROGRESS, false);
    ai(sim, ctx).set_can_path_through_units(FALSE);
    movement::move_out_of_way_on_exit(sim, ctx, id);
}

/// `JetTakeoffOrLandingState::onEnter`.
fn runway_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    let owner = ctx.owner_slot;
    let landing = id == s::LANDING;
    if is_dead(sim, owner) {
        return StateReturnType::Failure;
    }
    set_progress(sim, ctx, !landing, landing);
    set_allow_air_loco(sim, ctx, true);
    choose(sim, ctx, LocomotorSetType::Normal);
    let condition = sim.object_body_damage_state(owner);
    let penalty = sim.rules().global_data.movement_penalty_damage_state;
    let mut max_lift = 0.0;
    if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
        locomotor.set_max_lift(BIGNUM);
        max_lift = locomotor.get_max_lift(condition, penalty);
        if landing {
            let min_speed = locomotor.template.min_speed;
            locomotor.set_max_speed(min_speed);
        } else {
            locomotor.set_max_lift(0.0);
        }
    }
    ai(sim, ctx).machine.jet_states.max_lift[usize::from(landing)] = max_lift;
    set_precise(sim, ctx, true);
    let producer_id = producer(sim, owner);
    ai(sim, ctx).ignore_obstacle_id = producer_id;
    let Some(airfield) = get_pp(sim, producer_id) else {
        return no_airfield();
    };
    let Some(mut info) = reserve_space(sim, ctx, airfield) else {
        return StateReturnType::Failure;
    };
    // For takeoff the reservation may already belong to the jet behind.
    if landing && !reserve_runway(sim, ctx, airfield, landing) {
        return StateReturnType::Failure;
    }
    let path = if landing {
        vec![info.runway_approach, info.runway_end, info.runway_start]
    } else {
        info.runway_end.z = info.runway_approach.z;
        vec![info.runway_end, info.runway_exit]
    };
    movement::set_adjusts_destination(sim, ctx, id, false);
    ai(sim, ctx).machine.goal_path = path;
    movement::follow_on_enter(sim, ctx, id)
}

const BIGNUM: Real = 99999.0;

/// `PartitionManager`'s `HUGE_DIST`.
const HUGE_DIST: Real = 1_000_000.0;
/// `JetOrHeliCirclingDeadAirfieldState::HOW_OFTEN_TO_CHECK`.
const HOW_OFTEN_TO_CHECK: Int = 30;

fn runway_update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    let owner = ctx.owner_slot;
    if is_dead(sim, owner) {
        return StateReturnType::Failure;
    }
    if id == s::LANDING {
        if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
            locomotor.set_max_lift(BIGNUM);
        }
    } else if let Some(airfield) = get_pp(sim, producer(sim, owner)) {
        transfer_runway(sim, ctx, airfield);
        // Lift grows with the way covered along the runway.
        let jet_id = ctx.owner_id;
        let mut info = ParkingPlaceInfo::default();
        with_pp(sim, airfield, |pp, sim, pc| {
            pp.calc_pp_info(&*sim, pc, jet_id, &mut info);
        });
        let pos = position(sim, owner);
        let dx = info.runway_end.x - pos.x;
        let dy = info.runway_end.y - pos.y;
        let dz = info.runway_end.z - pos.z;
        let distance = gm_sqrtf(dx * dx + dy * dy + dz * dz);
        let mut ratio = 1.0 - (distance / info.runway_takeoff_dist);
        ratio *= ratio;
        if ratio < 0.0 {
            ratio = 0.0;
        }
        if ratio > 1.0 {
            ratio = 1.0;
        }
        let max_lift = ai(sim, ctx).machine.jet_states.max_lift[0];
        if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
            locomotor.set_max_lift(max_lift * ratio);
        }
    }
    movement::follow_update(sim, ctx, id)
}

fn runway_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) {
    movement::follow_on_exit(sim, ctx, id);
    let owner = ctx.owner_slot;
    set_progress(sim, ctx, false, false);
    enable_afterburners(sim, ctx, false);
    let dead = is_dead(sim, owner);
    if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
        locomotor.set_use_precise_z_pos(FALSE);
        locomotor.set_ultra_accurate(FALSE);
        // A dying jet's lift belongs to its slow death.
        if !dead {
            locomotor.set_max_lift(BIGNUM);
        }
    }
    ai(sim, ctx).ignore_obstacle_id = ObjectId::INVALID;
    let Some(airfield) = get_pp(sim, producer(sim, owner)) else {
        return;
    };
    let jet_id = ctx.owner_id;
    let keeps = jet(sim, ctx).data.keeps_parking_space_when_airborne != FALSE;
    if id != s::LANDING && !keeps {
        with_pp(sim, airfield, |pp, sim, pc| {
            pp.release_space(sim, pc, jet_id)
        });
    }
    with_pp(sim, airfield, |pp, sim, pc| {
        pp.release_runway(sim, pc, jet_id)
    });
}

/// `JetOrHeliParkOrientState::update`.
fn orient_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    if is_dead(sim, owner) {
        return StateReturnType::Failure;
    }
    let Some(airfield) = get_pp(sim, producer(sim, owner)) else {
        return StateReturnType::Failure;
    };
    let Some(info) = reserve_space(sim, ctx, airfield) else {
        return StateReturnType::Failure;
    };
    let heading = sim.object(owner).map_or(0.0, |o| o.thing.get_orientation());
    if gm_fabsf(normalize_angle(heading - info.parking_orientation)) <= 0.001 {
        return StateReturnType::Success;
    }
    if let Some(physics) = physics_update::physics_mut(sim, owner) {
        physics.scrub_velocity_2d(0.0);
    }
    let mut hover = info.parking_space;
    hover.z = position(sim, owner).z;
    sim.set_object_position(owner, &hover);
    ai(sim, ctx).set_goal_orientation(info.parking_orientation);
    StateReturnType::Continue
}

/// `JetPauseBeforeTakeoffState::onEnter`.
fn pause_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    set_progress(sim, ctx, true, false);
    let states = &mut ai(sim, ctx).machine.jet_states;
    states.when_takeoff = 0;
    states.when_transfer = 0;
    states.waited_for_taxi = ObjectId::INVALID;
    states.reset_timer = FALSE;
    states.afterburners = FALSE;
    // Without an airfield or a space, skip the step.
    let Some(airfield) = get_pp(sim, producer(sim, owner)) else {
        return StateReturnType::Success;
    };
    let Some(info) = reserve_space(sim, ctx, airfield) else {
        return StateReturnType::Success;
    };
    ai(sim, ctx)
        .machine
        .set_goal_position(Some(&info.runway_end));
    let turns = ai(sim, ctx)
        .cur_locomotor()
        .is_some_and(|l| l.get_min_speed() == 0.0);
    ai(sim, ctx).machine.jet_states.face_turns = Bool::from(turns);
    StateReturnType::Continue
}

/// The state of the AI of another jet.
fn state_of(sim: &mut dyn SimApi, id: ObjectId) -> Option<StateId> {
    let slot = sim.find_object(id)?;
    let module = sim.object(slot)?.ai_slot?;
    sim.resident_state_mut(module)?
        .downcast_mut::<AiUpdate>()
        .map(|other| other.machine.current_state_id())
}

/// `findWaiter`: another jet with a takeoff runway is still taxiing to it. The
/// first one seen is remembered.
fn find_waiter(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    let Some(airfield) = get_pp(sim, producer(sim, ctx.owner_slot)) else {
        return false;
    };
    let me = ctx.owner_id;
    let count = with_pp(sim, airfield, |pp, _, _| pp.get_runway_count()).unwrap_or(0);
    for runway in 0..count {
        let other = with_pp(sim, airfield, |pp, sim, pc| {
            pp.get_runway_reservation(sim, pc, runway, RunwayReservationType::Takeoff)
        });
        let Some(other) = other else {
            continue;
        };
        if other == me || sim.find_object(other).is_none() {
            continue;
        }
        if state_of(sim, other) == Some(s::TAXI_TO_TAKEOFF) {
            let states = &mut ai(sim, ctx).machine.jet_states;
            if states.waited_for_taxi == ObjectId::INVALID {
                states.waited_for_taxi = other;
            }
            return true;
        }
    }
    false
}

/// `JetPauseBeforeTakeoffState::update` as the reference build has it, with
/// `RETAIL_COMPATIBLE_XFER_SAVE`. The rewrite for a build without either retail
/// switch has no reference to be checked against and is not ported.
fn pause_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    if is_dead(sim, owner) {
        return StateReturnType::Failure;
    }
    // Always turn towards the runway.
    let goal = ai(sim, ctx).machine.goal_position;
    let turns = ai(sim, ctx).machine.jet_states.face_turns;
    let facing = errand::face_toward(sim, ctx, &goal, turns);
    if find_waiter(sim, ctx) {
        return StateReturnType::Continue;
    }
    let pause = jet(sim, ctx).data.takeoff_pause;
    let now = sim.frame();
    let me = ctx.owner_id;
    let states = &mut ai(sim, ctx).machine.jet_states;
    if states.reset_timer == FALSE {
        // Everyone else is ready: the countdown starts.
        states.when_takeoff = now.wrapping_add(pause);
        if states.waited_for_taxi == ObjectId::INVALID {
            states.waited_for_taxi = me;
            states.when_transfer = now.wrapping_add(1);
        } else {
            states.when_transfer = now.wrapping_add(2);
        }
        states.reset_timer = TRUE;
    }
    if states.afterburners == FALSE {
        states.afterburners = TRUE;
        enable_afterburners(sim, ctx, true);
    }
    let states = ai(sim, ctx).machine.jet_states;
    if now >= states.when_transfer {
        if let Some(airfield) = get_pp(sim, producer(sim, owner)) {
            transfer_runway(sim, ctx, airfield);
        }
    }
    if now >= states.when_takeoff {
        facing
    } else {
        StateReturnType::Continue
    }
}

/// `JetOrHeliReloadAmmoState::onEnter`.
fn reload_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    set_progress(sim, ctx, false, false);
    set_flag(sim, ctx, USE_SPECIAL_RETURN_LOCO, false);
    let now = sim.frame();
    let mut reload_time: UnsignedInt = 0;
    for slot in SLOTS {
        let Some(mut weapon) = weapon_mut(sim, owner, slot).map(|w| w.clone()) else {
            continue;
        };
        let remaining = weapon.get_remaining_ammo(now) as Int;
        let clip = weapon.template.clip_size;
        let bonus = weapon_fire::compute_bonus(&weapon, &*sim, owner, 0);
        let mut time = weapon.template.get_clip_reload_time(&bonus);
        if let Some(w) = weapon_mut(sim, owner, slot) {
            *w = weapon;
        }
        if clip > 0 {
            // Weighted by how much is missing.
            let needed = clip.wrapping_sub(remaining);
            time = time.wrapping_mul(needed) / clip;
        }
        if time as UnsignedInt > reload_time {
            reload_time = time as UnsignedInt;
        }
    }
    let reload_time = reload_time.max(1);
    let states = &mut ai(sim, ctx).machine.jet_states;
    states.reload_time = reload_time;
    states.reload_done_frame = reload_time.wrapping_add(now);
    StateReturnType::Continue
}

fn reload_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    if !cfg!(feature = "retail-crc") && get_pp(sim, producer(sim, owner)).is_none() {
        return StateReturnType::Failure;
    }
    let now = sim.frame();
    let states = ai(sim, ctx).machine.jet_states;
    let mut done = true;
    for slot in SLOTS {
        let Some(weapon) = weapon_mut(sim, owner, slot) else {
            continue;
        };
        let percent = if now >= states.reload_done_frame {
            1.0
        } else {
            let elapsed = states
                .reload_time
                .wrapping_sub(states.reload_done_frame.wrapping_sub(now));
            elapsed as Real / states.reload_time as Real
        };
        weapon.set_clip_percent_full(percent, FALSE, now);
        if weapon.get_remaining_ammo(now) as Int != weapon.template.clip_size {
            done = false;
        }
    }
    if done {
        StateReturnType::Success
    } else {
        StateReturnType::Continue
    }
}

/// `JetOrHeliReturnForLandingState::onEnter`.
/// `findSuitableAirfield`: the closest living, finished, allied airfield on the
/// jet's side of the map edge that gives it a space
/// (`PartitionFilterHasParkingPlace`).
fn find_suitable_airfield(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<ObjectSlot> {
    let owner = ctx.owner_slot;
    let id = ctx.owner_id;
    let mut tried: Vec<ObjectSlot> = Vec::new();
    loop {
        let found = {
            let view: &dyn SimApi = &*sim;
            let off_map = |slot: ObjectSlot| {
                view.object(slot)
                    .map_or(0, |o| o.private_status & PRIVATE_STATUS_OFF_MAP)
            };
            let mine = off_map(owner);
            view.closest_object_from(
                owner,
                HUGE_DIST,
                DistanceCalculationType::FromCenter2d,
                &mut |other| {
                    view.object_is_kind_of(other, KindOfType::FsAirfield) != FALSE
                        && !has_status(view, other, ObjectStatusType::UnderConstruction)
                        && !has_status(view, other, ObjectStatusType::Sold)
                        && view.player_relationship(owner, other) == Relationship::Allies
                        && !is_dead(view, other)
                        && off_map(other) == mine
                        && view
                            .object(other)
                            .is_some_and(|o| get_pp(view, o.id).is_some())
                        && !tried.contains(&other)
                },
            )
        }?;
        let accepted = with_pp(sim, found, |pp, sim, pc| {
            pp.reserve_space(sim, pc, id, 0.0, None)
        }) == Some(TRUE);
        if accepted {
            return Some(found);
        }
        tried.push(found);
    }
}

/// `JetOrHeliReturnForLandingState::onEnter`.
fn return_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    let owner = ctx.owner_slot;
    let airfield = match get_pp(sim, producer(sim, owner)) {
        Some(airfield) => airfield,
        None => {
            // Nuke the producer id, since it's dead.
            if let Some(o) = sim.object_mut(owner) {
                o.producer_id = ObjectId::INVALID;
            }
            let Some(found) = find_suitable_airfield(sim, ctx) else {
                return StateReturnType::Failure;
            };
            let new_id = sim.object(found).map_or(ObjectId::INVALID, |o| o.id);
            let Some(airfield) = get_pp(sim, new_id) else {
                return StateReturnType::Failure;
            };
            if let Some(o) = sim.object_mut(owner) {
                o.producer_id = new_id;
            }
            airfield
        }
    };
    let goal = if is_helipad_aircraft(sim, owner) {
        jet(sim, ctx).landing_pos_for_helipad
    } else {
        let Some(info) = reserve_space(sim, ctx, airfield) else {
            return StateReturnType::Failure;
        };
        if jet(sim, ctx).data.needs_runway != FALSE {
            info.runway_approach
        } else {
            info.parking_space
        }
    };
    movement::set_goal(sim, ctx, id, &goal);
    movement::set_adjusts_destination(sim, ctx, id, false);
    movement::internal_on_enter(sim, ctx, id)
}

/// `JetOrHeliReturningToDeadAirfieldState::onEnter`.
fn dead_return_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    movement::set_adjusts_destination(sim, ctx, id, true);
    let goal = jet(sim, ctx).producer_location;
    movement::set_goal(sim, ctx, id, &goal);
    movement::internal_on_enter(sim, ctx, id)
}

/// `JetOrHeliCirclingDeadAirfieldState::onEnter`, without the low fuel voice.
fn circling_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    // A jet placed on the map has no airfield, and idles back out.
    if !is_out_of_special_reload_ammo(sim, owner) && producer(sim, owner) == ObjectId::INVALID {
        return StateReturnType::Failure;
    }
    ai_update::set_locomotor_goal_none(sim, ctx);
    ai(sim, ctx).machine.jet_states.check_airfield = HOW_OFTEN_TO_CHECK;
    StateReturnType::Continue
}

/// `JetOrHeliCirclingDeadAirfieldState::update`.
fn circling_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    ai_update::set_locomotor_goal_none(sim, ctx);

    let mut rate = jet(sim, ctx).data.out_of_ammo_damage_per_second;
    if rate > 0.0 {
        // Damage per second to damage per frame, of the maximum health.
        rate *= SECONDS_PER_LOGICFRAME_REAL;
        rate *= sim.object_max_health(owner);
        let mut damage = DamageInfo::default();
        damage.input.damage_type = DamageType::Unresistable;
        damage.input.death_type = DeathType::Normal;
        damage.input.source_id = ObjectId::INVALID;
        damage.input.amount = rate;
        sim.attempt_damage(owner, &mut damage);
    }

    let check = {
        let states = &mut ai(sim, ctx).machine.jet_states;
        states.check_airfield -= 1;
        states.check_airfield <= 0
    };
    if check {
        ai(sim, ctx).machine.jet_states.check_airfield = HOW_OFTEN_TO_CHECK;
        if let Some(airfield) = find_suitable_airfield(sim, ctx) {
            let new_id = sim.object(airfield).map_or(ObjectId::INVALID, |o| o.id);
            if let Some(o) = sim.object_mut(owner) {
                o.producer_id = new_id;
            }
            return StateReturnType::Success;
        }
    }
    StateReturnType::Continue
}

pub fn state_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    let needs_runway = ai(sim, ctx).machine.jet_states.needs_runway;
    match id {
        // `HeliAIStateMachine` has plain success states here.
        s::TAKING_OFF_AWAIT_CLEARANCE | s::LANDING_AWAIT_CLEARANCE if !needs_runway => {
            StateReturnType::Success
        }
        s::TAKING_OFF_AWAIT_CLEARANCE | s::LANDING_AWAIT_CLEARANCE => {
            let landing = id == s::LANDING_AWAIT_CLEARANCE;
            set_progress(sim, ctx, !landing, landing);
            set_flag(sim, ctx, ALLOW_CIRCLING, true);
            StateReturnType::Continue
        }
        s::TAXI_FROM_HANGAR | s::TAXI_TO_TAKEOFF | s::TAXI_FROM_LANDING => {
            taxi_on_enter(sim, ctx, id)
        }
        s::PAUSE_BEFORE_TAKEOFF => pause_on_enter(sim, ctx),
        s::TAKING_OFF | s::LANDING => runway_on_enter(sim, ctx, id),
        s::ORIENT_FOR_PARKING_PLACE => {
            let owner = ctx.owner_slot;
            if is_helipad_aircraft(sim, owner) {
                return StateReturnType::Success;
            }
            set_progress(sim, ctx, false, true);
            ai(sim, ctx).ignore_obstacle_id = producer(sim, owner);
            StateReturnType::Continue
        }
        s::RELOAD_AMMO => reload_on_enter(sim, ctx),
        s::RETURNING_FOR_LANDING => return_on_enter(sim, ctx, id),
        s::RETURN_TO_DEAD_AIRFIELD => dead_return_on_enter(sim, ctx, id),
        s::CIRCLING_DEAD_AIRFIELD => circling_on_enter(sim, ctx),
        _ => StateReturnType::Failure,
    }
}

pub fn state_update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        s::TAKING_OFF_AWAIT_CLEARANCE => await_update(sim, ctx, false),
        s::LANDING_AWAIT_CLEARANCE => await_update(sim, ctx, true),
        s::TAXI_FROM_HANGAR | s::TAXI_TO_TAKEOFF | s::TAXI_FROM_LANDING => {
            // Only a carrier gives a taxiing jet a better space.
            if is_dead(sim, ctx.owner_slot) {
                return StateReturnType::Failure;
            }
            movement::internal_update(sim, ctx, id)
        }
        s::PAUSE_BEFORE_TAKEOFF => pause_update(sim, ctx),
        s::TAKING_OFF | s::LANDING => runway_update(sim, ctx, id),
        s::ORIENT_FOR_PARKING_PLACE => orient_update(sim, ctx),
        s::RELOAD_AMMO => reload_update(sim, ctx),
        s::RETURNING_FOR_LANDING | s::RETURN_TO_DEAD_AIRFIELD => {
            movement::internal_update(sim, ctx, id)
        }
        s::CIRCLING_DEAD_AIRFIELD => circling_update(sim, ctx),
        _ => StateReturnType::Failure,
    }
}

pub fn state_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) {
    match id {
        s::TAKING_OFF_AWAIT_CLEARANCE | s::LANDING_AWAIT_CLEARANCE => {
            if ai(sim, ctx).machine.jet_states.needs_runway {
                set_progress(sim, ctx, false, false);
                set_flag(sim, ctx, ALLOW_CIRCLING, false);
            }
        }
        s::TAXI_FROM_HANGAR | s::TAXI_TO_TAKEOFF | s::TAXI_FROM_LANDING => {
            taxi_on_exit(sim, ctx, id)
        }
        s::PAUSE_BEFORE_TAKEOFF | s::RELOAD_AMMO => set_progress(sim, ctx, false, false),
        s::TAKING_OFF | s::LANDING => runway_on_exit(sim, ctx, id),
        s::ORIENT_FOR_PARKING_PLACE => {
            set_progress(sim, ctx, false, false);
            ai(sim, ctx).ignore_obstacle_id = ObjectId::INVALID;
        }
        s::RETURNING_FOR_LANDING | s::RETURN_TO_DEAD_AIRFIELD => {
            movement::internal_on_exit(sim, ctx, id)
        }
        _ => {}
    }
}

pub fn create_jet_ai_update(data: &dyn ModuleData, _ctx: ModuleContext) -> Box<dyn BehaviorModule> {
    let data: &dyn Any = data.as_any();
    let typed = data
        .downcast_ref::<JetAIUpdateModuleData>()
        .expect("JetAIUpdate data type mismatch");
    let mut module = AiUpdate::new(Arc::new(typed.ai.clone()));
    module.machine.is_jet = TRUE;
    module.machine.moves.is_jet = true;
    module.machine.jet_states.needs_runway = typed.needs_runway != FALSE;
    module.derived = DerivedAi::Jet(Box::new(JetAi {
        data: Arc::new(typed.clone()),
        constructed: false,
        producer_location: Coord3D::default(),
        // The reference never initialises the storage; its pool is zeroed.
        most_recent_command: AiCommandParms::new(
            AiCommandType::MoveToPosition,
            CommandSourceType::FromPlayer,
        ),
        attack_loco_expire_frame: 0,
        attackers_miss_expire_frame: 0,
        return_to_base_frame: 0,
        targeted_by: Vec::new(),
        untargetable_expire_frame: 0,
        flags: 0,
        landing_pos_for_helipad: Coord3D::default(),
        engines_on: TRUE,
    }));
    Box::new(module)
}
