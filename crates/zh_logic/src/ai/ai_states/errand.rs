//! `PKT-429`: `AIFaceState` (object and position), `AIWaitState`,
//! `AIMoveAndEvacuateState` (both ids) and `AIMoveAndDeleteState` of
//! `AIStates.cpp`. Packet doc: `packets/phase6/PKT-429_AIStates.md`. Golden
//! test: `tests/pathfind/golden_s11_container_states.rs`.
//!
//! `AIMoveAndEvacuateState` also marks the owner's team active; teams are the
//! `TeamFactory`'s, which the simulation does not hold, so the activation is queued
//! (`SimApi::activate_object_team`).

use crate::ai::ai_state_machine::state_id;
use crate::ai::ai_states::movement::{
    internal_on_enter, internal_on_exit, internal_update, position, set_adjusts_destination,
    InternalMove,
};
use crate::arena::ModuleContext;
use crate::modules::module::CommandSourceType;
use crate::modules::update::ai_update::{
    self, ai, relative_angle_2d, AiCommandParms, AiCommandType,
};
use crate::pathfinder::pathfind_constants::PathfindLayerEnum;
use crate::sim::SimApi;
use zh_common::core::state_machine::{StateId, StateReturnType};
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Real, XferVersion, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

/// `REL_THRESH`: about two degrees.
const FACING_THRESHOLD: Real = 0.035;

/// Whether this module ports the state.
pub fn is_errand_state(id: StateId) -> bool {
    matches!(
        id,
        state_id::FACE_OBJECT
            | state_id::FACE_POSITION
            | state_id::WAIT
            | state_id::MOVE_AND_EVACUATE
            | state_id::MOVE_AND_EVACUATE_AND_EXIT
            | state_id::MOVE_AND_DELETE
    )
}

/// The members of an `AIMoveAndEvacuateState`.
#[derive(Debug, Clone, Copy, Default)]
pub struct EvacuateData {
    pub base: InternalMove,
    pub origin: Coord3D,
}

/// The members of an `AIMoveAndDeleteState`.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeleteData {
    pub base: InternalMove,
    pub append_goal_position: Bool,
}

/// The state objects of an `AIStateMachine` this module ports.
#[derive(Debug, Clone, Default)]
pub struct ErrandStates {
    /// `m_canTurnInPlace` of the two face states.
    pub face_object: Bool,
    pub face_position: Bool,
    pub evacuate: EvacuateData,
    pub evacuate_and_exit: EvacuateData,
    pub delete: DeleteData,
}

impl ErrandStates {
    /// The `AIInternalMoveToState` of a state that moves.
    pub(crate) fn internal(&mut self, id: StateId) -> &mut InternalMove {
        match id {
            state_id::MOVE_AND_EVACUATE => &mut self.evacuate.base,
            state_id::MOVE_AND_EVACUATE_AND_EXIT => &mut self.evacuate_and_exit.base,
            _ => &mut self.delete.base,
        }
    }

    fn evacuation(&mut self, id: StateId) -> &mut EvacuateData {
        if id == state_id::MOVE_AND_EVACUATE_AND_EXIT {
            &mut self.evacuate_and_exit
        } else {
            &mut self.evacuate
        }
    }

    pub(crate) fn xfer(&mut self, id: StateId, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        match id {
            state_id::FACE_OBJECT => xfer.xfer_bool(&mut self.face_object),
            state_id::FACE_POSITION => xfer.xfer_bool(&mut self.face_position),
            state_id::WAIT => Ok(()),
            state_id::MOVE_AND_DELETE => {
                self.delete.base.xfer(xfer)?;
                xfer.xfer_bool(&mut self.delete.append_goal_position)
            }
            _ => {
                let data = self.evacuation(id);
                data.base.xfer(xfer)?;
                xfer.xfer_coord3d(&mut data.origin)
            }
        }
    }
}

fn states(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut ErrandStates {
    &mut ai(sim, ctx).machine.moves.errand
}

/// The goal object's position, else the machine's goal position.
fn goal_point(sim: &mut dyn SimApi, ctx: ModuleContext) -> Coord3D {
    let id = ai(sim, ctx).machine.goal_object_id;
    match sim.find_object(id) {
        Some(slot) => position(sim, slot),
        None => ai(sim, ctx).machine.goal_position,
    }
}

fn is_dead(sim: &dyn SimApi, ctx: ModuleContext) -> bool {
    sim.object(ctx.owner_slot)
        .is_some_and(|o| o.is_effectively_dead() != FALSE)
}

// -----------------------------------------------------------------------------
// `AIFaceState`
// -----------------------------------------------------------------------------

fn face_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    let turns = Bool::from(
        ai(sim, ctx)
            .cur_locomotor()
            .is_some_and(|l| l.get_min_speed() == 0.0),
    );
    if id == state_id::FACE_POSITION {
        states(sim, ctx).face_position = turns;
        return StateReturnType::Continue;
    }
    states(sim, ctx).face_object = turns;
    let target = ai(sim, ctx).machine.goal_object_id;
    if sim.find_object(target).is_none() {
        return StateReturnType::Failure;
    }
    StateReturnType::Continue
}

fn face_update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    let (pos, turns) = if id == state_id::FACE_OBJECT {
        let target = ai(sim, ctx).machine.goal_object_id;
        let Some(slot) = sim.find_object(target) else {
            return StateReturnType::Failure;
        };
        (position(sim, slot), states(sim, ctx).face_object)
    } else {
        (
            ai(sim, ctx).machine.goal_position,
            states(sim, ctx).face_position,
        )
    };
    face_toward(sim, ctx, &pos, turns)
}

/// `AIFaceState::update` once the point to face is known.
pub(crate) fn face_toward(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    pos: &Coord3D,
    turns: Bool,
) -> StateReturnType {
    let owner = ctx.owner_slot;
    let relative = relative_angle_2d(sim, owner, pos);
    if relative.abs() < FACING_THRESHOLD {
        return StateReturnType::Success;
    }
    if turns != FALSE {
        let heading = sim.object(owner).map_or(0.0, |o| o.thing.get_orientation());
        ai(sim, ctx).set_goal_orientation(heading + relative);
    } else {
        ai(sim, ctx).set_goal_position_explicit(pos);
    }
    StateReturnType::Continue
}

// -----------------------------------------------------------------------------
// `AIMoveAndEvacuateState` and `AIMoveAndDeleteState`
// -----------------------------------------------------------------------------

fn evacuate_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    // Not interruptable.
    ai(sim, ctx).machine.lock();
    let origin = position(sim, ctx.owner_slot);
    states(sim, ctx).evacuation(id).origin = origin;
    set_adjusts_destination(sim, ctx, id, true);
    let goal = goal_point(sim, ctx);
    states(sim, ctx).internal(id).goal_position = goal;
    internal_on_enter(sim, ctx, id)
}

fn evacuate_update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    if is_dead(sim, ctx) {
        return StateReturnType::Failure;
    }
    let status = internal_update(sim, ctx, id);
    if status != StateReturnType::Continue {
        if is_dead(sim, ctx) {
            return StateReturnType::Failure;
        }
        let parms = AiCommandParms::new(AiCommandType::Evacuate, CommandSourceType::FromAi);
        ai_update::execute_command(sim, ctx, &parms);
        // `obj->getTeam()->setActive()` (`AIStates.cpp:3513`): a team still being built
        // runs its `OnCreate` script at the next `updateState`.
        sim.activate_object_team(ctx.owner_slot);
    }
    status
}

fn evacuate_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) {
    let origin = states(sim, ctx).evacuation(id).origin;
    let machine = &mut ai(sim, ctx).machine;
    machine.unlock();
    // For a move-and-delete that follows.
    machine.set_goal_position(Some(&origin));
    internal_on_exit(sim, ctx, id);
}

fn delete_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    const ID: StateId = state_id::MOVE_AND_DELETE;
    set_adjusts_destination(sim, ctx, ID, false);
    ai(sim, ctx).machine.lock();
    let goal = goal_point(sim, ctx);
    states(sim, ctx).delete.base.goal_position = goal;
    // It may be moving off the map.
    states(sim, ctx).delete.append_goal_position = TRUE;
    internal_on_enter(sim, ctx, ID)
}

fn delete_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    if is_dead(sim, ctx) {
        return StateReturnType::Failure;
    }
    if let Some(locomotor) = ai(sim, ctx).cur_locomotor_mut() {
        locomotor.set_allow_invalid_position(TRUE);
    }
    if states(sim, ctx).delete.append_goal_position != FALSE {
        let unit = ai(sim, ctx);
        if unit.waiting_for_path == FALSE && unit.path.is_some() {
            let mut goal = states(sim, ctx).delete.base.goal_position;
            goal.z = sim.get_layer_height(goal.x, goal.y, PathfindLayerEnum::Ground);
            states(sim, ctx).delete.base.goal_position = goal;
            if let Some(path) = ai(sim, ctx).path.as_mut() {
                path.append_node(&goal, PathfindLayerEnum::Ground);
            }
            states(sim, ctx).delete.append_goal_position = FALSE;
        }
    }
    let status = internal_update(sim, ctx, state_id::MOVE_AND_DELETE);
    if status != StateReturnType::Continue {
        sim.destroy_object(ctx.owner_slot);
    }
    status
}

// -----------------------------------------------------------------------------
// The state table
// -----------------------------------------------------------------------------

pub fn on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        state_id::FACE_OBJECT | state_id::FACE_POSITION => face_on_enter(sim, ctx, id),
        state_id::WAIT => StateReturnType::Continue,
        state_id::MOVE_AND_DELETE => delete_on_enter(sim, ctx),
        _ => evacuate_on_enter(sim, ctx, id),
    }
}

pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        state_id::FACE_OBJECT | state_id::FACE_POSITION => face_update(sim, ctx, id),
        state_id::WAIT => StateReturnType::Continue,
        state_id::MOVE_AND_DELETE => delete_update(sim, ctx),
        _ => evacuate_update(sim, ctx, id),
    }
}

pub fn on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) {
    match id {
        state_id::FACE_OBJECT | state_id::FACE_POSITION | state_id::WAIT => {}
        state_id::MOVE_AND_DELETE => {
            ai(sim, ctx).machine.unlock();
            internal_on_exit(sim, ctx, id);
        }
        _ => evacuate_on_exit(sim, ctx, id),
    }
}
