//! `Object::doCommandButton` and `AIGroup::groupDoCommandButton`: a command
//! button pressed for an object without a target (`TEAM_USE_COMMANDBUTTON_ABILITY`).
//! From `Object.cpp` and `AIGroup.cpp`. Test: `command_button_order.rs`.

use crate::ai::ai_group::{member_ids, send_order, GroupId};
use crate::arena::ObjectSlot;
use crate::modules::module::CommandSourceType;
use crate::modules::update::ai_update::{AiCommandParms, AiCommandType};
use crate::rules::command_set::CommandButtonType;
use crate::sim::{SimContext, SimView};

/// `Object::doCommandButton` for the named button. Returns the command word of a
/// button whose command is not ported.
pub fn object_do_command_button(
    sim: &mut SimContext,
    slot: ObjectSlot,
    name: &str,
    source: CommandSourceType,
) -> Option<&'static str> {
    if sim.object(slot).is_none_or(|o| o.is_disabled() != 0) {
        return None;
    }
    let (word, button) = sim.rules.command_sets.button(name)?;
    let (word, button) = (word.to_ascii_uppercase(), button.clone());
    match word.as_str() {
        "OBJECT_UPGRADE" | "PLAYER_UPGRADE" => {
            let rules = &mut sim.rules;
            // `queueUpgrade` makes the object upgrade checks of this case again.
            let key = rules
                .upgrade_center
                .find_upgrade(&button.upgrade, &mut rules.name_keys)
                .map(|u| u.upgrade_name_key());
            if let Some(key) = key {
                let _ = sim.with_production(slot, |production, sim, ctx| {
                    production.queue_upgrade(sim, ctx, key)
                });
            }
            None
        }
        "STOP" => {
            if sim.object(slot).is_some_and(|o| o.ai_slot.is_some()) {
                send_order(sim, slot, AiCommandParms::new(AiCommandType::Idle, source));
            }
            None
        }
        _ if matches!(
            button.command,
            CommandButtonType::UnitBuild | CommandButtonType::DozerConstruct
        ) =>
        {
            let template = sim.rules.thing_factory.find_template_id(&button.object);
            if let Some(template) = template {
                let _ = sim.with_production(slot, |production, sim, ctx| {
                    let id = production.request_unique_unit_id();
                    production.queue_create_unit(sim, ctx, template, id)
                });
            }
            None
        }
        "SPECIAL_POWER" => Some("Object::doCommandButton SPECIAL_POWER"),
        "SWITCH_WEAPON" => Some("Object::doCommandButton SWITCH_WEAPON"),
        "FIRE_WEAPON" => Some("Object::doCommandButton FIRE_WEAPON"),
        "HACK_INTERNET" => Some("Object::doCommandButton HACK_INTERNET"),
        "SELL" => Some("Object::doCommandButton SELL"),
        // The reference does nothing for the other commands.
        _ => None,
    }
}

/// `AIGroup::groupDoCommandButton`.
pub fn group_do_command_button(
    sim: &mut SimContext,
    group: GroupId,
    name: &str,
    source: CommandSourceType,
) -> Vec<&'static str> {
    let mut unported = Vec::new();
    for member in member_ids(sim, group) {
        if let Some(slot) = sim.find_object(member) {
            unported.extend(object_do_command_button(sim, slot, name, source));
        }
    }
    unported
}
