//! `GUICommandTranslator` and the order builders of `CommandTranslator`'s GUI-command path
//! (`issueSpecialPowerCommand`, `issueFireWeaponCommand`, `issueCombatDropCommand`).
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/MessageStream/
//! GUICommandTranslator.cpp` (`translateGameMessage` and the `do*Command` helpers) and
//! `CommandXlat.cpp` (the three `issue*Command` functions).
//!
//! With a `CommandButton` waiting for a target (`InGameUI::getGUICommand`), a left click that is
//! not a context command becomes the button's order: fire a weapon, guard (a position or an
//! object), attack move, set a rally point, evacuate to a spot, place a beacon. The click then
//! ends the mode. A context command (`CONTEXTMODE_COMMAND`, special powers) is left to
//! `CommandTranslator::handleGuiCommand`, which asks the host to validate and to build the order;
//! the order builders here give the host the messages.
//!
//! The button's data (command, options, weapon slot, shots, special power) comes through
//! [`SelectionHost::ui_gui_command`] and [`CommandHost::gui_weapon`] and
//! [`CommandHost::gui_special_power`]. No packet. Unit tests follow the C++ text; not compared
//! with the reference by running it.

use zh_common::math::{Coord3D, ICoord2D};
use zh_common::types::{DrawableId, Int, ObjectId, Relationship, UnsignedInt};
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageDisposition, GameMessageType};
use zh_logic::rules::command_button::{
    GuiCommandType, COMMAND_OPTION_NEED_OBJECT_TARGET, CONTEXTMODE_COMMAND,
};

use crate::command_xlat::{CommandEvaluateType, IssuedOrder};
use crate::select_xlat::{
    GuiCommandView, OPTION_ALLOW_MINE_TARGET, OPTION_ALLOW_SHRUBBERY_TARGET, PICK_TYPE_MINES,
    PICK_TYPE_SELECTABLE, PICK_TYPE_SHRUBBERY,
};
use crate::xlat::{ClientTranslator, XlatCtx};

/// `NEED_TARGET_POS`.
pub const NEED_TARGET_POS: UnsignedInt = 1 << 5;
/// `ATTACK_OBJECTS_POSITION`.
pub const ATTACK_OBJECTS_POSITION: UnsignedInt = 1 << 12;
/// `INVALID_ANGLE` of `GameType.h`.
pub const INVALID_ANGLE: f32 = -100.0;

/// `GuardMode`.
const GUARDMODE_NORMAL: Int = 0;
const GUARDMODE_GUARD_WITHOUT_PURSUIT: Int = 1;
const GUARDMODE_GUARD_FLYING_UNITS_ONLY: Int = 2;

fn append_with(ctx: &mut XlatCtx<'_>, t: GameMessageType, f: impl FnOnce(&mut GameMessage)) {
    let id = ctx.append_message(t);
    if let Some(m) = ctx.list.get_message_mut(id) {
        f(m);
    }
}

/// `CommandButton::isValidRelationshipTarget`.
pub fn is_valid_relationship_target(options: UnsignedInt, r: Relationship) -> bool {
    let mask = match r {
        Relationship::Enemies => 1,
        Relationship::Neutral => 2,
        Relationship::Allies => 4,
    };
    options & mask != 0
}

/// `validUnderCursor`: the object under the mouse if the button can be used on it.
fn valid_under_cursor(
    ctx: &XlatCtx<'_>,
    mouse: ICoord2D,
    command: GuiCommandView,
    pick: UnsignedInt,
) -> Option<ObjectId> {
    let id = ctx.host.view_pick_drawable(mouse, false, pick)?;
    let o = ctx.host.drawable(id)?.object?;
    is_valid_relationship_target(command.options, o.relationship).then_some(o.id)
}

/// `doFireWeaponCommand`.
fn do_fire_weapon(ctx: &mut XlatCtx<'_>, command: GuiCommandView, mouse: ICoord2D) {
    use GameMessageType as T;
    let (slot, shots) = ctx.host.gui_weapon();
    if command.options & NEED_TARGET_POS != 0 {
        let Some(world) = ctx.host.view_screen_to_terrain(mouse) else {
            return;
        };
        let target = valid_under_cursor(ctx, mouse, command, PICK_TYPE_SELECTABLE);
        append_with(ctx, T::MsgDoWeaponAtLocation, |m| {
            m.append_integer_argument(slot);
            m.append_location_argument(world);
            m.append_integer_argument(shots);
            m.append_object_id_argument(target.unwrap_or(ObjectId::INVALID));
        });
    } else if command.options & COMMAND_OPTION_NEED_OBJECT_TARGET != 0 {
        let mut pick = PICK_TYPE_SELECTABLE;
        if command.options & OPTION_ALLOW_SHRUBBERY_TARGET != 0 {
            pick |= PICK_TYPE_SHRUBBERY;
        }
        if command.options & OPTION_ALLOW_MINE_TARGET != 0 {
            pick |= PICK_TYPE_MINES;
        }
        if let Some(target) = valid_under_cursor(ctx, mouse, command, pick) {
            append_with(ctx, T::MsgDoWeaponAtObject, |m| {
                m.append_integer_argument(slot);
                m.append_object_id_argument(target);
                m.append_integer_argument(shots);
            });
        }
    } else {
        append_with(ctx, T::MsgDoWeapon, |m| {
            m.append_integer_argument(slot);
            m.append_integer_argument(shots);
        });
    }
}

/// `doGuardCommand`.
fn do_guard(ctx: &mut XlatCtx<'_>, command: GuiCommandView, mode: Int, mouse: ICoord2D) {
    use GameMessageType as T;
    if ctx.host.ui_select_count() == 0 {
        return;
    }
    if command.options & COMMAND_OPTION_NEED_OBJECT_TARGET != 0 {
        if let Some(target) = valid_under_cursor(ctx, mouse, command, PICK_TYPE_SELECTABLE) {
            append_with(ctx, T::MsgDoGuardObject, |m| {
                m.append_object_id_argument(target);
                m.append_integer_argument(mode);
            });
            ctx.host.voice_response(T::MsgDoGuardObject);
            return;
        }
    }
    let world = if command.options & NEED_TARGET_POS != 0 {
        match ctx.host.view_screen_to_terrain(mouse) {
            Some(w) => w,
            None => return,
        }
    } else {
        let Some(first) = ctx.host.ui_first_selected_drawable() else {
            return;
        };
        ctx.host.command_object_position(ObjectId(first.0))
    };
    append_with(ctx, T::MsgDoGuardPosition, |m| {
        m.append_location_argument(world);
        m.append_integer_argument(mode);
    });
    ctx.host.voice_response(T::MsgDoGuardPosition);
}

/// `GUICommandTranslator`.
#[derive(Debug, Default)]
pub struct GuiCommandTranslator;

impl ClientTranslator for GuiCommandTranslator {
    fn translate_game_message(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        use GameMessageDisposition::*;
        use GameMessageType as T;
        // Only clicks with a pending GUI command are this translator's.
        let Some(command) = ctx.host.ui_gui_command() else {
            return KeepMessage;
        };
        let mut disp = KeepMessage;
        match msg.message_type() {
            // The press must not start a selection box inside the mode.
            T::MsgRawMouseLeftButtonDown => disp = DestroyMessage,
            T::MsgMouseLeftDoubleClick | T::MsgMouseLeftClick => {
                if command.options & CONTEXTMODE_COMMAND == 0 {
                    let mouse = msg.get_argument(0).pixel_region.hi;
                    match command.command {
                        GuiCommandType::FireWeapon => do_fire_weapon(ctx, command, mouse),
                        GuiCommandType::Evacuate => {
                            if command.options & NEED_TARGET_POS != 0 {
                                if let Some(world) = ctx.host.view_screen_to_terrain(mouse) {
                                    append_with(ctx, T::MsgEvacuate, |m| {
                                        m.append_location_argument(world)
                                    });
                                    ctx.host.voice_response(T::MsgEvacuate);
                                }
                            }
                        }
                        GuiCommandType::Guard => do_guard(ctx, command, GUARDMODE_NORMAL, mouse),
                        GuiCommandType::GuardWithoutPursuit => {
                            do_guard(ctx, command, GUARDMODE_GUARD_WITHOUT_PURSUIT, mouse)
                        }
                        GuiCommandType::GuardFlyingUnitsOnly => {
                            do_guard(ctx, command, GUARDMODE_GUARD_FLYING_UNITS_ONLY, mouse)
                        }
                        // Special powers are context commands now: `CommandTranslator` has them.
                        GuiCommandType::SpecialPower | GuiCommandType::SpecialPowerFromShortcut => {
                            return KeepMessage
                        }
                        GuiCommandType::AttackMove => {
                            if let (Some(_), Some(world)) = (
                                ctx.host.ui_first_selected_drawable(),
                                ctx.host.view_screen_to_terrain(mouse),
                            ) {
                                append_with(ctx, T::MsgDoAttackmoveto, |m| {
                                    m.append_location_argument(world)
                                });
                                ctx.host.voice_response(T::MsgDoAttackmoveto);
                            }
                        }
                        GuiCommandType::SetRallyPoint => {
                            if let (Some(first), Some(world)) = (
                                ctx.host.ui_first_selected_drawable(),
                                ctx.host.view_screen_to_terrain(mouse),
                            ) {
                                append_with(ctx, T::MsgSetRallyPoint, |m| {
                                    m.append_object_id_argument(ObjectId(first.0));
                                    m.append_location_argument(world);
                                });
                            }
                        }
                        GuiCommandType::PlaceBeacon => {
                            if let Some(world) = ctx.host.view_screen_to_terrain(mouse) {
                                append_with(ctx, T::MsgPlaceBeacon, |m| {
                                    m.append_location_argument(world)
                                });
                            }
                        }
                        _ => {}
                    }
                    // Used the input; every command here completes, which ends the mode.
                    disp = DestroyMessage;
                    ctx.host.ui_set_prevent_left_click_deselection(true);
                    ctx.host.ui_clear_gui_command();
                }
            }
            _ => {}
        }
        if disp == DestroyMessage {
            ctx.host.ui_clear_attack_move_to_mode();
        }
        disp
    }
}

fn done(msg_type: GameMessageType, messages: Vec<GameMessage>) -> IssuedOrder {
    IssuedOrder { msg_type, messages }
}

/// `issueSpecialPowerCommand`: the order of a special power button on `target` or `pos`.
/// `target` is the object under the cursor that fits the button's relationship options (what
/// `resolveGuiCommandTarget` keeps); `source` is the specific source object or `INVALID`.
pub fn special_power_order(
    power: Int,
    options: UnsignedInt,
    ty: CommandEvaluateType,
    target: Option<ObjectId>,
    pos: Coord3D,
    source: ObjectId,
) -> IssuedOrder {
    use GameMessageType as T;
    let make = ty == CommandEvaluateType::DoCommand;
    if options & COMMAND_OPTION_NEED_OBJECT_TARGET != 0 {
        let Some(t) = target else {
            return IssuedOrder::default();
        };
        let mut messages = Vec::new();
        if make {
            let mut m = GameMessage::new(T::MsgDoSpecialPowerAtObject, 0);
            m.append_integer_argument(power);
            m.append_object_id_argument(t);
            m.append_integer_argument(options as Int);
            m.append_object_id_argument(source);
            messages.push(m);
        }
        done(T::MsgDoSpecialPowerAtObject, messages)
    } else if options & NEED_TARGET_POS != 0 {
        let mut messages = Vec::new();
        if make {
            let mut m = GameMessage::new(T::MsgDoSpecialPowerAtLocation, 0);
            m.append_integer_argument(power);
            m.append_location_argument(pos);
            m.append_real_argument(INVALID_ANGLE);
            m.append_object_id_argument(target.unwrap_or(ObjectId::INVALID));
            m.append_integer_argument(options as Int);
            m.append_object_id_argument(source);
            messages.push(m);
        }
        done(T::MsgDoSpecialPowerAtLocation, messages)
    } else {
        let mut messages = Vec::new();
        if make {
            let mut m = GameMessage::new(T::MsgDoSpecialPower, 0);
            m.append_integer_argument(power);
            m.append_integer_argument(options as Int);
            m.append_object_id_argument(source);
            messages.push(m);
        }
        done(T::MsgDoSpecialPower, messages)
    }
}

/// `issueFireWeaponCommand`.
pub fn fire_weapon_order(
    slot: Int,
    shots: Int,
    power: Option<Int>,
    options: UnsignedInt,
    ty: CommandEvaluateType,
    target: Option<ObjectId>,
    pos: Coord3D,
) -> IssuedOrder {
    use GameMessageType as T;
    let make = ty == CommandEvaluateType::DoCommand;
    let mut messages = Vec::new();
    if options & COMMAND_OPTION_NEED_OBJECT_TARGET != 0 {
        let Some(t) = target else {
            return IssuedOrder::default();
        };
        if options & ATTACK_OBJECTS_POSITION != 0 {
            if make {
                let mut m = GameMessage::new(T::MsgDoWeaponAtLocation, 0);
                m.append_integer_argument(slot);
                m.append_location_argument(pos);
                m.append_integer_argument(shots);
                m.append_object_id_argument(t);
                messages.push(m);
            }
            return done(T::MsgDoWeaponAtLocation, messages);
        }
        if make {
            let mut m = GameMessage::new(T::MsgDoWeaponAtObject, 0);
            m.append_integer_argument(slot);
            m.append_object_id_argument(t);
            m.append_integer_argument(shots);
            messages.push(m);
        }
        done(T::MsgDoWeaponAtObject, messages)
    } else if options & NEED_TARGET_POS != 0 {
        if make {
            let mut m = GameMessage::new(T::MsgDoWeaponAtLocation, 0);
            m.append_integer_argument(slot);
            m.append_location_argument(pos);
            m.append_integer_argument(shots);
            m.append_object_id_argument(target.unwrap_or(ObjectId::INVALID));
            messages.push(m);
        }
        done(T::MsgDoWeaponAtLocation, messages)
    } else {
        if make {
            // The C++ appends the special power template's id here, not the weapon slot.
            let mut m = GameMessage::new(T::MsgDoWeapon, 0);
            m.append_integer_argument(power.unwrap_or(0));
            messages.push(m);
        }
        done(T::MsgDoWeapon, messages)
    }
}

/// `issueCombatDropCommand`.
pub fn combat_drop_order(
    options: UnsignedInt,
    ty: CommandEvaluateType,
    target: Option<ObjectId>,
    pos: Coord3D,
) -> IssuedOrder {
    use GameMessageType as T;
    let make = ty == CommandEvaluateType::DoCommand;
    let mut messages = Vec::new();
    if let (Some(t), true) = (target, options & COMMAND_OPTION_NEED_OBJECT_TARGET != 0) {
        if make {
            let mut m = GameMessage::new(T::MsgCombatdropAtObject, 0);
            m.append_object_id_argument(t);
            messages.push(m);
        }
        done(T::MsgCombatdropAtObject, messages)
    } else if options & NEED_TARGET_POS != 0 {
        if make {
            let mut m = GameMessage::new(T::MsgCombatdropAtLocation, 0);
            m.append_location_argument(pos);
            messages.push(m);
        }
        done(T::MsgCombatdropAtLocation, messages)
    } else {
        IssuedOrder::default()
    }
}

/// The drawable of an object id (`DrawableId(n)` is `ObjectId(n)` in this port).
pub fn drawable_of(id: ObjectId) -> DrawableId {
    DrawableId(id.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg_count(m: &GameMessage) -> usize {
        m.get_argument_count() as usize
    }

    #[test]
    fn special_power_at_a_location_has_the_six_arguments_of_zero_hour() {
        let o = special_power_order(
            7,
            NEED_TARGET_POS,
            CommandEvaluateType::DoCommand,
            None,
            Coord3D::new(1.0, 2.0, 3.0),
            ObjectId::INVALID,
        );
        assert_eq!(o.msg_type, GameMessageType::MsgDoSpecialPowerAtLocation);
        assert_eq!(o.messages.len(), 1);
        let m = &o.messages[0];
        assert_eq!(arg_count(m), 6);
        assert_eq!(m.get_argument(0).integer, 7);
        assert_eq!(m.get_argument(2).real, INVALID_ANGLE);
    }

    #[test]
    fn evaluation_alone_makes_no_message() {
        let o = special_power_order(
            7,
            NEED_TARGET_POS,
            CommandEvaluateType::EvaluateOnly,
            None,
            Coord3D::default(),
            ObjectId::INVALID,
        );
        assert_eq!(o.msg_type, GameMessageType::MsgDoSpecialPowerAtLocation);
        assert!(o.messages.is_empty());
    }

    #[test]
    fn an_object_power_without_a_target_is_invalid() {
        let o = special_power_order(
            7,
            COMMAND_OPTION_NEED_OBJECT_TARGET,
            CommandEvaluateType::DoCommand,
            None,
            Coord3D::default(),
            ObjectId::INVALID,
        );
        assert_eq!(o.msg_type, GameMessageType::MsgInvalid);
    }

    #[test]
    fn fire_weapon_on_an_object_position_attacks_the_location() {
        let o = fire_weapon_order(
            1,
            5,
            None,
            COMMAND_OPTION_NEED_OBJECT_TARGET | ATTACK_OBJECTS_POSITION,
            CommandEvaluateType::DoCommand,
            Some(ObjectId(9)),
            Coord3D::new(4.0, 5.0, 6.0),
        );
        assert_eq!(o.msg_type, GameMessageType::MsgDoWeaponAtLocation);
        assert_eq!(arg_count(&o.messages[0]), 4);
    }

    #[test]
    fn combat_drop_needs_a_target_or_a_position() {
        let none = combat_drop_order(0, CommandEvaluateType::DoCommand, None, Coord3D::default());
        assert_eq!(none.msg_type, GameMessageType::MsgInvalid);
        let at = combat_drop_order(
            NEED_TARGET_POS,
            CommandEvaluateType::DoCommand,
            None,
            Coord3D::default(),
        );
        assert_eq!(at.msg_type, GameMessageType::MsgCombatdropAtLocation);
    }

    #[test]
    fn relationship_options_pick_who_can_be_targeted() {
        assert!(is_valid_relationship_target(1, Relationship::Enemies));
        assert!(!is_valid_relationship_target(1, Relationship::Allies));
        assert!(is_valid_relationship_target(4, Relationship::Allies));
    }
}
