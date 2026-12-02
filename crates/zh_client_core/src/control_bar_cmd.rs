//! A click on a command button of the bar: `ControlBar::processCommandUI` and
//! `processCommandTransitionUI` (slice U4 of `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/ControlBar/`
//! `ControlBarCommandProcessing.cpp`.
//!
//! A button either waits for a target (the bar sets the GUI command of the in-game UI, which
//! the command translator then reads: [`crate::command_xlat::CommandHost::issue_gui_command`]
//! and [`crate::select_xlat::SelectionHost::ui_gui_command`]) or turns into game messages at
//! once. The messages come back in the outcome, in the order the C++ appends them to
//! `TheMessageStream`; every other call of the C++ is a [`CommandUiHost`] method.
//!
//! No packet. Unit tests follow the C++ text (`control_bar_tests.rs`).

use zh_common::types::{DrawableId, Int, ObjectId};
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageType};
use zh_logic::modules::module::CanMakeType;
use zh_logic::object::weapon_set::WeaponSlotType;
use zh_logic::rules::command_button::GuiCommandType;

use crate::control_bar::SCIENCE_INVALID;
use crate::control_bar::{
    opt, ButtonId, CbButton, ControlBar, ControlBarContext, ControlBarHost, QueueKind, ThingId,
    UpgradeId, MAX_BUILD_QUEUE_BUTTONS,
};

/// `CBCommandStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CbCommandStatus {
    CommandUsed,
    CommandNotUsed,
}

/// Which button window was hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickTarget {
    /// One of the 18 command slots.
    Slot(usize),
    /// One of the build queue buttons.
    Queue(usize),
    /// A button of a context panel (the cancel button of the under construction panel, the
    /// sell or rally button of the OCL timer panel).
    Button(ButtonId),
}

/// What a click did besides the calls on the host.
#[derive(Debug, Clone, PartialEq)]
pub struct ClickOutcome {
    pub status: CbCommandStatus,
    /// What the C++ appends to `TheMessageStream`, in order.
    pub messages: Vec<GameMessage>,
}

/// The GUI-side calls a click makes (`TheInGameUI`, `TheEva`, `TheAudio`, `ThePlayerList`,
/// `TheBuildAssistant`, `TheUpgradeCenter`, `TheScienceStore`).
pub trait CommandUiHost: ControlBarHost {
    /// `TheInGameUI->message(label)`.
    fn ui_message(&mut self, _label: &str) {}
    /// `TheEva->setShouldPlay(EVA_InsufficientFunds)`.
    fn eva_insufficient_funds(&mut self) {}
    /// `TheInGameUI->setGUICommand(button)`; `None` clears it.
    fn ui_set_gui_command(&mut self, _button: Option<ButtonId>) {}
    /// `TheInGameUI->placeBuildAvailable(thing, drawable)`.
    fn ui_place_build_available(&mut self, _thing: Option<ThingId>, _source: Option<DrawableId>) {}
    /// The unit specific sound of the button, with the local player index.
    fn play_unit_specific_sound(&mut self, _button: ButtonId) {}
    /// `TheUpgradeCenter->canAffordUpgrade(player, upgrade, displayReason = TRUE)`.
    fn can_afford_upgrade_with_reason(&mut self, _upgrade: UpgradeId) -> bool {
        true
    }
    /// `ProductionUpdateInterface::canQueueUpgrade`.
    fn can_queue_upgrade(&self, _obj: ObjectId, _upgrade: UpgradeId) -> CanMakeType {
        CanMakeType::Ok
    }
    /// `ProductionUpdateInterface::requestUniqueUnitID`; `None` without a production update.
    fn request_unique_unit_id(&mut self, _obj: ObjectId) -> Option<Int> {
        None
    }
    /// `ThingTemplate::getTemplateID`.
    fn thing_template_id(&self, thing: ThingId) -> Int {
        thing as Int
    }
    /// `UpgradeTemplate::getUpgradeNameKey`.
    fn upgrade_name_key(&self, upgrade: UpgradeId) -> Int {
        upgrade as Int
    }
    /// `setSpecialPowerConstructionCommandButton`.
    fn set_special_power_construction_button(&mut self, _obj: ObjectId, _button: Option<ButtonId>) {
    }
    /// `Object::markSingleUseCommandUsed`.
    fn mark_single_use_command_used(&mut self, _obj: ObjectId) {}
    /// `TheInGameUI->deselectAllDrawables()`.
    fn ui_deselect_all_drawables(&mut self) {}
    /// `TheInGameUI->selectDrawable` of the drawable of the object.
    fn ui_select_object_drawable(&mut self, _obj: ObjectId) {}
    /// `localPlayer->iterateObjects` with `isEquivalentTo(thing)`, in order.
    fn local_objects_equivalent_to(&self, _thing: ThingId) -> Vec<ObjectId> {
        Vec::new()
    }
    /// `pickAndPlayUnitVoiceResponse(selected, msg)`.
    fn voice_response(&mut self, _msg: GameMessageType, _weapon_slot: Option<WeaponSlotType>) {}
    /// `!player->hasScience(st) && playerHasPrereqsForScience && cost <= purchase points`.
    fn can_purchase_science(&self, _science: Int) -> bool {
        false
    }
    /// `TheGameLogic->findObjectByID(id)` finds the object.
    fn object_exists(&self, _id: ObjectId) -> bool {
        true
    }
    /// There is a local player.
    fn has_local_player(&self) -> bool {
        true
    }
}

impl ControlBar {
    /// `ControlBar::processCommandTransitionUI`.
    pub fn process_command_transition_ui(
        &mut self,
        host: &mut dyn CommandUiHost,
    ) -> CbCommandStatus {
        let have_object = self
            .current_drawable
            .and_then(|d| host.object_of_drawable(d))
            .and_then(|o| host.object(o))
            .is_some();
        if self.context != ControlBarContext::MultiSelect && !have_object {
            if !matches!(
                self.context,
                ControlBarContext::None
                    | ControlBarContext::ObserverInfo
                    | ControlBarContext::ObserverList
            ) {
                self.switch_to_context(host, ControlBarContext::None, None);
            }
            return CbCommandStatus::CommandNotUsed;
        }
        CbCommandStatus::CommandUsed
    }

    /// `ControlBar::processCommandUI`.
    pub fn process_command_ui(
        &mut self,
        host: &mut dyn CommandUiHost,
        target: ClickTarget,
    ) -> ClickOutcome {
        use GuiCommandType as G;
        let mut messages: Vec<GameMessage> = Vec::new();
        let not_used = |messages| ClickOutcome {
            status: CbCommandStatus::CommandNotUsed,
            messages,
        };
        let used = |messages| ClickOutcome {
            status: CbCommandStatus::CommandUsed,
            messages,
        };
        let button_id = match target {
            ClickTarget::Slot(i) => self.slots.get(i).and_then(|s| s.command),
            ClickTarget::Queue(i) => self.queue.get(i).and_then(|q| q.command),
            ClickTarget::Button(b) => Some(b),
        };
        let Some(bid) = button_id else {
            return not_used(messages);
        };
        let Some(button) = host.button(bid) else {
            return not_used(messages);
        };
        let global = matches!(
            button.command,
            G::PurchaseScience
                | G::SpecialPowerFromShortcut
                | G::SpecialPowerConstructFromShortcut
                | G::SelectAllUnitsOfType
        );
        let current_object = self
            .current_drawable
            .and_then(|d| host.object_of_drawable(d))
            .and_then(|o| host.object(o));
        if self.context != ControlBarContext::MultiSelect && !global && current_object.is_none() {
            if self.context != ControlBarContext::None {
                self.switch_to_context(host, ControlBarContext::None, None);
            }
            return not_used(messages);
        }
        host.set_flash_count(bid, 0);
        self.flash = false;

        let obj = if self.context != ControlBarContext::MultiSelect && !global {
            current_object
        } else {
            None
        };
        if let Some(o) = &obj {
            if button.has(opt::SINGLE_USE_COMMAND) {
                host.mark_single_use_command_used(o.id);
            }
        }
        host.ui_place_build_available(None, None);
        if host.has_local_player() {
            host.play_unit_specific_sound(bid);
        }
        let current_drawable = self.current_drawable;

        if button.has(opt::NEED_TARGET) {
            if button.has(opt::USES_MINE_CLEARING_WEAPONSET) {
                messages.push(GameMessage::new(
                    GameMessageType::MsgSetMineClearingDetail,
                    0,
                ));
            }
            host.ui_set_gui_command(Some(bid));
            return used(messages);
        }
        match button.command {
            G::DozerConstruct | G::SpecialPowerConstruct => {
                if current_drawable.is_none() {
                    return used(messages);
                }
                let Some(o) = &obj else {
                    return used(messages);
                };
                let thing = button.thing;
                if !Self::check_can_make(host, o.id, thing) {
                    return used(messages);
                }
                host.ui_place_build_available(thing, current_drawable);
                if button.command == G::SpecialPowerConstruct && o.production.is_some() {
                    host.set_special_power_construction_button(o.id, Some(bid));
                }
            }
            G::SpecialPowerConstructFromShortcut => {
                let Some(sp) = host.shortcut_power_object(&button) else {
                    return used(messages);
                };
                let Some(src) = host.object(sp) else {
                    return used(messages);
                };
                if !Self::check_can_make(host, src.id, button.thing) {
                    return used(messages);
                }
                host.ui_place_build_available(button.thing, src.drawable);
                if src.production.is_some() {
                    host.set_special_power_construction_button(src.id, Some(bid));
                }
            }
            G::DozerConstructCancel => {
                let Some(b) = &obj else {
                    return used(messages);
                };
                if !b.locally_controlled {
                    return used(messages);
                }
                messages.push(GameMessage::new(
                    GameMessageType::MsgDozerCancelConstruct,
                    0,
                ));
            }
            G::UnitBuild => {
                let Some(factory) = &obj else {
                    return used(messages);
                };
                let Some(thing) = button.thing else {
                    return used(messages);
                };
                match host.can_make_unit(factory.id, thing) {
                    CanMakeType::NoMoney => {
                        host.eva_insufficient_funds();
                        host.ui_message("GUI:NotEnoughMoneyToBuild");
                        return used(messages);
                    }
                    CanMakeType::QueueFull => {
                        host.ui_message("GUI:ProductionQueueFull");
                        return used(messages);
                    }
                    CanMakeType::ParkingPlacesFull => {
                        host.ui_message("GUI:ParkingPlacesFull");
                        return used(messages);
                    }
                    CanMakeType::MaxedOutForPlayer => {
                        host.ui_message("GUI:UnitMaxedOut");
                        return used(messages);
                    }
                    CanMakeType::Ok => {}
                    _ => return used(messages),
                }
                let Some(production_id) = host.request_unique_unit_id(factory.id) else {
                    return used(messages);
                };
                let mut msg = GameMessage::new(GameMessageType::MsgQueueUnitCreate, 0);
                msg.append_integer_argument(host.thing_template_id(thing));
                msg.append_integer_argument(production_id);
                messages.push(msg);
            }
            G::CancelUnitBuild => {
                let ClickTarget::Queue(i) = target else {
                    return used(messages);
                };
                if i >= MAX_BUILD_QUEUE_BUTTONS || self.queue[i].kind != QueueKind::Unit {
                    return used(messages);
                }
                let Some(production_id) = self.queue[i].production_id else {
                    return used(messages);
                };
                let Some(producer) = &obj else {
                    return used(messages);
                };
                if !producer.locally_controlled {
                    return used(messages);
                }
                let mut msg = GameMessage::new(GameMessageType::MsgCancelUnitCreate, 0);
                msg.append_integer_argument(production_id);
                messages.push(msg);
            }
            G::PlayerUpgrade | G::ObjectUpgrade => {
                let Some(up) = button.upgrade else {
                    return used(messages);
                };
                if button.command == G::PlayerUpgrade && obj.is_none() {
                    return used(messages);
                }
                if !host.can_afford_upgrade_with_reason(up) {
                    return used(messages);
                }
                if let Some(o) = &obj {
                    if o.production.is_some()
                        && host.can_queue_upgrade(o.id, up) == CanMakeType::QueueFull
                    {
                        host.ui_message("GUI:ProductionQueueFull");
                        return used(messages);
                    }
                    if button.command == G::ObjectUpgrade
                        && (host.object_has_upgrade(o.id, up)
                            || !host.object_affected_by_upgrade(o.id, up))
                    {
                        return used(messages);
                    }
                }
                let mut msg = GameMessage::new(GameMessageType::MsgQueueUpgrade, 0);
                msg.append_object_id_argument(obj.as_ref().map_or(ObjectId::INVALID, |o| o.id));
                msg.append_integer_argument(host.upgrade_name_key(up));
                messages.push(msg);
            }
            G::CancelUpgrade => {
                let ClickTarget::Queue(i) = target else {
                    return used(messages);
                };
                if i >= MAX_BUILD_QUEUE_BUTTONS || self.queue[i].kind != QueueKind::Upgrade {
                    return used(messages);
                }
                let (Some(up), Some(_producer)) = (self.queue[i].upgrade, &obj) else {
                    return used(messages);
                };
                let mut msg = GameMessage::new(GameMessageType::MsgCancelUpgrade, 0);
                msg.append_integer_argument(host.upgrade_name_key(up));
                messages.push(msg);
            }
            G::AttackMove => messages.push(GameMessage::new(
                GameMessageType::MsgMetaToggleAttackmove,
                0,
            )),
            G::Stop => messages.push(GameMessage::new(GameMessageType::MsgDoStop, 0)),
            G::SelectAllUnitsOfType => {
                if !host.has_local_player() {
                    return used(messages);
                }
                let Some(thing) = button.thing else {
                    return used(messages);
                };
                host.ui_deselect_all_drawables();
                let mut msg = GameMessage::new(GameMessageType::MsgCreateSelectedGroup, 0);
                msg.append_boolean_argument(1);
                for id in host.local_objects_equivalent_to(thing) {
                    msg.append_object_id_argument(id);
                    host.ui_select_object_drawable(id);
                }
                messages.push(msg);
            }
            G::Waypoints | G::SetRallyPoint | G::BeaconDelete => {}
            G::ExitContainer => {
                let ClickTarget::Slot(slot) = target else {
                    return used(messages);
                };
                let Some(id) = self.slots[slot].contained else {
                    return used(messages);
                };
                if !host.object_exists(id) {
                    self.slots[slot].contained = None;
                    return used(messages);
                }
                let mut msg = GameMessage::new(GameMessageType::MsgExit, 0);
                msg.append_object_id_argument(id);
                messages.push(msg);
            }
            G::Evacuate => {
                host.ui_set_gui_command(None);
                if !button.has(opt::NEED_TARGET_POS) {
                    host.voice_response(GameMessageType::MsgEvacuate, None);
                    messages.push(GameMessage::new(GameMessageType::MsgEvacuate, 0));
                }
            }
            G::ExecuteRailedTransport => {
                messages.push(GameMessage::new(
                    GameMessageType::MsgExecuteRailedTransport,
                    0,
                ));
            }
            G::HackInternet => {
                host.voice_response(GameMessageType::MsgInternetHack, None);
                messages.push(GameMessage::new(GameMessageType::MsgInternetHack, 0));
            }
            G::Sell => messages.push(GameMessage::new(GameMessageType::MsgSell, 0)),
            G::ToggleOvercharge => {
                messages.push(GameMessage::new(GameMessageType::MsgToggleOvercharge, 0))
            }
            G::Guard | G::GuardWithoutPursuit | G::GuardFlyingUnitsOnly | G::CombatDrop => {
                // "hmm, should never occur"
            }
            G::SwitchWeapon => {
                let mut msg = GameMessage::new(GameMessageType::MsgSwitchWeapons, 0);
                host.voice_response(GameMessageType::MsgSwitchWeapons, Some(button.weapon_slot));
                msg.append_integer_argument(button.weapon_slot as Int);
                messages.push(msg);
            }
            G::FireWeapon => {
                let mut msg = GameMessage::new(GameMessageType::MsgDoWeapon, 0);
                msg.append_integer_argument(button.weapon_slot as Int);
                msg.append_integer_argument(button.max_shots_to_fire);
                messages.push(msg);
            }
            G::SpecialPowerFromShortcut => {
                let Some(sp) = host.shortcut_power_object(&button) else {
                    return used(messages);
                };
                messages.push(Self::special_power_message(&button, sp));
            }
            G::SpecialPower => {
                messages.push(Self::special_power_message(&button, ObjectId::INVALID))
            }
            G::PurchaseScience => {
                let mut st = SCIENCE_INVALID;
                for &s in &button.sciences {
                    st = s;
                    if host.can_purchase_science(s) {
                        break;
                    }
                }
                if st == SCIENCE_INVALID {
                    self.switch_to_context(host, ControlBarContext::None, None);
                    return used(messages);
                }
                let mut msg = GameMessage::new(GameMessageType::MsgPurchaseScience, 0);
                msg.append_integer_argument(st);
                messages.push(msg);
                self.mark_ui_dirty();
            }
            // PLACE_BEACON has no case in the C++ switch: "Unknown command".
            _ => return not_used(messages),
        }
        used(messages)
    }

    /// The `canMakeUnit` answers every build-like command turns into a message for the player.
    fn check_can_make(
        host: &mut dyn CommandUiHost,
        builder: ObjectId,
        thing: Option<ThingId>,
    ) -> bool {
        let Some(thing) = thing else {
            return true;
        };
        match host.can_make_unit(builder, thing) {
            CanMakeType::NoMoney => {
                host.eva_insufficient_funds();
                host.ui_message("GUI:NotEnoughMoneyToBuild");
                false
            }
            CanMakeType::QueueFull => {
                host.ui_message("GUI:ProductionQueueFull");
                false
            }
            CanMakeType::ParkingPlacesFull => {
                host.ui_message("GUI:ParkingPlacesFull");
                false
            }
            CanMakeType::MaxedOutForPlayer => {
                host.ui_message("GUI:UnitMaxedOut");
                false
            }
            _ => true,
        }
    }

    /// `MSG_DO_SPECIAL_POWER`: the power id, the options and the source object.
    fn special_power_message(button: &CbButton, source: ObjectId) -> GameMessage {
        let mut msg = GameMessage::new(GameMessageType::MsgDoSpecialPower, 0);
        msg.append_integer_argument(button.special_power.unwrap_or(0));
        msg.append_integer_argument(button.options as Int);
        msg.append_object_id_argument(source);
        msg
    }
}
