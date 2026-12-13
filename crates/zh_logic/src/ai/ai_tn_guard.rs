//! `PKT-430`: `AITNGuard` (`AITNGuard.h`, `AITNGuard.cpp`) with the
//! `AITunnelNetworkGuardState` of `AIStates.cpp` that owns its machine.
//! Reference: `tests/cpp_harness/gen_s18_tn_guard_states.cpp`, run by
//! `tests/ai/golden_s14_attack_states.rs` (AI save bytes and checksum included),
//! and the stock engine's checkpoints of `chosen_spots.rep`
//! (`tests/golden_game_crc_long.rs`). Unverified: a crate to pick up, loading a
//! save.
//!
//! The machine is plain data inside the AI module, like [`super::ai_guard`]. Its
//! attack states are [`attack`] with [`Host::TunnelGuard`], whose goal is this
//! machine's goal; its return state is the enter state of
//! [`super::ai_states::contain`] with [`EnterHost::TunnelGuard`].
//!
//! Reference quirks kept:
//! - `AITNGuardInnerState::m_scanForEnemy` is never assigned, so the pool's
//!   zero stays and the state never scans; the scan is not written here.
//! - The aggressor state tells the tracker its nemesis only while the machine
//!   that `m_attackState->getMachine()` names is in the attack machine's
//!   `FIRE_WEAPON`; that is the guard machine, whose ids start at 5000, so it
//!   never does.
//! - The inner, outer and aggressor states do not override `isAttack`.
//!
//! Loading a save enters the inner, outer and aggressor states again, as their
//! `loadPostProcess` does ([`load_post_process`]); a game the port saved itself
//! keeps them whole instead. No save of the reference with this machine in one of
//! those states has been loaded.

use super::ai_states::attack::{self, AttackState, Host};
use super::ai_states::contain::{self, EnterData, EnterHost};
use super::ai_states::movement::InternalMove;
use crate::ai::ai_state_machine::state_id;
use crate::ai::ai_states::pick_up_crate::{self, CrateHost, PickUpCrate};
use crate::ai::seams::{ai_seams, SeamsGuard};
use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::contain::tunnel_contain::{
    tracker_cur_nemesis, tracker_update_nemesis, TrackerKey,
};
use crate::modules::module::CommandSourceType;
use crate::modules::update::ai_update::{self, ai, GUARDTARGET_NONE};
use crate::object::weapon_set::{CanAttackResult, ATTACK_NEW_TARGET, ATTACK_TUNNEL_NETWORK_GUARD};
use crate::rules::kind_of::KindOfType;
use crate::sim::SimApi;
use zh_common::core::state_machine::{
    StateExitType, StateId, StateReturnType, INVALID_STATE_ID, MAX_TRANSITION_DEPTH,
};
use zh_common::math::Coord3D;
use zh_common::types::{
    Bool, Int, ObjectId, Real, Relationship, UnsignedInt, XferVersion, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError, XferMode};

/// The states of `AITNGuardMachine`; the values are those of `AIGuardMachine`.
pub mod tn_guard_state {
    use zh_common::core::state_machine::StateId;

    pub const INNER: StateId = 5000;
    pub const IDLE: StateId = 5001;
    pub const OUTER: StateId = 5002;
    pub const RETURN: StateId = 5003;
    pub const GET_CRATE: StateId = 5004;
    pub const ATTACK_AGGRESSOR: StateId = 5005;
}

use tn_guard_state as g;

/// The movement key of the return state, which is an `AIEnterState`.
const MOVE_KEY: StateId = 0x0400_0000;

pub(super) fn is_move_key(key: StateId) -> bool {
    key & MOVE_KEY != 0
}

/// The key the return state moves under.
pub(super) const fn move_key() -> StateId {
    MOVE_KEY
}

/// An `AITNGuardMachine` and the members of its states.
#[derive(Debug, Clone)]
pub struct TnGuardMachine {
    pub sleep_till: UnsignedInt,
    pub current: StateId,
    pub goal_object_id: ObjectId,
    pub goal_position: Coord3D,
    pub locked: Bool,
    pub default_state_inited: Bool,
    pub nemesis: ObjectId,
    pub position_to_guard: Coord3D,
    /// `m_guardMode`; not saved.
    pub mode: Int,
    idle_next_enemy_scan: UnsignedInt,
    next_return_scan: UnsignedInt,
    enter: EnterData,
    crate_state: PickUpCrate,
    /// `m_attackGiveUpFrame`; each attack state sets it before it is asked.
    give_up_frame: UnsignedInt,
    /// The entered state has an `m_attackState`.
    has_attack: bool,
}

impl TnGuardMachine {
    /// What the reference's save leaves out of the machine and a game goes on to use
    /// (the guard mode, whether the entered state has an attack state, the give up
    /// frame and the scan times of states that are not the current one): the port's
    /// extra block holds it, either direction.
    pub fn xfer_hidden(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        // Version 1 since the owner's reset of 2026-12-07 (OPEN_DECISIONS.md item 13).
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        let mut flags = Bool::from(self.has_attack);
        xfer.xfer_bool(&mut flags)?;
        self.has_attack = flags != FALSE;
        xfer.xfer_int(&mut self.mode)?;
        xfer.xfer_unsigned_int(&mut self.give_up_frame)?;
        xfer.xfer_unsigned_int(&mut self.idle_next_enemy_scan)?;
        xfer.xfer_unsigned_int(&mut self.next_return_scan)?;
        // The return state's move, which its `xfer` leaves out.
        self.enter.base.xfer(xfer)?;
        xfer.xfer_bool(&mut self.enter.base.try_one_more_repath)?;
        Ok(())
    }
}

impl Default for TnGuardMachine {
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
            mode: 0,
            idle_next_enemy_scan: 0,
            next_return_scan: 0,
            enter: EnterData::default(),
            crate_state: PickUpCrate::default(),
            give_up_frame: 0,
            has_attack: false,
        }
    }
}

/// The pickup state object of the machine.
pub(crate) fn crate_state(guard: &mut TnGuard) -> &mut PickUpCrate {
    &mut guard.get().crate_state
}

/// The enter state object of the machine.
pub(super) fn enter_data(guard: &mut TnGuard) -> &mut EnterData {
    &mut guard.get().enter
}

/// The `AITunnelNetworkGuardState` of an `AIStateMachine`.
#[derive(Debug, Clone, Default)]
pub struct TnGuard {
    /// `m_guardMachine`, while in the state.
    pub machine: Option<Box<TnGuardMachine>>,
    /// What a state whose machine was deleted under it works on.
    orphan: Box<TnGuardMachine>,
    generation: u32,
}

impl TnGuard {
    fn get(&mut self) -> &mut TnGuardMachine {
        match &mut self.machine {
            Some(machine) => machine,
            None => &mut self.orphan,
        }
    }

    pub(super) fn return_move(&mut self) -> &mut InternalMove {
        &mut self.get().enter.base
    }

    /// `AITunnelNetworkGuardState::isAttack`: no state of the machine overrides
    /// `isAttack`, so only a machine without a state says yes.
    pub fn is_attack(&self) -> bool {
        self.machine
            .as_ref()
            .is_some_and(|m| m.current == INVALID_STATE_ID)
    }

    /// `AITunnelNetworkGuardState::xfer`.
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
        // `AITNGuardMachine::xfer`, then `StateMachine::xfer`.
        let mut machine_version: XferVersion = 2;
        xfer.xfer_version(&mut machine_version, 2)?;
        if machine_version >= 2 {
            let mut base_version: XferVersion = 1;
            xfer.xfer_version(&mut base_version, 1)?;
            xfer.xfer_unsigned_int(&mut m.sleep_till)?;
            let mut default_state = g::RETURN;
            xfer.xfer_unsigned_int(&mut default_state)?;
            let mut current = m.current;
            xfer.xfer_unsigned_int(&mut current)?;
            m.current = current;
            let mut snapshot_all = FALSE;
            xfer.xfer_bool(&mut snapshot_all)?;
            if m.current == INVALID_STATE_ID {
                m.current = g::RETURN;
            }
            if m.current == g::GET_CRATE {
                if seams.replaces_state(owner, state_id::PICK_UP_CRATE) == FALSE {
                    m.crate_state.xfer(xfer)?;
                } else {
                    seams.state_xfer(owner, state_id::PICK_UP_CRATE, xfer)?;
                }
            } else {
                let mut state_version: XferVersion = 1;
                xfer.xfer_version(&mut state_version, 1)?;
                if m.current == g::IDLE {
                    xfer.xfer_unsigned_int(&mut m.idle_next_enemy_scan)?;
                } else if m.current == g::RETURN {
                    // `AIEnterState::xfer`.
                    let mut enter_version: XferVersion = 1;
                    xfer.xfer_version(&mut enter_version, 1)?;
                    m.enter.base.xfer(xfer)?;
                    xfer.xfer_object_id(&mut m.enter.entry_to_clear)?;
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

fn guard(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut TnGuard {
    &mut ai(sim, ctx).machine.tn_guard
}

fn gm(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut TnGuardMachine {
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

/// `m_goalObject` of the machine.
pub(super) fn goal_id(sim: &mut dyn SimApi, ctx: ModuleContext) -> ObjectId {
    gm(sim, ctx).goal_object_id
}

fn position(sim: &dyn SimApi, slot: ObjectSlot) -> Coord3D {
    sim.object(slot)
        .map_or_else(Coord3D::default, |o| *o.thing.get_position())
}

fn id_of(sim: &dyn SimApi, slot: ObjectSlot) -> ObjectId {
    sim.object(slot).map_or(ObjectId::INVALID, |o| o.id)
}

fn is_contained(sim: &dyn SimApi, slot: ObjectSlot) -> bool {
    sim.object(slot).is_some_and(|o| o.contained_by.is_some())
}

/// The controlling player's `TunnelTracker`.
fn tunnels(sim: &dyn SimApi, owner: ObjectSlot) -> Option<TrackerKey> {
    sim.object(owner)
        .map(|o| TrackerKey::Player(sim.player_index(o.team_id)))
}

/// `findBestTunnel`: the player's tunnel nearest to `pos` on the ground.
fn find_best_tunnel(sim: &dyn SimApi, owner: ObjectSlot, pos: &Coord3D) -> Option<ObjectSlot> {
    let key = tunnels(sim, owner)?;
    let mut best: Option<(ObjectSlot, Real)> = None;
    for &id in key.get(sim).map_or(&[][..], |t| t.tunnel_ids.as_slice()) {
        let Some(tunnel) = sim.find_object(id) else {
            continue;
        };
        let at = position(sim, tunnel);
        let dx = at.x - pos.x;
        let dy = at.y - pos.y;
        let distance = dx * dx + dy * dy;
        if best.is_none_or(|(_, least)| distance < least) {
            best = Some((tunnel, distance));
        }
    }
    best.map(|(slot, _)| slot)
}

fn can_attack(result: CanAttackResult) -> bool {
    matches!(
        result,
        CanAttackResult::Possible | CanAttackResult::PossibleAfterMoving
    )
}

/// `AITNGuardMachine::lookForInnerTarget`.
fn look_for_inner_target(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    let owner = ctx.owner_slot;
    if sim.team_common_target(owner).is_some() {
        if let Some(victim) = ai_update::current_team_target(sim, owner) {
            gm(sim, ctx).nemesis = id_of(sim, victim);
            return true;
        }
    }
    let Some(key) = tunnels(sim, owner) else {
        return false;
    };
    if let Some(nemesis) = tracker_cur_nemesis(sim, key) {
        gm(sim, ctx).nemesis = id_of(sim, nemesis);
        return true;
    }
    let all: Vec<ObjectId> = key.get(sim).map_or_else(Vec::new, |t| t.tunnel_ids.clone());
    for id in all {
        let Some(tunnel) = sim.find_object(id) else {
            continue;
        };
        // Whom the tunnel attacks.
        if let Some(victim) = sim.object_ai_goal_object(tunnel) {
            if sim.player_relationship(owner, victim) == Relationship::Enemies {
                gm(sim, ctx).nemesis = id_of(sim, victim);
                return true;
            }
        }
        // Who attacked the tunnel.
        if sim.object_last_damage_had_no_effect(tunnel) != FALSE {
            continue;
        }
        let Some((source, timestamp)) = sim.object_last_damage(tunnel) else {
            continue;
        };
        if timestamp.wrapping_add(sim.rules().ai_data.guard_enemy_scan_rate) <= sim.frame() {
            continue;
        }
        let Some(attacker) = sim.find_object(source) else {
            continue;
        };
        if sim.player_relationship(owner, attacker) != Relationship::Enemies {
            continue;
        }
        let result = sim.able_to_attack_specific_object(
            owner,
            ATTACK_TUNNEL_NETWORK_GUARD,
            attacker,
            CommandSourceType::FromAi,
        );
        if can_attack(result) {
            gm(sim, ctx).nemesis = source;
            ai_update::set_team_target(sim, owner, Some(attacker));
            tracker_update_nemesis(sim, key, Some(attacker));
            return true;
        }
    }
    false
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
        && can_attack(sim.able_to_attack_specific_object(
            owner,
            ATTACK_NEW_TARGET,
            target,
            CommandSourceType::FromAi,
        ))
}

/// `TunnelNetworkExitConditions::shouldExit`.
pub(super) fn should_exit(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    sim.frame() >= gm(sim, ctx).give_up_frame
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

fn nemesis(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<ObjectSlot> {
    let id = gm(sim, ctx).nemesis;
    sim.find_object(id)
}

fn restart_chase(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let frame = sim
        .frame()
        .wrapping_add(sim.rules().ai_data.guard_chase_unit_frames);
    gm(sim, ctx).give_up_frame = frame;
}

/// A new attack state on `target`, entered.
fn new_attack(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    target: ObjectSlot,
    kind: StateId,
) -> StateReturnType {
    restart_chase(sim, ctx);
    ai(sim, ctx).machine.attacks.guard = AttackState::default();
    gm(sim, ctx).has_attack = true;
    set_goal_object(sim, ctx, Some(target));
    attack::on_enter(sim, ctx, Host::TunnelGuard, kind)
}

/// What the `onEnter` of the three attack states returns for it.
fn entered(status: StateReturnType) -> StateReturnType {
    match status {
        StateReturnType::Continue => StateReturnType::Continue,
        _ => StateReturnType::Success,
    }
}

fn inner_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let Some(target) = nemesis(sim, ctx) else {
        return StateReturnType::Success;
    };
    entered(new_attack(sim, ctx, target, state_id::ATTACK_OBJECT))
}

fn inner_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    if !gm(sim, ctx).has_attack {
        return StateReturnType::Success;
    }
    let owner = ctx.owner_slot;
    let found = nemesis(sim, ctx);
    let key = tunnels(sim, owner);
    let team_victim = ai_update::current_team_target(sim, owner);
    match found {
        None => {
            let other = team_victim.or_else(|| key.and_then(|key| tracker_cur_nemesis(sim, key)));
            if let Some(other) = other {
                gm(sim, ctx).nemesis = id_of(sim, other);
                restart_chase(sim, ctx);
                return StateReturnType::Continue;
            }
        }
        Some(found) => {
            if let Some(victim) = team_victim.filter(|&victim| victim != found) {
                if let Some(key) = key {
                    tracker_update_nemesis(sim, key, Some(found));
                }
                gm(sim, ctx).nemesis = id_of(sim, victim);
            }
        }
    }
    attack::update(sim, ctx, Host::TunnelGuard)
}

fn outer_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    if gm(sim, ctx).mode == super::ai_guard::GUARDMODE_GUARD_WITHOUT_PURSUIT {
        return StateReturnType::Success;
    }
    let Some(target) = nemesis(sim, ctx) else {
        return StateReturnType::Success;
    };
    entered(new_attack(sim, ctx, target, state_id::ATTACK_OBJECT))
}

fn outer_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    if !gm(sim, ctx).has_attack {
        let Some(target) = nemesis(sim, ctx) else {
            return StateReturnType::Success;
        };
        let status = new_attack(sim, ctx, target, state_id::ATTACK_OBJECT);
        if status != StateReturnType::Continue {
            return status;
        }
    }
    let goal = gm(sim, ctx).goal_object_id;
    if sim.find_object(goal).is_none() {
        let mut goal = nemesis(sim, ctx);
        if goal.is_none() && sim.team_common_target(owner).is_some() {
            goal = ai_update::current_team_target(sim, owner);
            set_goal_object(sim, ctx, goal);
            return attack::on_enter(sim, ctx, Host::TunnelGuard, state_id::ATTACK_OBJECT);
        }
    }
    attack::update(sim, ctx, Host::TunnelGuard)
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
    if let Some(key) = tunnels(sim, owner) {
        tracker_update_nemesis(sim, key, Some(target));
    }
    entered(new_attack(
        sim,
        ctx,
        target,
        state_id::ATTACK_AND_FOLLOW_OBJECT,
    ))
}

fn return_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    let now = sim.frame();
    let rate = sim.rules().ai_data.guard_enemy_return_scan_rate;
    let offset = sim.rng_logic_int(0, rate as Int);
    gm(sim, ctx).next_return_scan = now.wrapping_add(offset as UnsignedInt);
    if is_contained(sim, owner) {
        return StateReturnType::Success;
    }
    if let Some(victim) = ai_update::current_team_target(sim, owner) {
        gm(sim, ctx).nemesis = id_of(sim, victim);
        return StateReturnType::Failure;
    }
    let from = position(sim, owner);
    let Some(tunnel) = find_best_tunnel(sim, owner, &from) else {
        return StateReturnType::Failure;
    };
    set_goal_object(sim, ctx, Some(tunnel));
    let id = id_of(sim, tunnel);
    ai_update::friend_set_goal_object(sim, ctx, Some(id));
    contain::enter_on_enter(sim, ctx, EnterHost::TunnelGuard)
}

fn return_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    if let Some(victim) = ai_update::current_team_target(sim, owner) {
        gm(sim, ctx).nemesis = id_of(sim, victim);
        return StateReturnType::Failure;
    }
    if let Some(nemesis) = tunnels(sim, owner).and_then(|key| tracker_cur_nemesis(sim, key)) {
        gm(sim, ctx).nemesis = id_of(sim, nemesis);
        return StateReturnType::Failure;
    }
    match contain::enter_update(sim, ctx, EnterHost::TunnelGuard) {
        StateReturnType::Continue => StateReturnType::Continue,
        _ => StateReturnType::Success,
    }
}

fn idle_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let now = sim.frame();
    let rate = sim.rules().ai_data.guard_enemy_scan_rate;
    let offset = sim.rng_logic_int(0, rate as Int);
    gm(sim, ctx).idle_next_enemy_scan = now.wrapping_add(offset as UnsignedInt);
    ai_update::friend_set_goal_object(sim, ctx, None);
    StateReturnType::Continue
}

fn idle_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    let now = sim.frame();
    let next = gm(sim, ctx).idle_next_enemy_scan;
    if now < next {
        return StateReturnType::Sleep(next.wrapping_sub(now));
    }
    let next = now.wrapping_add(sim.rules().ai_data.guard_enemy_scan_rate);
    gm(sim, ctx).idle_next_enemy_scan = next;
    let sleep = StateReturnType::Sleep(next.wrapping_sub(now));
    ai_update::friend_set_goal_object(sim, ctx, None);
    if ai(sim, ctx).crate_created != ObjectId::INVALID {
        set_state(sim, ctx, g::GET_CRATE);
        // The reference reads `m_nextEnemyScanTime` again: the crate state can end by
        // entering this state anew, which draws the time again.
        let next = gm(sim, ctx).idle_next_enemy_scan;
        return StateReturnType::Sleep(next.wrapping_sub(now));
    }
    if look_for_inner_target(sim, ctx) {
        let Some(target) = nemesis(sim, ctx) else {
            return StateReturnType::Continue;
        };
        if !is_contained(sim, owner) {
            return StateReturnType::Success;
        }
        // Out of the tunnel nearest to the nemesis.
        let at = position(sim, target);
        let Some(tunnel) = find_best_tunnel(sim, owner, &at) else {
            return StateReturnType::Failure;
        };
        let mut status = StateReturnType::Failure;
        sim.with_contain(tunnel, &mut |module, sim, container| {
            if let Some(exit) = module.as_exit_mut() {
                if exit.is_exit_busy(sim, container) == FALSE {
                    exit.exit_object_in_a_hurry(sim, container, owner);
                }
                status = StateReturnType::Continue;
            }
        });
        return status;
    }
    if !is_contained(sim, owner) {
        let from = position(sim, owner);
        if find_best_tunnel(sim, owner, &from).is_some() {
            // To the return state, which enters a tunnel.
            return StateReturnType::Failure;
        }
    }
    sleep
}

fn is_ported_pickup(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    ai_seams(sim).replaces_state(ctx.owner_id, state_id::PICK_UP_CRATE) == FALSE
}

/// `loadPostProcess` of the loaded machine's current state: the inner, outer and
/// attack aggressor states enter again (`AITNGuard.cpp` 318 to 321, 462 to 465 and
/// 912 to 915). The result is not used.
pub(crate) fn load_post_process(sim: &mut dyn SimApi, ctx: ModuleContext) {
    // The port's exact load puts the attack state and the members back from its own
    // block; entering again would also reset the weapons' shot counts and the
    // locomotor (g2_044).
    if sim.exact_xfer() {
        return;
    }
    let id = current(sim, ctx);
    if matches!(id, g::INNER | g::OUTER | g::ATTACK_AGGRESSOR) {
        state_on_enter(sim, ctx, id);
    }
}

fn state_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        g::INNER => inner_on_enter(sim, ctx),
        g::IDLE => idle_on_enter(sim, ctx),
        g::OUTER => outer_on_enter(sim, ctx),
        g::RETURN => return_on_enter(sim, ctx),
        g::GET_CRATE => {
            let Some(found) = ai_update::check_for_crate_to_pickup(sim, ctx) else {
                return StateReturnType::Success;
            };
            let slot = sim.find_object(found);
            set_goal_object(sim, ctx, slot);
            if is_ported_pickup(sim, ctx) {
                let goal = gm(sim, ctx).goal_object_id;
                return pick_up_crate::on_enter(sim, ctx, CrateHost::TunnelGuard, goal);
            }
            ai_seams(sim).state_enter(ctx.owner_id, state_id::PICK_UP_CRATE)
        }
        g::ATTACK_AGGRESSOR => aggressor_on_enter(sim, ctx),
        _ => StateReturnType::Failure,
    }
}

fn state_update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    match id {
        g::INNER => inner_update(sim, ctx),
        g::IDLE => idle_update(sim, ctx),
        g::OUTER => outer_update(sim, ctx),
        g::RETURN => return_update(sim, ctx),
        g::GET_CRATE => {
            if is_ported_pickup(sim, ctx) {
                return pick_up_crate::update(sim, ctx, CrateHost::TunnelGuard);
            }
            ai_seams(sim).state_update(ctx.owner_id, state_id::PICK_UP_CRATE)
        }
        g::ATTACK_AGGRESSOR => {
            if !gm(sim, ctx).has_attack {
                return StateReturnType::Success;
            }
            attack::update(sim, ctx, Host::TunnelGuard)
        }
        _ => StateReturnType::Failure,
    }
}

fn state_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId, status: StateExitType) {
    match id {
        g::INNER | g::OUTER | g::ATTACK_AGGRESSOR => {
            if gm(sim, ctx).has_attack {
                attack::on_exit(sim, ctx, Host::TunnelGuard, status);
                gm(sim, ctx).has_attack = false;
            }
            if id == g::ATTACK_AGGRESSOR {
                ai_update::set_team_target(sim, ctx.owner_slot, None);
            }
        }
        g::RETURN => contain::enter_on_exit(sim, ctx, EnterHost::TunnelGuard),
        _ => {}
    }
}

// -----------------------------------------------------------------------------
// `AITNGuardMachine`
// -----------------------------------------------------------------------------

/// The success and failure targets, and whether being attacked ends the state.
fn links(id: StateId) -> (StateId, StateId, bool) {
    match id {
        g::RETURN => (g::IDLE, g::INNER, true),
        g::IDLE => (g::INNER, g::RETURN, false),
        g::INNER => (g::OUTER, g::OUTER, true),
        g::OUTER => (g::GET_CRATE, g::GET_CRATE, false),
        _ => (g::RETURN, g::RETURN, false),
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
                internal_set_state(sim, ctx, g::ATTACK_AGGRESSOR, depth + 1)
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
        return internal_set_state(sim, ctx, g::ATTACK_AGGRESSOR, depth);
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
// `AITunnelNetworkGuardState`
// -----------------------------------------------------------------------------

pub(super) fn on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let unit = ai(sim, ctx);
    let machine = TnGuardMachine {
        mode: unit.guard_mode,
        position_to_guard: unit.location_to_guard,
        ..TnGuardMachine::default()
    };
    let state = guard(sim, ctx);
    state.generation = state.generation.wrapping_add(1);
    state.machine = Some(Box::new(machine));
    // `initDefaultState`.
    gm(sim, ctx).default_state_inited = TRUE;
    if internal_set_state(sim, ctx, g::RETURN, 0) == StateReturnType::Failure {
        return StateReturnType::Failure;
    }
    set_state(sim, ctx, g::RETURN)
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
    if sim
        .object_mut(owner)
        .is_some_and(|o| o.weapon_set.is_out_of_ammo(now) != FALSE)
        && sim.object_is_kind_of(owner, KindOfType::Projectile) == FALSE
    {
        return StateReturnType::Failure;
    }
    // The machine's states must not switch the AI out of guarding.
    ai(sim, ctx).machine.lock();
    let status = update_machine(sim, ctx);
    ai(sim, ctx).machine.unlock();
    status
}

#[cfg(test)]
mod hidden_tests {
    use super::*;
    use zh_common::xfer::{XferLoad, XferSave};

    /// What the reference's save leaves out of the machine comes back from the extra block.
    #[test]
    fn the_hidden_members_save_and_load_back() {
        let mut machine = TnGuardMachine::default();
        machine.has_attack = true;
        machine.mode = 2;
        machine.give_up_frame = 99;
        machine.idle_next_enemy_scan = 123;
        machine.next_return_scan = 456;
        let mut save = XferSave::new();
        machine.xfer_hidden(&mut save).expect("save");
        let bytes = save.into_bytes();
        let mut back = TnGuardMachine::default();
        back.xfer_hidden(&mut XferLoad::new(&bytes)).expect("load");
        assert!(back.has_attack);
        assert_eq!((back.mode, back.give_up_frame), (2, 99));
        assert_eq!((back.idle_next_enemy_scan, back.next_return_scan), (123, 456));
    }
}
