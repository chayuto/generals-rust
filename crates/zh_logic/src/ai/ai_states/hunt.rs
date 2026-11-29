//! `PKT-429`: `AIHuntState`, `AIAttackAreaState` and `AIAttackSquadState` of
//! `AIStates.cpp`, each with its `AIAttackThenIdleStateMachine` of attack, crate
//! pickup and idle. Packet doc: `packets/phase6/PKT-429_AIStates.md`. Golden
//! test: `hunt_states_match_the_reference` in
//! `tests/golden_s14_attack_states.rs`.
//!
//! Only one of the three states is entered at a time and each builds its
//! machine anew, so one set of objects serves them all. Crate pickup is the
//! state seam. No unit has an attack priority set here
//! (`AIUpdateInterface::getAttackInfo` is not ported), so the priority branches
//! of the hunt and area searches are not taken.
//!
//! The squad state does not lock the AI's machine, so an order given by what a
//! shot set off can delete its machine while it runs; the reference then reads
//! freed memory, and here the call ends.

use super::attack::{self, AttackState, Host};
use super::movement::SubMachine;
use crate::ai::ai::{MM_CONTROLLER_AI, MM_MOOD_PASSIVE, MM_MOOD_SLEEP};
use crate::ai::ai_player::{DIFFICULTY_EASY, DIFFICULTY_HARD, DIFFICULTY_NORMAL};
use crate::ai::ai_state_machine::state_id;
use crate::ai::ai_states::pick_up_crate::{self, CrateHost, PickUpCrate};
use crate::ai::seams::{ai_seams, SeamsGuard};
use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::module::CommandSourceType;
use crate::modules::update::ai_update::{self, ai};
use crate::object::weapon_set::WeaponLockType;
use crate::player::squad::{self, Squad};
use crate::rules::kind_of::KindOfType;
use crate::sim::{SimApi, SimView, PRIVATE_STATUS_OFF_MAP};
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::core::state_machine::{
    StateExitType, StateId, StateReturnType, INVALID_STATE_ID, MAX_TRANSITION_DEPTH,
};
use zh_common::ini::LOGICFRAMES_PER_SECOND;
use zh_common::math::ICoord3D;
use zh_common::types::{Bool, Int, ObjectId, Real, UnsignedInt, XferVersion, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError, XferMode};

/// `ENEMY_SCAN_RATE`.
const ENEMY_SCAN_RATE: Int = LOGICFRAMES_PER_SECOND as Int;
/// The range of the hunt and area searches.
const SEARCH_RANGE: Real = 9999.9;
/// `HUGE_DIST`.
const HUGE_DIST: Real = 1_000_000.0;

/// The members of whichever of the three states is entered.
#[derive(Debug, Clone, Default)]
pub struct ThenIdle {
    /// `m_huntMachine`, `m_attackMachine` or `m_attackSquadMachine`. Its idle
    /// state's members are `AiStateMachine::then_idle_idle` and its attack
    /// state is `AttackStates::then_idle`.
    pub machine: Option<SubMachine>,
    /// `m_nextEnemyScanTime`.
    pub next_enemy_scan_time: UnsignedInt,
    generation: u32,
}

pub fn is_then_idle_state(id: StateId) -> bool {
    matches!(
        id,
        state_id::HUNT | state_id::ATTACK_AREA | state_id::ATTACK_SQUAD
    )
}

impl ThenIdle {
    /// `isAttack` of the three states.
    pub fn is_attack(&self) -> bool {
        self.machine
            .as_ref()
            .is_some_and(SubMachine::is_in_attack_state)
    }

    /// `xfer` of the state with this id.
    pub fn xfer(
        &mut self,
        id: StateId,
        idle: &mut super::IdleState,
        attack: &mut AttackState,
        crate_state: &mut PickUpCrate,
        xfer: &mut dyn Xfer,
        owner: ObjectId,
        seams: &mut SeamsGuard,
    ) -> Result<(), XferError> {
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        let mut has_machine = Bool::from(self.machine.is_some());
        xfer.xfer_bool(&mut has_machine)?;
        if xfer.mode() == XferMode::Load {
            self.machine = (has_machine != FALSE).then(SubMachine::default);
        }
        if let Some(m) = &mut self.machine {
            // `AIAttackThenIdleStateMachine::xfer`, then `StateMachine::xfer`.
            let mut machine_version: XferVersion = 1;
            xfer.xfer_version(&mut machine_version, 1)?;
            let mut base_version: XferVersion = 1;
            xfer.xfer_version(&mut base_version, 1)?;
            xfer.xfer_unsigned_int(&mut m.sleep_till)?;
            let mut default_state = state_id::ATTACK_OBJECT;
            xfer.xfer_unsigned_int(&mut default_state)?;
            let mut current = m.current;
            xfer.xfer_unsigned_int(&mut current)?;
            m.current = current;
            let mut snapshot_all = FALSE;
            xfer.xfer_bool(&mut snapshot_all)?;
            if m.current == INVALID_STATE_ID {
                m.current = state_id::ATTACK_OBJECT;
            }
            if m.current == state_id::IDLE {
                idle.xfer(xfer)?;
            } else if m.current == state_id::ATTACK_OBJECT
                && seams.replaces_state(owner, m.current) == FALSE
            {
                attack.xfer(xfer)?;
            } else if m.current == state_id::PICK_UP_CRATE
                && seams.replaces_state(owner, m.current) == FALSE
            {
                crate_state.xfer(xfer)?;
            } else {
                seams.state_xfer(owner, m.current, xfer)?;
            }
            xfer.xfer_object_id(&mut m.goal_object_id)?;
            xfer.xfer_coord3d(&mut m.goal_position)?;
            xfer.xfer_bool(&mut m.locked)?;
            xfer.xfer_bool(&mut m.default_state_inited)?;
        }
        if id != state_id::ATTACK_SQUAD {
            xfer.xfer_unsigned_int(&mut self.next_enemy_scan_time)?;
        }
        Ok(())
    }
}

// -----------------------------------------------------------------------------
// `AIAttackThenIdleStateMachine`
// -----------------------------------------------------------------------------

fn state(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut ThenIdle {
    &mut ai(sim, ctx).machine.then_idle
}

fn generation(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<u32> {
    let s = state(sim, ctx);
    s.machine.is_some().then_some(s.generation)
}

fn sub(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<&mut SubMachine> {
    state(sim, ctx).machine.as_mut()
}

fn current(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateId {
    sub(sim, ctx).map_or(INVALID_STATE_ID, |m| m.current)
}

fn is_ported_attack(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> bool {
    id == state_id::ATTACK_OBJECT && ai_seams(sim).replaces_state(ctx.owner_id, id) == FALSE
}

fn is_ported_pickup(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> bool {
    id == state_id::PICK_UP_CRATE && ai_seams(sim).replaces_state(ctx.owner_id, id) == FALSE
}

fn sub_on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    if is_ported_attack(sim, ctx, id) {
        return attack::on_enter(sim, ctx, Host::ThenIdle, id);
    }
    if is_ported_pickup(sim, ctx, id) {
        let goal = self::sub(sim, ctx).map_or(ObjectId::INVALID, |m| m.goal_object_id);
        return pick_up_crate::on_enter(sim, ctx, CrateHost::ThenIdle, goal);
    }
    if id != state_id::IDLE {
        return ai_seams(sim).state_enter(ctx.owner_id, id);
    }
    ai_update::reset_next_mood_check_time(sim, ctx);
    ai(sim, ctx).machine.then_idle_idle.inited = TRUE;
    let offset = super::idle_on_enter(sim);
    ai(sim, ctx).machine.then_idle_idle.initial_sleep_offset = offset;
    StateReturnType::Continue
}

fn sub_on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId, status: StateExitType) {
    if is_ported_attack(sim, ctx, id) {
        attack::on_exit(sim, ctx, Host::ThenIdle, status);
    } else if is_ported_pickup(sim, ctx, id) {
        pick_up_crate::on_exit(sim, ctx, CrateHost::ThenIdle, status);
    } else if id != state_id::IDLE {
        ai_seams(sim).state_exit(ctx.owner_id, id, status);
    }
}

/// `internalSetState`. All three states lead back to idle.
fn internal_set_state(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    new_id: StateId,
    depth: u32,
) -> StateReturnType {
    let Some(made) = generation(sim, ctx) else {
        return StateReturnType::Failure;
    };
    if let Some(m) = sub(sim, ctx) {
        m.sleep_till = 0;
    }
    if !matches!(
        new_id,
        state_id::IDLE | state_id::PICK_UP_CRATE | state_id::ATTACK_OBJECT
    ) {
        return StateReturnType::Failure;
    }
    let old = current(sim, ctx);
    if old != INVALID_STATE_ID {
        sub_on_exit(sim, ctx, old, StateExitType::Normal);
    }
    if generation(sim, ctx) != Some(made) {
        return StateReturnType::Failure;
    }
    if let Some(m) = sub(sim, ctx) {
        m.current = new_id;
    }
    let status = sub_on_enter(sim, ctx, new_id);
    if generation(sim, ctx) != Some(made) {
        return StateReturnType::Failure;
    }
    finish(sim, ctx, new_id, status, depth)
}

/// What follows `onEnter` and `update` of a sub state.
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
    match status {
        StateReturnType::Sleep(frames) => {
            let until = sim.frame().wrapping_add(frames);
            if let Some(m) = sub(sim, ctx) {
                m.sleep_till = until;
            }
            status
        }
        StateReturnType::Success | StateReturnType::Failure => {
            if depth + 1 >= MAX_TRANSITION_DEPTH {
                return StateReturnType::Failure;
            }
            internal_set_state(sim, ctx, state_id::IDLE, depth + 1)
        }
        other => other,
    }
}

/// `StateMachine::setState`.
fn set_state(sim: &mut dyn SimApi, ctx: ModuleContext, new_id: StateId) {
    if sub(sim, ctx).is_some_and(|m| m.locked == FALSE) {
        let _ = internal_set_state(sim, ctx, new_id, 0);
    }
}

/// `StateMachine::setGoalObject`.
fn set_goal_object(sim: &mut dyn SimApi, ctx: ModuleContext, goal: Option<ObjectId>) {
    let goal = goal.and_then(|id| {
        let slot = sim.find_object(id)?;
        let pos = *sim.object(slot)?.thing.get_position();
        Some((id, pos))
    });
    let Some(m) = sub(sim, ctx).filter(|m| m.locked == FALSE) else {
        return;
    };
    match goal {
        Some((id, pos)) => {
            m.goal_object_id = id;
            m.goal_position = pos;
        }
        None => m.goal_object_id = ObjectId::INVALID,
    }
}

/// `AIIdleState::update` of the sub machine's idle state, which never looks for
/// targets.
fn idle_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    if ai(sim, ctx).machine.then_idle_idle.inited != FALSE {
        ai(sim, ctx).machine.then_idle_idle.inited = FALSE;
        super::init_idle(sim, ctx);
    }
    let idle = &mut ai(sim, ctx).machine.then_idle_idle;
    let sleep =
        super::IDLE_COUNTDOWN_DELAY.wrapping_add(UnsignedInt::from(idle.initial_sleep_offset));
    idle.initial_sleep_offset = 0;
    StateReturnType::Sleep(sleep)
}

/// `updateStateMachine`, with `CONVERT_SLEEP_TO_CONTINUE`.
fn update_machine(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let now = sim.frame();
    let Some(made) = generation(sim, ctx) else {
        return StateReturnType::Failure;
    };
    let Some(m) = sub(sim, ctx) else {
        return StateReturnType::Failure;
    };
    let id = m.current;
    if m.sleep_till != 0 && now < m.sleep_till {
        return if id == INVALID_STATE_ID {
            StateReturnType::Failure
        } else {
            StateReturnType::Continue
        };
    }
    m.sleep_till = 0;
    if id == INVALID_STATE_ID {
        return StateReturnType::Failure;
    }
    let status = if id == state_id::IDLE {
        idle_update(sim, ctx)
    } else if is_ported_attack(sim, ctx, id) {
        attack::update(sim, ctx, Host::ThenIdle)
    } else if is_ported_pickup(sim, ctx, id) {
        pick_up_crate::update(sim, ctx, CrateHost::ThenIdle)
    } else {
        ai_seams(sim).state_update(ctx.owner_id, id)
    };
    if generation(sim, ctx) != Some(made) {
        return StateReturnType::Failure;
    }
    match finish(sim, ctx, id, status, 0) {
        StateReturnType::Sleep(_) => StateReturnType::Continue,
        status => status,
    }
}

/// A new machine, with new state objects.
fn new_machine(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let unit = ai(sim, ctx);
    unit.machine.then_idle.generation = unit.machine.then_idle.generation.wrapping_add(1);
    unit.machine.then_idle.machine = Some(SubMachine::default());
    unit.machine.then_idle_idle = super::IdleState::new(FALSE);
    unit.machine.attacks.then_idle = AttackState::default();
    unit.machine.then_idle_crate = PickUpCrate::default();
}

/// `initDefaultState`: the attack state, the first one defined.
fn init_default_state(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    if let Some(m) = sub(sim, ctx) {
        m.default_state_inited = TRUE;
    }
    internal_set_state(sim, ctx, state_id::ATTACK_OBJECT, 0)
}

/// `deleteInstance` of the machine: its current state exits.
fn delete_machine(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let Some(made) = generation(sim, ctx) else {
        return;
    };
    let id = current(sim, ctx);
    if id != INVALID_STATE_ID {
        sub_on_exit(sim, ctx, id, StateExitType::Reset);
    }
    if generation(sim, ctx) == Some(made) {
        state(sim, ctx).machine = None;
    }
}

// -----------------------------------------------------------------------------
// The three states
// -----------------------------------------------------------------------------

pub fn on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    new_machine(sim, ctx);
    if id == state_id::ATTACK_SQUAD {
        let victim = choose_victim(sim, ctx);
        set_goal_object(sim, ctx, victim);
    } else {
        let sleep = sim.rng_logic_int(0, ENEMY_SCAN_RATE);
        let now = sim.frame();
        state(sim, ctx).next_enemy_scan_time = now.wrapping_add(sleep as UnsignedInt);
    }
    init_default_state(sim, ctx)
}

pub fn on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) {
    delete_machine(sim, ctx);
    if id == state_id::HUNT {
        if let Some(o) = sim.object_mut(ctx.owner_slot) {
            o.weapon_set
                .release_weapon_lock(WeaponLockType::LockedTemporarily);
        }
    }
}

pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    if id == state_id::ATTACK_SQUAD {
        return squad_update(sim, ctx);
    }
    let now = sim.frame();
    if now >= state(sim, ctx).next_enemy_scan_time {
        let scanned = if id == state_id::HUNT {
            hunt_scan(sim, ctx)
        } else {
            area_scan(sim, ctx)
        };
        if let Some(status) = scanned {
            return status;
        }
    }
    // The idle state of the sub machine must not change the AI's machine.
    ai(sim, ctx).machine.lock();
    let status = update_machine(sim, ctx);
    ai(sim, ctx).machine.unlock();
    status
}

/// Out of ammunition and not a projectile.
fn is_spent(sim: &mut dyn SimApi, owner: ObjectSlot) -> bool {
    let now = sim.frame();
    let out = sim
        .object_mut(owner)
        .is_some_and(|o| o.weapon_set.is_out_of_ammo(now) != FALSE);
    out && sim.object_is_kind_of(owner, KindOfType::Projectile) == FALSE
}

fn pick_up_crate(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    let Some(crate_id) = ai_update::check_for_crate_to_pickup(sim, ctx) else {
        return false;
    };
    set_goal_object(sim, ctx, Some(crate_id));
    set_state(sim, ctx, state_id::PICK_UP_CRATE);
    true
}

/// Gives the machine what the scan found, and starts on it from idle.
fn attack_found(sim: &mut dyn SimApi, ctx: ModuleContext, victim: Option<ObjectId>) {
    set_goal_object(sim, ctx, victim);
    if current(sim, ctx) == state_id::IDLE && victim.is_some() {
        set_state(sim, ctx, state_id::ATTACK_OBJECT);
    }
}

/// The scan of `AIHuntState::update`; a status ends the update.
fn hunt_scan(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<StateReturnType> {
    let owner = ctx.owner_slot;
    if is_spent(sim, owner) {
        return Some(StateReturnType::Failure);
    }
    if pick_up_crate(sim, ctx) {
        return Some(StateReturnType::Continue);
    }
    let now = sim.frame();
    state(sim, ctx).next_enemy_scan_time = now.wrapping_add(ENEMY_SCAN_RATE as UnsignedInt);

    // The team has a common target only if its prototype says so.
    let common = sim.team_common_target(owner).is_some();
    let team_victim = if common {
        ai_update::current_team_target(sim, owner)
    } else {
        None
    };
    let info = ai_update::attack_info(sim, ctx);
    let victim = match team_victim {
        Some(theirs) if info.is_none() => Some(theirs),
        _ => {
            let mut found = ai_update::closest_attackable_enemy(
                sim,
                owner,
                SEARCH_RANGE,
                info.as_ref(),
                None,
            );
            // Without a set the second search would ask the same again.
            if found.is_none()
                && info.is_some()
                && sim.player_units_should_hunt(owner) != FALSE
            {
                found =
                    ai_update::closest_attackable_enemy(sim, owner, SEARCH_RANGE, None, None);
            }
            if common {
                // The team's target wins unless the new one has a higher priority.
                if let (Some(theirs), Some(info)) = (team_victim, info.as_ref()) {
                    let view: &dyn SimView = sim;
                    let ours = found.map_or(0, |slot| info.priority_of(view, slot));
                    if found.is_none() || info.priority_of(view, theirs) >= ours {
                        found = Some(theirs);
                    }
                }
                ai_update::set_team_target(sim, owner, found);
            }
            found
        }
    };
    let victim = victim.and_then(|slot| sim.object(slot)).map(|o| o.id);
    attack_found(sim, ctx, victim);
    // Everything is killed.
    (sim.player_units_should_hunt(owner) == FALSE
        && current(sim, ctx) == state_id::IDLE
        && victim.is_none())
    .then_some(StateReturnType::Success)
}

/// The scan of `AIAttackAreaState::update`.
fn area_scan(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<StateReturnType> {
    let owner = ctx.owner_slot;
    if is_spent(sim, owner) {
        return Some(StateReturnType::Failure);
    }
    let now = sim.frame();
    state(sim, ctx).next_enemy_scan_time = now.wrapping_add(ENEMY_SCAN_RATE as UnsignedInt);
    let name = ai(sim, ctx).area_to_guard.clone();
    let Some(area) = sim.terrain().trigger_area(&name).cloned() else {
        return Some(StateReturnType::Failure);
    };
    // `PartitionFilterPolygonTrigger`: the position cut to integers.
    let mut inside = |view: &dyn SimView, other: ObjectSlot| {
        view.object(other).is_some_and(|o| {
            let p = o.thing.get_position();
            area.contains_point(ICoord3D {
                x: p.x as Int,
                y: p.y as Int,
                z: 0,
            }) != FALSE
        })
    };
    let info = ai_update::attack_info(sim, ctx);
    let victim = ai_update::closest_attackable_enemy(
        sim,
        owner,
        SEARCH_RANGE,
        info.as_ref(),
        Some(&mut inside),
    );
    let victim = victim.and_then(|slot| sim.object(slot)).map(|o| o.id);
    attack_found(sim, ctx, victim);
    victim.is_none().then_some(StateReturnType::Success)
}

fn squad_update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let Some(made) = generation(sim, ctx) else {
        return StateReturnType::Failure;
    };
    let status = update_machine(sim, ctx);
    if generation(sim, ctx) != Some(made) || current(sim, ctx) != state_id::IDLE {
        return status;
    }
    if pick_up_crate(sim, ctx) {
        return StateReturnType::Continue;
    }
    let Some(victim) = choose_victim(sim, ctx) else {
        return StateReturnType::Success;
    };
    set_goal_object(sim, ctx, Some(victim));
    set_state(sim, ctx, state_id::ATTACK_OBJECT);
    StateReturnType::Continue
}

/// `AIAttackSquadState::chooseVictim`.
fn choose_victim(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<ObjectId> {
    let owner = ctx.owner_slot;
    ai(sim, ctx).machine.goal_squad.as_ref()?;
    let mood = ai_update::mood_matrix_value(sim, ctx);
    if mood & MM_CONTROLLER_AI != 0 {
        if mood & MM_MOOD_SLEEP != 0 {
            return None;
        }
        if mood & MM_MOOD_PASSIVE != 0 {
            let (source, _) = sim.object_last_damage(owner)?;
            return sim.find_object(source).map(|_| source);
        }
    }
    let mut difficulty = sim.player_difficulty_of(owner);
    if ai(sim, ctx).last_command_source == CommandSourceType::FromPlayer {
        difficulty = DIFFICULTY_HARD;
    }
    // `ScriptEngine::getChooseVictimAlwaysUsesNormal` is not wired.
    match difficulty {
        DIFFICULTY_EASY => {
            let live = live_squad(sim, ctx);
            if live.is_empty() {
                return None;
            }
            let at = sim.rng_logic_int(0, live.len() as Int - 1);
            live.get(at as usize).copied()
        }
        DIFFICULTY_NORMAL => {
            let members = ai(sim, ctx).machine.goal_squad.clone()?;
            let mine = off_map(sim, owner);
            let found = sim.closest_object_from(
                owner,
                HUGE_DIST,
                DistanceCalculationType::FromCenter2d,
                &mut |other| {
                    sim.object(other).is_some_and(|o| {
                        squad::is_on_squad(&members, o.id) && o.is_effectively_dead() == FALSE
                    }) && off_map(sim, other) == mine
                },
            );
            found.and_then(|slot| sim.object(slot)).map(|o| o.id)
        }
        DIFFICULTY_HARD => live_squad(sim, ctx).first().copied(),
        _ => None,
    }
}

fn off_map(sim: &dyn SimView, slot: ObjectSlot) -> u8 {
    sim.object(slot)
        .map_or(0, |o| o.private_status & PRIVATE_STATUS_OFF_MAP)
}

/// `getLiveObjects` of the goal squad.
fn live_squad(sim: &mut dyn SimApi, ctx: ModuleContext) -> Vec<ObjectId> {
    let Some(mut members) = ai(sim, ctx).machine.goal_squad.take() else {
        return Vec::new();
    };
    let live = squad::live_objects(&mut members, sim);
    ai(sim, ctx).machine.goal_squad = Some(members);
    live
}

/// `squadFromTeam`: the members of the team, in team list order.
pub fn squad_of_team(sim: &dyn SimApi, team: zh_common::types::TeamId) -> Squad {
    Squad {
        ids: sim
            .team_members_of(team)
            .into_iter()
            .filter_map(|slot| sim.object(slot))
            .map(|o| o.id.0 as u32)
            .collect(),
    }
}
