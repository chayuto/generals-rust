//! `PKT-422`: `AIDock.cpp` (`AIDockMachine` and its eight states) with the
//! `AIDockState` of `AIStates.cpp` that runs it. Packet doc:
//! `packets/phase6/PKT-422_AIDock.md`. Golden test:
//! `tests/ai/golden_s15_supply_gather.rs`.
//!
//! The reference halts the machine before it deletes it, so no state of a dock
//! machine is ever left with `EXIT_RESET` and the machine's goal move is never
//! ended when the order is replaced.

use crate::ai::ai_states::movement::{
    internal_on_enter, internal_on_exit, internal_update, set_adjusts_destination, InternalMove,
};
use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::module::DockFacet;
use crate::modules::update::ai_update::{self, ai};
use crate::rules::kind_of::KindOfType;
use crate::sim::SimApi;
use zh_common::core::state_machine::{StateId, StateReturnType, INVALID_STATE_ID};
use zh_common::ini::LOGICFRAMES_PER_SECOND;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, ObjectId, UnsignedInt, XferVersion, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError, XferMode};

pub const APPROACH: StateId = 0;
pub const WAIT_FOR_CLEARANCE: StateId = 1;
pub const ADVANCE_POSITION: StateId = 2;
pub const MOVE_TO_ENTRY: StateId = 3;
pub const MOVE_TO_DOCK: StateId = 4;
pub const PROCESS_DOCK: StateId = 5;
pub const MOVE_TO_EXIT: StateId = 6;
pub const MOVE_TO_RALLY: StateId = 7;

const WAIT_LIMIT: UnsignedInt = 30 * LOGICFRAMES_PER_SECOND as UnsignedInt;

/// A move key of [`crate::ai::ai_states::movement`] that names a state here.
const MOVE_KEY: StateId = 0x2000_0000;

/// The dock machine state a movement key names.
pub fn split_move_key(key: StateId) -> Option<StateId> {
    (key & MOVE_KEY != 0 && key & 0x4000_0000 == 0).then(|| key & 0x0f)
}

/// The success and failure targets; `None` leaves the machine.
fn links(id: StateId) -> (Result<StateId, StateReturnType>, Result<StateId, StateReturnType>) {
    let success = Err(StateReturnType::Success);
    let failure = Err(StateReturnType::Failure);
    match id {
        APPROACH | ADVANCE_POSITION => (Ok(WAIT_FOR_CLEARANCE), failure),
        WAIT_FOR_CLEARANCE => (Ok(MOVE_TO_ENTRY), failure),
        MOVE_TO_ENTRY => (Ok(MOVE_TO_DOCK), Ok(MOVE_TO_EXIT)),
        MOVE_TO_DOCK => (Ok(PROCESS_DOCK), Ok(MOVE_TO_EXIT)),
        PROCESS_DOCK => (Ok(MOVE_TO_EXIT), Ok(MOVE_TO_EXIT)),
        MOVE_TO_EXIT => (Ok(MOVE_TO_RALLY), failure),
        _ => (success, failure),
    }
}

/// The members of an `AIDockMachine` and of its states.
#[derive(Debug, Clone)]
pub struct DockMachine {
    pub current: StateId,
    pub goal_object_id: ObjectId,
    pub goal_position: Coord3D,
    pub locked: Bool,
    pub default_state_inited: Bool,
    depth: u32,
    pub approach_position: Int,
    /// The move states by state id; the two that are no move states stay unused.
    moves: [InternalMove; 8],
    pub enter_frame: UnsignedInt,
    pub next_action_frame: UnsignedInt,
    /// Not saved.
    pub drone_id: ObjectId,
}

impl DockMachine {
    fn new(goal: ObjectId, position: Coord3D) -> Self {
        Self {
            current: INVALID_STATE_ID,
            goal_object_id: goal,
            goal_position: position,
            locked: FALSE,
            default_state_inited: FALSE,
            depth: 0,
            approach_position: -1,
            moves: [InternalMove::default(); 8],
            enter_frame: 0,
            next_action_frame: 0,
            drone_id: ObjectId::INVALID,
        }
    }

    pub(crate) fn internal(&mut self, id: StateId) -> &mut InternalMove {
        &mut self.moves[(id & 7) as usize]
    }

    /// What the reference's save leaves out: `AIDockProcessDockState::m_nextDockActionFrame`
    /// (its comment says a save in the middle of docking loses it), the frame a state was
    /// entered and the drone. The port's extra block holds them.
    pub fn xfer_hidden(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer.xfer_unsigned_int(&mut self.enter_frame)?;
        xfer.xfer_unsigned_int(&mut self.next_action_frame)?;
        xfer.xfer_object_id(&mut self.drone_id)
    }

    /// `AIDockMachine::xfer` with `StateMachine::xfer`.
    fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        let mut base_version: XferVersion = 1;
        xfer.xfer_version(&mut base_version, 1)?;
        let mut sleep_till: UnsignedInt = 0;
        xfer.xfer_unsigned_int(&mut sleep_till)?;
        let mut default_state = APPROACH;
        xfer.xfer_unsigned_int(&mut default_state)?;
        let mut current = self.current;
        xfer.xfer_unsigned_int(&mut current)?;
        self.current = current;
        let mut snapshot_all = FALSE;
        xfer.xfer_bool(&mut snapshot_all)?;
        if self.current == INVALID_STATE_ID {
            self.current = APPROACH;
        }
        match self.current {
            WAIT_FOR_CLEARANCE => {
                let mut v: XferVersion = 2;
                xfer.xfer_version(&mut v, 2)?;
                xfer.xfer_unsigned_int(&mut self.enter_frame)?;
            }
            PROCESS_DOCK => {
                let mut v: XferVersion = 1;
                xfer.xfer_version(&mut v, 1)?;
            }
            APPROACH => {
                let mut v: XferVersion = 2;
                xfer.xfer_version(&mut v, 2)?;
                self.internal(APPROACH).xfer(xfer)?;
            }
            id => self.internal(id).xfer(xfer)?,
        }
        xfer.xfer_object_id(&mut self.goal_object_id)?;
        xfer.xfer_coord3d(&mut self.goal_position)?;
        xfer.xfer_bool(&mut self.locked)?;
        xfer.xfer_bool(&mut self.default_state_inited)?;
        xfer.xfer_int(&mut self.approach_position)
    }
}

/// `AIDockState::xfer`.
pub fn xfer(machine: &mut Option<DockMachine>, xfer: &mut dyn Xfer) -> Result<(), XferError> {
    let mut version: XferVersion = 1;
    xfer.xfer_version(&mut version, 1)?;
    let mut has_machine = Bool::from(machine.is_some());
    xfer.xfer_bool(&mut has_machine)?;
    if xfer.mode() == XferMode::Load {
        let fresh = || DockMachine::new(ObjectId::INVALID, Coord3D::default());
        *machine = (has_machine != FALSE).then(fresh);
    }
    if let Some(machine) = machine {
        machine.xfer(xfer)?;
    }
    // `m_usingPrecisionMovement`: nothing sets it.
    let mut precision = FALSE;
    xfer.xfer_bool(&mut precision)
}

fn slot_of_state(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<&mut DockMachine> {
    ai(sim, ctx).machine.moves.dock.as_mut()
}

fn current(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateId {
    slot_of_state(sim, ctx).map_or(INVALID_STATE_ID, |m| m.current)
}

/// `getMachineGoalObject`.
fn goal(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<(ObjectId, ObjectSlot)> {
    let id = slot_of_state(sim, ctx)?.goal_object_id;
    sim.find_object(id).map(|slot| (id, slot))
}

/// Runs `f` on the `DockUpdateInterface` of `slot`; `None` when it has none.
fn with_dock<R>(
    sim: &mut dyn SimApi,
    slot: ObjectSlot,
    f: impl FnOnce(&mut dyn DockFacet, &mut dyn SimApi, ModuleContext) -> R,
) -> Option<R> {
    let mut f = Some(f);
    let mut out = None;
    sim.with_dock(slot, &mut |dock, sim, dock_ctx| {
        if let Some(f) = f.take() {
            out = Some(f(dock, sim, dock_ctx));
        }
    });
    out
}

/// The goal's dock, if there is a goal and it has one.
fn goal_dock<R>(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    f: impl FnOnce(&mut dyn DockFacet, &mut dyn SimApi, ModuleContext) -> R,
) -> Option<R> {
    let (_, slot) = goal(sim, ctx)?;
    with_dock(sim, slot, f)
}

fn cancel(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let owner = ctx.owner_slot;
    goal_dock(sim, ctx, |d, sim, dc| d.cancel_dock(sim, dc, owner));
}

/// `FALSE` for a closed dock, after cancelling; `None` without a dock.
fn open_or_cancel(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<bool> {
    let open = goal_dock(sim, ctx, |d, _, _| d.is_dock_open() != FALSE)?;
    if !open {
        cancel(sim, ctx);
    }
    Some(open)
}

fn ignore_obstacle(sim: &mut dyn SimApi, ctx: ModuleContext, id: ObjectId) {
    ai(sim, ctx).ignore_obstacle_id = id;
}

fn set_goal(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId, pos: Coord3D) {
    if let Some(m) = slot_of_state(sim, ctx) {
        m.internal(id).goal_position = pos;
    }
}

fn set_locked(sim: &mut dyn SimApi, ctx: ModuleContext, locked: Bool) {
    if let Some(m) = slot_of_state(sim, ctx) {
        m.locked = locked;
    }
}

fn move_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    internal_on_enter(sim, ctx, MOVE_KEY | id)
}

fn move_update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    internal_update(sim, ctx, MOVE_KEY | id)
}

fn move_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) {
    internal_on_exit(sim, ctx, MOVE_KEY | id);
}

/// `onEnter` of the approach and advance states.
fn queue_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match open_or_cancel(sim, ctx) {
        Some(true) => {}
        _ => return StateReturnType::Failure,
    }
    let owner = ctx.owner_slot;
    let index = slot_of_state(sim, ctx).map_or(-1, |m| m.approach_position);
    let reserved = goal_dock(sim, ctx, |d, sim, dc| {
        if id == APPROACH {
            d.reserve_approach_position(sim, dc, owner)
        } else {
            d.advance_approach_position(sim, dc, owner, index)
        }
    })
    .flatten();
    let Some((pos, index)) = reserved else {
        return StateReturnType::Failure;
    };
    set_goal(sim, ctx, id, pos);
    if let Some(m) = slot_of_state(sim, ctx) {
        m.approach_position = index;
    }
    ignore_obstacle(sim, ctx, ObjectId::INVALID);
    move_on_enter(sim, ctx, id)
}

#[derive(Clone, Copy)]
enum Position {
    Enter,
    Dock,
    Exit,
}

fn dock_position(sim: &mut dyn SimApi, ctx: ModuleContext, which: Position) -> Option<(Coord3D, bool)> {
    let owner = ctx.owner_slot;
    goal_dock(sim, ctx, |d, sim, dc| {
        let pos = match which {
            Position::Enter => d.get_enter_position(sim, dc, owner),
            Position::Dock => d.get_dock_position(sim, dc, owner),
            Position::Exit => d.get_exit_position(sim, dc, owner),
        };
        (pos, d.is_allow_passthrough_type() != FALSE)
    })
}

/// `setNextDockActionFrame`.
fn set_next_action_frame(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let goal = goal(sim, ctx).map(|(_, slot)| slot);
    let delay = ai_update::supply_action_delay(sim, ctx, goal);
    let next = sim.frame().wrapping_add(delay);
    if let Some(m) = slot_of_state(sim, ctx) {
        m.next_action_frame = next;
    }
}

/// `findMyDrone`.
fn find_my_drone(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<ObjectSlot> {
    let known = slot_of_state(sim, ctx)?.drone_id;
    if let Some(slot) = sim.find_object(known) {
        return Some(slot);
    }
    let team = sim.object(ctx.owner_slot)?.team_id;
    let found = sim
        .controlling_player_objects(team)
        .into_iter()
        .find_map(|slot| {
            if sim.object_is_kind_of(slot, KindOfType::Drone) == FALSE {
                return None;
            }
            let o = sim.object(slot)?;
            (o.producer_id == ctx.owner_id).then_some((o.id, slot))
        });
    let (id, slot) = found?;
    if let Some(m) = slot_of_state(sim, ctx) {
        m.drone_id = id;
    }
    Some(slot)
}

fn on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        APPROACH | ADVANCE_POSITION => queue_on_enter(sim, ctx, id),
        WAIT_FOR_CLEARANCE => {
            let now = sim.frame();
            if let Some(m) = slot_of_state(sim, ctx) {
                m.enter_frame = now;
            }
            StateReturnType::Continue
        }
        MOVE_TO_ENTRY => {
            match open_or_cancel(sim, ctx) {
                Some(true) => {}
                _ => return StateReturnType::Failure,
            }
            let goal_id = goal(sim, ctx).map_or(ObjectId::INVALID, |g| g.0);
            let Some((pos, passthrough)) = dock_position(sim, ctx, Position::Enter) else {
                return StateReturnType::Failure;
            };
            if passthrough {
                ignore_obstacle(sim, ctx, goal_id);
            }
            set_goal(sim, ctx, id, pos);
            if let Some(m) = slot_of_state(sim, ctx) {
                m.approach_position = -1;
            }
            move_on_enter(sim, ctx, id)
        }
        MOVE_TO_DOCK => {
            match open_or_cancel(sim, ctx) {
                Some(true) => {}
                _ => return StateReturnType::Failure,
            }
            let goal_id = goal(sim, ctx).map_or(ObjectId::INVALID, |g| g.0);
            let Some((pos, passthrough)) = dock_position(sim, ctx, Position::Dock) else {
                return StateReturnType::Failure;
            };
            set_goal(sim, ctx, id, pos);
            if passthrough {
                ignore_obstacle(sim, ctx, goal_id);
                set_adjusts_destination(sim, ctx, MOVE_KEY | id, false);
            }
            set_locked(sim, ctx, TRUE);
            move_on_enter(sim, ctx, id)
        }
        PROCESS_DOCK => {
            if goal_dock(sim, ctx, |_, _, _| ()).is_none() {
                return StateReturnType::Failure;
            }
            set_next_action_frame(sim, ctx);
            StateReturnType::Continue
        }
        MOVE_TO_EXIT => {
            let goal_id = goal(sim, ctx).map_or(ObjectId::INVALID, |g| g.0);
            let Some((pos, passthrough)) = dock_position(sim, ctx, Position::Exit) else {
                return StateReturnType::Failure;
            };
            set_goal(sim, ctx, id, pos);
            if passthrough {
                ignore_obstacle(sim, ctx, goal_id);
                set_adjusts_destination(sim, ctx, MOVE_KEY | id, false);
            }
            move_on_enter(sim, ctx, id)
        }
        _ => {
            let Some(after) = goal_dock(sim, ctx, |d, _, _| d.is_rally_point_after_dock_type())
            else {
                return StateReturnType::Failure;
            };
            let rally = goal(sim, ctx).and_then(|(_, slot)| sim.exit_rally_point(slot));
            match rally {
                Some(point) if after != FALSE => {
                    set_goal(sim, ctx, id, point);
                    move_on_enter(sim, ctx, id)
                }
                _ => StateReturnType::Success,
            }
        }
    }
}

fn update_state(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        APPROACH | ADVANCE_POSITION | MOVE_TO_ENTRY | MOVE_TO_EXIT => {
            if goal(sim, ctx).is_none() {
                return StateReturnType::Failure;
            }
            move_update(sim, ctx, id)
        }
        WAIT_FOR_CLEARANCE => {
            match open_or_cancel(sim, ctx) {
                Some(true) => {}
                _ => return StateReturnType::Failure,
            }
            let me = ctx.owner_id;
            if goal_dock(sim, ctx, |d, sim, dc| d.is_clear_to_enter(&*sim, dc, me) != FALSE) == Some(true) {
                return StateReturnType::Success;
            }
            let entered = slot_of_state(sim, ctx).map_or(0, |m| m.enter_frame);
            if entered.wrapping_add(WAIT_LIMIT) < sim.frame() {
                return StateReturnType::Failure;
            }
            StateReturnType::Continue
        }
        MOVE_TO_DOCK => {
            // The reference reads the dock without a null test.
            if goal_dock(sim, ctx, |d, _, _| d.is_dock_open() != FALSE) != Some(true) {
                return StateReturnType::Failure;
            }
            move_update(sim, ctx, id)
        }
        PROCESS_DOCK => {
            if goal_dock(sim, ctx, |_, _, _| ()).is_none() {
                return StateReturnType::Failure;
            }
            if sim.frame() < slot_of_state(sim, ctx).map_or(0, |m| m.next_action_frame) {
                return StateReturnType::Continue;
            }
            set_next_action_frame(sim, ctx);
            let drone = find_my_drone(sim, ctx);
            let owner = ctx.owner_slot;
            let again = goal_dock(sim, ctx, |d, sim, dc| {
                d.is_dock_open() != FALSE && d.action(sim, dc, owner, drone) != FALSE
            });
            if again != Some(true) {
                return StateReturnType::Success;
            }
            StateReturnType::Continue
        }
        _ => move_update(sim, ctx, id),
    }
}

/// `onExit` with `EXIT_NORMAL`, the only status a dock machine passes.
fn on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) {
    let owner = ctx.owner_slot;
    let me = ctx.owner_id;
    match id {
        APPROACH | ADVANCE_POSITION => {
            goal_dock(sim, ctx, |d, sim, dc| {
                if d.is_dock_open() == FALSE {
                    d.cancel_dock(sim, dc, owner);
                } else {
                    d.on_approach_reached(me);
                }
            });
            move_on_exit(sim, ctx, id);
        }
        WAIT_FOR_CLEARANCE => {
            goal_dock(sim, ctx, |d, sim, dc| {
                if d.is_dock_open() == FALSE {
                    d.cancel_dock(sim, dc, owner);
                }
            });
        }
        MOVE_TO_ENTRY => {
            goal_dock(sim, ctx, |d, sim, dc| {
                if d.is_dock_open() == FALSE {
                    d.cancel_dock(sim, dc, owner);
                } else {
                    d.on_enter_reached(sim, dc, owner);
                }
            });
            move_on_exit(sim, ctx, id);
        }
        MOVE_TO_DOCK => {
            goal_dock(sim, ctx, |d, sim, dc| {
                if d.is_dock_open() == FALSE {
                    d.cancel_dock(sim, dc, owner);
                } else {
                    d.on_dock_reached(sim, dc, owner);
                }
            });
            set_locked(sim, ctx, FALSE);
            move_on_exit(sim, ctx, id);
        }
        PROCESS_DOCK => set_locked(sim, ctx, FALSE),
        MOVE_TO_EXIT => {
            goal_dock(sim, ctx, |d, sim, dc| d.on_exit_reached(sim, dc, owner));
            set_locked(sim, ctx, FALSE);
            move_on_exit(sim, ctx, id);
        }
        _ => move_on_exit(sim, ctx, id),
    }
}

/// `internalSetState`; `None` finishes the machine.
fn set_state(sim: &mut dyn SimApi, ctx: ModuleContext, next: Option<StateId>) -> StateReturnType {
    let old = current(sim, ctx);
    if old != INVALID_STATE_ID {
        on_exit(sim, ctx, old);
    }
    let Some(machine) = slot_of_state(sim, ctx) else {
        return StateReturnType::Failure;
    };
    machine.current = next.unwrap_or(INVALID_STATE_ID);
    let Some(next) = next else {
        return StateReturnType::Continue;
    };
    let status = on_enter(sim, ctx, next);
    finish(sim, ctx, next, status)
}

/// What follows `onEnter` and `update`: `friend_checkForTransitions`.
fn finish(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    ran: StateId,
    mut status: StateReturnType,
) -> StateReturnType {
    let id = current(sim, ctx);
    if id == INVALID_STATE_ID {
        return StateReturnType::Failure;
    }
    if id != ran {
        status = StateReturnType::Continue;
    }
    let depth = slot_of_state(sim, ctx).map_or(0, |m| {
        m.depth = m.depth.wrapping_add(1);
        m.depth
    });
    let result = if depth >= 20 {
        StateReturnType::Failure
    } else {
        match status {
            StateReturnType::Success | StateReturnType::Failure => {
                let (success, failure) = links(id);
                let link = if status == StateReturnType::Success {
                    success
                } else {
                    failure
                };
                match link {
                    Ok(next) => set_state(sim, ctx, Some(next)),
                    Err(done) => {
                        let _ = set_state(sim, ctx, None);
                        done
                    }
                }
            }
            StateReturnType::Continue if id == WAIT_FOR_CLEARANCE && able_to_advance(sim, ctx) => {
                set_state(sim, ctx, Some(ADVANCE_POSITION))
            }
            other => other,
        }
    };
    if let Some(m) = slot_of_state(sim, ctx) {
        m.depth = m.depth.saturating_sub(1);
    }
    result
}

/// `AIDockMachine::ableToAdvance`.
fn able_to_advance(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    let me = ctx.owner_id;
    let index = slot_of_state(sim, ctx).map_or(-1, |m| m.approach_position);
    goal_dock(sim, ctx, |d, _, _| d.is_clear_to_advance(me, index) != FALSE) == Some(true)
}

/// `AIDockState::onEnter`.
pub fn state_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let goal_id = ai(sim, ctx).machine.goal_object_id;
    let Some(slot) = sim.find_object(goal_id) else {
        return StateReturnType::Failure;
    };
    if with_dock(sim, slot, |_, _, _| ()).is_none() {
        return StateReturnType::Failure;
    }
    ignore_obstacle(sim, ctx, goal_id);
    let position = sim
        .object(slot)
        .map_or_else(Coord3D::default, |o| *o.thing.get_position());
    let mut machine = DockMachine::new(goal_id, position);
    machine.default_state_inited = TRUE;
    ai(sim, ctx).machine.moves.dock = Some(machine);
    set_state(sim, ctx, Some(APPROACH))
}

/// `AIDockState::update`.
pub fn state_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    ai(sim, ctx).set_can_path_through_units(TRUE);
    let id = current(sim, ctx);
    if id == INVALID_STATE_ID {
        return StateReturnType::Failure;
    }
    let status = update_state(sim, ctx, id);
    match finish(sim, ctx, id, status) {
        StateReturnType::Sleep(_) => StateReturnType::Continue,
        other => other,
    }
}

/// `AIDockMachine::halt`, which the destructor of `AIDockState` runs too.
pub fn halt(sim: &mut dyn SimApi, ctx: ModuleContext) {
    if slot_of_state(sim, ctx).is_none() {
        return;
    }
    cancel(sim, ctx);
    ai(sim, ctx).machine.moves.dock = None;
}

/// `AIDockState::onExit`.
pub fn state_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext) {
    halt(sim, ctx);
    ai(sim, ctx).set_can_path_through_units(FALSE);
    ignore_obstacle(sim, ctx, ObjectId::INVALID);
}
