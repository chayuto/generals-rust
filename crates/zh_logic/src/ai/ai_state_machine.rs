//! `PKT-428`: `AIStateMachine` (`AIStateMachine.h`, the machine part of
//! `AIStates.cpp`) with the `StateMachine` base it relies on. Packet doc:
//! `packets/phase6/PKT-428_AIStateMachine.md`. Golden test:
//! `tests/pathfind/golden_s8_ai_orders.rs`.
//!
//! This is [`zh_common::core::state_machine::StateMachine`] again, in the form a
//! resident module needs (see [`crate::ai`]): the machine is plain data inside the
//! AI module, and every transition is a function of `(sim, ctx)` that borrows the
//! data one statement at a time, so a state can order its own unit and the order
//! reaches the machine while the state is still running.

use crate::ai::ai_dock;
use crate::ai::ai_guard::Guard;
use crate::ai::ai_tn_guard::TnGuard;
use crate::ai::ai_guard_retaliate::GuardRetaliate;
use crate::ai::ai_states::hunt::{self, ThenIdle};
use crate::player::squad::{self, Squad};
use crate::ai::ai_states::attack::{self, AttackStates};
use crate::ai::ai_states::movement::{self, MoveStates};
use crate::ai::ai_states::pick_up_crate::PickUpCrate;
use crate::ai::ai_states::rappel::RappelState;
use crate::ai::ai_states::{self, contain, errand, waypoint, IdleState};
use crate::ai::seams::SeamsGuard;
use crate::arena::ModuleContext;
use crate::modules::update::ai_update::{self, ai};
use crate::sim::SimApi;
use zh_common::core::state_machine::{
    StateExitType, StateId, StateReturnType, EXIT_MACHINE_WITH_FAILURE, EXIT_MACHINE_WITH_SUCCESS,
    INVALID_STATE_ID, MACHINE_DONE_STATE_ID, MAX_TRANSITION_DEPTH,
};
use zh_common::ini::LOGICFRAMES_PER_SECOND;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, ObjectId, UnsignedInt, XferVersion, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError, XferMode};

use crate::modules::update::chinook_ai_update::{self as chinook, ChinookStates};
use crate::modules::update::jet_ai_update::{self as jet, JetStates};

/// `AIStateType`.
pub mod state_id {
    use zh_common::core::state_machine::StateId;

    pub const IDLE: StateId = 0;
    pub const MOVE_TO: StateId = 1;
    pub const FOLLOW_WAYPOINT_PATH_AS_TEAM: StateId = 2;
    pub const FOLLOW_WAYPOINT_PATH_AS_INDIVIDUALS: StateId = 3;
    pub const FOLLOW_WAYPOINT_PATH_AS_TEAM_EXACT: StateId = 4;
    pub const FOLLOW_WAYPOINT_PATH_AS_INDIVIDUALS_EXACT: StateId = 5;
    pub const FOLLOW_PATH: StateId = 6;
    pub const FOLLOW_EXITPRODUCTION_PATH: StateId = 7;
    pub const WAIT: StateId = 8;
    pub const ATTACK_POSITION: StateId = 9;
    pub const ATTACK_OBJECT: StateId = 10;
    pub const FORCE_ATTACK_OBJECT: StateId = 11;
    pub const ATTACK_AND_FOLLOW_OBJECT: StateId = 12;
    pub const DEAD: StateId = 13;
    pub const DOCK: StateId = 14;
    pub const ENTER: StateId = 15;
    pub const GUARD: StateId = 16;
    pub const HUNT: StateId = 17;
    pub const WANDER: StateId = 18;
    pub const PANIC: StateId = 19;
    pub const ATTACK_SQUAD: StateId = 20;
    pub const GUARD_TUNNEL_NETWORK: StateId = 21;
    pub const GET_REPAIRED: StateId = 22;
    pub const MOVE_OUT_OF_THE_WAY: StateId = 23;
    pub const MOVE_AND_TIGHTEN: StateId = 24;
    pub const MOVE_AND_EVACUATE: StateId = 25;
    pub const MOVE_AND_EVACUATE_AND_EXIT: StateId = 26;
    pub const MOVE_AND_DELETE: StateId = 27;
    pub const ATTACK_AREA: StateId = 28;
    pub const HACK_INTERNET: StateId = 29;
    pub const ATTACK_MOVE_TO: StateId = 30;
    pub const ATTACKFOLLOW_WAYPOINT_PATH_AS_INDIVIDUALS: StateId = 31;
    pub const ATTACKFOLLOW_WAYPOINT_PATH_AS_TEAM: StateId = 32;
    pub const FACE_OBJECT: StateId = 33;
    pub const FACE_POSITION: StateId = 34;
    pub const RAPPEL_INTO: StateId = 35;
    pub const COMBATDROP: StateId = 36;
    pub const EXIT: StateId = 37;
    pub const PICK_UP_CRATE: StateId = 38;
    pub const MOVE_AWAY_FROM_REPULSORS: StateId = 39;
    pub const WANDER_IN_PLACE: StateId = 40;
    pub const BUSY: StateId = 41;
    pub const EXIT_INSTANTLY: StateId = 42;
    pub const GUARD_RETALIATE: StateId = 43;
    /// The states `HackInternetStateMachine` adds.
    pub const HACKER_UNPACKING: StateId = 1000;
    pub const HACKER_HACKING: StateId = 1001;
    pub const HACKER_PACKING: StateId = 1002;
}

/// The success and failure targets of a state `AIStateMachine` defines; `None` for
/// an id it does not define.
pub fn state_links(id: StateId) -> Option<(StateId, StateId)> {
    use state_id as s;
    Some(match id {
        s::ATTACK_AND_FOLLOW_OBJECT => (s::IDLE, s::IDLE),
        s::GET_REPAIRED | s::HACK_INTERNET | s::COMBATDROP => return None,
        // Only the hacker's own code sets these.
        s::HACKER_UNPACKING => (s::HACKER_HACKING, s::HACKER_HACKING),
        s::HACKER_HACKING => (s::HACKER_PACKING, s::HACKER_PACKING),
        s::HACKER_PACKING => (s::IDLE, s::IDLE),
        s::MOVE_AWAY_FROM_REPULSORS => (s::WANDER_IN_PLACE, s::WANDER_IN_PLACE),
        s::WANDER_IN_PLACE => (s::MOVE_AWAY_FROM_REPULSORS, s::MOVE_AWAY_FROM_REPULSORS),
        s::MOVE_AND_EVACUATE_AND_EXIT => (s::MOVE_AND_DELETE, s::MOVE_AND_DELETE),
        s::WANDER | s::PANIC => (s::IDLE, s::MOVE_AWAY_FROM_REPULSORS),
        _ if id <= s::GUARD_RETALIATE => (s::IDLE, s::IDLE),
        _ => return None,
    })
}

/// The members of `AIStateMachine` and of its `StateMachine` base.
#[derive(Debug, Clone)]
pub struct AiStateMachine {
    pub sleep_till: UnsignedInt,
    pub default_state_id: StateId,
    /// `m_currentState`; [`INVALID_STATE_ID`] for none.
    pub current: StateId,
    pub goal_object_id: ObjectId,
    pub goal_position: Coord3D,
    pub locked: Bool,
    pub default_state_inited: Bool,
    /// The reference's count of nested transition checks.
    pub(crate) transition_depth: u32,
    pub goal_path: Vec<Coord3D>,
    /// `m_goalWaypoint`: id and name.
    pub goal_waypoint: Option<(UnsignedInt, String)>,
    /// `m_goalSquad`.
    pub goal_squad: Option<Squad>,
    /// `m_temporaryState`; [`INVALID_STATE_ID`] for none.
    pub temporary: StateId,
    pub temporary_frame_end: UnsignedInt,
    /// The `AI_GUARD` state object.
    pub guard: Guard,
    /// The `AI_GUARD_TUNNEL_NETWORK` state object.
    pub tn_guard: TnGuard,
    /// The `AI_GUARD_RETALIATE` state object.
    pub guard_retaliate: GuardRetaliate,
    /// The `AI_IDLE` state object.
    pub idle: IdleState,
    /// The idle states of the three attack-move sub machines.
    pub attack_move_idle: [IdleState; 3],
    /// The movement state objects.
    pub moves: MoveStates,
    /// The attack state objects.
    pub attacks: AttackStates,
    /// The hunt, attack area and squad state objects.
    pub then_idle: ThenIdle,
    /// The idle state of their machine.
    pub then_idle_idle: IdleState,
    /// The pickup state of the same machine.
    pub then_idle_crate: PickUpCrate,
    /// The `AI_RAPPEL_INTO` state object.
    pub rappel: RappelState,
    /// `m_framesRemaining` of the three hacker states.
    pub hacker_frames: [UnsignedInt; 3],
    /// Whether this is a `ChinookAIStateMachine`, and its states' members.
    pub is_chinook: Bool,
    pub chinook_states: ChinookStates,
    /// Whether this is a jet's or helicopter's machine, and its states' members.
    pub is_jet: Bool,
    pub jet_states: JetStates,
}

impl Default for AiStateMachine {
    fn default() -> Self {
        Self {
            sleep_till: 0,
            default_state_id: state_id::IDLE,
            current: INVALID_STATE_ID,
            goal_object_id: ObjectId::INVALID,
            goal_position: Coord3D::default(),
            locked: FALSE,
            default_state_inited: FALSE,
            transition_depth: 0,
            goal_path: Vec::new(),
            goal_waypoint: None,
            goal_squad: None,
            temporary: INVALID_STATE_ID,
            temporary_frame_end: 0,
            idle: IdleState::new(TRUE),
            attack_move_idle: [IdleState::new(FALSE); 3],
            moves: MoveStates::default(),
            attacks: AttackStates::default(),
            then_idle: ThenIdle::default(),
            then_idle_idle: IdleState::new(FALSE),
            then_idle_crate: PickUpCrate::default(),
            guard: Guard::default(),
            tn_guard: TnGuard::default(),
            guard_retaliate: GuardRetaliate::default(),
            rappel: RappelState::default(),
            hacker_frames: [0; 3],
            is_chinook: FALSE,
            chinook_states: ChinookStates::default(),
            is_jet: FALSE,
            jet_states: JetStates::default(),
        }
    }
}

impl AiStateMachine {
    /// The success and failure targets of a state this machine defines.
    pub fn links(&self, id: StateId) -> Option<(StateId, StateId)> {
        if self.is_jet != FALSE {
            if let Some(links) = jet::state_links(id, self.jet_states.needs_runway) {
                return Some(links);
            }
        }
        match chinook::state_links(id) {
            Some(links) if self.is_chinook != FALSE => Some(links),
            _ => state_links(id),
        }
    }

    /// `getCurrentStateID`.
    pub fn current_state_id(&self) -> StateId {
        self.current
    }

    /// `isInIdleState`.
    pub fn is_in_idle_state(&self) -> Bool {
        Bool::from(self.current == INVALID_STATE_ID || self.current == state_id::IDLE)
    }

    /// `isInBusyState`.
    pub fn is_in_busy_state(&self) -> Bool {
        Bool::from(self.current == state_id::BUSY)
    }

    /// `setGoalObject`: the id and position of the object, or none.
    pub fn set_goal_object(&mut self, obj: Option<(ObjectId, Coord3D)>) {
        if self.locked != FALSE {
            return;
        }
        match obj {
            Some((id, pos)) => {
                self.goal_object_id = id;
                self.goal_position = pos;
            }
            None => self.goal_object_id = ObjectId::INVALID,
        }
    }

    /// `setGoalPosition`.
    pub fn set_goal_position(&mut self, pos: Option<&Coord3D>) {
        if self.locked != FALSE {
            return;
        }
        if let Some(pos) = pos {
            self.goal_position = *pos;
        }
    }

    /// `addToGoalPath`.
    pub fn add_to_goal_path(&mut self, point: &Coord3D) {
        if self.goal_path.last() != Some(point) {
            self.goal_path.push(*point);
        }
    }

    pub fn lock(&mut self) {
        self.locked = TRUE;
    }

    pub fn unlock(&mut self) {
        self.locked = FALSE;
    }

    /// `halt`.
    pub fn halt(&mut self) {
        self.locked = TRUE;
        self.current = INVALID_STATE_ID;
    }

    /// `AIStateMachine::xfer` with `StateMachine::xfer`. A load leaves the id
    /// of the goal waypoint to the caller, which has the map. In CRC mode the
    /// reference's `crc` is empty, so nothing is written.
    pub fn xfer(
        &mut self,
        xfer: &mut dyn Xfer,
        owner: ObjectId,
        seams: &mut SeamsGuard,
        exact: bool,
    ) -> Result<(), XferError> {
        if xfer.mode() == XferMode::Crc {
            return Ok(());
        }
        let load = xfer.mode() == XferMode::Load;
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        let mut base_version: XferVersion = 1;
        xfer.xfer_version(&mut base_version, 1)?;
        let mut current = self.current;
        xfer.xfer_unsigned_int(&mut self.sleep_till)?;
        xfer.xfer_unsigned_int(&mut self.default_state_id)?;
        xfer.xfer_unsigned_int(&mut current)?;
        self.current = current;
        let mut snapshot_all = FALSE;
        xfer.xfer_bool(&mut snapshot_all)?;
        if snapshot_all != FALSE {
            return Err(XferError::InvalidData);
        }
        // Without a current state the reference writes the default state's snapshot after
        // the invalid id and makes the default state current, saving and loading alike.
        // The port's own save and exact load keep the invalid id (`exact`), so that a save
        // changes nothing and a loaded game goes on as the saved one does.
        let state = if self.current == INVALID_STATE_ID {
            self.default_state_id
        } else {
            self.current
        };
        if !exact {
            self.current = state;
        }
        if load {
            self.attacks.prepare_load(state);
        }
        self.xfer_state(state, xfer, owner, seams)?;
        xfer.xfer_object_id(&mut self.goal_object_id)?;
        xfer.xfer_coord3d(&mut self.goal_position)?;
        xfer.xfer_bool(&mut self.locked)?;
        xfer.xfer_bool(&mut self.default_state_inited)?;

        let mut count = self.goal_path.len() as Int;
        xfer.xfer_int(&mut count)?;
        if load {
            // The reference appends, to the new machine's empty path.
            self.goal_path.clear();
            for _ in 0..count {
                let mut point = Coord3D::default();
                xfer.xfer_coord3d(&mut point)?;
                self.goal_path.push(point);
            }
        } else {
            for point in &mut self.goal_path {
                xfer.xfer_coord3d(point)?;
            }
        }
        let mut waypoint = self
            .goal_waypoint
            .as_ref()
            .map_or_else(String::new, |(_, name)| name.clone());
        xfer.xfer_ascii_string(&mut waypoint)?;
        if load {
            self.goal_waypoint = Some((0, waypoint)).filter(|(_, name)| !name.is_empty());
        }
        let mut has_squad = Bool::from(self.goal_squad.is_some());
        xfer.xfer_bool(&mut has_squad)?;
        if load {
            self.goal_squad = (has_squad != FALSE).then(Squad::default);
        }
        if let Some(members) = &mut self.goal_squad {
            squad::xfer_squad(members, xfer)?;
        }
        let mut temporary = self.temporary;
        xfer.xfer_unsigned_int(&mut temporary)?;
        self.temporary = temporary;
        if temporary != INVALID_STATE_ID {
            self.xfer_state(temporary, xfer, owner, seams)?;
        }
        xfer.xfer_unsigned_int(&mut self.temporary_frame_end)
    }

    /// `State::xfer` of the state with this id.
    fn xfer_state(
        &mut self,
        id: StateId,
        xfer: &mut dyn Xfer,
        owner: ObjectId,
        seams: &mut SeamsGuard,
    ) -> Result<(), XferError> {
        match id {
            _ if self.is_jet != FALSE
                && jet::state_index(id).is_some()
                && jet::is_ported_state(id, self.jet_states.needs_runway) =>
            {
                if jet::is_follow_state(id) || jet::is_taxi_state(id) || matches!(id, jet::state_id::RETURNING_FOR_LANDING | jet::state_id::RETURN_TO_DEAD_AIRFIELD) {
                    self.moves.xfer_jet(id, xfer)
                } else {
                    self.jet_states.xfer(id, xfer)
                }
            }
            _ if self.is_chinook != FALSE && chinook::state_index(id).is_some() => {
                match chinook::state_index(id) {
                    Some(index) if chinook::is_move_state(id) => {
                        self.moves.chinook[index].xfer(xfer)
                    }
                    _ => self.chinook_states.xfer(id, xfer),
                }
            }
            state_id::IDLE => self.idle.xfer(xfer),
            state_id::RAPPEL_INTO if seams.replaces_state(owner, id) == FALSE => {
                self.rappel.xfer(xfer)
            }
            state_id::DEAD | state_id::BUSY => {
                let mut version: XferVersion = 1;
                xfer.xfer_version(&mut version, 1)
            }
            state_id::GUARD if seams.replaces_state(owner, id) == FALSE => {
                self.guard.xfer(xfer, owner, seams)
            }
            state_id::GUARD_TUNNEL_NETWORK if seams.replaces_state(owner, id) == FALSE => {
                self.tn_guard.xfer(xfer, owner, seams)
            }
            state_id::GUARD_RETALIATE if seams.replaces_state(owner, id) == FALSE => {
                self.guard_retaliate.xfer(xfer, owner, seams)
            }
            state_id::DOCK if seams.replaces_state(owner, id) == FALSE => {
                ai_dock::xfer(&mut self.moves.dock, xfer)
            }
            _ if movement::is_movement_state(id) && seams.replaces_state(owner, id) == FALSE => {
                self.moves.xfer(
                    id,
                    &mut self.attack_move_idle[0],
                    &mut self.attacks.attack_move,
                    xfer,
                    owner,
                    seams,
                )
            }
            _ if waypoint::is_waypoint_state(id) && seams.replaces_state(owner, id) == FALSE => {
                self.moves.waypoint.xfer(id, xfer)?;
                if !waypoint::is_attack_follow(id) {
                    return Ok(());
                }
                self.moves.attack_move.xfer_sub_machine(
                    &mut self.attack_move_idle[0],
                    &mut self.attacks.attack_move,
                    xfer,
                    owner,
                    seams,
                )
            }
            _ if contain::is_container_state(id) && seams.replaces_state(owner, id) == FALSE => {
                self.moves.container.xfer(id, xfer)
            }
            _ if errand::is_errand_state(id) && seams.replaces_state(owner, id) == FALSE => {
                self.moves.errand.xfer(id, xfer)
            }
            _ if attack::is_attack_state(id) && seams.replaces_state(owner, id) == FALSE => {
                self.attacks.main.xfer(xfer)
            }
            _ if hunt::is_then_idle_state(id) && seams.replaces_state(owner, id) == FALSE => {
                self.then_idle.xfer(
                    id,
                    &mut self.then_idle_idle,
                    &mut self.attacks.then_idle,
                    &mut self.then_idle_crate,
                    xfer,
                    owner,
                    seams,
                )
            }
            state_id::HACKER_UNPACKING..=state_id::HACKER_PACKING => {
                let mut version: XferVersion = 1;
                xfer.xfer_version(&mut version, 1)?;
                let index = (id - state_id::HACKER_UNPACKING) as usize;
                xfer.xfer_unsigned_int(&mut self.hacker_frames[index])
            }
            _ => seams.state_xfer(owner, id, xfer),
        }
    }
}

fn sm(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut AiStateMachine {
    &mut ai(sim, ctx).machine
}

/// The base `StateMachine::internalSetState`.
fn internal_set_state(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    new_id: StateId,
) -> StateReturnType {
    sm(sim, ctx).sleep_till = 0;
    let mut next = INVALID_STATE_ID;
    if new_id != MACHINE_DONE_STATE_ID {
        next = if new_id == INVALID_STATE_ID {
            sm(sim, ctx).default_state_id
        } else {
            new_id
        };
        if sm(sim, ctx).links(next).is_none() {
            return StateReturnType::Failure;
        }
    }
    let old = sm(sim, ctx).current;
    if old != INVALID_STATE_ID {
        ai_states::on_exit(sim, ctx, old, StateExitType::Normal);
    }
    sm(sim, ctx).current = next;
    if next == INVALID_STATE_ID {
        return StateReturnType::Continue;
    }
    let status = ai_states::on_enter(sim, ctx, next);
    finish_state_call(sim, ctx, next, status)
}

/// What follows `onEnter` and `update` alike.
fn finish_state_call(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    ran: StateId,
    mut status: StateReturnType,
) -> StateReturnType {
    let current = sm(sim, ctx).current;
    if current == INVALID_STATE_ID {
        return StateReturnType::Failure;
    }
    if current != ran {
        status = StateReturnType::Continue;
    }
    if let StateReturnType::Sleep(frames) = status {
        let now = sim.frame();
        sm(sim, ctx).sleep_till = now.wrapping_add(frames);
        // No `AIStateMachine` state has sleep transitions.
        return status;
    }
    check_normal_transitions(sim, ctx, status, current)
}

fn check_normal_transitions(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    status: StateReturnType,
    id: StateId,
) -> StateReturnType {
    let machine = sm(sim, ctx);
    machine.transition_depth = machine.transition_depth.wrapping_add(1);
    if machine.transition_depth >= MAX_TRANSITION_DEPTH {
        machine.transition_depth = machine.transition_depth.wrapping_sub(1);
        return StateReturnType::Failure;
    }
    let Some((success, failure)) = sm(sim, ctx).links(id) else {
        return StateReturnType::Failure;
    };
    let result = match status {
        StateReturnType::Success | StateReturnType::Failure => {
            let next = if status == StateReturnType::Success {
                success
            } else {
                failure
            };
            match next {
                EXIT_MACHINE_WITH_SUCCESS => {
                    let _ = internal_set_state(sim, ctx, MACHINE_DONE_STATE_ID);
                    StateReturnType::Success
                }
                EXIT_MACHINE_WITH_FAILURE => {
                    let _ = internal_set_state(sim, ctx, MACHINE_DONE_STATE_ID);
                    StateReturnType::Failure
                }
                next => internal_set_state(sim, ctx, next),
            }
        }
        other => other,
    };
    let machine = sm(sim, ctx);
    machine.transition_depth = machine.transition_depth.wrapping_sub(1);
    result
}

/// `StateMachine::initDefaultState`.
pub fn init_default_state(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let machine = sm(sim, ctx);
    if machine.default_state_inited != FALSE {
        return StateReturnType::Failure;
    }
    if machine.locked != FALSE {
        return StateReturnType::Continue;
    }
    machine.default_state_inited = TRUE;
    let default = machine.default_state_id;
    internal_set_state(sim, ctx, default)
}

/// `StateMachine::updateStateMachine`.
fn base_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let now = sim.frame();
    let machine = sm(sim, ctx);
    let id = machine.current;
    if machine.sleep_till != 0 && now < machine.sleep_till {
        if id == INVALID_STATE_ID {
            return StateReturnType::Failure;
        }
        return StateReturnType::Sleep(machine.sleep_till.wrapping_sub(now));
    }
    machine.sleep_till = 0;
    if id == INVALID_STATE_ID {
        return StateReturnType::Failure;
    }
    let status = ai_states::update(sim, ctx, id);
    finish_state_call(sim, ctx, id, status)
}

/// `AIStateMachine::updateStateMachine`.
pub fn update_state_machine(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let temporary = sm(sim, ctx).temporary;
    if temporary != INVALID_STATE_ID {
        let mut status = ai_states::update(sim, ctx, temporary);
        let now = sim.frame();
        let machine = sm(sim, ctx);
        if machine.temporary != temporary {
            if machine.temporary != INVALID_STATE_ID {
                return StateReturnType::Continue;
            }
        } else {
            if machine.temporary_frame_end < now && status == StateReturnType::Continue {
                status = StateReturnType::Success;
            }
            if status == StateReturnType::Continue {
                return status;
            }
            ai_states::on_exit(sim, ctx, temporary, StateExitType::Normal);
            sm(sim, ctx).temporary = INVALID_STATE_ID;
        }
    }
    base_update(sim, ctx)
}

/// `AIStateMachine::setTemporaryState`.
pub fn set_temporary_state(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    new_id: StateId,
    frame_limit: Int,
) -> StateReturnType {
    let old = sm(sim, ctx).temporary;
    if old != INVALID_STATE_ID {
        ai_states::on_exit(sim, ctx, old, StateExitType::Reset);
        sm(sim, ctx).temporary = INVALID_STATE_ID;
    }
    if sm(sim, ctx).links(new_id).is_none() {
        return StateReturnType::Failure;
    }
    sm(sim, ctx).temporary = new_id;
    let ret = ai_states::on_enter(sim, ctx, new_id);
    if ret != StateReturnType::Continue {
        ai_states::on_exit(sim, ctx, new_id, StateExitType::Normal);
        sm(sim, ctx).temporary = INVALID_STATE_ID;
        return ret;
    }
    let limit = frame_limit.min(60 * LOGICFRAMES_PER_SECOND as Int);
    let end = sim.frame().wrapping_add(limit as UnsignedInt);
    sm(sim, ctx).temporary_frame_end = end;
    ret
}

/// `StateMachine::clear`.
fn base_clear(sim: &mut dyn SimApi, ctx: ModuleContext) {
    if sm(sim, ctx).locked != FALSE {
        return;
    }
    let old = sm(sim, ctx).current;
    if old != INVALID_STATE_ID {
        ai_states::on_exit(sim, ctx, old, StateExitType::Reset);
    }
    let machine = sm(sim, ctx);
    machine.current = INVALID_STATE_ID;
    machine.goal_object_id = ObjectId::INVALID;
    machine.goal_position = Coord3D::default();
}

/// `AIStateMachine::clear`.
pub fn clear(sim: &mut dyn SimApi, ctx: ModuleContext) {
    base_clear(sim, ctx);
    let machine = sm(sim, ctx);
    machine.goal_path.clear();
    machine.goal_waypoint = None;
    machine.goal_squad = None;
    if cfg!(not(feature = "retail-crc")) {
        let temporary = machine.temporary;
        if temporary != INVALID_STATE_ID {
            ai_states::on_exit(sim, ctx, temporary, StateExitType::Reset);
        }
        sm(sim, ctx).temporary = INVALID_STATE_ID;
    }
    ai_update::wake_up_now(sim, ctx);
}

/// `AIStateMachine::setState`.
pub fn set_state(sim: &mut dyn SimApi, ctx: ModuleContext, new_id: StateId) -> StateReturnType {
    let old = sm(sim, ctx).current;
    let result = if sm(sim, ctx).locked != FALSE {
        StateReturnType::Continue
    } else {
        internal_set_state(sim, ctx, new_id)
    };
    if old != new_id {
        ai_update::wake_up_now(sim, ctx);
    }
    result
}
