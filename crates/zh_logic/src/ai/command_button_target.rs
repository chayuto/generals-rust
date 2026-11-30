//! What a script asks before it presses a command button on something it chose:
//! `CommandButton::isValidToUseOn`, `AIGroup::getCommandButtonSourceObject` and
//! `Object::doCommandButtonUsingWaypoints`.
//! Reference: `GameClient/GUI/ControlBar/ControlBar.cpp`, `GameLogic/AI/AIGroup.cpp`,
//! `GameLogic/Object/Object.cpp`, `Common/RTS/ActionManager.cpp`.
//! Test: `tests/golden_script_named_orders.rs`.

use crate::ai::ai_group::{member_ids, special_power_source, GroupId};
use crate::arena::ObjectSlot;
use crate::modules::module::{CommandSourceType, SpecialPowerFacet};
use crate::player::action_manager::can_do_special_power_at_object;
use crate::rules::command_button::{
    CommandButtonId, GuiCommandType, COMMAND_FIRED_BY_SCRIPT, COMMAND_OPTION_NEED_OBJECT_TARGET,
    MAX_COMMANDS_PER_SET,
};
use crate::rules::special_power_types::SpecialPowerType;
use crate::sim::{SimApi, SimContext, SimView};
use zh_common::types::{UnsignedInt, FALSE};

/// `NEED_TARGET_POS`.
const NEED_TARGET_POS: u32 = 0x0000_0020;
/// `CAN_USE_WAYPOINTS`.
const CAN_USE_WAYPOINTS: u32 = 0x0040_0000;

/// `canDoSpecialPower` without the source requirements.
fn can_do_special_power(sim: &SimContext, source: ObjectSlot, power: UnsignedInt) -> bool {
    use SpecialPowerType as P;
    if sim.find_special_power_module(source, power).is_none() {
        return false;
    }
    sim.rules
        .special_power_store
        .find_special_power_template_by_id(power)
        .is_some_and(|t| {
            matches!(
                t.special_power_type(),
                P::RemoteCharges
                    | P::CiaIntelligence
                    | P::CommunicationsDownload
                    | P::DetonateDirtyNuke
                    | P::ChangeBattlePlans
                    | P::LaunchBaikonurRocket
            )
        })
}

/// `CommandButton::isValidToUseOn` for a script, with no target location. The
/// error names the call that has no port.
pub fn is_valid_to_use_on(
    sim: &mut SimContext,
    source: ObjectSlot,
    target: Option<ObjectSlot>,
    button: CommandButtonId,
) -> Result<bool, &'static str> {
    let Some(b) = sim.rules.command_store.button(button) else {
        return Ok(false);
    };
    let (options, power) = (b.options, b.special_power_id);
    // `m_upgradeTemplate` is set for the buttons that name an upgrade (the name
    // is looked up when the button is read, so an unknown one is a null template).
    if !b.upgrade.is_empty() {
        let key = sim.rules.name_keys.lookup_key(&b.upgrade);
        if let Some(key) = key.filter(|&k| sim.rules.upgrade_center.find_upgrade_by_key(k).is_some())
        {
            // No production interface means the button cannot be used. Any entry
            // in the queue refuses it (`getProductionUpgrade()` shares a union
            // with the unit an entry makes).
            let Some(queue) = sim.production_module(source) else {
                return Ok(false);
            };
            if queue.any_entry_has_production_upgrade() != FALSE {
                return Ok(false);
            }
            let has = sim
                .rules
                .upgrade_center
                .find_upgrade_by_key(key)
                .zip(sim.object(source))
                .is_some_and(|(template, o)| {
                    o.upgrades_completed.test_for_all(template.upgrade_mask()) != FALSE
                });
            return Ok(sim.affected_by_upgrade(source, key) != FALSE && !has);
        }
    }
    if options & COMMAND_OPTION_NEED_OBJECT_TARGET != 0 {
        let Some(target) = target else {
            return Ok(false);
        };
        let Some((power, kind)) = power.and_then(|id| {
            sim.rules
                .special_power_store
                .find_special_power_template_by_id(id)
                .map(|t| (id, t.special_power_type()))
        }) else {
            return Ok(false);
        };
        return Ok(can_do_special_power_at_object(
            sim,
            source,
            target,
            CommandSourceType::FromScript,
            power,
            kind,
            false,
        ));
    }
    if options & NEED_TARGET_POS != 0 {
        if target.is_none() || power.is_none() {
            return Ok(false);
        }
        return Err("ActionManager::canDoSpecialPowerAtLocation");
    }
    Ok(power.is_some_and(|power| can_do_special_power(sim, source, power)))
}

/// The member of the group a script asks about the button:
/// `getSpecialPowerSourceObject` for a button with a power, else
/// `getCommandButtonSourceObject` for the button's command.
pub fn button_source(
    sim: &SimContext,
    group: GroupId,
    button: CommandButtonId,
) -> Option<ObjectSlot> {
    let b = sim.rules.command_store.button(button)?;
    match b.special_power_id {
        Some(power) => special_power_source(sim, group, power).and_then(|id| sim.find_object(id)),
        None => command_source(sim, group, b.command),
    }
}

fn command_source(sim: &SimContext, group: GroupId, command: GuiCommandType) -> Option<ObjectSlot> {
    member_ids(sim, group)
        .into_iter()
        .filter_map(|id| sim.find_object(id))
        .find(|&slot| {
            let set = sim.object_command_set_string(slot);
            sim.rules.command_store.find_command_set(&set).is_some()
                && (0..MAX_COMMANDS_PER_SET).any(|index| {
                    sim.command_set_button(&set, index)
                        .and_then(|id| sim.rules.command_store.button(id))
                        .is_some_and(|b| b.command == command)
                })
        })
}

/// `Object::doCommandButtonUsingWaypoints` with `CMD_FROM_SCRIPT`. Only a special
/// power takes a path; the power module is not handed the waypoint.
pub fn do_command_button_using_waypoints(
    sim: &mut SimContext,
    slot: ObjectSlot,
    button: CommandButtonId,
) {
    if sim.object(slot).is_none_or(|o| o.is_disabled() != FALSE) {
        return;
    }
    let Some((command, options, power)) = sim
        .rules
        .command_store
        .button(button)
        .map(|b| (b.command, b.options, b.special_power_id))
    else {
        return;
    };
    if options & CAN_USE_WAYPOINTS == 0 || command != GuiCommandType::SpecialPower {
        return;
    }
    if let Some(module) = power.and_then(|p| sim.find_special_power_module(slot, p)) {
        let options = options | COMMAND_FIRED_BY_SCRIPT;
        sim.with_special_power_module(module, &mut |sp: &mut dyn SpecialPowerFacet, sim, ctx| {
            sp.do_special_power_using_waypoints(sim, ctx, &[], options);
        });
    }
}
