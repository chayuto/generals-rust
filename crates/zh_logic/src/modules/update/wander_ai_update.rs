//! `PKT-386`: `WanderAIUpdate` (`WanderAIUpdate.h`, `WanderAIUpdate.cpp` in
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngine`): a unit that gives itself a
//! short random move whenever it stands still.
//!
//! The module is an `AIUpdateInterface` with [`DerivedAi::Wander`], which adds no
//! members: its `xfer` writes a version byte before the base, as the transport's
//! does. It makes a plain `AIStateMachine` (named `WanderAIUpdateMachine`; the name
//! is not part of the CRC). Checked against the generated games
//! (`tests/cpp_harness/gen_games.py compare`) and `golden_game_crc_long.rs`.

use std::any::Any;
use std::sync::Arc;

use crate::arena::ModuleContext;
use crate::modules::module::{BehaviorModule, CommandSourceType, ModuleData};
use crate::modules::module_data::module_data;
use crate::modules::update::ai_update::{
    self, AiCommandParms, AiCommandType, AiUpdate, AiUpdateModuleData, DerivedAi,
};
use crate::sim::SimApi;
use zh_common::types::{Int, Real, UpdateSleepTime, FALSE};

module_data! {
    /// `AIUpdateModuleData` as `WanderAIUpdate` takes it.
    WanderAIUpdateModuleData = "WanderAIUpdate";
    part ai: AiUpdateModuleData = AiUpdateModuleData::new;
}

/// `WanderAIUpdate::update`.
pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
    // If I'm standing still, move somewhere.
    if ai_update::ai(sim, ctx).is_idle() != FALSE {
        let Some(mut dest) = sim.object(ctx.owner_slot).map(|o| *o.thing.get_position()) else {
            return UpdateSleepTime::NONE;
        };
        // `RETAIL_COMPATIBLE_CRC` draws only forward offsets.
        let (low, high): (Int, Int) = if cfg!(feature = "retail-crc") {
            (5, 50)
        } else {
            (-50, 50)
        };
        dest.x += sim.rng_logic_int(low, high) as Real;
        dest.y += sim.rng_logic_int(low, high) as Real;
        let mut parms =
            AiCommandParms::new(AiCommandType::MoveToPosition, CommandSourceType::FromAi);
        parms.pos = dest;
        ai_update::execute_command(sim, ctx, &parms);
    }
    // `AIUpdateInterface::update`; its result is dropped and the module never sleeps.
    let _ = ai_update::update(sim, ctx);
    UpdateSleepTime::NONE
}

pub fn create_wander_ai_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let data: &dyn Any = data.as_any();
    let typed = data
        .downcast_ref::<WanderAIUpdateModuleData>()
        .expect("WanderAIUpdate data type mismatch");
    let mut ai = AiUpdate::new(Arc::new(typed.ai.clone()));
    ai.derived = DerivedAi::Wander;
    Box::new(ai)
}
