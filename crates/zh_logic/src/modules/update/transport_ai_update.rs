//! `PKT-384`: `TransportAIUpdate`: the module data, and the attack orders that
//! also reach the passengers allowed to fire.
//!
//! Packet doc: `packets/phase5/PKT-384_TransportAIUpdate.md`. Golden test:
//! `tests/ai/golden_s15_supply_gather.rs`.
//!
//! The module is an `AIUpdateInterface` with [`DerivedAi::Transport`], which
//! adds no members. `getAiFreeToExit` answers as the base does.

use std::any::Any;
use std::sync::Arc;

use crate::arena::ModuleContext;
use crate::modules::module::{BehaviorModule, CommandSourceType, ModuleData};
use crate::modules::module_data::module_data;
use crate::modules::update::ai_update::{
    self, AiCommandParms, AiCommandType, AiUpdate, AiUpdateModuleData, DerivedAi,
};
use crate::rules::disabled_types::DisabledType;
use crate::rules::kind_of::KindOfType;
use crate::sim::SimApi;
use zh_common::types::{ObjectId, FALSE};

module_data! {
    /// `AIUpdateModuleData` as `TransportAIUpdate` takes it.
    TransportAIUpdateModuleData = "TransportAIUpdate";
    part ai: AiUpdateModuleData = AiUpdateModuleData::new;
}

/// What each override does before the base's private order: a player's or a
/// script's attack is also given to every passenger, in the contain list's
/// order. A disabled portable structure is passed over.
fn order_passengers(sim: &mut dyn SimApi, ctx: ModuleContext, parms: &AiCommandParms) {
    let owner = ctx.owner_slot;
    if sim.contain_is_passenger_allowed_to_fire(owner, ObjectId::INVALID) == FALSE
        || !matches!(
            parms.source,
            CommandSourceType::FromPlayer | CommandSourceType::FromScript
        )
    {
        return;
    }
    let victim = parms.obj.and_then(|id| sim.find_object(id));
    for id in sim.contain_items(owner) {
        let Some(passenger) = sim.find_object(id) else {
            continue;
        };
        if sim.object_is_kind_of(passenger, KindOfType::PortableStructure) != FALSE
            && sim.object(passenger).is_some_and(|o| {
                [
                    DisabledType::Hacked,
                    DisabledType::Emp,
                    DisabledType::Subdued,
                    DisabledType::Paralyzed,
                ]
                .into_iter()
                .any(|t| o.is_disabled_by_type(t) != FALSE)
            })
        {
            continue;
        }
        if sim.has_ai(passenger) == FALSE {
            continue;
        }
        let (shots, source) = (parms.int_value, parms.source);
        match (parms.cmd, victim) {
            (AiCommandType::AttackObject, Some(victim)) => {
                sim.ai_attack_object(passenger, victim, shots, source);
            }
            (AiCommandType::ForceAttackObject, Some(victim)) => {
                sim.ai_force_attack_object(passenger, victim, shots, source);
            }
            (AiCommandType::AttackPosition, _) => {
                sim.ai_attack_position(passenger, &parms.pos, shots, source);
            }
            _ => {}
        }
    }
}

/// `privateAttackObject`, `privateForceAttackObject` and `privateAttackPosition`.
pub fn do_command(sim: &mut dyn SimApi, ctx: ModuleContext, parms: &AiCommandParms) {
    if matches!(
        parms.cmd,
        AiCommandType::AttackObject
            | AiCommandType::ForceAttackObject
            | AiCommandType::AttackPosition
    ) && ai_update::is_allowed_to_respond(sim, ctx, parms)
    {
        order_passengers(sim, ctx, parms);
    }
    ai_update::base_command(sim, ctx, parms);
}

pub fn create_transport_ai_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let data: &dyn Any = data.as_any();
    let typed = data
        .downcast_ref::<TransportAIUpdateModuleData>()
        .expect("TransportAIUpdate data type mismatch");
    let mut ai = AiUpdate::new(Arc::new(typed.ai.clone()));
    ai.derived = DerivedAi::Transport;
    Box::new(ai)
}
