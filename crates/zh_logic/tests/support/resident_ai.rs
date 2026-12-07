//! The shared shape of a test's AI stand-in. Every production AI module is resident:
//! `AiUpdate` takes every order and call through
//! [`BehaviorModule::ai_call_entry`](zh_logic::modules::module::BehaviorModule::ai_call_entry),
//! never through facet methods. A stand-in does the same: it implements [`TestAi`]
//! and its `BehaviorModule` impl returns `Some(resident_ai::entry::<Self>)` from
//! `ai_call_entry` (and `Some(self)` from `as_any_mut` when it reads itself back
//! with [`me`]).
//!
//! A resident module gets `onObjectCreated` as [`AiCall::ObjectCreated`], not
//! through `BehaviorModule::on_object_created`.
//!
//! A grouped test binary declares it once in its `main.rs`
//! (`#[path = "../support/resident_ai.rs"] mod resident_ai;`) and a suite reaches it with
//! `use crate::resident_ai;`.

#![allow(dead_code)]

use std::any::Any;
use zh_common::types::{Int, FALSE};
use zh_logic::arena::{ModuleContext, ObjectSlot};
use zh_logic::modules::module::CommandSourceType;
use zh_logic::modules::update::ai_update::{AiCall, AiCommandParms};
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::sim::{SimApi, SimContext};

/// `AI_IDLE_COUNTDOWN_DELAY`: the range of the draw `AIIdleState::onEnter` makes.
const AI_IDLE_COUNTDOWN_DELAY: Int = 60;

/// What a stand-in does with the calls its owner's AI gets. Each defaults to nothing.
pub trait TestAi: Any {
    /// `onObjectCreated`.
    fn object_created(_sim: &mut dyn SimApi, _ctx: ModuleContext) {}
    /// `aiDoCommand`: every order.
    fn command(_sim: &mut dyn SimApi, _ctx: ModuleContext, _parms: &AiCommandParms) {}
    /// Every other call.
    fn call(_sim: &mut dyn SimApi, _ctx: ModuleContext, _call: &AiCall) {}
}

/// The command entry of a stand-in.
pub fn entry<T: TestAi>(sim: &mut dyn SimApi, ctx: ModuleContext, call: &AiCall) {
    match call {
        AiCall::ObjectCreated => T::object_created(sim, ctx),
        AiCall::Command(parms) => T::command(sim, ctx, parms),
        other => T::call(sim, ctx, other),
    }
}

/// The stand-in itself, which stays in the arena while its entry runs.
pub fn me<T: Any>(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut T {
    sim.resident_state_mut(ctx.mod_slot)
        .and_then(|a| a.downcast_mut::<T>())
        .expect("a resident stand-in returns itself from as_any_mut")
}

/// Delivers `call` to `owner`'s AI, as `SimContext::call_ai` does: through the
/// command entry of a resident module (a stand-in or `AiUpdate`). `false` for an
/// object without one.
pub fn call(sim: &mut SimContext, owner: ObjectSlot, call: &AiCall) -> bool {
    let Some(ms) = sim.world.objects.get(owner).and_then(|o| o.ai_slot) else {
        return false;
    };
    let Some(entry) = sim
        .world
        .modules
        .payload(ms)
        .and_then(|m| m.ai_call_entry())
    else {
        return false;
    };
    let ctx = sim.world.modules.meta(ms).context(ms);
    entry(sim, ctx, call);
    true
}

/// `friend_setGoalObject`, which the reference harnesses call to give an AI a goal
/// object without an order. Nothing for an object without an AI.
pub fn set_goal_object(sim: &mut SimContext, owner: ObjectSlot, goal: Option<ObjectSlot>) {
    let goal = goal.and_then(|g| sim.world.objects.id_of(g));
    let _ = call(sim, owner, &AiCall::SetGoalObject(goal));
}

/// The stand-in of `owner`'s AI, if it has one of type `T`.
pub fn stand_in_mut<T: Any>(sim: &mut dyn SimApi, owner: ObjectSlot) -> Option<&mut T> {
    let ms = sim.object(owner)?.ai_slot?;
    sim.resident_state_mut(ms)?.downcast_mut::<T>()
}

/// The id `parms.obj` names, `0` for none.
pub fn obj_id(parms: &AiCommandParms) -> i32 {
    parms.obj.map_or(0, |o| o.0)
}

/// `AIUpdateInterface::privateIdle` of a stand-in whose owner has the AI state
/// machine (`SimApi::ai_init_state_machine`): `AI_IDLE` is entered again (one logic
/// draw), then everything the owner contains is idled. `isAllowedToRespondToAiCommands`
/// drops the command to the dead and to projectiles first.
pub fn private_idle(sim: &mut dyn SimApi, ctx: ModuleContext, cmd_source: CommandSourceType) {
    let owner = ctx.owner_slot;
    let ready = sim
        .object(owner)
        .is_some_and(|o| o.ai_state_machine_ready != FALSE && o.is_effectively_dead() == FALSE)
        && sim.object_is_kind_of(owner, KindOfType::Projectile) == FALSE;
    if !ready {
        return;
    }
    let _ = sim.rng_logic_int(0, AI_IDLE_COUNTDOWN_DELAY);
    for id in sim.contain_items(owner) {
        if let Some(rider) = sim.find_object(id) {
            sim.ai_idle(rider, cmd_source);
        }
    }
}
