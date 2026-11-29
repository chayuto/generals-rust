//! `AIGroup::groupDoCommandButton` and `Object::doCommandButton`: a command
//! button a script presses on a team without a target
//! (`TEAM_USE_COMMANDBUTTON_ABILITY`).
//! Reference: `GameLogic/Object/Object.cpp`, `GameLogic/AI/AIGroup.cpp`. Packets
//! `PKT-390` and `PKT-423`.
//! Tests: `tests/golden_script_orders.rs` (stop, hack and fire weapon),
//! `tests/command_button_order.rs` (upgrade), `tests/golden_game_frames.rs`.

use crate::ai::ai_group::{member_ids, send_order, GroupId};
use crate::ai::seams::ai_seams;
use crate::arena::ObjectSlot;
use crate::modules::module::{CommandSourceType, SpecialPowerFacet};
use crate::modules::update::ai_update::{AiCommandParms, AiCommandType};
use crate::object::weapon_set::WeaponLockType;
use crate::rules::command_button::{
    CommandButtonId, GuiCommandType, COMMAND_FIRED_BY_SCRIPT, COMMAND_OPTION_NEED_OBJECT_TARGET,
};
use crate::rules::upgrade::UpgradeType;
use crate::sim::{SimApi, SimContext, SimView};
use zh_common::types::{ObjectId, FALSE};

/// `NEED_TARGET_POS`.
const NEED_TARGET_POS: u32 = 0x0000_0020;

/// `AIGroup::groupDoCommandButton` with `CMD_FROM_SCRIPT`: each member presses
/// the button. Returns one entry for each press that reached an unported call.
pub fn group_do_command_button(
    sim: &mut SimContext,
    group: GroupId,
    button: CommandButtonId,
) -> Vec<&'static str> {
    let mut unported = Vec::new();
    for member in member_ids(sim, group) {
        if let Some(slot) = sim.find_object(member) {
            unported.extend(do_command_button(sim, member, slot, button));
        }
    }
    unported
}

/// `Object::doCommandButton` with `CMD_FROM_SCRIPT`. A command it has no case
/// for does nothing.
fn do_command_button(
    sim: &mut SimContext,
    id: ObjectId,
    slot: ObjectSlot,
    button: CommandButtonId,
) -> Option<&'static str> {
    let source = CommandSourceType::FromScript;
    if sim.object(slot).is_none_or(|o| o.is_disabled() != FALSE) {
        return None;
    }
    let has_ai = sim.object(slot).is_some_and(|o| o.ai_slot.is_some());
    let b = sim.rules.command_store.button(button)?;
    let (command, options, power, weapon, shots) = (
        b.command,
        b.options,
        b.special_power_id,
        b.weapon_slot,
        b.max_shots_to_fire,
    );
    let (upgrade, object) = (b.upgrade.clone(), b.object.clone());
    match command {
        GuiCommandType::SpecialPower => {
            let power = power?;
            // A script's power skips `canUseSpecialPower`.
            if let Some(module) = sim.find_special_power_module(slot, power) {
                let options = options | COMMAND_FIRED_BY_SCRIPT;
                sim.with_special_power_module(
                    module,
                    &mut |sp: &mut dyn SpecialPowerFacet, sim, ctx| {
                        sp.do_special_power(sim, ctx, options);
                    },
                );
            }
        }
        GuiCommandType::Stop if has_ai => {
            send_order(sim, slot, AiCommandParms::new(AiCommandType::Idle, source));
        }
        GuiCommandType::SwitchWeapon => {
            sim.lock_weapon_slot(slot, weapon, WeaponLockType::LockedPermanently);
        }
        GuiCommandType::FireWeapon
            if has_ai && options & (COMMAND_OPTION_NEED_OBJECT_TARGET | NEED_TARGET_POS) == 0 =>
        {
            sim.lock_weapon_slot(slot, weapon, WeaponLockType::LockedTemporarily);
            let mut parms = AiCommandParms::new(AiCommandType::AttackPosition, source);
            if let Some(at) = sim.object(slot).map(|o| *o.thing.get_position()) {
                parms.pos = at;
                parms.int_value = shots;
                send_order(sim, slot, parms);
            }
        }
        GuiCommandType::ObjectUpgrade | GuiCommandType::PlayerUpgrade => {
            let Some((kind, key, mask)) = sim
                .rules
                .upgrade_center
                .find_upgrade(&upgrade, &mut sim.rules.name_keys)
                .map(|u| {
                    (
                        u.upgrade_type(),
                        u.upgrade_name_key(),
                        u.upgrade_mask().clone(),
                    )
                })
            else {
                return None;
            };
            if kind == UpgradeType::Object
                && (sim.object_has_upgrade(slot, &mask) != FALSE
                    || sim.affected_by_upgrade(slot, key) == FALSE)
            {
                return None;
            }
            let _ = sim.with_production(slot, |production, sim, ctx| {
                production.queue_upgrade(sim, ctx, key);
            });
        }
        GuiCommandType::UnitBuild | GuiCommandType::DozerConstruct => {
            if let Some(thing) = sim.rules.thing_factory.find_template_id(&object) {
                let _ = sim.ai_queue_create_unit(slot, thing);
            }
        }
        GuiCommandType::HackInternet if has_ai => {
            send_order(sim, slot, AiCommandParms::new(AiCommandType::HackInternet, source));
        }
        // Selling itself is not ported: only the seam hears of it.
        GuiCommandType::Sell => {
            ai_seams(sim).sell_object(id);
            return Some("Object::doCommandButton SELL");
        }
        _ => {}
    }
    None
}
