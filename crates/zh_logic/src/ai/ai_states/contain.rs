//! `PKT-429`: the states of `AIStates.cpp` that board and leave a container:
//! `AIEnterState`, `AIExitState` and `AIExitInstantlyState`. Packet doc:
//! `packets/phase6/PKT-429_AIStates.md`. Golden test:
//! `tests/pathfind/golden_s11_container_states.rs`.
//!
//! `ActionManager` is asked through [`ai_may_act_on`].

use crate::ai::ai_state_machine::state_id;
use crate::ai::{ai_guard, ai_guard_retaliate, ai_tn_guard};
use crate::ai::ai_states::movement::{
    internal_on_enter, internal_on_exit, internal_update, position, set_adjusts_destination,
    InternalMove,
};
use crate::ai::seams::AiActionQuery;
use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::module::{ExitDoorType, ObjectEnterExitType};
use crate::modules::update::ai_update::{self, ai, AiCommandParms, AiCommandType};
use crate::object::weapon::NO_MAX_SHOTS_LIMIT;
use crate::player::action_manager::ai_may_act_on;
use crate::rules::disabled_types::DisabledType;
use crate::sim::SimApi;
use zh_common::core::state_machine::{StateId, StateReturnType};
use zh_common::math::geometry::GeometryType;
use zh_common::types::{Bool, ObjectId, Relationship, XferVersion, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

/// Whether this module ports the state.
pub fn is_container_state(id: StateId) -> bool {
    matches!(
        id,
        state_id::ENTER | state_id::EXIT | state_id::EXIT_INSTANTLY
    )
}

/// The members of an `AIEnterState`.
#[derive(Debug, Clone, Copy)]
pub struct EnterData {
    pub base: InternalMove,
    pub entry_to_clear: ObjectId,
}

impl Default for EnterData {
    fn default() -> Self {
        Self {
            base: InternalMove::default(),
            entry_to_clear: ObjectId::INVALID,
        }
    }
}

/// The state objects of an `AIStateMachine` this module ports.
#[derive(Debug, Clone, Default)]
pub struct ContainerStates {
    pub enter: EnterData,
    /// `m_entryToClear` of the exit state.
    pub exit: ObjectId,
    /// `m_entryToClear` of the instant exit state.
    pub exit_instantly: ObjectId,
}

impl ContainerStates {
    pub(crate) fn xfer(&mut self, id: StateId, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        match id {
            state_id::ENTER => {
                self.enter.base.xfer(xfer)?;
                xfer.xfer_object_id(&mut self.enter.entry_to_clear)
            }
            state_id::EXIT => xfer.xfer_object_id(&mut self.exit),
            _ => xfer.xfer_object_id(&mut self.exit_instantly),
        }
    }
}

fn states(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut ContainerStates {
    &mut ai(sim, ctx).machine.moves.container
}

/// `getMachineGoalObject`.
fn goal(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<(ObjectId, ObjectSlot)> {
    let id = ai(sim, ctx).machine.goal_object_id;
    sim.find_object(id).map(|slot| (id, slot))
}

/// The machine an `AIEnterState` is a state of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EnterHost {
    /// The AI's own machine.
    Main,
    /// The tunnel network guard machine, whose return state it is.
    TunnelGuard,
    /// The inner state of the guard machine of a unit with `EnterGuard`.
    Guard,
    /// The inner state of the guard-retaliate machine of a unit with `EnterGuard`.
    GuardRetaliate,
}

fn enter_goal(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    host: EnterHost,
) -> Option<(ObjectId, ObjectSlot)> {
    match host {
        EnterHost::Main => goal(sim, ctx),
        EnterHost::TunnelGuard => {
            let id = ai_tn_guard::goal_id(sim, ctx);
            sim.find_object(id).map(|slot| (id, slot))
        }
        EnterHost::Guard => {
            let id = ai(sim, ctx).machine.guard.enter_goal_id();
            sim.find_object(id).map(|slot| (id, slot))
        }
        EnterHost::GuardRetaliate => {
            let id = ai(sim, ctx).machine.guard_retaliate.enter_goal_id();
            sim.find_object(id).map(|slot| (id, slot))
        }
    }
}

fn enter_data(sim: &mut dyn SimApi, ctx: ModuleContext, host: EnterHost) -> &mut EnterData {
    match host {
        EnterHost::Main => &mut states(sim, ctx).enter,
        EnterHost::TunnelGuard => ai_tn_guard::enter_data(&mut ai(sim, ctx).machine.tn_guard),
        EnterHost::Guard => ai(sim, ctx).machine.guard.enter_data(),
        EnterHost::GuardRetaliate => ai(sim, ctx).machine.guard_retaliate.enter_data(),
    }
}

fn enter_key(host: EnterHost) -> StateId {
    match host {
        EnterHost::Main => state_id::ENTER,
        EnterHost::TunnelGuard => ai_tn_guard::move_key(),
        EnterHost::Guard => ai_guard::ENTER_KEY,
        EnterHost::GuardRetaliate => ai_guard_retaliate::ENTER_KEY,
    }
}

fn is_above_terrain(sim: &dyn SimApi, slot: ObjectSlot) -> bool {
    sim.object_height_above_terrain(slot) > 0.0
}

fn set_allow_invalid_position(sim: &mut dyn SimApi, ctx: ModuleContext, allow: Bool) {
    if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
        locomotor.set_allow_invalid_position(allow);
    }
}

/// `onObjectWantsToEnterOrExit(owner, WANTS_NEITHER)` of the remembered entry.
fn clear_entry(sim: &mut dyn SimApi, ctx: ModuleContext, entry: ObjectId) {
    if entry == ObjectId::INVALID {
        return;
    }
    if let Some(slot) = sim.find_object(entry) {
        sim.contain_object_wants(slot, ctx.owner_id, ObjectEnterExitType::WantsNeither);
    }
}

// -----------------------------------------------------------------------------
// `AIEnterState`
// -----------------------------------------------------------------------------

pub(crate) fn enter_on_enter(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    host: EnterHost,
) -> StateReturnType {
    enter_data(sim, ctx, host).entry_to_clear = ObjectId::INVALID;
    let Some((goal_id, goal_slot)) = enter_goal(sim, ctx, host) else {
        return StateReturnType::Failure;
    };
    let source = ai(sim, ctx).last_command_source;
    if !ai_may_act_on(sim, AiActionQuery::EnterWithRoom, ctx.owner_id, goal_id, source) {
        return StateReturnType::Failure;
    }
    let pos = position(sim, goal_slot);
    enter_data(sim, ctx, host).base.goal_position = pos;
    if sim.object_has_contain(goal_slot) != FALSE {
        sim.contain_object_wants(goal_slot, ctx.owner_id, ObjectEnterExitType::WantsToEnter);
        enter_data(sim, ctx, host).entry_to_clear = goal_id;
    }
    ai(sim, ctx).ignore_obstacle_id = goal_id;
    set_allow_invalid_position(sim, ctx, TRUE);
    set_adjusts_destination(sim, ctx, enter_key(host), false);
    internal_on_enter(sim, ctx, enter_key(host))
}

pub(crate) fn enter_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, host: EnterHost) {
    internal_on_exit(sim, ctx, enter_key(host));
    ai(sim, ctx).ignore_obstacle_id = ObjectId::INVALID;
    set_allow_invalid_position(sim, ctx, FALSE);
    let entry = enter_data(sim, ctx, host).entry_to_clear;
    clear_entry(sim, ctx, entry);
}

/// `hasVerticalOverlap`.
#[cfg(not(feature = "retail-crc"))]
fn has_vertical_overlap(sim: &dyn SimApi, a: ObjectSlot, b: ObjectSlot) -> bool {
    let range = |slot: ObjectSlot| {
        sim.object(slot).map_or((0.0, 0.0), |o| {
            let lower = o.thing.get_position().z;
            (lower, lower + o.geometry.get_max_height_above_position())
        })
    };
    let (a_lower, a_upper) = range(a);
    let (b_lower, b_upper) = range(b);
    a_upper >= b_lower && a_lower <= b_upper
}

/// Whether arriving does not yet count: the goal is out of reach in height.
fn out_of_reach(sim: &dyn SimApi, owner: ObjectSlot, goal: ObjectSlot) -> bool {
    #[cfg(feature = "retail-crc")]
    {
        is_above_terrain(sim, goal) && !is_above_terrain(sim, owner)
    }
    #[cfg(not(feature = "retail-crc"))]
    {
        !has_vertical_overlap(sim, goal, owner)
    }
}

pub(crate) fn enter_update(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    host: EnterHost,
) -> StateReturnType {
    let owner = ctx.owner_slot;
    let Some((goal_id, goal_slot)) = enter_goal(sim, ctx, host) else {
        return StateReturnType::Failure;
    };
    let goal_held = sim
        .object(goal_slot)
        .is_some_and(|o| o.contained_by.is_some());
    if goal_held && is_above_terrain(sim, goal_slot) && !is_above_terrain(sim, owner) {
        return StateReturnType::Failure;
    }
    let pos = position(sim, goal_slot);
    enter_data(sim, ctx, host).base.goal_position = pos;
    ai_update::friend_set_goal_object(sim, ctx, Some(goal_id));

    let source = ai(sim, ctx).last_command_source;
    if !ai_may_act_on(sim, AiActionQuery::EnterWithRoom, ctx.owner_id, goal_id, source) {
        // An enemy took the container first: attack it instead.
        if sim.player_relationship(owner, goal_slot) == Relationship::Enemies
            && ai_may_act_on(
                sim,
                AiActionQuery::AttackNewTarget,
                ctx.owner_id,
                goal_id,
                source,
            )
        {
            let mut parms = AiCommandParms::new(AiCommandType::AttackObject, source);
            parms.obj = Some(goal_id);
            parms.int_value = NO_MAX_SHOTS_LIMIT;
            ai_update::execute_command(sim, ctx, &parms);
            return StateReturnType::Continue;
        }
        return StateReturnType::Failure;
    }
    let held = sim
        .object(owner)
        .is_some_and(|o| o.is_disabled_by_type(DisabledType::Held) != FALSE);
    if held {
        return StateReturnType::Success;
    }

    let mut code = internal_update(sim, ctx, enter_key(host));
    if code == StateReturnType::Success && out_of_reach(sim, owner, goal_slot) {
        code = StateReturnType::Continue;
    }
    if code == StateReturnType::Success {
        let ours = position(sim, owner);
        let theirs = position(sim, goal_slot);
        let dx = ours.x - theirs.x;
        let dy = ours.y - theirs.y;
        let radius = sim.object(goal_slot).map_or(0.0, |o| {
            if o.geometry.get_geom_type() != GeometryType::Box {
                o.geometry.get_major_radius()
            } else {
                o.geometry.get_minor_radius()
            }
        });
        if dx * dx + dy * dy < radius * radius && sim.object_has_contain(goal_slot) != FALSE {
            sim.contain_add(goal_slot, owner);
        }
    }
    code
}

// -----------------------------------------------------------------------------
// `AIExitState` and `AIExitInstantlyState`
// -----------------------------------------------------------------------------

/// `exitObjectViaDoor` of the container's exit interface.
fn exit_via_door(sim: &mut dyn SimApi, ctx: ModuleContext, goal: ObjectSlot, door: ExitDoorType) {
    let rider = ctx.owner_slot;
    sim.with_contain(goal, &mut |module, sim, container| {
        if let Some(exit) = module.as_exit_mut() {
            exit.exit_object_via_door(sim, container, rider, door);
        }
    });
}

/// `reserveDoorForExit`, unless the container can not take the exit now.
#[cfg(not(feature = "retail-crc"))]
fn reserve_door(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    goal: ObjectSlot,
) -> Result<ExitDoorType, StateReturnType> {
    let rider = ctx.owner_slot;
    if sim
        .object(goal)
        .is_some_and(|o| o.is_effectively_dead() != FALSE)
    {
        return Err(StateReturnType::Failure);
    }
    let Some(template) = sim.object_template_id(rider) else {
        return Err(StateReturnType::Failure);
    };
    let mut door = Err(StateReturnType::Continue);
    sim.with_contain(goal, &mut |module, sim, container| {
        if let Some(exit) = module.as_exit_mut() {
            if exit.is_exit_busy(sim, container) == FALSE {
                door = Ok(exit.reserve_door_for_exit(sim, container, template, Some(rider)));
            }
        }
    });
    match door {
        Ok(ExitDoorType::DoorNoneAvailable) => Err(StateReturnType::Failure),
        other => other,
    }
}

#[cfg(feature = "retail-crc")]
fn reserve_door(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    goal: ObjectSlot,
) -> Result<ExitDoorType, StateReturnType> {
    let rider = ctx.owner_slot;
    let Some(template) = sim.object_template_id(rider) else {
        return Err(StateReturnType::Failure);
    };
    let mut door = Err(StateReturnType::Failure);
    sim.with_contain(goal, &mut |module, sim, container| {
        if let Some(exit) = module.as_exit_mut() {
            door = Ok(exit.reserve_door_for_exit(sim, container, template, Some(rider)));
        }
    });
    match door {
        Ok(ExitDoorType::DoorNoneAvailable) => Err(StateReturnType::Failure),
        other => other,
    }
}

fn exit_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    states(sim, ctx).exit = ObjectId::INVALID;
    let Some((goal_id, goal_slot)) = goal(sim, ctx) else {
        return StateReturnType::Failure;
    };
    if sim.object_has_contain(goal_slot) != FALSE {
        sim.contain_object_wants(goal_slot, ctx.owner_id, ObjectEnterExitType::WantsToExit);
        states(sim, ctx).exit = goal_id;
    }
    StateReturnType::Continue
}

fn exit_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let Some((_, goal_slot)) = goal(sim, ctx) else {
        return StateReturnType::Failure;
    };
    if sim.has_ai(goal_slot) != FALSE && sim.ai_free_to_exit(goal_slot) == FALSE {
        return StateReturnType::Continue;
    }
    if sim.object_has_contain(goal_slot) == FALSE {
        return StateReturnType::Failure;
    }
    let door = match reserve_door(sim, ctx, goal_slot) {
        Ok(door) => door,
        Err(status) => return status,
    };
    exit_via_door(sim, ctx, goal_slot, door);
    // The container sends the rider down a path: that is no success of this
    // state.
    if ai(sim, ctx).machine.current_state_id() != state_id::EXIT {
        StateReturnType::Continue
    } else {
        StateReturnType::Success
    }
}

fn exit_instantly_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    states(sim, ctx).exit_instantly = ObjectId::INVALID;
    let Some((goal_id, goal_slot)) = goal(sim, ctx) else {
        return StateReturnType::Failure;
    };
    if sim.object_has_contain(goal_slot) == FALSE {
        return StateReturnType::Failure;
    }
    sim.contain_object_wants(goal_slot, ctx.owner_id, ObjectEnterExitType::WantsToExit);
    states(sim, ctx).exit_instantly = goal_id;
    exit_via_door(sim, ctx, goal_slot, ExitDoorType::Door1);
    StateReturnType::Continue
}

// -----------------------------------------------------------------------------
// The state table
// -----------------------------------------------------------------------------

pub fn on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        state_id::ENTER => enter_on_enter(sim, ctx, EnterHost::Main),
        state_id::EXIT => exit_on_enter(sim, ctx),
        _ => exit_instantly_on_enter(sim, ctx),
    }
}

pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        state_id::ENTER => enter_update(sim, ctx, EnterHost::Main),
        state_id::EXIT => exit_update(sim, ctx),
        _ => {
            if ai(sim, ctx).machine.current_state_id() != state_id::EXIT_INSTANTLY {
                StateReturnType::Continue
            } else {
                StateReturnType::Success
            }
        }
    }
}

pub fn on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) {
    match id {
        state_id::ENTER => enter_on_exit(sim, ctx, EnterHost::Main),
        state_id::EXIT => {
            let entry = states(sim, ctx).exit;
            clear_entry(sim, ctx, entry);
        }
        _ => {
            let entry = states(sim, ctx).exit_instantly;
            clear_entry(sim, ctx, entry);
        }
    }
}
