//! `CommandTranslator` (`CommandXlat.cpp`): which order a click becomes. A click, a double click,
//! a right click or a mouse-over turns into a move, an attack, an attack-move, a force attack, an
//! enter, a dock, a repair, a capture, a rally point, a special-power or other GUI-command target,
//! or a waypoint, and the `GameMessage` for it with its arguments; the hover version of the same
//! decision is the hint message `HintSpyTranslator` shows as a cursor.
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/MessageStream/CommandXlat.cpp`:
//! `evaluateContextCommand` and its `handle*Command`, `issueMoveToLocationCommand`,
//! `issueAttackCommand`, `createEnterMessage`, `evaluateForceAttack`, `resolveContextTarget`,
//! and the group, mode, hint and mouse cases of `translateGameMessage`.
//!
//! The order of the checks is the C++'s and decides which order a click gets. Whether the selected
//! units can do something to the target is `TheInGameUI->canSelectedObjectsDoAction` and
//! `getCanSelectedObjectsAttack` in the C++, over the real objects, so it is a [`CommandHost`]
//! answer here. Not ported (the host seam): the arguments of `issueSpecialPowerCommand`,
//! `issueFireWeaponCommand` and `issueCombatDropCommand` ([`CommandHost::issue_gui_command`]
//! and [`CommandHost::issue_hack_power`] return the messages), the unit voice lines, the
//! select-next/previous/idle-worker/hero/all-aircraft keys, chat, beacons, the cheat and debug
//! keys, the frame-rate and camera toggles (`translateGameMessage` cases that are not orders).
//!
//! No packet. Not compared with the reference: the answers come from `ActionManager`, the AI and
//! the weapon sets of live objects; unit tests follow the C++ text.

use zh_common::math::{Coord3D, ICoord2D};
use zh_common::types::{DrawableId, Int, ObjectId, Relationship, UnsignedInt};
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageDisposition, GameMessageType};
use zh_logic::rules::command_button::{GuiCommandType, CONTEXTMODE_COMMAND};
use zh_logic::rules::kind_of::KindOfType;

use crate::select_xlat::{
    pick_types_for_context, DrawableView, GuiCommandView, OPTION_ALLOW_MINE_TARGET,
    OPTION_ALLOW_SHRUBBERY_TARGET,
};
use crate::xlat::{ClientHost, ClientTranslator, XlatCtx};

/// `CommandTranslator::CommandEvaluateType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandEvaluateType {
    /// Do it: append the order.
    DoCommand,
    /// The cursor is over it: append the hint message.
    DoHint,
    /// Only say which order it would be.
    EvaluateOnly,
}

/// `CanAttackResult`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanAttackResult {
    NotPossible,
    Possible,
    PossibleAfterMoving,
    InvalidShot,
}

/// `InGameUI::ActionType`: what the selected units can do to a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionType {
    ResumeConstruction,
    DockAt,
    RepairObject,
    GetRepairedAt,
    GetHealedAt,
    HijackVehicle,
    ConvertObjectToCarbomb,
    SabotageBuilding,
    EnterObject,
    CaptureBuilding,
    DisableVehicleViaHacking,
    StealCashViaHacking,
    DisableBuildingViaHacking,
    SetRallyPoint,
    CombatDropInto,
    MakeDefector,
}

/// `InGameUI::SelectionRules`: one of the selected can do it, or all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionRule {
    Any,
    All,
}

/// The special power a capture or hack order is made from (`SPECIAL_*` of the command set of the
/// first selected object).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HackKind {
    BlackLotusCaptureBuilding,
    InfantryCaptureBuilding,
    BlackLotusDisableVehicle,
    BlackLotusStealCash,
    HackerDisableBuilding,
}

/// What a GUI command or special power issued: the order type and the messages to append.
#[derive(Debug, Clone)]
pub struct IssuedOrder {
    pub msg_type: GameMessageType,
    pub messages: Vec<GameMessage>,
}

impl Default for IssuedOrder {
    fn default() -> Self {
        Self {
            msg_type: GameMessageType::MsgInvalid,
            messages: Vec::new(),
        }
    }
}

/// What `CommandTranslator` asks of the selection, the objects and the UI modes.
pub trait CommandHost {
    fn ui_is_waypoint_mode(&self) -> bool {
        false
    }
    fn ui_set_waypoint_mode(&mut self, _on: bool) {}
    fn ui_is_attack_move_mode(&self) -> bool {
        false
    }
    /// `TheInGameUI->toggleAttackMoveToMode()`.
    fn ui_toggle_attack_move_mode(&mut self) {}
    fn ui_set_force_move_mode(&mut self, _on: bool) {}
    fn ui_set_prefer_selection_mode(&mut self, _on: bool) {}
    /// `TheTerrainLogic != nullptr`.
    fn terrain_logic_exists(&self) -> bool {
        true
    }
    /// `canSelectedObjectsDoAction(action, target, rule, ...)`; `special` is the last argument of
    /// the enter check.
    fn can_selected_do_action(
        &self,
        _action: ActionType,
        _target: Option<ObjectId>,
        _rule: SelectionRule,
        _special: bool,
    ) -> bool {
        false
    }
    /// `getCanSelectedObjectsAttack(ACTIONTYPE_ATTACK_OBJECT, target, SELECTION_ANY, force)`.
    fn can_selected_attack(&self, _target: Option<ObjectId>, _force: bool) -> CanAttackResult {
        CanAttackResult::NotPossible
    }
    /// `canAnyForceAttack(selected, victim, pos)`.
    fn can_any_force_attack(
        &self,
        _victim: Option<ObjectId>,
        _pos: Option<Coord3D>,
    ) -> CanAttackResult {
        CanAttackResult::NotPossible
    }
    /// `canSelectionSalvage(target)`.
    fn can_selection_salvage(&self, _target: ObjectId) -> bool {
        false
    }
    /// `canSelectedObjectsOverrideSpecialPowerDestination(pos, SELECTION_ANY, SPECIAL_INVALID)`.
    fn can_override_special_power_destination(&self, _pos: Coord3D) -> bool {
        false
    }
    /// The shroud and quick-path test of `handleDefaultMoveCommand`.
    fn valid_quick_path(&self, _pos: Coord3D) -> bool {
        true
    }
    /// The `GUI_COMMAND_*` path of `handleGuiCommand`: whether the target is valid, then (for
    /// `DoCommand` and `EvaluateOnly`) the order. A hint is `MSG_VALID_GUICOMMAND_HINT` or
    /// `MSG_INVALID_GUICOMMAND_HINT` with the target, which the translator appends.
    fn gui_command_valid(
        &mut self,
        _command: GuiCommandView,
        _target: Option<ObjectId>,
        _pos: Coord3D,
    ) -> bool {
        false
    }
    fn issue_gui_command(
        &mut self,
        _command: GuiCommandView,
        _ty: CommandEvaluateType,
        _target: Option<DrawableId>,
        _pos: Coord3D,
    ) -> IssuedOrder {
        IssuedOrder::default()
    }
    /// The special power of `kind` in the first selected object's command set, if it has one.
    fn hack_power_available(&self, _kind: HackKind) -> bool {
        false
    }
    /// `issueSpecialPowerCommand` for a hack or capture power.
    fn issue_hack_power(
        &mut self,
        _kind: HackKind,
        _target: DrawableId,
        _pos: Coord3D,
        _ty: CommandEvaluateType,
    ) -> IssuedOrder {
        IssuedOrder::default()
    }
    /// `pickAndPlayUnitVoiceResponse`.
    fn voice_response(&mut self, _msg_type: GameMessageType) {}
    /// `TheGlobalData->m_doubleClickAttackMove`.
    fn double_click_attack_move(&self) -> bool {
        false
    }
    /// `recordDoubleClickAttackMoveOrderGiven` and `triggerDoubleClickAttackMoveGuardHint`.
    fn note_double_click_guard(&mut self) {}
    /// `MSG_META_TOGGLE_PLAYER_OBSERVER`: toggles the observed player and says whether there is
    /// a look-at player to toggle (`TheControlBar->getObserverLookAtPlayer()`).
    fn toggle_player_observer(&mut self) -> bool {
        false
    }
    /// `MSG_META_VIEW_LAST_RADAR_EVENT`: `TheTacticalView->userLookAt` the place of
    /// `TheRadar->getLastEventLoc`, when there is one. The radar's events are the host's.
    fn view_last_radar_event(&mut self) {}
    /// `TheGameClient->findDrawableByID(id)` and the position of the drawable.
    fn command_object_position(&self, _target: ObjectId) -> Coord3D {
        Coord3D::default()
    }
    /// `TheInGameUI->getSelectCount()`.
    fn command_select_count(&self) -> Int {
        0
    }
    /// `getWeaponSlot()` and `getMaxShotsToFire()` of the pending GUI command's button.
    fn gui_weapon(&self) -> (Int, Int) {
        (0, 0x7fff_ffff)
    }
    /// `getSpecialPowerTemplate()->getID()` of the pending GUI command's button.
    fn gui_special_power(&self) -> Option<Int> {
        None
    }
    /// `TheMouse->isClick` (the 2d form) for the right button; the selection translator has the
    /// 3d form.
    fn right_click_is_click(
        &self,
        _down_ms: UnsignedInt,
        _up_ms: UnsignedInt,
        _down: ICoord2D,
        _up: ICoord2D,
    ) -> bool {
        true
    }
}

fn append_with(ctx: &mut XlatCtx<'_>, t: GameMessageType, f: impl FnOnce(&mut GameMessage)) {
    let id = ctx.append_message(t);
    if let Some(m) = ctx.list.get_message_mut(id) {
        f(m);
    }
}

/// `CommandTranslator`.
#[derive(Debug, Default)]
pub struct CommandTranslator {
    team_exists: bool,
    right_mouse_down_anchor: ICoord2D,
    right_mouse_down_time_ms: UnsignedInt,
    right_mouse_up_anchor: ICoord2D,
    right_mouse_up_time_ms: UnsignedInt,
}

/// What `resolveContextTarget` leaves: the drawable and object that count as the target, and the
/// drawable "in the way" of a move.
struct Target {
    draw: Option<DrawableView>,
    in_way: Option<DrawableView>,
}

impl Target {
    fn obj(&self) -> Option<ObjectId> {
        self.draw.and_then(|d| d.object).map(|o| o.id)
    }
}

impl CommandTranslator {
    pub fn new() -> Self {
        Self::default()
    }

    /// A translator that has seen a selection group made (or not): what a query on a selection
    /// that is already there needs.
    pub fn with_team_exists(mut self, exists: bool) -> Self {
        self.team_exists = exists;
        self
    }

    /// `m_teamExists`: a selection group was created and not destroyed since.
    pub fn team_exists(&self) -> bool {
        self.team_exists
    }

    fn resolve_context_target(host: &dyn ClientHost, draw: Option<DrawableId>) -> Target {
        let original = draw.and_then(|d| host.drawable(d));
        let mut d = original;
        let masked_out = match d.and_then(|v| v.object) {
            None => true,
            Some(o) => {
                o.masked
                    && !d.unwrap().is_kind_of(KindOfType::Shrubbery)
                    && !d.unwrap().is_kind_of(KindOfType::ForceAttackable)
            }
        };
        if masked_out {
            d = None;
        }
        if let Some(v) = d {
            if v.object.is_some_and(|o| o.locally_controlled) && v.is_kind_of(KindOfType::Mine) {
                d = None;
            }
        }
        let mut in_way = original;
        if host.ui_is_force_move_mode() {
            d = None;
        } else if host.is_in_force_attack_mode() {
            in_way = d;
        }
        Target { draw: d, in_way }
    }

    /// `createEnterMessage`.
    fn create_enter_message(
        &self,
        ctx: &mut XlatCtx<'_>,
        enter: Option<DrawableView>,
        ty: CommandEvaluateType,
    ) -> GameMessageType {
        let t = GameMessageType::MsgEnter;
        if ty == CommandEvaluateType::EvaluateOnly {
            return t;
        }
        let Some(obj) = enter.and_then(|d| d.object) else {
            return t;
        };
        if self.team_exists {
            ctx.host.voice_response(t);
            append_with(ctx, t, |m| {
                m.append_object_id_argument(ObjectId::INVALID);
                m.append_object_id_argument(obj.id);
            });
        }
        t
    }

    /// `issueMoveToLocationCommand`.
    fn issue_move_to_location(
        &self,
        ctx: &mut XlatCtx<'_>,
        pos: Coord3D,
        in_way: Option<DrawableView>,
        ty: CommandEvaluateType,
    ) -> GameMessageType {
        use GameMessageType as T;
        let mut msg_type = T::MsgInvalid;
        let obj = in_way.and_then(|d| d.object);
        let force_attackable = in_way.is_some_and(|d| d.is_kind_of(KindOfType::ForceAttackable));
        if self.team_exists {
            msg_type = if ctx.host.ui_is_waypoint_mode() {
                T::MsgAddWaypoint
            } else if ctx.host.ui_is_attack_move_mode() {
                T::MsgDoAttackmoveto
            } else if ctx.host.ui_is_force_move_mode() {
                T::MsgDoForcemoveto
            } else if ctx.host.is_in_force_attack_mode() && force_attackable {
                T::MsgDoAttackObject
            } else {
                T::MsgDoMoveto
            };
            if ty == CommandEvaluateType::DoCommand {
                append_with(ctx, msg_type, |m| {
                    if msg_type == T::MsgDoAttackObject {
                        m.append_object_id_argument(obj.map_or(ObjectId::INVALID, |o| o.id));
                    } else {
                        m.append_location_argument(pos);
                    }
                });
            }
        }
        if ty == CommandEvaluateType::DoCommand {
            ctx.host.voice_response(T::MsgDoMoveto);
        }
        msg_type
    }

    /// `issueAttackCommand` for `GUI_COMMAND_NONE`. The selected units are one team here (the
    /// per-unit attack of the C++ without a team needs the unit list, which only a team-less
    /// selection has and never reaches this far).
    fn issue_attack(
        &self,
        ctx: &mut XlatCtx<'_>,
        target: Option<DrawableView>,
        ty: CommandEvaluateType,
    ) -> GameMessageType {
        let t = GameMessageType::MsgDoAttackObject;
        let Some(obj) = target.and_then(|d| d.object) else {
            return GameMessageType::MsgInvalid;
        };
        if self.team_exists {
            if ty == CommandEvaluateType::DoCommand {
                append_with(ctx, t, |m| m.append_object_id_argument(obj.id));
            }
        } else {
            // per selected unit: `createAttackMessage` appends one message per unit
            if ty == CommandEvaluateType::DoCommand {
                for id in ctx.host.ui_selected_drawables() {
                    if ctx.host.drawable(id).is_some_and(|d| d.object.is_some()) {
                        append_with(ctx, t, |m| m.append_object_id_argument(obj.id));
                    }
                }
            }
        }
        if ty == CommandEvaluateType::DoCommand {
            ctx.host.voice_response(t);
        }
        t
    }

    /// A message that names the target object: the order, or the hint.
    fn object_order(
        &self,
        ctx: &mut XlatCtx<'_>,
        ty: CommandEvaluateType,
        order: GameMessageType,
        hint: GameMessageType,
        obj: ObjectId,
    ) -> GameMessageType {
        if ty != CommandEvaluateType::DoHint {
            if ty == CommandEvaluateType::DoCommand {
                append_with(ctx, order, |m| m.append_object_id_argument(obj));
                ctx.host.voice_response(order);
            }
            order
        } else {
            append_with(ctx, hint, |m| m.append_object_id_argument(obj));
            hint
        }
    }

    /// `evaluateContextCommand`: what the selected units would do for a click on `draw` (or at
    /// `pos` on the ground), and with `DoCommand` or `DoHint` the message for it.
    pub fn evaluate_context_command(
        &mut self,
        ctx: &mut XlatCtx<'_>,
        draw: Option<DrawableId>,
        pos: Coord3D,
        ty: CommandEvaluateType,
    ) -> GameMessageType {
        use CommandEvaluateType::*;
        use GameMessageType as T;
        let tg = Self::resolve_context_target(&*ctx.host, draw);
        let draw = tg.draw;
        let obj = tg.obj();
        if draw
            .and_then(|d| d.object)
            .is_some_and(|o| o.locally_controlled)
            && ctx.host.ui_is_prefer_selection_mode()
        {
            return T::MsgInvalid;
        }
        let command = ctx.host.ui_gui_command();
        if command.is_some_and(|c| c.command == GuiCommandType::PlaceBeacon) {
            ctx.append_message(T::MsgValidGuicommandHint);
            return T::MsgValidGuicommandHint;
        }
        let from_shortcut =
            command.is_some_and(|c| c.command == GuiCommandType::SpecialPowerFromShortcut);
        if !(ctx.host.ui_selected_objects_controllable() || from_shortcut) {
            return T::MsgInvalid;
        }
        let force = ctx.host.is_in_force_attack_mode();
        // handleWaypointModeCommand
        if ctx.host.ui_is_waypoint_mode() {
            if ty == DoCommand || ty == EvaluateOnly {
                return if ctx.host.terrain_logic_exists() {
                    self.issue_move_to_location(ctx, pos, draw, ty)
                } else {
                    T::MsgInvalid
                };
            }
            append_with(ctx, T::MsgAddWaypointHint, |m| {
                m.append_location_argument(pos)
            });
            return T::MsgAddWaypointHint;
        }
        let mut attack = CanAttackResult::NotPossible;
        if let Some(cmd) = command.filter(|c| {
            c.options & CONTEXTMODE_COMMAND != 0
                || matches!(
                    c.command,
                    GuiCommandType::SpecialPower | GuiCommandType::SpecialPowerFromShortcut
                )
        }) {
            return self.handle_gui_command(ctx, cmd, draw, pos, ty);
        }
        if command.is_some_and(|c| {
            matches!(
                c.command,
                GuiCommandType::SpecialPowerConstruct
                    | GuiCommandType::SpecialPowerConstructFromShortcut
            )
        }) {
            // handleSpecialPowerConstructCommand: only a click issues it
            if ty == DoCommand {
                if let Some(c) = command {
                    let o = ctx.host.issue_gui_command(c, ty, draw.map(|d| d.id), pos);
                    for m in o.messages {
                        ctx.list.append_message(m);
                    }
                    return o.msg_type;
                }
            }
            return T::MsgInvalid;
        }
        if ctx.host.can_override_special_power_destination(pos) {
            // handleSpecialPowerOverrideDestinationCommand
            if ty == DoCommand || ty == EvaluateOnly {
                if ty == DoCommand {
                    append_with(ctx, T::MsgDoSpecialPowerOverrideDestination, |m| {
                        m.append_location_argument(pos);
                        m.append_integer_argument(0); // SPECIAL_INVALID
                        m.append_object_id_argument(ObjectId::INVALID);
                    });
                }
                return T::MsgDoSpecialPowerOverrideDestination;
            }
            ctx.append_message(T::MsgDoSpecialPowerOverrideDestinationHint);
            return T::MsgDoSpecialPowerOverrideDestinationHint;
        }
        let any = |h: &dyn ClientHost, a: ActionType| {
            h.can_selected_do_action(a, obj, SelectionRule::Any, false)
        };
        if let (Some(d), Some(o)) = (draw, obj) {
            if !force {
                if any(&*ctx.host, ActionType::ResumeConstruction) {
                    return self.object_order(
                        ctx,
                        ty,
                        T::MsgResumeConstruction,
                        T::MsgResumeConstructionHint,
                        o,
                    );
                }
                if ctx.host.can_selected_do_action(
                    ActionType::DockAt,
                    obj,
                    SelectionRule::All,
                    false,
                ) {
                    return self.object_order(ctx, ty, T::MsgDock, T::MsgDockHint, o);
                }
                if any(&*ctx.host, ActionType::RepairObject) {
                    return self.object_order(ctx, ty, T::MsgDoRepair, T::MsgDoRepairHint, o);
                }
                if any(&*ctx.host, ActionType::GetRepairedAt) {
                    return self.object_order(ctx, ty, T::MsgGetRepaired, T::MsgGetRepairedHint, o);
                }
                if any(&*ctx.host, ActionType::GetHealedAt) {
                    return self.object_order(ctx, ty, T::MsgGetHealed, T::MsgGetHealedHint, o);
                }
                // hijack, car bomb and sabotage all enter the target
                for (action, hint) in [
                    (ActionType::HijackVehicle, T::MsgHijackHint),
                    (
                        ActionType::ConvertObjectToCarbomb,
                        T::MsgConvertToCarbombHint,
                    ),
                    (ActionType::SabotageBuilding, T::MsgSabotageHint),
                ] {
                    if any(&*ctx.host, action) {
                        if ty == DoCommand || ty == EvaluateOnly {
                            return self.create_enter_message(ctx, Some(d), ty);
                        }
                        append_with(ctx, hint, |m| m.append_object_id_argument(o));
                        return hint;
                    }
                }
                if ctx.host.can_selection_salvage(o) {
                    let at = ctx.host.command_object_position(o);
                    return if ty == DoCommand || ty == EvaluateOnly {
                        if ty == DoCommand {
                            append_with(ctx, T::MsgDoSalvage, |m| m.append_location_argument(at));
                            ctx.host.voice_response(T::MsgDoSalvage);
                        }
                        T::MsgDoSalvage
                    } else {
                        append_with(ctx, T::MsgDoSalvageHint, |m| m.append_location_argument(at));
                        T::MsgDoSalvageHint
                    };
                }
                if ctx.host.can_selected_do_action(
                    ActionType::EnterObject,
                    obj,
                    SelectionRule::Any,
                    true,
                ) {
                    if ty == DoCommand || ty == EvaluateOnly {
                        return self.create_enter_message(ctx, Some(d), ty);
                    }
                    append_with(ctx, T::MsgEnterHint, |m| m.append_object_id_argument(o));
                    return T::MsgEnterHint;
                }
            }
        }
        if draw.is_some() {
            attack = ctx.host.can_selected_attack(obj, force);
        }
        if let (Some(d), Some(o)) = (draw, obj) {
            let hint = match attack {
                CanAttackResult::Possible => Some(T::MsgDoAttackObjectHint),
                CanAttackResult::PossibleAfterMoving => Some(T::MsgDoAttackObjectAfterMovingHint),
                _ => None,
            };
            if let Some(hint) = hint {
                return if ty == DoCommand || ty == EvaluateOnly {
                    self.issue_attack(ctx, Some(d), ty)
                } else {
                    append_with(ctx, hint, |m| m.append_object_id_argument(o));
                    hint
                };
            }
            // capture and hack: through the special power of the first selected unit
            if any(&*ctx.host, ActionType::CaptureBuilding) {
                return self.handle_capture(ctx, d, o, pos, ty);
            }
            for (action, kind) in [
                (
                    ActionType::DisableVehicleViaHacking,
                    HackKind::BlackLotusDisableVehicle,
                ),
                (
                    ActionType::StealCashViaHacking,
                    HackKind::BlackLotusStealCash,
                ),
                (
                    ActionType::DisableBuildingViaHacking,
                    HackKind::HackerDisableBuilding,
                ),
            ] {
                if any(&*ctx.host, action) {
                    if ty == DoCommand || ty == EvaluateOnly {
                        if ctx.host.hack_power_available(kind) {
                            return self.issue_power(ctx, kind, d, pos, ty);
                        }
                        return T::MsgInvalid;
                    }
                    append_with(ctx, T::MsgHackHint, |m| m.append_object_id_argument(o));
                    return T::MsgHackHint;
                }
            }
        }
        if draw.is_none()
            && ctx.host.can_selected_do_action(
                ActionType::SetRallyPoint,
                None,
                SelectionRule::All,
                false,
            )
        {
            // handleSetRallyPointCommand
            if ty == DoCommand {
                for id in ctx.host.ui_selected_drawables() {
                    if let Some(o) = ctx.host.drawable(id).and_then(|d| d.object) {
                        append_with(ctx, T::MsgSetRallyPoint, |m| {
                            m.append_object_id_argument(o.id);
                            m.append_location_argument(pos);
                        });
                    }
                }
            } else if ty == DoHint {
                append_with(ctx, T::MsgSetRallyPointHint, |m| {
                    m.append_location_argument(pos)
                });
                return T::MsgSetRallyPointHint;
            }
            return T::MsgSetRallyPoint;
        }
        if draw.is_some() && attack == CanAttackResult::InvalidShot {
            append_with(ctx, T::MsgImpossibleAttackHint, |m| {
                m.append_location_argument(pos)
            });
            return T::MsgImpossibleAttackHint;
        }
        // handleDefaultMoveCommand
        let valid_quick_path = ctx.host.valid_quick_path(pos);
        let mut msg_type = T::MsgInvalid;
        if ty == DoCommand || ty == EvaluateOnly {
            if draw.is_none() {
                msg_type = self.issue_move_to_location(ctx, pos, tg.in_way, ty);
            }
        } else {
            msg_type = if !valid_quick_path {
                T::MsgDoInvalidHint
            } else if ctx.host.ui_is_waypoint_mode() {
                T::MsgAddWaypointHint
            } else if ctx.host.ui_is_attack_move_mode() {
                T::MsgDoAttackmovetoHint
            } else {
                T::MsgDoMovetoHint
            };
            append_with(ctx, msg_type, |m| m.append_location_argument(pos));
        }
        msg_type
    }

    fn handle_capture(
        &self,
        ctx: &mut XlatCtx<'_>,
        d: DrawableView,
        o: ObjectId,
        pos: Coord3D,
        ty: CommandEvaluateType,
    ) -> GameMessageType {
        use CommandEvaluateType::*;
        use GameMessageType as T;
        let kinds = [
            HackKind::BlackLotusCaptureBuilding,
            HackKind::InfantryCaptureBuilding,
        ];
        let Some(kind) = kinds
            .into_iter()
            .find(|k| ctx.host.hack_power_available(*k))
        else {
            return T::MsgInvalid;
        };
        if ty == DoCommand || ty == EvaluateOnly {
            return self.issue_power(ctx, kind, d, pos, ty);
        }
        let hint = if kind == HackKind::BlackLotusCaptureBuilding {
            T::MsgHackHint
        } else {
            T::MsgCapturebuildingHint
        };
        append_with(ctx, hint, |m| m.append_object_id_argument(o));
        hint
    }

    fn issue_power(
        &self,
        ctx: &mut XlatCtx<'_>,
        kind: HackKind,
        d: DrawableView,
        pos: Coord3D,
        ty: CommandEvaluateType,
    ) -> GameMessageType {
        let order = ctx.host.issue_hack_power(kind, d.id, pos, ty);
        for m in order.messages {
            ctx.list.append_message(m);
        }
        order.msg_type
    }

    /// `handleGuiCommand`: the target must fit the button; then the host's order or a hint.
    fn handle_gui_command(
        &mut self,
        ctx: &mut XlatCtx<'_>,
        command: GuiCommandView,
        draw: Option<DrawableView>,
        pos: Coord3D,
        ty: CommandEvaluateType,
    ) -> GameMessageType {
        use CommandEvaluateType::*;
        use GameMessageType as T;
        // resolveGuiCommandTarget
        let mut draw = draw;
        if let Some(d) = draw {
            let drop = (d.is_kind_of(KindOfType::Shrubbery)
                && command.options & OPTION_ALLOW_SHRUBBERY_TARGET == 0)
                || (d.is_kind_of(KindOfType::Mine)
                    && command.options & OPTION_ALLOW_MINE_TARGET == 0)
                || (command.options & 7 != 0
                    && d.object.is_some_and(|o| {
                        let bit = match o.relationship {
                            Relationship::Allies => 4,
                            Relationship::Enemies => 1,
                            Relationship::Neutral => 2,
                        };
                        command.options & bit == 0
                    }));
            if drop {
                draw = None;
            }
        }
        let target = draw.and_then(|d| d.object).map(|o| o.id);
        let valid = ctx.host.gui_command_valid(command, target, pos);
        if !valid {
            append_with(ctx, T::MsgInvalidGuicommandHint, |m| {
                m.append_object_id_argument(target.unwrap_or(ObjectId::INVALID))
            });
            return T::MsgInvalidGuicommandHint;
        }
        if ty == DoCommand || ty == EvaluateOnly {
            let order = ctx
                .host
                .issue_gui_command(command, ty, draw.map(|d| d.id), pos);
            for m in order.messages {
                ctx.list.append_message(m);
            }
            if ty == DoCommand {
                ctx.host.ui_clear_gui_command();
            }
            order.msg_type
        } else {
            append_with(ctx, T::MsgValidGuicommandHint, |m| {
                m.append_object_id_argument(target.unwrap_or(ObjectId::INVALID))
            });
            T::MsgValidGuicommandHint
        }
    }

    /// `evaluateForceAttack`.
    pub fn evaluate_force_attack(
        &mut self,
        ctx: &mut XlatCtx<'_>,
        draw: Option<DrawableId>,
        pos: Option<Coord3D>,
        ty: CommandEvaluateType,
    ) -> GameMessageType {
        use CommandEvaluateType::*;
        use GameMessageType as T;
        let mut ret = T::MsgInvalid;
        if draw.is_none() && pos.is_none() {
            return ret;
        }
        if let Some(d) = draw {
            let Some(obj) = ctx.host.drawable(d).and_then(|v| v.object) else {
                return ret;
            };
            let result = ctx.host.can_any_force_attack(Some(obj.id), pos);
            if matches!(
                result,
                CanAttackResult::Possible | CanAttackResult::PossibleAfterMoving
            ) {
                ret = T::MsgDoForceAttackObject;
                if ty == DoCommand {
                    ctx.host.voice_response(ret);
                    append_with(ctx, ret, |m| m.append_object_id_argument(obj.id));
                } else if ty == DoHint {
                    ret = T::MsgDoForceAttackObjectHint;
                    ctx.append_message(ret);
                }
            } else if result == CanAttackResult::InvalidShot && ty == DoHint {
                ret = T::MsgImpossibleAttackHint;
                ctx.append_message(ret);
            }
        } else if let Some(p) = pos {
            let result = ctx.host.can_any_force_attack(None, Some(p));
            if matches!(
                result,
                CanAttackResult::Possible | CanAttackResult::PossibleAfterMoving
            ) {
                ret = T::MsgDoForceAttackGround;
                if ty == DoCommand {
                    ctx.host.voice_response(ret);
                    append_with(ctx, ret, |m| m.append_location_argument(p));
                } else if ty == DoHint {
                    ret = T::MsgDoForceAttackGroundHint;
                    ctx.append_message(ret);
                }
            } else if result == CanAttackResult::InvalidShot && ty == DoHint {
                ret = T::MsgImpossibleAttackHint;
                ctx.append_message(ret);
            }
        }
        ret
    }

    /// `MSG_MOUSE_LEFT_CLICK` and `MSG_MOUSE_RIGHT_CLICK` (alternate mouse): the click that gives
    /// the order.
    fn on_click_order(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        // the C++ reads the pixel of a region argument: the union's first two ints, `lo`
        let Some(pos) = ctx
            .host
            .view_screen_to_terrain(msg.get_argument(0).pixel_region.lo)
        else {
            return GameMessageDisposition::KeepMessage;
        };
        let command = ctx.host.ui_gui_command();
        let region = msg.get_argument(0).pixel_region;
        let is_point = region.height() == 0 && region.width() == 0;
        let controllable = ctx.host.ui_selected_objects_controllable()
            || command.is_some_and(|c| c.command == GuiCommandType::SpecialPowerFromShortcut);
        let mut disp = GameMessageDisposition::KeepMessage;
        if is_point && controllable {
            let force = ctx.host.is_in_force_attack_mode();
            let pick = pick_types_for_context(&*ctx.host, force);
            let draw = ctx
                .host
                .view_pick_drawable(region.lo, force, pick)
                .and_then(|id| ctx.host.drawable(id))
                .filter(|d| {
                    d.object.is_some_and(|o| {
                        !o.effectively_dead || d.is_kind_of(KindOfType::AlwaysSelectable)
                    })
                })
                .map(|d| d.id);
            if force {
                self.evaluate_force_attack(ctx, draw, Some(pos), CommandEvaluateType::DoCommand);
            } else {
                self.evaluate_context_command(ctx, draw, pos, CommandEvaluateType::DoCommand);
            }
            disp = GameMessageDisposition::DestroyMessage;
        }
        ctx.host.ui_clear_attack_move_to_mode();
        disp
    }

    fn on_double_click_guard(&mut self, msg: &GameMessage, ctx: &mut XlatCtx<'_>) -> bool {
        let Some(pos) = ctx
            .host
            .view_screen_to_terrain(msg.get_argument(0).pixel_region.lo)
        else {
            return true;
        };
        append_with(ctx, GameMessageType::MsgDoGuardPosition, |m| {
            m.append_location_argument(pos);
            m.append_integer_argument(0); // GUARDMODE_NORMAL
        });
        ctx.host.note_double_click_guard();
        true
    }
}

impl ClientTranslator for CommandTranslator {
    fn translate_game_message(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        use CommandEvaluateType::*;
        use GameMessageDisposition::*;
        use GameMessageType as T;
        let t = msg.message_type();
        let ti = t as Int;
        let in_range = |base: T| (base as Int..base as Int + 10).contains(&ti);
        match t {
            T::MsgMetaTogglePlayerObserver => {
                if ctx.host.toggle_player_observer() {
                    return DestroyMessage;
                }
            }
            // "You don't need radar for the space bar. That's silly."
            T::MsgMetaViewLastRadarEvent => {
                ctx.host.view_last_radar_event();
                return DestroyMessage;
            }
            T::MsgMetaBeginForcemove => ctx.host.ui_set_force_move_mode(true),
            T::MsgMetaEndForcemove => ctx.host.ui_set_force_move_mode(false),
            T::MsgMetaBeginWaypoints => ctx.host.ui_set_waypoint_mode(true),
            T::MsgMetaEndWaypoints => ctx.host.ui_set_waypoint_mode(false),
            T::MsgMetaBeginPreferSelection => ctx.host.ui_set_prefer_selection_mode(true),
            T::MsgMetaEndPreferSelection => ctx.host.ui_set_prefer_selection_mode(false),
            T::MsgMetaBeginForceattack => ctx.host.ui_set_force_attack_mode(true),
            T::MsgMetaEndForceattack => ctx.host.ui_set_force_attack_mode(false),
            T::MsgMetaToggleAttackmove => ctx.host.ui_toggle_attack_move_mode(),
            T::MsgCreateSelectedGroup => {
                if ctx.host.ui_selected_drawables().iter().any(|&id| {
                    ctx.host
                        .drawable(id)
                        .and_then(|d| d.object)
                        .is_some_and(|o| o.locally_controlled)
                }) {
                    ctx.host.voice_response(T::MsgCreateSelectedGroup);
                }
                self.team_exists = true;
            }
            _ if in_range(T::MsgSelectTeam0) => {
                if ctx.host.ui_selected_drawables().iter().any(|&id| {
                    ctx.host
                        .drawable(id)
                        .and_then(|d| d.object)
                        .is_some_and(|o| o.locally_controlled)
                }) {
                    ctx.host.voice_response(T::MsgCreateSelectedGroup);
                }
                self.team_exists = true;
            }
            T::MsgCreateSelectedGroupNoSound => self.team_exists = true,
            _ if in_range(T::MsgAddTeam0) => self.team_exists = true,
            T::MsgDestroySelectedGroup => self.team_exists = false,
            T::MsgMouseoverDrawableHint => {
                let command = ctx.host.ui_gui_command();
                if ctx.host.command_select_count() > 0
                    || command
                        .is_some_and(|c| c.command == GuiCommandType::SpecialPowerFromShortcut)
                {
                    let id = msg.get_argument(0).drawable_id;
                    if let Some(d) = ctx.host.drawable(id) {
                        if ctx.host.is_in_force_attack_mode() {
                            self.evaluate_force_attack(ctx, Some(id), Some(d.position), DoHint);
                        } else {
                            self.evaluate_context_command(ctx, Some(id), d.position, DoHint);
                        }
                    }
                }
            }
            T::MsgMouseoverLocationHint => {
                let pos = msg.get_argument(0).location;
                if ctx.host.is_in_force_attack_mode() {
                    self.evaluate_force_attack(ctx, None, Some(pos), DoHint);
                } else {
                    self.evaluate_context_command(ctx, None, pos, DoHint);
                }
            }
            T::MsgRawMouseRightDoubleClick | T::MsgRawMouseRightButtonDown => {
                self.right_mouse_down_anchor = msg.get_argument(0).pixel;
                self.right_mouse_down_time_ms = msg.get_argument(2).integer as UnsignedInt;
            }
            T::MsgRawMouseRightButtonUp => {
                self.right_mouse_up_anchor = msg.get_argument(0).pixel;
                self.right_mouse_up_time_ms = msg.get_argument(2).integer as UnsignedInt;
                if ctx.mouse.is_click(
                    self.right_mouse_down_time_ms,
                    self.right_mouse_up_time_ms,
                    self.right_mouse_down_anchor,
                    self.right_mouse_up_anchor,
                ) {
                    ctx.host.ui_cancel_place_build();
                }
            }
            T::MsgMouseRightDoubleClick | T::MsgMouseRightClick => {
                if t == T::MsgMouseRightDoubleClick
                    && ctx.host.use_alternate_mouse()
                    && ctx.host.double_click_attack_move()
                {
                    self.on_double_click_guard(msg, ctx);
                    return KeepMessage;
                }
                if ctx.host.use_alternate_mouse()
                    && ctx.mouse.is_click(
                        self.right_mouse_down_time_ms,
                        self.right_mouse_up_time_ms,
                        self.right_mouse_down_anchor,
                        self.right_mouse_up_anchor,
                    )
                {
                    return self.on_click_order(msg, ctx);
                }
            }
            T::MsgMouseLeftDoubleClick | T::MsgMouseLeftClick => {
                if t == T::MsgMouseLeftDoubleClick
                    && !ctx.host.use_alternate_mouse()
                    && ctx.host.double_click_attack_move()
                {
                    self.on_double_click_guard(msg, ctx);
                    return KeepMessage;
                }
                let command = ctx.host.ui_gui_command();
                let firing = command.is_some_and(|c| {
                    matches!(
                        c.command,
                        GuiCommandType::SpecialPower
                            | GuiCommandType::SpecialPowerFromShortcut
                            | GuiCommandType::FireWeapon
                            | GuiCommandType::CombatDrop
                            | GuiCommandType::HijackVehicle
                            | GuiCommandType::ConvertToCarBomb
                    )
                });
                if ctx.host.use_alternate_mouse() && !firing {
                    return KeepMessage;
                }
                return self.on_click_order(msg, ctx);
            }
            _ => {}
        }
        KeepMessage
    }
}
