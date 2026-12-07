//! `PKT-429`: `AIPickUpCrateState`, and what `AIGuardPickUpCrateState`
//! (`PKT-424`) takes from it. It is a state of the attack-move sub machine
//! ([`movement`]), of the machine of the hunt, attack-area and attack-team
//! states ([`crate::ai::ai_states::hunt`]) and of the guard machine
//! ([`ai_guard`]). Packet doc: `packets/phase6/PKT-429_AIStates.md`. Golden
//! test: `tests/pathfind/golden_s10_movement_states.rs`.

use crate::ai::ai_guard;
use crate::ai::ai_tn_guard;
use crate::ai::ai_guard_retaliate;
use crate::ai::ai_states::movement::{self, InternalMove};
use crate::arena::ModuleContext;
use crate::modules::update::ai_update::ai;
use crate::sim::SimApi;
use zh_common::core::state_machine::{StateExitType, StateId, StateReturnType};
use zh_common::types::{Int, ObjectId, XferVersion};
use zh_common::xfer::{Xfer, XferError};

/// The state object's members.
#[derive(Debug, Clone, Copy, Default)]
pub struct PickUpCrate {
    pub base: InternalMove,
    pub delay_counter: Int,
}

impl PickUpCrate {
    /// `AIPickUpCrateState::xfer`. The goal position is written twice.
    pub(crate) fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        self.base.xfer(xfer)?;
        xfer.xfer_int(&mut self.delay_counter)?;
        xfer.xfer_coord3d(&mut self.base.goal_position)
    }
}

/// The machine whose state object this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrateHost {
    AttackMove,
    ThenIdle,
    Guard,
    TunnelGuard,
    Retaliate,
}

/// The movement key of a pickup state, clear of the keys of the other hosts of
/// `AIInternalMoveToState`.
const MOVE_KEY: StateId = 0x0800_0000;

fn move_key(host: CrateHost) -> StateId {
    MOVE_KEY | host as StateId
}

pub(crate) fn split_move_key(key: StateId) -> Option<CrateHost> {
    (key & MOVE_KEY != 0).then(|| match key & 0x7 {
        0 => CrateHost::AttackMove,
        1 => CrateHost::ThenIdle,
        2 => CrateHost::Guard,
        3 => CrateHost::TunnelGuard,
        _ => CrateHost::Retaliate,
    })
}

pub(crate) fn state(sim: &mut dyn SimApi, ctx: ModuleContext, host: CrateHost) -> &mut PickUpCrate {
    let machine = &mut ai(sim, ctx).machine;
    match host {
        CrateHost::AttackMove => &mut machine.moves.attack_move.crate_state,
        CrateHost::ThenIdle => &mut machine.then_idle_crate,
        CrateHost::Guard => ai_guard::crate_state(&mut machine.guard),
        CrateHost::TunnelGuard => ai_tn_guard::crate_state(&mut machine.tn_guard),
        CrateHost::Retaliate => ai_guard_retaliate::crate_state(&mut machine.guard_retaliate),
    }
}

/// `AIPickUpCrateState::onEnter`. `goal` is the goal object of the host machine.
/// The move itself starts three updates later.
pub(crate) fn on_enter(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    host: CrateHost,
    goal: ObjectId,
) -> StateReturnType {
    let Some(slot) = sim.find_object(goal) else {
        return StateReturnType::Failure;
    };
    movement::set_adjusts_destination(sim, ctx, move_key(host), true);
    let position = movement::position(sim, slot);
    let state = state(sim, ctx, host);
    state.base.goal_position = position;
    state.delay_counter = 3;
    StateReturnType::Continue
}

/// `AIPickUpCrateState::update`.
pub(crate) fn update(sim: &mut dyn SimApi, ctx: ModuleContext, host: CrateHost) -> StateReturnType {
    let counting = state(sim, ctx, host);
    if counting.delay_counter != 0 {
        counting.delay_counter -= 1;
        if counting.delay_counter == 0 {
            return movement::internal_on_enter(sim, ctx, move_key(host));
        }
        return StateReturnType::Continue;
    }
    movement::internal_update(sim, ctx, move_key(host))
}

/// `AIPickUpCrateState::onExit`. The guard's state overrides it with nothing,
/// so a guard does not end its move here.
pub(crate) fn on_exit(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    host: CrateHost,
    _status: StateExitType,
) {
    if !matches!(host, CrateHost::Guard | CrateHost::TunnelGuard | CrateHost::Retaliate) {
        movement::internal_on_exit(sim, ctx, move_key(host));
    }
}
