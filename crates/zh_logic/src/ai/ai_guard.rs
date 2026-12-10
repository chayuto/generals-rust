//! `PKT-424`: `AIGuard` (`AIGuard.h`, `AIGuard.cpp`) with the `AIGuardState` of
//! `AIStates.cpp` that owns its machine. Packet doc:
//! `packets/phase6/PKT-424_AIGuard.md`. Golden test:
//! `guard_states_match_the_reference` in `tests/ai/golden_s14_attack_states.rs`.
//!
//! The guard machine is plain data inside the AI module, like the machines of
//! [`super::ai_states::hunt`]. Its attack states are [`attack`] with
//! [`Host::Guard`], whose goal is the guard machine's goal and which asks
//! [`ExitConditions`] before it enters and before each update.
//!
//! A unit with `EnterGuard` (the hijacker) looks for what it can enter, and with
//! `HijackGuard` for an enemy vehicle it can hijack; its inner state is then
//! [`super::ai_states::contain`]'s enter state with [`EnterHost::Guard`]. Crate pickup
//! is the state seam.

use super::ai_states::attack::{self, AttackState, Host};
use super::ai_states::contain::{self, EnterData, EnterHost};
use super::ai_states::movement::{self, InternalMove};
use crate::ai::ai::{AI_VISIONFACTOR_GUARDINNER, AI_VISIONFACTOR_MOOD, AI_VISIONFACTOR_OWNERTYPE};
use crate::ai::ai_state_machine::state_id;
use crate::ai::ai_states::pick_up_crate::{self, CrateHost, PickUpCrate};
use crate::ai::seams::{ai_seams, SeamsGuard};
use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::contain::transport_contain::is_using_airborne_locomotor;
use crate::modules::module::CommandSourceType;
use crate::modules::update::ai_update::{
    self, ai, AiCommandParms, AiCommandType, GUARDTARGET_AREA, GUARDTARGET_LOCATION,
    GUARDTARGET_NONE, GUARDTARGET_OBJECT,
};
use crate::object::weapon_set::{CanAttackResult, ATTACK_NEW_TARGET};
use crate::pathfinder::pathfind_constants::PATHFIND_CELL_SIZE_F;
use crate::player::action_manager::{can_enter_object, can_hijack_vehicle, CanEnterType};
use crate::rules::kind_of::KindOfType;
use crate::sim::{SimApi, SimView, PRIVATE_STATUS_OFF_MAP};
use crate::spatial::partition_query::DistanceCalculationType;
use crate::spatial::PolygonTrigger;
use zh_common::core::state_machine::{
    StateExitType, StateId, StateReturnType, INVALID_STATE_ID, MAX_TRANSITION_DEPTH,
};
use zh_common::math::{Coord3D, ICoord3D};
use zh_common::types::{
    Bool, Int, ObjectId, Real, Relationship, UnsignedInt, XferVersion, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError, XferMode};

/// The states of `AIGuardMachine`.
pub mod guard_state {
    use zh_common::core::state_machine::StateId;

    pub const INNER: StateId = 5000;
    pub const IDLE: StateId = 5001;
    pub const OUTER: StateId = 5002;
    pub const RETURN: StateId = 5003;
    pub const GET_CRATE: StateId = 5004;
    pub const ATTACK_AGGRESSOR: StateId = 5005;
}

/// `GuardMode`.
pub const GUARDMODE_NORMAL: Int = 0;
pub const GUARDMODE_GUARD_WITHOUT_PURSUIT: Int = 1;
pub const GUARDMODE_GUARD_FLYING_UNITS_ONLY: Int = 2;

const EXIT_IF_OUTSIDE_RADIUS: u32 = 0x01;
const EXIT_IF_EXPIRED_DURATION: u32 = 0x02;
const EXIT_IF_NO_UNIT_FOUND: u32 = 0x04;

/// The movement key of the return state, which is an `AIInternalMoveToState`.
const MOVE_KEY: StateId = 0x1000_0000;

/// The movement key of the enter state of the inner state.
pub(crate) const ENTER_KEY: StateId = MOVE_KEY | 1;

pub(super) fn is_move_key(key: StateId) -> bool {
    key & MOVE_KEY != 0
}

/// The guard orders as `aiDoCommand` takes them; the script layer, the group
/// code and the player's commands send these to a unit's AI.
impl AiCommandParms {
    pub fn guard_position(pos: Coord3D, mode: Int, source: CommandSourceType) -> Self {
        let mut parms = Self::new(AiCommandType::GuardPosition, source);
        parms.pos = pos;
        parms.int_value = mode;
        parms
    }

    pub fn guard_object(target: ObjectId, mode: Int, source: CommandSourceType) -> Self {
        let mut parms = Self::new(AiCommandType::GuardObject, source);
        parms.obj = Some(target);
        parms.int_value = mode;
        parms
    }

    /// `name` and `center` are the polygon trigger's.
    pub fn guard_area(name: String, center: Coord3D, mode: Int, source: CommandSourceType) -> Self {
        let mut parms = Self::new(AiCommandType::GuardArea, source);
        parms.area = Some((name, center));
        parms.int_value = mode;
        parms
    }

    /// The state it orders is [`super::ai_tn_guard`].
    pub fn guard_tunnel_network(mode: Int, source: CommandSourceType) -> Self {
        let mut parms = Self::new(AiCommandType::GuardTunnelNetwork, source);
        parms.int_value = mode;
        parms
    }
}

/// `ExitConditions`. Each of the three attack states sets all it asks about when
/// it is entered, so one object serves them.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExitConditions {
    conditions: u32,
    center: Coord3D,
    radius_sqr: Real,
    give_up_frame: UnsignedInt,
}

impl ExitConditions {
    /// The members the attack state set when it was entered, which a load would leave
    /// empty: the port's extra block holds them, either direction.
    fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer.xfer_unsigned_int(&mut self.conditions)?;
        xfer.xfer_coord3d(&mut self.center)?;
        xfer.xfer_real(&mut self.radius_sqr)?;
        xfer.xfer_unsigned_int(&mut self.give_up_frame)
    }
}

/// An `AIGuardMachine` and the members of its states.
#[derive(Debug, Clone)]
pub struct GuardMachine {
    pub sleep_till: UnsignedInt,
    pub current: StateId,
    pub goal_object_id: ObjectId,
    pub goal_position: Coord3D,
    pub locked: Bool,
    pub default_state_inited: Bool,
    pub target_to_guard: ObjectId,
    pub nemesis: ObjectId,
    pub position_to_guard: Coord3D,
    /// `m_areaToGuard`, by trigger name.
    pub area: Option<String>,
    /// `m_guardMode`; not saved.
    pub mode: Int,
    idle_next_enemy_scan: UnsignedInt,
    /// Where the guarded object was last.
    guardee_pos: Coord3D,
    next_return_scan: UnsignedInt,
    return_move: InternalMove,
    crate_state: PickUpCrate,
    exit: ExitConditions,
    /// The entered state has an `m_attackState`.
    has_attack: bool,
    /// The inner state has an `m_enterState`.
    has_enter: bool,
    /// That `AIEnterState`.
    enter: EnterData,
}

impl GuardMachine {
    /// What the reference's save leaves out of the machine and a game goes on to use:
    /// the port's extra block holds it, either direction.
    pub fn xfer_hidden(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        // Version 1 since the owner's reset of 2026-12-07 (OPEN_DECISIONS.md item 13).
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        let mut flags = Bool::from(self.has_attack) | Bool::from(self.has_enter) << 1;
        xfer.xfer_bool(&mut flags)?;
        self.has_attack = flags & 1 != 0;
        self.has_enter = flags & 2 != 0;
        xfer.xfer_int(&mut self.mode)?;
        xfer.xfer_coord3d(&mut self.guardee_pos)?;
        xfer.xfer_unsigned_int(&mut self.idle_next_enemy_scan)?;
        xfer.xfer_unsigned_int(&mut self.next_return_scan)?;
        self.exit.xfer(xfer)?;
        // The return state is an `AIInternalMoveToState` whose `xfer` saves only its
        // scan time; a loaded unit on its way back headed for the map's corner.
        self.return_move.xfer(xfer)?;
        xfer.xfer_bool(&mut self.return_move.try_one_more_repath)?;
        Ok(())
    }
}

impl Default for GuardMachine {
    fn default() -> Self {
        Self {
            sleep_till: 0,
            current: INVALID_STATE_ID,
            goal_object_id: ObjectId::INVALID,
            goal_position: Coord3D::default(),
            locked: FALSE,
            default_state_inited: FALSE,
            target_to_guard: ObjectId::INVALID,
            nemesis: ObjectId::INVALID,
            position_to_guard: Coord3D::default(),
            area: None,
            mode: GUARDMODE_NORMAL,
            idle_next_enemy_scan: 0,
            guardee_pos: Coord3D::default(),
            next_return_scan: 0,
            return_move: InternalMove::default(),
            crate_state: PickUpCrate::default(),
            exit: ExitConditions::default(),
            has_attack: false,
            has_enter: false,
            enter: EnterData::default(),
        }
    }
}

/// The pickup state object of the guard machine.
pub(crate) fn crate_state(guard: &mut Guard) -> &mut PickUpCrate {
    &mut guard.get().crate_state
}

fn is_ported_pickup(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    ai_seams(sim).replaces_state(ctx.owner_id, state_id::PICK_UP_CRATE) == FALSE
}

/// The `AIGuardState` of an `AIStateMachine`.
#[derive(Debug, Clone, Default)]
pub struct Guard {
    /// `m_guardMachine`, while in the state.
    pub machine: Option<Box<GuardMachine>>,
    /// What a state whose machine was deleted under it works on.
    orphan: Box<GuardMachine>,
    generation: u32,
}

impl Guard {
    fn get(&mut self) -> &mut GuardMachine {
        match &mut self.machine {
            Some(machine) => machine,
            None => &mut self.orphan,
        }
    }

    /// The move of the return state, or of the enter state under [`ENTER_KEY`].
    pub(super) fn internal_move(&mut self, key: StateId) -> &mut InternalMove {
        if key == ENTER_KEY {
            &mut self.get().enter.base
        } else {
            &mut self.get().return_move
        }
    }

    /// The goal of the enter state: the guard machine's goal object.
    pub(crate) fn enter_goal_id(&mut self) -> ObjectId {
        self.get().goal_object_id
    }

    pub(crate) fn enter_data(&mut self) -> &mut EnterData {
        &mut self.get().enter
    }

    /// `AIGuardState::isAttack`: a machine without a state says yes.
    pub fn is_attack(&self) -> bool {
        self.machine.as_ref().is_some_and(|m| match m.current {
            INVALID_STATE_ID => true,
            guard_state::INNER | guard_state::OUTER | guard_state::ATTACK_AGGRESSOR => m.has_attack,
            _ => false,
        })
    }

    /// `AIGuardState::isGuardIdle`.
    pub fn is_guard_idle(&self) -> bool {
        self.machine
            .as_ref()
            .is_some_and(|m| m.current == guard_state::IDLE)
    }

    /// `AIGuardState::xfer`.
    pub fn xfer(
        &mut self,
        xfer: &mut dyn Xfer,
        owner: ObjectId,
        seams: &mut SeamsGuard,
    ) -> Result<(), XferError> {
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        let mut has_machine = Bool::from(self.machine.is_some());
        xfer.xfer_bool(&mut has_machine)?;
        let load = xfer.mode() == XferMode::Load;
        if load {
            self.generation = self.generation.wrapping_add(1);
            self.machine = (has_machine != FALSE).then(Box::default);
        }
        let Some(m) = &mut self.machine else {
            return Ok(());
        };
        // `AIGuardMachine::xfer`, then `StateMachine::xfer`.
        let mut machine_version: XferVersion = 2;
        xfer.xfer_version(&mut machine_version, 2)?;
        let mut base_version: XferVersion = 1;
        xfer.xfer_version(&mut base_version, 1)?;
        xfer.xfer_unsigned_int(&mut m.sleep_till)?;
        let mut default_state = guard_state::INNER;
        xfer.xfer_unsigned_int(&mut default_state)?;
        let mut current = m.current;
        xfer.xfer_unsigned_int(&mut current)?;
        m.current = current;
        let mut snapshot_all = FALSE;
        xfer.xfer_bool(&mut snapshot_all)?;
        if m.current == INVALID_STATE_ID {
            m.current = guard_state::INNER;
        }
        if m.current == guard_state::GET_CRATE {
            if seams.replaces_state(owner, state_id::PICK_UP_CRATE) == FALSE {
                m.crate_state.xfer(xfer)?;
            } else {
                seams.state_xfer(owner, state_id::PICK_UP_CRATE, xfer)?;
            }
        } else {
            let mut state_version: XferVersion = 1;
            xfer.xfer_version(&mut state_version, 1)?;
            if m.current == guard_state::IDLE {
                xfer.xfer_unsigned_int(&mut m.idle_next_enemy_scan)?;
            } else if m.current == guard_state::RETURN {
                xfer.xfer_unsigned_int(&mut m.next_return_scan)?;
            }
        }
        xfer.xfer_object_id(&mut m.goal_object_id)?;
        xfer.xfer_coord3d(&mut m.goal_position)?;
        xfer.xfer_bool(&mut m.locked)?;
        xfer.xfer_bool(&mut m.default_state_inited)?;
        xfer.xfer_object_id(&mut m.target_to_guard)?;
        xfer.xfer_object_id(&mut m.nemesis)?;
        xfer.xfer_coord3d(&mut m.position_to_guard)?;
        let mut name = m.area.clone().unwrap_or_default();
        xfer.xfer_ascii_string(&mut name)?;
        if load {
            m.area = Some(name).filter(|name| !name.is_empty());
        }
        Ok(())
    }
}

// -----------------------------------------------------------------------------
// The unit and the world
// -----------------------------------------------------------------------------

fn guard(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut Guard {
    &mut ai(sim, ctx).machine.guard
}

fn gm(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut GuardMachine {
    guard(sim, ctx).get()
}

/// Which machine is running, if any.
fn generation(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<u32> {
    let g = guard(sim, ctx);
    g.machine.is_some().then_some(g.generation)
}

fn current(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateId {
    guard(sim, ctx)
        .machine
        .as_ref()
        .map_or(INVALID_STATE_ID, |m| m.current)
}

fn position(sim: &dyn SimApi, slot: ObjectSlot) -> Coord3D {
    sim.object(slot)
        .map_or_else(Coord3D::default, |o| *o.thing.get_position())
}

fn is_enter_guard(sim: &dyn SimApi, owner: ObjectSlot) -> bool {
    sim.object(owner).is_some_and(|o| {
        o.thing
            .template_override()
            .get_final(&sim.rules().thing_factory)
            .is_some_and(|t| t.is_enter_guard() != FALSE)
    })
}

fn guarded_object(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<ObjectSlot> {
    let id = gm(sim, ctx).target_to_guard;
    sim.find_object(id)
}

/// Where the guarded object is, or else the guarded position.
fn guard_center(sim: &mut dyn SimApi, ctx: ModuleContext) -> Coord3D {
    match guarded_object(sim, ctx) {
        Some(target) => position(sim, target),
        None => gm(sim, ctx).position_to_guard,
    }
}

/// The guarded polygon trigger, with its radius and center point.
fn guard_area_of(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
) -> Option<(PolygonTrigger, Real, Coord3D)> {
    let name = gm(sim, ctx).area.clone()?;
    let terrain = sim.terrain();
    let mut area = terrain.trigger_area(&name)?.clone();
    let radius = area.get_radius();
    let center = area.get_center_point(|x, y| terrain.get_ground_height(x, y, None));
    Some((area, radius, center))
}

/// `AIGuardMachine::getStdGuardRange`.
fn std_guard_range(sim: &mut dyn SimApi, ctx: ModuleContext) -> Real {
    ai_update::vision_range(
        sim,
        ctx,
        AI_VISIONFACTOR_OWNERTYPE | AI_VISIONFACTOR_MOOD | AI_VISIONFACTOR_GUARDINNER,
    )
}

fn can_attack(result: CanAttackResult) -> bool {
    matches!(
        result,
        CanAttackResult::Possible | CanAttackResult::PossibleAfterMoving
    )
}

/// `AIGuardMachine::lookForInnerTarget`.
fn look_for_inner_target(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    let owner = ctx.owner_slot;
    if sim.object_is_able_to_attack(owner) == FALSE {
        return false;
    }
    if sim.team_common_target(owner).is_some() {
        let victim = ai_update::current_team_target(sim, owner)
            .and_then(|slot| sim.object(slot))
            .map(|o| o.id);
        if let Some(victim) = victim {
            gm(sim, ctx).nemesis = victim;
            return true;
        }
    }
    let mut pos = guard_center(sim, ctx);
    let area = guard_area_of(sim, ctx);
    let enter = is_enter_guard(sim, owner);
    let hijack = enter && is_hijack_guard(sim, owner);
    let mut range = std_guard_range(sim, ctx);
    if let Some((_, radius, center)) = &area {
        let changed = sim.frame_objects_changed_trigger_areas();
        let check = changed.wrapping_add(sim.rules().ai_data.guard_enemy_scan_rate);
        if sim.frame() > check {
            return false;
        }
        range = *radius;
        pos = *center;
    }
    let flying_only = gm(sim, ctx).mode == GUARDMODE_GUARD_FLYING_UNITS_ONLY;
    let enterable = if enter { possible_to_enter(sim, owner, &pos, range) } else { Vec::new() };
    let view: &dyn SimView = sim;
    let off_map = |slot: ObjectSlot| {
        view.object(slot)
            .is_some_and(|o| o.private_status & PRIVATE_STATUS_OFF_MAP != 0)
    };
    let mut filter = |other: ObjectSlot| {
        let Some(object) = view.object(other) else {
            return false;
        };
        enter_or_attack_filter(view, owner, other, enter, hijack, &enterable)
            && off_map(other) == off_map(owner)
            && area.as_ref().is_none_or(|(area, _, _)| {
                // `PartitionFilterPolygonTrigger`: the position cut to integers.
                let p = object.thing.get_position();
                area.contains_point(ICoord3D {
                    x: p.x as Int,
                    y: p.y as Int,
                    z: p.z as Int,
                }) != FALSE
            })
            // `PartitionFilterIsFlying`: the locomotor decides, landed or not.
            && (!flying_only || is_using_airborne_locomotor(view, other))
    };
    let found = view.closest_object_to_position(
        &pos,
        range,
        DistanceCalculationType::FromCenter2d,
        &mut filter,
    );
    let Some(id) = found.and_then(|slot| view.object(slot)).map(|o| o.id) else {
        return false;
    };
    gm(sim, ctx).nemesis = id;
    true
}

pub(super) fn is_hijack_guard(sim: &dyn SimApi, owner: ObjectSlot) -> bool {
    sim.object(owner).is_some_and(|o| {
        o.thing
            .template_override()
            .get_final(&sim.rules().thing_factory)
            .is_some_and(|t| t.is_hijack_guard() != FALSE)
    })
}

/// `PartitionFilterPossibleToEnter` (`canEnterObject` from the AI, capacity not
/// checked) over every object the closest-object search around `pos` can visit.
/// The action manager's question reaches into the target's modules, which the
/// search's filter cannot, so it is asked first; it changes nothing.
pub(super) fn possible_to_enter(
    sim: &mut dyn SimApi,
    owner: ObjectSlot,
    pos: &Coord3D,
    range: Real,
) -> Vec<ObjectSlot> {
    let mut out = sim.find_objects_in_range(pos, range);
    out.retain(|&other| {
        can_enter_object(sim, owner, other, CommandSourceType::FromAi, CanEnterType::DontCheckCapacity)
    });
    out
}

/// The first filters of the inner target search. An enter guard takes what it can
/// enter: an enemy vehicle it can hijack (`HijackGuard`) or else anything neutral.
/// Any other guard takes an enemy it can attack.
pub(super) fn enter_or_attack_filter(
    view: &dyn SimView,
    owner: ObjectSlot,
    other: ObjectSlot,
    enter: bool,
    hijack: bool,
    enterable: &[ObjectSlot],
) -> bool {
    if enter {
        if !enterable.contains(&other) {
            return false;
        }
        if hijack {
            view.player_relationship(owner, other) == Relationship::Enemies
                && can_hijack_vehicle(view, owner, other, CommandSourceType::FromAi)
        } else {
            view.player_relationship(owner, other) == Relationship::Neutral
        }
    } else {
        view.player_relationship(owner, other) == Relationship::Enemies
            && can_attack(view.able_to_attack_specific_object(
                owner,
                ATTACK_NEW_TARGET,
                other,
                CommandSourceType::FromAi,
            ))
    }
}

/// `hasAttackedMeAndICanReturnFire`, which forgets the attacker it asked about.
fn has_attacked_me(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    let owner = ctx.owner_slot;
    let attacker = sim.object_take_clearable_last_attacker(owner);
    if attacker == ObjectId::INVALID {
        return false;
    }
    let Some(target) = sim.find_object(attacker) else {
        return false;
    };
    sim.player_relationship(owner, target) == Relationship::Enemies
        && sim
            .object(target)
            .is_some_and(|o| o.is_effectively_dead() == FALSE)
        && sim.object_is_able_to_attack(owner) != FALSE
        && can_attack(sim.able_to_attack_specific_object(
            owner,
            ATTACK_NEW_TARGET,
            target,
            CommandSourceType::FromAi,
        ))
}

/// `ExitConditions::shouldExit` on the guard machine.
pub(super) fn should_exit(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    let machine = gm(sim, ctx);
    let (exit, goal) = (machine.exit, machine.goal_object_id);
    let Some(goal) = sim.find_object(goal) else {
        return exit.conditions & EXIT_IF_NO_UNIT_FOUND != 0;
    };
    if exit.conditions & EXIT_IF_EXPIRED_DURATION != 0 && sim.frame() >= exit.give_up_frame {
        return true;
    }
    if exit.conditions & EXIT_IF_OUTSIDE_RADIUS != 0 {
        let pos = position(sim, goal);
        let x = pos.x - exit.center.x;
        let y = pos.y - exit.center.y;
        let z: Real = 0.0;
        if x * x + y * y + z * z > exit.radius_sqr {
            return true;
        }
    }
    false
}

/// `setGoalObject` of the guard machine.
pub(super) fn set_goal_object(sim: &mut dyn SimApi, ctx: ModuleContext, goal: Option<ObjectSlot>) {
    let goal = goal.and_then(|slot| {
        let o = sim.object(slot)?;
        Some((o.id, *o.thing.get_position()))
    });
    let machine = gm(sim, ctx);
    if machine.locked != FALSE {
        return;
    }
    match goal {
        Some((id, pos)) => {
            machine.goal_object_id = id;
            machine.goal_position = pos;
        }
        None => machine.goal_object_id = ObjectId::INVALID,
    }
}

// -----------------------------------------------------------------------------
// The states
// -----------------------------------------------------------------------------

/// A new attack state on the nemesis, entered; the state succeeds unless the
/// attack goes on.
fn begin_attack(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    nemesis: ObjectSlot,
    kind: StateId,
) -> StateReturnType {
    ai(sim, ctx).machine.attacks.guard = AttackState::default();
    gm(sim, ctx).has_attack = true;
    set_goal_object(sim, ctx, Some(nemesis));
    match attack::on_enter(sim, ctx, Host::Guard, kind) {
        StateReturnType::Continue => StateReturnType::Continue,
        _ => StateReturnType::Success,
    }
}

fn nemesis(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<ObjectSlot> {
    let id = gm(sim, ctx).nemesis;
    sim.find_object(id)
}

fn inner_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    if is_enter_guard(sim, owner) {
        let Some(target) = nemesis(sim, ctx) else {
            return StateReturnType::Success;
        };
        gm(sim, ctx).has_enter = true;
        set_goal_object(sim, ctx, Some(target));
        return match contain::enter_on_enter(sim, ctx, EnterHost::Guard) {
            StateReturnType::Continue => StateReturnType::Continue,
            _ => StateReturnType::Success,
        };
    }
    let center = guard_center(sim, ctx);
    let Some(target) = nemesis(sim, ctx) else {
        return StateReturnType::Success;
    };
    let range = std_guard_range(sim, ctx);
    let exit = &mut gm(sim, ctx).exit;
    exit.center = center;
    exit.radius_sqr = range * range;
    exit.conditions = EXIT_IF_OUTSIDE_RADIUS | EXIT_IF_NO_UNIT_FOUND;
    begin_attack(sim, ctx, target, state_id::ATTACK_OBJECT)
}

/// The exit conditions follow the guarded object.
fn follow_guardee(sim: &mut dyn SimApi, ctx: ModuleContext) {
    if let Some(target) = guarded_object(sim, ctx) {
        let pos = position(sim, target);
        gm(sim, ctx).exit.center = pos;
    }
}

fn outer_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    if gm(sim, ctx).mode == GUARDMODE_GUARD_WITHOUT_PURSUIT {
        return StateReturnType::Success;
    }
    let mut center = guard_center(sim, ctx);
    let Some(target) = nemesis(sim, ctx) else {
        return StateReturnType::Success;
    };
    let mut range =
        ai_update::vision_range(sim, ctx, AI_VISIONFACTOR_OWNERTYPE | AI_VISIONFACTOR_MOOD);
    if let Some((_, radius, area_center)) = guard_area_of(sim, ctx) {
        if range < radius {
            range = radius;
        }
        center = area_center;
    }
    let give_up = sim
        .frame()
        .wrapping_add(sim.rules().ai_data.guard_chase_unit_frames);
    let exit = &mut gm(sim, ctx).exit;
    exit.center = center;
    exit.radius_sqr = range * range;
    exit.give_up_frame = give_up;
    exit.conditions = EXIT_IF_EXPIRED_DURATION | EXIT_IF_OUTSIDE_RADIUS | EXIT_IF_NO_UNIT_FOUND;
    begin_attack(sim, ctx, target, state_id::ATTACK_OBJECT)
}

fn outer_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    if !gm(sim, ctx).has_attack {
        return StateReturnType::Success;
    }
    follow_guardee(sim, ctx);
    let goal = gm(sim, ctx).goal_object_id;
    if let Some(goal) = sim.find_object(goal) {
        let center = gm(sim, ctx).exit.center;
        let pos = position(sim, goal);
        let x = center.x - pos.x;
        let y = center.y - pos.y;
        let z = center.z - pos.z;
        let range = std_guard_range(sim, ctx);
        if x * x + y * y + z * z <= range * range {
            let give_up = sim
                .frame()
                .wrapping_add(sim.rules().ai_data.guard_chase_unit_frames);
            gm(sim, ctx).exit.give_up_frame = give_up;
        }
    }
    attack::update(sim, ctx, Host::Guard)
}

fn aggressor_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    if let Some((source, _)) = sim.object_last_damage(owner) {
        if source != ObjectId::INVALID {
            gm(sim, ctx).nemesis = source;
        }
    }
    let Some(target) = nemesis(sim, ctx) else {
        return StateReturnType::Success;
    };
    let center = guard_center(sim, ctx);
    let range = std_guard_range(sim, ctx);
    let give_up = sim
        .frame()
        .wrapping_add(sim.rules().ai_data.guard_chase_unit_frames);
    let exit = &mut gm(sim, ctx).exit;
    exit.center = center;
    exit.radius_sqr = range * range;
    exit.give_up_frame = give_up;
    exit.conditions = EXIT_IF_EXPIRED_DURATION | EXIT_IF_NO_UNIT_FOUND | EXIT_IF_OUTSIDE_RADIUS;
    begin_attack(sim, ctx, target, state_id::ATTACK_AND_FOLLOW_OBJECT)
}

fn idle_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let now = sim.frame();
    let rate = sim.rules().ai_data.guard_enemy_scan_rate;
    let offset = sim.rng_logic_int(0, rate as Int);
    gm(sim, ctx).idle_next_enemy_scan = now.wrapping_add(offset as UnsignedInt);
    StateReturnType::Continue
}

fn idle_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let now = sim.frame();
    let next = gm(sim, ctx).idle_next_enemy_scan;
    if now < next {
        return StateReturnType::Sleep(next.wrapping_sub(now));
    }
    let next = now.wrapping_add(sim.rules().ai_data.guard_enemy_scan_rate);
    gm(sim, ctx).idle_next_enemy_scan = next;
    let sleep = StateReturnType::Sleep(next.wrapping_sub(now));
    if ai(sim, ctx).crate_created != ObjectId::INVALID {
        set_state(sim, ctx, guard_state::GET_CRATE);
        // `m_nextEnemyScanTime` is read again: the crate state can end by entering
        // this state anew, which draws the time again.
        let next = gm(sim, ctx).idle_next_enemy_scan;
        return StateReturnType::Sleep(next.wrapping_sub(now));
    }
    if look_for_inner_target(sim, ctx) {
        return StateReturnType::Success;
    }
    if let Some(target) = guarded_object(sim, ctx) {
        let pos = position(sim, target);
        let limit = 4.0_f32 * PATHFIND_CELL_SIZE_F * PATHFIND_CELL_SIZE_F;
        let machine = gm(sim, ctx);
        let dx = machine.guardee_pos.x - pos.x;
        let dy = machine.guardee_pos.y - pos.y;
        if dx * dx > limit || dy * dy > limit {
            machine.guardee_pos = pos;
            return StateReturnType::Failure;
        }
    }
    sleep
}

fn return_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let now = sim.frame();
    let rate = sim.rules().ai_data.guard_enemy_return_scan_rate;
    let offset = sim.rng_logic_int(0, rate as Int);
    gm(sim, ctx).next_return_scan = now.wrapping_add(offset as UnsignedInt);
    let mut goal = guard_center(sim, ctx);
    if let Some((_, _, center)) = guard_area_of(sim, ctx) {
        goal = center;
    }
    if ai_update::is_doing_ground_movement(sim, ctx) != FALSE {
        movement::adjust_destination(sim, ctx, &mut goal);
    }
    gm(sim, ctx).return_move.goal_position = goal;
    movement::set_adjusts_destination(sim, ctx, MOVE_KEY, true);
    movement::internal_on_enter(sim, ctx, MOVE_KEY)
}

fn return_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let now = sim.frame();
    if now >= gm(sim, ctx).next_return_scan {
        let rate = sim.rules().ai_data.guard_enemy_return_scan_rate;
        gm(sim, ctx).next_return_scan = now.wrapping_add(rate);
        if look_for_inner_target(sim, ctx) {
            return StateReturnType::Failure;
        }
    }
    movement::internal_update(sim, ctx, MOVE_KEY)
}

fn state_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        guard_state::INNER => inner_on_enter(sim, ctx),
        guard_state::IDLE => idle_on_enter(sim, ctx),
        guard_state::OUTER => outer_on_enter(sim, ctx),
        guard_state::RETURN => return_on_enter(sim, ctx),
        guard_state::GET_CRATE => {
            let Some(found) = ai_update::check_for_crate_to_pickup(sim, ctx) else {
                return StateReturnType::Success;
            };
            let slot = sim.find_object(found);
            set_goal_object(sim, ctx, slot);
            if is_ported_pickup(sim, ctx) {
                let goal = gm(sim, ctx).goal_object_id;
                return pick_up_crate::on_enter(sim, ctx, CrateHost::Guard, goal);
            }
            ai_seams(sim).state_enter(ctx.owner_id, state_id::PICK_UP_CRATE)
        }
        guard_state::ATTACK_AGGRESSOR => aggressor_on_enter(sim, ctx),
        _ => StateReturnType::Failure,
    }
}

/// `loadPostProcess` of the loaded machine's current state. The inner, outer and
/// attack aggressor states enter again, which makes their attack state (`AIGuard.cpp`);
/// the idle and return states do nothing. The result is not used.
pub(crate) fn load_post_process(sim: &mut dyn SimApi, ctx: ModuleContext) {
    // The port's exact load puts the attack state and the members back from its own
    // block; entering again would also reset the weapons' shot counts and the
    // locomotor (g2_044).
    if sim.exact_xfer() {
        return;
    }
    let id = current(sim, ctx);
    if matches!(
        id,
        guard_state::INNER | guard_state::OUTER | guard_state::ATTACK_AGGRESSOR
    ) {
        state_on_enter(sim, ctx, id);
    }
}

fn state_update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        guard_state::INNER => {
            if gm(sim, ctx).has_attack {
                follow_guardee(sim, ctx);
                attack::update(sim, ctx, Host::Guard)
            } else if gm(sim, ctx).has_enter {
                contain::enter_update(sim, ctx, EnterHost::Guard)
            } else {
                StateReturnType::Success
            }
        }
        guard_state::IDLE => idle_update(sim, ctx),
        guard_state::OUTER => outer_update(sim, ctx),
        guard_state::RETURN => return_update(sim, ctx),
        guard_state::GET_CRATE => {
            if is_ported_pickup(sim, ctx) {
                return pick_up_crate::update(sim, ctx, CrateHost::Guard);
            }
            ai_seams(sim).state_update(ctx.owner_id, state_id::PICK_UP_CRATE)
        }
        guard_state::ATTACK_AGGRESSOR => {
            if !gm(sim, ctx).has_attack {
                return StateReturnType::Success;
            }
            follow_guardee(sim, ctx);
            attack::update(sim, ctx, Host::Guard)
        }
        _ => StateReturnType::Failure,
    }
}

fn state_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId, status: StateExitType) {
    match id {
        guard_state::INNER | guard_state::OUTER | guard_state::ATTACK_AGGRESSOR => {
            if gm(sim, ctx).has_attack {
                attack::on_exit(sim, ctx, Host::Guard, status);
                gm(sim, ctx).has_attack = false;
            } else if gm(sim, ctx).has_enter {
                contain::enter_on_exit(sim, ctx, EnterHost::Guard);
                gm(sim, ctx).has_enter = false;
            }
            // The outer state keeps the team's target.
            if id != guard_state::OUTER {
                sim.set_team_common_target(ctx.owner_slot, ObjectId::INVALID);
            }
        }
        guard_state::RETURN => movement::internal_on_exit(sim, ctx, MOVE_KEY),
        _ => {}
    }
}

// -----------------------------------------------------------------------------
// `AIGuardMachine`
// -----------------------------------------------------------------------------

/// The success and failure targets, and whether being attacked ends the state.
fn links(id: StateId) -> (StateId, StateId, bool) {
    use guard_state as g;
    let retail = cfg!(feature = "retail-crc");
    match id {
        g::INNER => (g::OUTER, g::OUTER, retail),
        g::RETURN => (g::IDLE, g::INNER, retail),
        g::IDLE => (g::INNER, g::RETURN, true),
        g::OUTER => (g::GET_CRATE, g::GET_CRATE, false),
        g::GET_CRATE => (g::RETURN, g::RETURN, false),
        _ => (g::INNER, g::INNER, false),
    }
}

/// `internalSetState`. `depth` counts the nested transition checks.
fn internal_set_state(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    new_id: StateId,
    depth: u32,
) -> StateReturnType {
    let Some(made) = generation(sim, ctx) else {
        return StateReturnType::Failure;
    };
    gm(sim, ctx).sleep_till = 0;
    let old = current(sim, ctx);
    if old != INVALID_STATE_ID {
        state_on_exit(sim, ctx, old, StateExitType::Normal);
    }
    if generation(sim, ctx) != Some(made) {
        return StateReturnType::Failure;
    }
    gm(sim, ctx).current = new_id;
    let status = state_on_enter(sim, ctx, new_id);
    if generation(sim, ctx) != Some(made) {
        return StateReturnType::Failure;
    }
    finish(sim, ctx, new_id, status, depth)
}

/// What follows `onEnter` and `update`.
fn finish(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    ran: StateId,
    mut status: StateReturnType,
    depth: u32,
) -> StateReturnType {
    let now_in = current(sim, ctx);
    if now_in == INVALID_STATE_ID {
        return StateReturnType::Failure;
    }
    if now_in != ran {
        status = StateReturnType::Continue;
    }
    if let StateReturnType::Sleep(frames) = status {
        let until = sim.frame().wrapping_add(frames);
        gm(sim, ctx).sleep_till = until;
        return check_sleep_transitions(sim, ctx, status, depth);
    }
    if depth + 1 >= MAX_TRANSITION_DEPTH {
        return StateReturnType::Failure;
    }
    let (success, failure, aggressors) = links(now_in);
    match status {
        StateReturnType::Success => internal_set_state(sim, ctx, success, depth + 1),
        StateReturnType::Failure => internal_set_state(sim, ctx, failure, depth + 1),
        other => {
            if aggressors && has_attacked_me(sim, ctx) {
                internal_set_state(sim, ctx, guard_state::ATTACK_AGGRESSOR, depth + 1)
            } else {
                other
            }
        }
    }
}

fn check_sleep_transitions(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    status: StateReturnType,
    depth: u32,
) -> StateReturnType {
    let (_, _, aggressors) = links(current(sim, ctx));
    if aggressors && has_attacked_me(sim, ctx) {
        return internal_set_state(sim, ctx, guard_state::ATTACK_AGGRESSOR, depth);
    }
    status
}

/// `StateMachine::setState`.
fn set_state(sim: &mut dyn SimApi, ctx: ModuleContext, new_id: StateId) -> StateReturnType {
    if gm(sim, ctx).locked != FALSE {
        return StateReturnType::Continue;
    }
    internal_set_state(sim, ctx, new_id, 0)
}

/// `StateMachine::updateStateMachine`.
fn update_machine(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let now = sim.frame();
    let Some(made) = generation(sim, ctx) else {
        return StateReturnType::Failure;
    };
    let machine = gm(sim, ctx);
    let (id, sleep_till) = (machine.current, machine.sleep_till);
    if sleep_till != 0 && now < sleep_till {
        if id == INVALID_STATE_ID {
            return StateReturnType::Failure;
        }
        let left = StateReturnType::Sleep(sleep_till.wrapping_sub(now));
        return check_sleep_transitions(sim, ctx, left, 0);
    }
    machine.sleep_till = 0;
    if id == INVALID_STATE_ID {
        return StateReturnType::Failure;
    }
    let status = state_update(sim, ctx, id);
    if generation(sim, ctx) != Some(made) {
        return StateReturnType::Failure;
    }
    finish(sim, ctx, id, status, 0)
}

// -----------------------------------------------------------------------------
// `AIGuardState`
// -----------------------------------------------------------------------------

pub(super) fn on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let unit = ai(sim, ctx);
    let mut machine = GuardMachine {
        mode: unit.guard_mode,
        ..GuardMachine::default()
    };
    let (kind, object) = (unit.guard_target_type[1], unit.object_to_guard);
    match kind {
        GUARDTARGET_LOCATION => machine.position_to_guard = unit.location_to_guard,
        GUARDTARGET_AREA => {
            machine.area = Some(unit.area_to_guard.clone()).filter(|name| !name.is_empty());
        }
        _ => {}
    }
    if kind == GUARDTARGET_OBJECT && sim.find_object(object).is_some() {
        machine.target_to_guard = object;
    }
    let g = guard(sim, ctx);
    g.generation = g.generation.wrapping_add(1);
    g.machine = Some(Box::new(machine));
    // `initDefaultState`.
    gm(sim, ctx).default_state_inited = TRUE;
    if internal_set_state(sim, ctx, guard_state::INNER, 0) == StateReturnType::Failure {
        return StateReturnType::Failure;
    }
    set_state(sim, ctx, guard_state::RETURN)
}

/// Deletes the machine, whose current state exits, and moves on to the guard
/// target given next.
pub(super) fn on_exit(sim: &mut dyn SimApi, ctx: ModuleContext) {
    if let Some(made) = generation(sim, ctx) {
        let id = current(sim, ctx);
        if id != INVALID_STATE_ID {
            state_on_exit(sim, ctx, id, StateExitType::Reset);
        }
        if generation(sim, ctx) == Some(made) {
            guard(sim, ctx).machine = None;
        }
    }
    let types = &mut ai(sim, ctx).guard_target_type;
    types[1] = types[0];
    types[0] = GUARDTARGET_NONE;
}

pub(super) fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    if generation(sim, ctx).is_none() {
        return StateReturnType::Failure;
    }
    let owner = ctx.owner_slot;
    let now = sim.frame();
    let jet = ai(sim, ctx).machine.is_jet != FALSE;
    if jet
        && sim
            .object_mut(owner)
            .is_some_and(|o| o.weapon_set.is_out_of_ammo(now) != FALSE)
        && sim.object_is_kind_of(owner, KindOfType::Projectile) == FALSE
        && !is_enter_guard(sim, owner)
    {
        return StateReturnType::Failure;
    }
    // The guard machine's states must not switch the AI out of guarding.
    ai(sim, ctx).machine.lock();
    let status = update_machine(sim, ctx);
    ai(sim, ctx).machine.unlock();
    status
}
