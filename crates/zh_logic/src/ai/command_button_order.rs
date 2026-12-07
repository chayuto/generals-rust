//! `AIGroup::groupDoCommandButton` and `Object::doCommandButton`, with their
//! `...AtObject` and `...AtPosition` forms: a command
//! button a script presses on a unit or a team
//! (`..._USE_COMMANDBUTTON_ABILITY...`).
//! Reference: `GameLogic/Object/Object.cpp`, `GameLogic/AI/AIGroup.cpp`. Packets
//! `PKT-390` and `PKT-423`.
//! Tests: `tests/scripts/golden_script_named_orders.rs` (at an object or a position),
//! `tests/scripts/golden_script_orders.rs` (stop, hack and fire weapon),
//! `tests/ai/command_button_order.rs` (upgrade), `tests/golden_game_frames.rs`.

use crate::ai::ai_group::{member_ids, send_order, GroupId};
use crate::ai::seams::ai_seams;
use crate::arena::ObjectSlot;
use crate::modules::module::{CommandSourceType, SpecialPowerFacet};
use crate::modules::update::ai_update::{AiCommandParms, AiCommandType};
use crate::object::ocl_runtime::INVALID_ANGLE;
use crate::object::weapon_set::WeaponLockType;
use crate::rules::command_button::{
    CommandButtonId, GuiCommandType, COMMAND_FIRED_BY_SCRIPT, COMMAND_OPTION_NEED_OBJECT_TARGET,
};
use crate::rules::upgrade::UpgradeType;
use crate::sim::SimContext;
use zh_common::math::Coord3D;
use zh_common::types::{ObjectId, Relationship, FALSE};
use crate::sim::prelude::*;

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
pub fn do_command_button(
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
        GuiCommandType::Sell => {
            ai_seams(sim).sell_object(id);
            crate::player::build_assistant::sell_object(sim, id);
        }
        _ => {}
    }
    None
}

/// What a script's command button is pressed on, when it is pressed on something.
#[derive(Clone, Copy, Debug)]
pub enum ButtonAim {
    Object(ObjectId),
    Position(Coord3D),
}

/// `NEED_TARGET_ENEMY_OBJECT`, `..._NEUTRAL_OBJECT`, `..._ALLY_OBJECT` and
/// `ATTACK_OBJECTS_POSITION`.
const TARGET_ENEMY: u32 = 0x0000_0001;
const TARGET_NEUTRAL: u32 = 0x0000_0002;
const TARGET_ALLY: u32 = 0x0000_0004;
const ATTACK_OBJECTS_POSITION: u32 = 0x0000_1000;

/// `AIGroup::groupDoCommandButtonAtObject` and `...AtPosition`. Returns as
/// [`group_do_command_button`] does.
pub fn group_do_command_button_at(
    sim: &mut SimContext,
    group: GroupId,
    button: CommandButtonId,
    aim: ButtonAim,
) -> Vec<&'static str> {
    let mut unported = Vec::new();
    for member in member_ids(sim, group) {
        if let Some(slot) = sim.find_object(member) {
            unported.extend(do_command_button_at(sim, slot, button, aim));
        }
    }
    unported
}

/// `Object::doCommandButtonAtObject` and `doCommandButtonAtPosition` with
/// `CMD_FROM_SCRIPT`, which skips `canUseSpecialPower`.
pub fn do_command_button_at(
    sim: &mut SimContext,
    slot: ObjectSlot,
    button: CommandButtonId,
    aim: ButtonAim,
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
    let object = b.object.clone();
    let mut parms = AiCommandParms::new(AiCommandType::Idle, source);
    match (command, aim) {
        (GuiCommandType::SpecialPower, _) => {
            if let Some(module) = sim.find_special_power_module(slot, power?) {
                let options = options | COMMAND_FIRED_BY_SCRIPT;
                let target = match aim {
                    ButtonAim::Object(id) => Some(sim.find_object(id)?),
                    ButtonAim::Position(_) => None,
                };
                sim.with_special_power_module(
                    module,
                    &mut |sp: &mut dyn SpecialPowerFacet, sim, ctx| match (aim, target) {
                        (ButtonAim::Position(at), _) => {
                            sp.do_special_power_at_location(sim, ctx, &at, INVALID_ANGLE, options);
                        }
                        (_, Some(target)) => {
                            sp.do_special_power_at_object(sim, ctx, target, options);
                        }
                        _ => {}
                    },
                );
            }
            return None;
        }
        (GuiCommandType::Stop, _) => {}
        (GuiCommandType::CombatDrop, ButtonAim::Object(id)) => {
            let target = sim.find_object(id)?;
            parms.cmd = AiCommandType::CombatDrop;
            parms.obj = Some(id);
            parms.pos = *sim.object(target)?.thing.get_position();
        }
        (
            GuiCommandType::HijackVehicle
            | GuiCommandType::ConvertToCarBomb
            | GuiCommandType::SabotageBuilding,
            ButtonAim::Object(id),
        ) => {
            parms.cmd = AiCommandType::Enter;
            parms.obj = Some(id);
        }
        (GuiCommandType::FireWeapon, ButtonAim::Object(id)) => {
            if !has_ai || options & COMMAND_OPTION_NEED_OBJECT_TARGET == 0 {
                return None;
            }
            // `CommandButton::isValidObjectTarget`: by relationship only.
            let target = sim.find_object(id)?;
            let wanted = match sim.player_relationship(slot, target) {
                Relationship::Enemies => TARGET_ENEMY,
                Relationship::Neutral => TARGET_NEUTRAL,
                Relationship::Allies => TARGET_ALLY,
            };
            if options & wanted == 0 {
                return None;
            }
            sim.lock_weapon_slot(slot, weapon, WeaponLockType::LockedTemporarily);
            if options & ATTACK_OBJECTS_POSITION != 0 {
                parms.cmd = AiCommandType::AttackPosition;
                parms.pos = *sim.object(target)?.thing.get_position();
            } else {
                parms.cmd = AiCommandType::AttackObject;
                parms.obj = Some(id);
            }
            parms.int_value = shots;
        }
        (GuiCommandType::FireWeapon, ButtonAim::Position(at)) => {
            if !has_ai || options & NEED_TARGET_POS == 0 {
                return None;
            }
            sim.lock_weapon_slot(slot, weapon, WeaponLockType::LockedTemporarily);
            parms.cmd = AiCommandType::AttackPosition;
            parms.pos = at;
            parms.int_value = shots;
        }
        (GuiCommandType::AttackMove, ButtonAim::Position(at)) => {
            parms.cmd = AiCommandType::AttackMoveToPosition;
            parms.pos = at;
            parms.int_value = shots;
        }
        (GuiCommandType::DozerConstruct, ButtonAim::Position(at)) => {
            // `BuildAssistant::buildObjectNow( this, thing, pos, 0, controlling player )`.
            let what = sim.rules.thing_factory.find_template_id(&object)?;
            let mut unported = std::collections::BTreeMap::new();
            crate::player::build_assistant::build_object_with_dozer(
                sim,
                &mut unported,
                slot,
                what,
                &at,
                0.0,
            );
            return unported.keys().next().copied();
        }
        _ => return None,
    }
    send_order(sim, slot, parms);
    None
}
