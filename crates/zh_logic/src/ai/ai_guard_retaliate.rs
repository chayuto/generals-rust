//! `PKT-425`: `AIGuardRetaliate` (`AIGuardRetaliate.h`, `AIGuardRetaliate.cpp`)
//! with the `AIGuardRetaliateState` of `AIStates.cpp` that owns its machine.
//! Reference: `tests/cpp_harness/gen_s18_retaliate_states.cpp`, run by
//! `tests/ai/golden_s14_attack_states.rs` (AI save bytes and checksum included).
//! Unverified: a unit that enters or hijacks, a crate to pick up, a nemesis that
//! is gone before the first state, loading a save, the `retail-crc` links.
//!
//! The machine is plain data inside the AI module, like [`super::ai_guard`]. Its
//! attack states are [`attack`] with [`Host::Retaliate`], whose goal is this
//! machine's goal and which asks [`should_exit`].
//!
//! Reference quirks kept:
//! - The first state defined, and so the one the machine starts in, is the
//!   aggressor state, whatever its comment says.
//! - The aggressor state attacks a last damager that is no enemy too; only the
//!   saved nemesis is left alone then.
//! - No state of the machine overrides `isAttack`.
//!
//! Loading a save enters the inner, outer and aggressor states again, as their
//! `loadPostProcess` does ([`load_post_process`]); a game the port saved itself
//! keeps them whole instead. No save of the reference with this machine in one of
//! those states has been loaded.
//! As for [`super::ai_guard`], a unit with `EnterGuard` looks for what it can enter,
//! and its inner state is then the enter state with [`EnterHost::GuardRetaliate`].

use super::ai_guard::{enter_or_attack_filter, is_hijack_guard, possible_to_enter};
use super::ai_states::attack::{self, AttackState, Host};
use super::ai_states::contain::{self, EnterData, EnterHost};
use super::ai_states::movement::{self, InternalMove};
use crate::ai::ai::{
    allow_reject_buildings, AI_VISIONFACTOR_GUARDINNER, AI_VISIONFACTOR_MOOD,
    AI_VISIONFACTOR_OWNERTYPE,
};
use crate::ai::ai_state_machine::state_id;
use crate::ai::ai_states::pick_up_crate::{self, CrateHost, PickUpCrate};
use crate::ai::seams::{ai_seams, SeamsGuard};
use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::module::CommandSourceType;
use crate::modules::update::ai_update::{self, ai, GUARDTARGET_NONE};
use crate::object::weapon_set::{CanAttackResult, ATTACK_NEW_TARGET};
use crate::rules::combat_types::DamageType;
use crate::rules::kind_of::KindOfType;
use crate::sim::{SimApi, SimView, PRIVATE_STATUS_OFF_MAP};
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::core::state_machine::{
    StateExitType, StateId, StateReturnType, EXIT_MACHINE_WITH_SUCCESS, INVALID_STATE_ID,
    MAX_TRANSITION_DEPTH,
};
use zh_common::math::Coord3D;
use zh_common::types::{
    Bool, ObjectId, Real, Relationship, UnsignedInt, XferVersion, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError, XferMode};

/// The states of `AIGuardRetaliateMachine`.
pub mod retaliate_state {
    use zh_common::core::state_machine::StateId;

    pub const INNER: StateId = 5000;
    pub const IDLE: StateId = 5001;
    pub const OUTER: StateId = 5002;
    pub const RETURN: StateId = 5003;
    pub const GET_CRATE: StateId = 5004;
    pub const ATTACK_AGGRESSOR: StateId = 5005;
}

use retaliate_state as r;

/// The movement key of the return state, which is an `AIInternalMoveToState`.
const MOVE_KEY: StateId = 0x0200_0000;

/// The movement key of the enter state of the inner state.
pub(crate) const ENTER_KEY: StateId = MOVE_KEY | 1;

pub(super) fn is_move_key(key: StateId) -> bool {
    key & MOVE_KEY != 0
}

const EXIT_IF_OUTSIDE_RADIUS: u32 = 0x01;
const EXIT_IF_EXPIRED_DURATION: u32 = 0x02;
const EXIT_IF_NO_UNIT_FOUND: u32 = 0x04;

/// `GuardRetaliateExitConditions`. Each of the three attack states sets all it
/// asks about when it is entered, so one object serves them.
#[derive(Debug, Clone, Copy, Default)]
struct ExitConditions {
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

/// An `AIGuardRetaliateMachine` and the members of its states.
#[derive(Debug, Clone)]
pub struct RetaliateMachine {
    pub sleep_till: UnsignedInt,
    pub current: StateId,
    pub goal_object_id: ObjectId,
    pub goal_position: Coord3D,
    pub locked: Bool,
    pub default_state_inited: Bool,
    pub nemesis: ObjectId,
    pub position_to_guard: Coord3D,
    idle_next_enemy_scan: UnsignedInt,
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

impl RetaliateMachine {
    /// What the reference's save leaves out of the machine and a game goes on to use
    /// (whether the entered state has an attack or an enter state, which a load makes
    /// again, and the two scan times of states that are not the current one): the port's
    /// extra block holds it, either direction.
    pub fn xfer_hidden(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        // Version 1 since the owner's reset of 2026-12-07 (OPEN_DECISIONS.md item 13).
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        let mut flags = Bool::from(self.has_attack) | Bool::from(self.has_enter) << 1;
        xfer.xfer_bool(&mut flags)?;
        self.has_attack = flags & 1 != 0;
        self.has_enter = flags & 2 != 0;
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

impl Default for RetaliateMachine {
    fn default() -> Self {
        Self {
            sleep_till: 0,
            current: INVALID_STATE_ID,
            goal_object_id: ObjectId::INVALID,
            goal_position: Coord3D::default(),
            locked: FALSE,
            default_state_inited: FALSE,
            nemesis: ObjectId::INVALID,
            position_to_guard: Coord3D::default(),
            idle_next_enemy_scan: 0,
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

/// The pickup state object of the machine.
pub(crate) fn crate_state(guard: &mut GuardRetaliate) -> &mut PickUpCrate {
    &mut guard.get().crate_state
}

/// The `AIGuardRetaliateState` of an `AIStateMachine`.
#[derive(Debug, Clone, Default)]
pub struct GuardRetaliate {
    /// `m_guardRetaliateMachine`, while in the state.
    pub machine: Option<Box<RetaliateMachine>>,
    /// What a state whose machine was deleted under it works on.
    orphan: Box<RetaliateMachine>,
    generation: u32,
}

impl GuardRetaliate {
    fn get(&mut self) -> &mut RetaliateMachine {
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

    /// The goal of the enter state: the machine's goal object.
    pub(crate) fn enter_goal_id(&mut self) -> ObjectId {
        self.get().goal_object_id
    }

    pub(crate) fn enter_data(&mut self) -> &mut EnterData {
        &mut self.get().enter
    }

    /// `AIGuardRetaliateState::isAttack`: only a machine without a state says
    /// yes.
    pub fn is_attack(&self) -> bool {
        self.machine
            .as_ref()
            .is_some_and(|m| m.current == INVALID_STATE_ID)
    }

    /// `AIGuardRetaliateState::xfer`.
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
        if xfer.mode() == XferMode::Load {
            self.generation = self.generation.wrapping_add(1);
            self.machine = (has_machine != FALSE).then(Box::default);
        }
        let Some(m) = &mut self.machine else {
            return Ok(());
        };
        // `AIGuardRetaliateMachine::xfer`, then `StateMachine::xfer`.
        let mut machine_version: XferVersion = 2;
        xfer.xfer_version(&mut machine_version, 2)?;
        if machine_version >= 2 {
            let mut base_version: XferVersion = 1;
            xfer.xfer_version(&mut base_version, 1)?;
            xfer.xfer_unsigned_int(&mut m.sleep_till)?;
            let mut default_state = r::ATTACK_AGGRESSOR;
            xfer.xfer_unsigned_int(&mut default_state)?;
            let mut current = m.current;
            xfer.xfer_unsigned_int(&mut current)?;
            m.current = current;
            let mut snapshot_all = FALSE;
            xfer.xfer_bool(&mut snapshot_all)?;
            if m.current == INVALID_STATE_ID {
                m.current = r::ATTACK_AGGRESSOR;
            }
            if m.current == r::GET_CRATE {
                if seams.replaces_state(owner, state_id::PICK_UP_CRATE) == FALSE {
                    m.crate_state.xfer(xfer)?;
                } else {
                    seams.state_xfer(owner, state_id::PICK_UP_CRATE, xfer)?;
                }
            } else {
                let mut state_version: XferVersion = 1;
                xfer.xfer_version(&mut state_version, 1)?;
                if m.current == r::IDLE {
                    xfer.xfer_unsigned_int(&mut m.idle_next_enemy_scan)?;
                } else if m.current == r::RETURN {
                    xfer.xfer_unsigned_int(&mut m.next_return_scan)?;
                }
            }
            xfer.xfer_object_id(&mut m.goal_object_id)?;
            xfer.xfer_coord3d(&mut m.goal_position)?;
            xfer.xfer_bool(&mut m.locked)?;
            xfer.xfer_bool(&mut m.default_state_inited)?;
        }
        xfer.xfer_object_id(&mut m.nemesis)?;
        xfer.xfer_coord3d(&mut m.position_to_guard)
    }
}

// -----------------------------------------------------------------------------
// The unit and the world
// -----------------------------------------------------------------------------

fn guard(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut GuardRetaliate {
    &mut ai(sim, ctx).machine.guard_retaliate
}

fn gm(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut RetaliateMachine {
    guard(sim, ctx).get()
}

/// Which machine is running, if any.
fn generation(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<u32> {
    let state = guard(sim, ctx);
    state.machine.is_some().then_some(state.generation)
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

fn nemesis(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<ObjectSlot> {
    let id = gm(sim, ctx).nemesis;
    sim.find_object(id)
}

/// `AIGuardRetaliateMachine::getStdGuardRange`.
fn std_guard_range(sim: &mut dyn SimApi, ctx: ModuleContext) -> Real {
    ai_update::vision_range(
        sim,
        ctx,
        AI_VISIONFACTOR_OWNERTYPE | AI_VISIONFACTOR_MOOD | AI_VISIONFACTOR_GUARDINNER,
    )
}

/// The vision range without the inner guard factor.
fn mood_range(sim: &mut dyn SimApi, ctx: ModuleContext) -> Real {
    ai_update::vision_range(sim, ctx, AI_VISIONFACTOR_OWNERTYPE | AI_VISIONFACTOR_MOOD)
}

fn chase_end(sim: &dyn SimApi) -> UnsignedInt {
    sim.frame()
        .wrapping_add(sim.rules().ai_data.guard_chase_unit_frames)
}

fn can_attack(result: CanAttackResult) -> bool {
    matches!(
        result,
        CanAttackResult::Possible | CanAttackResult::PossibleAfterMoving
    )
}

/// `AIGuardRetaliateMachine::lookForInnerTarget`.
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
    let enter = is_enter_guard(sim, owner);
    let hijack = enter && is_hijack_guard(sim, owner);
    let range = std_guard_range(sim, ctx);
    let pos = gm(sim, ctx).position_to_guard;
    let enterable = if enter { possible_to_enter(sim, owner, &pos, range) } else { Vec::new() };
    let view: &dyn SimView = sim;
    let off_map = |slot: ObjectSlot| {
        view.object(slot)
            .is_some_and(|o| o.private_status & PRIVATE_STATUS_OFF_MAP != 0)
    };
    let mut filter = |other: ObjectSlot| {
        view.object(other).is_some()
            && enter_or_attack_filter(view, owner, other, enter, hijack, &enterable)
            // `PartitionFilterRejectBuildings` is an attack guard's only.
            && (enter || allow_reject_buildings(view, owner, other))
            && off_map(other) == off_map(owner)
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

/// `GuardRetaliateExitConditions::shouldExit`.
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
        let theirs = position(sim, goal);
        let mine = position(sim, ctx.owner_slot);
        let range = std_guard_range(sim, ctx);
        let flat = |p: Coord3D| {
            let x = p.x - exit.center.x;
            let y = p.y - exit.center.y;
            let z: Real = 0.0;
            x * x + y * y + z * z
        };
        // The aggressor too far from the center, or the unit past its guard range.
        if flat(theirs) > exit.radius_sqr || flat(mine) > range * range {
            return true;
        }
    }
    false
}

/// `setGoalObject` of the machine.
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

/// A new attack state on `target`, entered; the state succeeds unless the attack
/// goes on.
fn begin_attack(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    target: ObjectSlot,
    exit: ExitConditions,
) -> StateReturnType {
    gm(sim, ctx).exit = exit;
    ai(sim, ctx).machine.attacks.guard = AttackState::default();
    gm(sim, ctx).has_attack = true;
    set_goal_object(sim, ctx, Some(target));
    match attack::on_enter(sim, ctx, Host::Retaliate, state_id::ATTACK_OBJECT) {
        StateReturnType::Continue => StateReturnType::Continue,
        _ => StateReturnType::Success,
    }
}

fn inner_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    if is_enter_guard(sim, owner) {
        let Some(target) = nemesis(sim, ctx) else {
            return StateReturnType::Success;
        };
        gm(sim, ctx).has_enter = true;
        set_goal_object(sim, ctx, Some(target));
        return match contain::enter_on_enter(sim, ctx, EnterHost::GuardRetaliate) {
            StateReturnType::Continue => StateReturnType::Continue,
            _ => StateReturnType::Success,
        };
    }
    let center = gm(sim, ctx).position_to_guard;
    let Some(target) = nemesis(sim, ctx) else {
        return StateReturnType::Success;
    };
    let radius = 1.5_f32 * std_guard_range(sim, ctx);
    let exit = ExitConditions {
        conditions: EXIT_IF_OUTSIDE_RADIUS | EXIT_IF_NO_UNIT_FOUND,
        center,
        radius_sqr: radius * radius,
        give_up_frame: 0,
    };
    begin_attack(sim, ctx, target, exit)
}

fn outer_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let center = gm(sim, ctx).position_to_guard;
    let Some(target) = nemesis(sim, ctx) else {
        return StateReturnType::Success;
    };
    let range = mood_range(sim, ctx);
    let radius = 0.67_f32 * (range + std_guard_range(sim, ctx));
    let exit = ExitConditions {
        conditions: EXIT_IF_EXPIRED_DURATION | EXIT_IF_OUTSIDE_RADIUS | EXIT_IF_NO_UNIT_FOUND,
        center,
        radius_sqr: radius * radius,
        give_up_frame: chase_end(sim),
    };
    begin_attack(sim, ctx, target, exit)
}

fn outer_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    if !gm(sim, ctx).has_attack {
        return StateReturnType::Success;
    }
    let goal = gm(sim, ctx).goal_object_id;
    if let Some(goal) = sim.find_object(goal) {
        let center = gm(sim, ctx).exit.center;
        let pos = position(sim, goal);
        let x = center.x - pos.x;
        let y = center.y - pos.y;
        let z = center.z - pos.z;
        let range = std_guard_range(sim, ctx);
        if x * x + y * y + z * z <= range * range {
            let give_up = chase_end(sim);
            gm(sim, ctx).exit.give_up_frame = give_up;
        }
    }
    attack::update(sim, ctx, Host::Retaliate)
}

fn aggressor_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    let mut target = nemesis(sim, ctx);
    if target.is_none() {
        let healing = sim.object_last_damage_type(owner) == Some(DamageType::Healing);
        if let Some((source, _)) = sim.object_last_damage(owner) {
            if source != ObjectId::INVALID && !healing {
                target = sim.find_object(source);
                if target
                    .is_some_and(|t| sim.player_relationship(owner, t) == Relationship::Enemies)
                {
                    gm(sim, ctx).nemesis = source;
                }
            }
        }
    }
    let Some(target) = target else {
        return StateReturnType::Success;
    };
    let center = gm(sim, ctx).position_to_guard;
    let range = mood_range(sim, ctx);
    let give_up_frame = chase_end(sim);
    let radius = range + std_guard_range(sim, ctx);
    let exit = ExitConditions {
        conditions: EXIT_IF_EXPIRED_DURATION | EXIT_IF_OUTSIDE_RADIUS | EXIT_IF_NO_UNIT_FOUND,
        center,
        radius_sqr: radius * radius,
        give_up_frame,
    };
    begin_attack(sim, ctx, target, exit)
}

fn idle_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let now = sim.frame();
    let rate = sim.rules().ai_data.guard_enemy_scan_rate;
    let offset = sim.rng_logic_int(0, rate as i32);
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
    if ai(sim, ctx).crate_created != ObjectId::INVALID {
        set_state(sim, ctx, r::GET_CRATE);
        // `m_nextEnemyScanTime` is read again: the crate state can end by entering
        // this state anew, which draws the time again.
        let next = gm(sim, ctx).idle_next_enemy_scan;
        return StateReturnType::Sleep(next.wrapping_sub(now));
    }
    if look_for_inner_target(sim, ctx) {
        StateReturnType::Success
    } else {
        // Nobody left: the machine is done.
        StateReturnType::Failure
    }
}

fn return_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let now = sim.frame();
    let rate = sim.rules().ai_data.guard_enemy_return_scan_rate;
    let offset = sim.rng_logic_int(0, rate as i32);
    gm(sim, ctx).next_return_scan = now.wrapping_add(offset as UnsignedInt);
    let mut goal = gm(sim, ctx).position_to_guard;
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

fn is_ported_pickup(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    ai_seams(sim).replaces_state(ctx.owner_id, state_id::PICK_UP_CRATE) == FALSE
}

/// `loadPostProcess` of the loaded machine's current state: the inner, outer and
/// attack aggressor states enter again (`AIGuardRetaliate.cpp` 363 to 366, 486 to
/// 489 and 876 to 879). The result is not used.
pub(crate) fn load_post_process(sim: &mut dyn SimApi, ctx: ModuleContext) {
    // The port's exact load puts the attack state and the members back from its own
    // block; entering again would also reset the weapons' shot counts and the
    // locomotor (g2_044).
    if sim.exact_xfer() {
        return;
    }
    let id = current(sim, ctx);
    if matches!(id, r::INNER | r::OUTER | r::ATTACK_AGGRESSOR) {
        state_on_enter(sim, ctx, id);
    }
}

fn state_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        r::INNER => inner_on_enter(sim, ctx),
        r::IDLE => idle_on_enter(sim, ctx),
        r::OUTER => outer_on_enter(sim, ctx),
        r::RETURN => return_on_enter(sim, ctx),
        r::GET_CRATE => {
            let Some(found) = ai_update::check_for_crate_to_pickup(sim, ctx) else {
                return StateReturnType::Success;
            };
            let slot = sim.find_object(found);
            set_goal_object(sim, ctx, slot);
            if is_ported_pickup(sim, ctx) {
                let goal = gm(sim, ctx).goal_object_id;
                return pick_up_crate::on_enter(sim, ctx, CrateHost::Retaliate, goal);
            }
            ai_seams(sim).state_enter(ctx.owner_id, state_id::PICK_UP_CRATE)
        }
        r::ATTACK_AGGRESSOR => aggressor_on_enter(sim, ctx),
        _ => StateReturnType::Failure,
    }
}

fn state_update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        r::INNER => {
            if gm(sim, ctx).has_attack {
                attack::update(sim, ctx, Host::Retaliate)
            } else if gm(sim, ctx).has_enter {
                contain::enter_update(sim, ctx, EnterHost::GuardRetaliate)
            } else {
                StateReturnType::Success
            }
        }
        r::IDLE => idle_update(sim, ctx),
        r::OUTER => outer_update(sim, ctx),
        r::RETURN => return_update(sim, ctx),
        r::GET_CRATE => {
            if is_ported_pickup(sim, ctx) {
                return pick_up_crate::update(sim, ctx, CrateHost::Retaliate);
            }
            ai_seams(sim).state_update(ctx.owner_id, state_id::PICK_UP_CRATE)
        }
        r::ATTACK_AGGRESSOR => {
            if !gm(sim, ctx).has_attack {
                return StateReturnType::Success;
            }
            attack::update(sim, ctx, Host::Retaliate)
        }
        _ => StateReturnType::Failure,
    }
}

fn state_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId, status: StateExitType) {
    match id {
        r::INNER | r::OUTER | r::ATTACK_AGGRESSOR => {
            if gm(sim, ctx).has_attack {
                attack::on_exit(sim, ctx, Host::Retaliate, status);
                gm(sim, ctx).has_attack = false;
            } else if gm(sim, ctx).has_enter {
                contain::enter_on_exit(sim, ctx, EnterHost::GuardRetaliate);
                gm(sim, ctx).has_enter = false;
            }
            // The outer state keeps the team's target.
            if id != r::OUTER {
                ai_update::set_team_target(sim, ctx.owner_slot, None);
            }
        }
        r::RETURN => movement::internal_on_exit(sim, ctx, MOVE_KEY),
        _ => {}
    }
}

// -----------------------------------------------------------------------------
// `AIGuardRetaliateMachine`
// -----------------------------------------------------------------------------

/// The success and failure targets, and whether being attacked ends the state.
fn links(id: StateId) -> (StateId, StateId, bool) {
    match id {
        r::RETURN => (r::IDLE, r::INNER, cfg!(feature = "retail-crc")),
        r::IDLE => (r::INNER, EXIT_MACHINE_WITH_SUCCESS, true),
        r::INNER => (r::OUTER, r::OUTER, false),
        r::OUTER => (r::GET_CRATE, r::GET_CRATE, false),
        _ => (r::RETURN, r::RETURN, false),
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

/// A transition, which may be out of the machine.
fn transition(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    target: StateId,
    depth: u32,
) -> StateReturnType {
    if target != EXIT_MACHINE_WITH_SUCCESS {
        return internal_set_state(sim, ctx, target, depth);
    }
    gm(sim, ctx).sleep_till = 0;
    let old = current(sim, ctx);
    if old != INVALID_STATE_ID {
        state_on_exit(sim, ctx, old, StateExitType::Normal);
    }
    gm(sim, ctx).current = INVALID_STATE_ID;
    StateReturnType::Success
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
        StateReturnType::Success => transition(sim, ctx, success, depth + 1),
        StateReturnType::Failure => transition(sim, ctx, failure, depth + 1),
        other => {
            if aggressors && has_attacked_me(sim, ctx) {
                internal_set_state(sim, ctx, r::ATTACK_AGGRESSOR, depth + 1)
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
        return internal_set_state(sim, ctx, r::ATTACK_AGGRESSOR, depth);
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
// `AIGuardRetaliateState`
// -----------------------------------------------------------------------------

pub(super) fn on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let unit = ai(sim, ctx);
    let (position_to_guard, goal) = (unit.machine.goal_position, unit.machine.goal_object_id);
    let mut machine = RetaliateMachine {
        position_to_guard,
        ..RetaliateMachine::default()
    };
    if sim.find_object(goal).is_some() {
        machine.nemesis = goal;
    }
    let state = guard(sim, ctx);
    state.generation = state.generation.wrapping_add(1);
    state.machine = Some(Box::new(machine));
    // `initDefaultState`.
    gm(sim, ctx).default_state_inited = TRUE;
    internal_set_state(sim, ctx, r::ATTACK_AGGRESSOR, 0)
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
    // Unlike the guard states, the AI machine stays unlocked.
    update_machine(sim, ctx)
}

#[cfg(test)]
mod hidden_tests {
    use super::*;
    use zh_common::xfer::{XferLoad, XferSave};

    /// What the reference's save leaves out of the machine comes back from the extra block.
    #[test]
    fn the_hidden_members_save_and_load_back() {
        let mut machine = RetaliateMachine::default();
        machine.has_attack = true;
        machine.has_enter = true;
        machine.idle_next_enemy_scan = 123;
        machine.next_return_scan = 456;
        let mut save = XferSave::new();
        machine.xfer_hidden(&mut save).expect("save");
        let bytes = save.into_bytes();
        let mut back = RetaliateMachine::default();
        back.xfer_hidden(&mut XferLoad::new(&bytes)).expect("load");
        assert!(back.has_attack && back.has_enter);
        assert_eq!((back.idle_next_enemy_scan, back.next_return_scan), (123, 456));
    }
}
