//! `ControlBar` context switching and button states (slice U4 of
//! `docs/CLIENT_ARCHITECTURE_PLAN.md`): what the command bar shows for the selection.
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/ControlBar/`
//! `ControlBar.cpp` (`evaluateContextUI`, `switchToContext`, `update`),
//! `ControlBarCommand.cpp` (`populateCommand`, `populateBuildQueue`, `updateContextCommand`,
//! `getCommandAvailability`, the veterancy overlays, the transport inventory),
//! `ControlBarMultiSelect.cpp`, `ControlBarUnderConstruction.cpp`, `ControlBarBeacon.cpp`,
//! `ControlBarOCLTimer.cpp` and `ControlBarStructureInventory.cpp`.
//!
//! The windows are not here: the bar keeps, for each of the 18 command slots, what the C++
//! does to the window (hidden, enabled, not-ready and always-colour status, the check mark,
//! the overlay image, the button's command), and the same for the nine build queue slots.
//! Every question about the world goes through [`ControlBarHost`], answered with plain
//! records ([`CbObject`], [`CbButton`]), as [`crate::select_xlat::SelectionHost`] does.
//!
//! Not ported here: the purchase-science window, the special power shortcut bar, the observer
//! info and list contents, the control bar schemes and the tooltip layout (their windows and
//! art are U5/U6 work). A button slot that is a science-upgraded power copies the images and
//! text of the purchase button; that copy is a window detail and is recorded as
//! [`ButtonSlot::images_from`].
//!
//! No packet. Unit tests follow the C++ text (`control_bar_tests.rs`).

use zh_common::math::Coord3D;
use zh_common::types::{DrawableId, Int, ObjectId, UnsignedInt};
use zh_logic::modules::module::CanMakeType;
use zh_logic::object::weapon_set::WeaponSlotType;
use zh_logic::rules::command_button::{GuiCommandType, MAX_COMMANDS_PER_SET};

use crate::select_xlat::{kind_bit, KindMask};
use zh_logic::rules::kind_of::KindOfType;

/// `MAX_BUILD_QUEUE_BUTTONS`.
pub const MAX_BUILD_QUEUE_BUTTONS: usize = 9;
/// `MAX_STRUCTURE_INVENTORY_BUTTONS`.
pub const MAX_STRUCTURE_INVENTORY_BUTTONS: usize = 10;
/// `STOP_ID` and `EVACUATE_ID` of `ControlBarStructureInventory.cpp`.
pub const STRUCTURE_STOP_SLOT: usize = 10;
pub const STRUCTURE_EVACUATE_SLOT: usize = 11;
/// `LOGICFRAMES_PER_SECOND`.
pub const LOGIC_FRAMES_PER_SECOND: UnsignedInt = 30;

/// `CommandOption` bits (`ControlBar.h`; the names are in `COMMAND_OPTION_NAMES`).
pub mod opt {
    use zh_common::types::UnsignedInt;
    pub const NEED_TARGET_ENEMY_OBJECT: UnsignedInt = 1 << 0;
    pub const NEED_TARGET_NEUTRAL_OBJECT: UnsignedInt = 1 << 1;
    pub const NEED_TARGET_ALLY_OBJECT: UnsignedInt = 1 << 2;
    pub const NEED_TARGET_POS: UnsignedInt = 1 << 5;
    pub const NEED_UPGRADE: UnsignedInt = 1 << 6;
    pub const NEED_SPECIAL_POWER_SCIENCE: UnsignedInt = 1 << 7;
    pub const OK_FOR_MULTI_SELECT: UnsignedInt = 1 << 8;
    pub const CONTEXTMODE_COMMAND: UnsignedInt = 1 << 9;
    pub const CHECK_LIKE: UnsignedInt = 1 << 10;
    pub const OPTION_ONE: UnsignedInt = 1 << 13;
    pub const NOT_QUEUEABLE: UnsignedInt = 1 << 16;
    pub const SINGLE_USE_COMMAND: UnsignedInt = 1 << 17;
    pub const SCRIPT_ONLY: UnsignedInt = 1 << 19;
    pub const IGNORES_UNDERPOWERED: UnsignedInt = 1 << 20;
    pub const USES_MINE_CLEARING_WEAPONSET: UnsignedInt = 1 << 21;
    pub const MUST_BE_STOPPED: UnsignedInt = 1 << 23;
    /// `COMMAND_OPTION_NEED_TARGET`: enemy, neutral or ally object, a position, or the
    /// context mode.
    pub const NEED_TARGET: UnsignedInt = NEED_TARGET_ENEMY_OBJECT
        | NEED_TARGET_NEUTRAL_OBJECT
        | NEED_TARGET_ALLY_OBJECT
        | NEED_TARGET_POS
        | CONTEXTMODE_COMMAND;
}

/// `ControlBarContext`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ControlBarContext {
    #[default]
    None,
    Command,
    StructureInventory,
    Beacon,
    UnderConstruction,
    MultiSelect,
    ObserverInfo,
    ObserverList,
    OclTimer,
}

/// `CommandAvailability`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandAvailability {
    Restricted,
    Available,
    Active,
    Hidden,
    NotReady,
    CantAfford,
}

/// `VeterancyLevel` as far as the rank icons go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Overlay {
    #[default]
    None,
    Veteran,
    Elite,
    Heroic,
}

impl Overlay {
    /// `LEVEL_REGULAR` (0) is no icon; 1, 2 and 3 are veteran, elite and heroic.
    pub fn from_level(level: Int) -> Overlay {
        match level {
            1 => Overlay::Veteran,
            2 => Overlay::Elite,
            3 => Overlay::Heroic,
            _ => Overlay::None,
        }
    }
}

/// Index of a button in the host's list of buttons (the order of the INI).
pub type ButtonId = usize;
/// A `ThingTemplate` (`getTemplateID`), an `UpgradeTemplate` (`getUpgradeNameKey`) and a
/// `ScienceType`; `-1` is `SCIENCE_INVALID`.
pub type ThingId = u32;
pub type UpgradeId = u32;
pub type ScienceId = Int;
pub const SCIENCE_INVALID: ScienceId = -1;

/// The parts of a `CommandButton` the bar reads.
#[derive(Debug, Clone, PartialEq)]
pub struct CbButton {
    pub name: String,
    pub command: GuiCommandType,
    pub options: UnsignedInt,
    pub thing: Option<ThingId>,
    pub upgrade: Option<UpgradeId>,
    /// `getScienceVec`.
    pub sciences: Vec<ScienceId>,
    /// `getSpecialPowerTemplate()->getID()`; `None` without a template.
    pub special_power: Option<Int>,
    /// `SpecialPowerTemplate::getRequiredScience`; `SCIENCE_INVALID` when none.
    pub power_required_science: ScienceId,
    pub weapon_slot: WeaponSlotType,
    pub max_shots_to_fire: Int,
    /// `getFlashCount`.
    pub flash_count: Int,
}

impl CbButton {
    pub fn new(name: &str, command: GuiCommandType) -> Self {
        Self {
            name: name.to_owned(),
            command,
            options: 0,
            thing: None,
            upgrade: None,
            sciences: Vec::new(),
            special_power: None,
            power_required_science: SCIENCE_INVALID,
            weapon_slot: WeaponSlotType::Primary,
            max_shots_to_fire: 0x7fff_ffff,
            flash_count: 0,
        }
    }
    pub fn has(&self, option: UnsignedInt) -> bool {
        self.options & option != 0
    }
}

/// One entry of a production queue (`ProductionEntry`).
#[derive(Debug, Clone, PartialEq)]
pub enum CbProduction {
    /// A unit: its id, the template and the percent complete (0 to 100).
    Unit {
        production_id: Int,
        thing: ThingId,
        percent: Int,
    },
    /// An upgrade being researched.
    Upgrade { upgrade: UpgradeId, percent: Int },
}

/// The `ProductionUpdateInterface` of an object.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CbProductionQueue {
    pub entries: Vec<CbProduction>,
}

/// One object contained in a transport or garrisoned structure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CbContained {
    pub id: ObjectId,
    /// `Object::getVeterancyLevel` as a number.
    pub veterancy: Int,
}

/// The `ContainModuleInterface` of an object.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CbContain {
    pub contain_max: Int,
    pub contain_count: Int,
    pub extra_slots_in_use: Int,
    pub garrisonable: bool,
    pub displayed_on_control_bar: bool,
    /// `iterateContained`, in order.
    pub contained: Vec<CbContained>,
    /// Number of contained objects that are `KINDOF_CAN_RAPPEL`.
    pub rappellers: Int,
    /// `getApparentControllingPlayer` is a relationship to the local player, by the player
    /// of that team (`None` when there is no such player).
    pub apparent_relationship: Option<Relation>,
}

/// `Relationship` plus the facts the bar needs from `getRelationship`.
pub type Relation = zh_common::types::Relationship;

/// What the bar asks of an `Object` (and its `Drawable`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CbObject {
    pub id: ObjectId,
    pub drawable: Option<DrawableId>,
    pub kinds: KindMask,
    /// `isLocallyControlled`.
    pub locally_controlled: bool,
    /// `getControllingPlayer()->getRelationship`'s result to the local player for the team.
    pub relationship: Option<Relation>,
    /// `OBJECT_STATUS_SOLD`.
    pub sold: bool,
    /// `OBJECT_STATUS_UNDER_CONSTRUCTION`.
    pub under_construction: bool,
    /// `getConstructionPercent`, as the C++ int display.
    pub construction_percent: Int,
    /// `getCommandSetString()`; empty is none.
    pub command_set: String,
    /// `OBJECT_STATUS_SCRIPT_DISABLED` or `OBJECT_STATUS_SCRIPT_UNPOWERED`.
    pub script_disabled_or_unpowered: bool,
    /// `OBJECT_STATUS_SCRIPT_UNSELLABLE`.
    pub script_unsellable: bool,
    /// `isDisabledByType(DISABLED_UNMANNED)`.
    pub unmanned: bool,
    /// `isDisabledByType(DISABLED_SUBDUED)`.
    pub subdued: bool,
    /// `isDisabled()`.
    pub disabled: bool,
    /// `getDisabledFlags()` is exactly `DISABLED_UNDERPOWERED`.
    pub only_underpowered: bool,
    /// `hasSingleUseCommandBeenUsed`.
    pub single_use_used: bool,
    /// `getAI()` exists, and `isMoving()`.
    pub has_ai: bool,
    pub ai_moving: bool,
    /// `getAIUpdateInterface()->getDozerAIInterface()` exists.
    pub has_dozer_ai: bool,
    /// `dozerAI->isTaskPending(DOZER_TASK_BUILD)`.
    pub dozer_build_pending: bool,
    pub contain: Option<CbContain>,
    pub production: Option<CbProductionQueue>,
    /// `findUpdateModule("OCLUpdate")`.
    pub has_ocl_update: bool,
    /// `OCLUpdate::getRemainingFrames` and `getCountdownPercent` (0 to 1).
    pub ocl_remaining_frames: UnsignedInt,
    pub ocl_percent: f32,
    /// `getDockUpdateInterface()` exists and `isDockOpen`.
    pub dock_open: bool,
    /// An overcharge behaviour is active.
    pub overcharge_active: bool,
    /// `getVeterancyLevel`.
    pub veterancy: Int,
    /// The player's beacon template is this object's template.
    pub is_beacon: bool,
    /// `getDrawable()->getCaptionText()`: a beacon's text.
    pub caption: String,
    /// `getObjectExitInterface()->getRallyPoint()`.
    pub has_exit_interface: bool,
    pub rally_point: Option<Coord3D>,
    /// `getControllingPlayer()->getPlayerType() == PLAYER_COMPUTER`.
    pub controller_is_computer: bool,
    /// `getTemplate()` identity for the portrait.
    pub template: ThingId,
    /// `isEffectivelyDead`.
    pub dead: bool,
}

impl CbObject {
    pub fn is_kind_of(&self, k: KindOfType) -> bool {
        self.kinds & kind_bit(k) != 0
    }
}

/// `Weapon` state for `GUI_COMMAND_FIRE_WEAPON` and `SWITCH_WEAPON`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CbWeapon {
    /// `getWeaponInWeaponSlot(slot)` is not null.
    pub present: bool,
    /// `getClipReloadTime(obj) == 0`.
    pub no_clip_reload: bool,
    /// `getStatus() == READY_TO_FIRE`.
    pub ready_to_fire: bool,
    /// `getPossibleNextShotFrame()` is this frame or the one before.
    pub next_shot_now: bool,
    /// `getStatus() == RELOADING_CLIP`, with `getPercentReadyToFire() * 100`.
    pub reloading_clip: Option<Int>,
    /// `testWeaponSetFlag(WEAPONSET_MINE_CLEARING_DETAIL)`.
    pub mine_clearing_detail: bool,
}

/// What a special power module says about a button (`getCommandAvailability`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerState {
    /// No module for the template (the C++ asserts and goes on: available).
    NoModule,
    /// `!isReady()`, with `getPercentReady() * 100`.
    NotReady(Int),
    /// A `SpecialAbilityUpdate` exists and `isPowerCurrentlyInUse(command)`.
    AbilityInUse,
    /// A `SpecialAbilityUpdate` exists and is idle.
    AbilityIdle,
    /// `SPECIAL_CHANGE_BATTLE_PLANS` with a `BattlePlanUpdate` whose command option is set.
    BattlePlanActive,
    Ready,
}

/// `BuildableStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Buildable {
    Yes,
    IgnorePrerequisites,
    No,
    OnlyByAi,
}

/// What the bar asks of the world, `TheInGameUI`, `ThePlayerList` and the rules. The defaults
/// describe an empty world.
pub trait ControlBarHost {
    // ---- TheInGameUI
    fn select_count(&self) -> Int {
        0
    }
    /// `getAllSelectedDrawables`, in list order.
    fn selected_drawables(&self) -> Vec<DrawableId> {
        Vec::new()
    }
    /// `getSoloNexusSelectedDrawableID`.
    fn solo_nexus_drawable(&self) -> Option<DrawableId> {
        None
    }
    /// `areSelectedObjectsControllable`.
    fn selected_objects_controllable(&self) -> bool {
        true
    }
    /// `TheInGameUI->setRadiusCursorNone()`.
    fn radius_cursor_none(&mut self) {}
    /// `TheInGameUI->deselectDrawable`.
    fn deselect_drawable(&mut self, _id: DrawableId) {}
    // ---- objects
    fn object_of_drawable(&self, _id: DrawableId) -> Option<ObjectId> {
        None
    }
    fn object(&self, _id: ObjectId) -> Option<CbObject> {
        None
    }
    /// `ThePlayerList->getLocalPlayer()` and the current frame.
    fn logic_frame(&self) -> UnsignedInt {
        0
    }
    // ---- command sets and buttons
    fn button(&self, _id: ButtonId) -> Option<CbButton> {
        None
    }
    /// `findCommandSet(name)`: the button of each of the 18 slots.
    fn command_set(&self, _name: &str) -> Option<[Option<ButtonId>; MAX_COMMANDS_PER_SET]> {
        None
    }
    /// `findCommandButton(name)`.
    fn find_button(&self, _name: &str) -> Option<ButtonId> {
        None
    }
    // ---- the local player
    fn local_has_science(&self, _science: ScienceId) -> bool {
        false
    }
    fn local_can_build(&self, _thing: ThingId) -> bool {
        true
    }
    fn local_can_afford_build(&self, _thing: ThingId) -> bool {
        true
    }
    fn local_has_upgrade_complete(&self, _upgrade: UpgradeId) -> bool {
        false
    }
    fn local_has_upgrade_in_production(&self, _upgrade: UpgradeId) -> bool {
        false
    }
    fn can_afford_upgrade(&self, _upgrade: UpgradeId) -> bool {
        true
    }
    /// `UpgradeTemplate::getUpgradeType() == UPGRADE_TYPE_PLAYER`.
    fn upgrade_is_player_type(&self, _upgrade: UpgradeId) -> bool {
        true
    }
    fn object_has_upgrade(&self, _obj: ObjectId, _upgrade: UpgradeId) -> bool {
        false
    }
    fn object_affected_by_upgrade(&self, _obj: ObjectId, _upgrade: UpgradeId) -> bool {
        true
    }
    fn upgrade_in_queue(&self, _obj: ObjectId, _upgrade: UpgradeId) -> bool {
        false
    }
    fn buildable(&self, _thing: ThingId) -> Buildable {
        Buildable::Yes
    }
    /// `TheBuildAssistant->canMakeUnit(obj, thing)`.
    fn can_make_unit(&self, _obj: ObjectId, _thing: ThingId) -> CanMakeType {
        CanMakeType::Ok
    }
    fn weapon(&self, _obj: ObjectId, _slot: WeaponSlotType) -> CbWeapon {
        CbWeapon::default()
    }
    /// The slot of the current weapon of the object, when it is locally controlled and armed.
    fn current_weapon_slot(&self, _obj: ObjectId) -> Option<WeaponSlotType> {
        None
    }
    fn power_state(&self, _obj: ObjectId, _button: &CbButton) -> PowerState {
        PowerState::Ready
    }
    /// `findMostReadyShortcutSpecialPowerOfType` of the local player, for a button.
    fn shortcut_power_object(&self, _button: &CbButton) -> Option<ObjectId> {
        None
    }
    /// `HackInternetAIInterface::isHackingPackingOrUnpacking`.
    fn is_hacking_or_packing(&self, _obj: ObjectId) -> bool {
        false
    }
    /// `BattlePlanUpdate::getActiveBattlePlan() != PLANSTATUS_BOMBARDMENT`, when there is
    /// such an update.
    fn battle_plan_not_bombardment(&self, _obj: ObjectId) -> Option<bool> {
        None
    }
    /// The `VeterancyGainCreate` entries of a template: starting level and science required.
    fn thing_veterancy_gains(&self, _thing: ThingId) -> Vec<(Int, ScienceId)> {
        Vec::new()
    }
    /// `CommandButton::getFlashCount` and `setFlashCount` (a button is shared state).
    fn flash_count(&self, _id: ButtonId) -> Int {
        0
    }
    fn set_flash_count(&mut self, _id: ButtonId, _count: Int) {}
    /// The button of a purchase-science button for a science, found through the player
    /// template's rank 1, 3 and 8 command sets.
    fn purchase_button_for_science(&self, _science: ScienceId) -> Option<ButtonId> {
        None
    }
}

/// The window state the C++ gives one command button window.
#[derive(Debug, Clone, PartialEq)]
pub struct ButtonSlot {
    pub command: Option<ButtonId>,
    pub hidden: bool,
    pub enabled: bool,
    /// `WIN_STATUS_NOT_READY`.
    pub not_ready: bool,
    /// `WIN_STATUS_ALWAYS_COLOR`.
    pub always_color: bool,
    /// `WIN_STATUS_FLASHING`.
    pub flashing: bool,
    /// `WIN_STATUS_USE_OVERLAY_STATES`.
    pub use_overlay_states: bool,
    /// `GadgetCheckLikeButtonSetVisualCheck`.
    pub checked: bool,
    /// `GadgetButtonDrawOverlayImage`.
    pub overlay: Overlay,
    /// `GadgetButtonDrawInverseClock`: percent, when the button draws one.
    pub clock_percent: Option<Int>,
    /// The contained object a transport exit button stands for (`m_containData`).
    pub contained: Option<ObjectId>,
    /// The purchase-science button whose images and text this slot copies.
    pub images_from: Option<ButtonId>,
}

impl Default for ButtonSlot {
    fn default() -> Self {
        Self {
            command: None,
            hidden: true,
            enabled: true,
            not_ready: false,
            always_color: false,
            flashing: false,
            use_overlay_states: false,
            checked: false,
            overlay: Overlay::None,
            clock_percent: None,
            contained: None,
            images_from: None,
        }
    }
}

/// `ProductionType` of a queue slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QueueKind {
    #[default]
    Invalid,
    Unit,
    Upgrade,
}

/// One of the nine build queue buttons (`m_queueData` and its window).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QueueSlot {
    pub enabled: bool,
    pub use_overlay_states: bool,
    pub command: Option<ButtonId>,
    pub kind: QueueKind,
    pub production_id: Option<Int>,
    pub upgrade: Option<UpgradeId>,
    /// The template whose button image the slot shows (a unit) and its rank overlay.
    pub image_thing: Option<ThingId>,
    pub image_upgrade: Option<UpgradeId>,
    pub overlay: Overlay,
    /// `GadgetButtonDrawInverseClock` of the first slot.
    pub clock_percent: Option<Int>,
}

/// Which context parents are shown (`m_contextParent[ ... ]->winIsHidden()` inverted).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Parents {
    pub command: bool,
    pub build_queue: bool,
    pub beacon: bool,
    pub under_construction: bool,
    pub ocl_timer: bool,
    pub observer_info: bool,
    pub observer_list: bool,
}

/// What the beacon context shows (`populateBeacon`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BeaconPanel {
    pub shown: bool,
    /// The caption the text entry is filled with (`GadgetTextEntrySetText`).
    pub text: String,
}

/// `ControlBar`: the state of the command bar.
#[derive(Debug, Clone)]
pub struct ControlBar {
    pub context: ControlBarContext,
    pub current_drawable: Option<DrawableId>,
    pub ui_dirty: bool,
    pub parents: Parents,
    pub slots: [ButtonSlot; MAX_COMMANDS_PER_SET],
    pub queue: [QueueSlot; MAX_BUILD_QUEUE_BUTTONS],
    /// `m_commonCommands`.
    pub common_commands: [Option<ButtonId>; MAX_COMMANDS_PER_SET],
    /// `m_portrait`: the object whose portrait shows.
    pub portrait: Option<ObjectId>,
    pub rally_point: Option<Coord3D>,
    pub beacon: BeaconPanel,
    /// `m_displayedQueueCount`, `m_lastRecordedInventoryCount`, `m_displayedConstructPercent`
    /// and `m_displayedOCLTimerSeconds`.
    pub displayed_queue_count: Int,
    pub last_recorded_inventory_count: Int,
    pub displayed_construct_percent: Int,
    pub displayed_ocl_seconds: UnsignedInt,
    /// The text of the OCL timer: seconds and percent.
    pub ocl_timer: Option<(UnsignedInt, f32)>,
    /// `m_flash`.
    pub flash: bool,
    /// The button the under-construction panel and the OCL timer panel show.
    pub cancel_construction_button: Option<ButtonId>,
    pub ocl_button: Option<ButtonId>,
}

impl Default for ControlBar {
    fn default() -> Self {
        Self::new()
    }
}

impl ControlBar {
    pub fn new() -> Self {
        Self {
            context: ControlBarContext::None,
            current_drawable: None,
            ui_dirty: false,
            parents: Parents::default(),
            slots: std::array::from_fn(|_| ButtonSlot::default()),
            queue: std::array::from_fn(|_| QueueSlot::default()),
            common_commands: [None; MAX_COMMANDS_PER_SET],
            portrait: None,
            rally_point: None,
            beacon: BeaconPanel::default(),
            displayed_queue_count: 0,
            last_recorded_inventory_count: 0,
            displayed_construct_percent: -1,
            displayed_ocl_seconds: u32::MAX,
            ocl_timer: None,
            flash: false,
            cancel_construction_button: None,
            ocl_button: None,
        }
    }

    /// `markUIDirty`.
    pub fn mark_ui_dirty(&mut self) {
        self.ui_dirty = true;
    }

    /// `onDrawableSelected`; the caller clears the GUI command (`setGUICommand(nullptr)`).
    pub fn on_drawable_selected(&mut self) {
        self.mark_ui_dirty();
    }

    /// `onDrawableDeselected`; the caller clears the GUI command when nothing is left selected
    /// and cancels a pending placement.
    pub fn on_drawable_deselected(&mut self) {
        self.mark_ui_dirty();
    }

    fn current_object(&self, host: &dyn ControlBarHost) -> Option<CbObject> {
        let draw = self.current_drawable?;
        host.object(host.object_of_drawable(draw)?)
    }

    // ------------------------------------------------------------------ evaluateContextUI

    /// `ControlBar::evaluateContextUI`.
    pub fn evaluate_context_ui(&mut self, host: &mut dyn ControlBarHost) {
        self.ui_dirty = false;
        self.switch_to_context(host, ControlBarContext::None, None);
        if host.select_count() == 0 {
            return;
        }
        let selected = host.selected_drawables();
        if selected.is_empty() {
            return;
        }
        if !host.selected_objects_controllable() {
            let draw = selected[0];
            let Some(oid) = host.object_of_drawable(draw) else {
                return;
            };
            let Some(obj) = host.object(oid) else {
                return;
            };
            if obj.is_beacon {
                self.switch_to_context(host, ControlBarContext::Beacon, Some(draw));
            } else {
                self.switch_to_context(host, ControlBarContext::None, Some(draw));
            }
            match &obj.contain {
                Some(c) if c.contain_max > 0 => {
                    let Some(relation) = c.apparent_relationship.or(obj.relationship) else {
                        return;
                    };
                    // The only case a non-controlled bar shows is a neutral garrisonable structure.
                    if !c.garrisonable || relation != Relation::Neutral {
                        return;
                    }
                }
                _ => return,
            }
        }

        let draw_to_evaluate: Option<DrawableId>;
        let multi_select;
        if host.select_count() > 1 {
            draw_to_evaluate = host.solo_nexus_drawable();
            multi_select = draw_to_evaluate.is_none();
        } else {
            draw_to_evaluate = Some(selected[0]);
            multi_select = false;
        }

        if multi_select {
            self.switch_to_context(host, ControlBarContext::MultiSelect, None);
        } else if let Some(draw) = draw_to_evaluate {
            let Some(oid) = host.object_of_drawable(draw) else {
                return;
            };
            let Some(obj) = host.object(oid) else {
                return;
            };
            if obj.sold {
                return;
            }
            if obj.under_construction {
                self.switch_to_context(host, ControlBarContext::UnderConstruction, Some(draw));
                return;
            }
            let garrisonable = obj.contain.as_ref().is_some_and(|c| c.garrisonable);
            if garrisonable && obj.command_set.is_empty() {
                // Graft the inventory of a garrisoned structure only when it is ours or neutral.
                let neutral = obj.relationship == Some(Relation::Neutral);
                if obj.locally_controlled || neutral {
                    self.switch_to_context(host, ControlBarContext::StructureInventory, Some(draw));
                }
            } else if obj.has_ocl_update {
                self.switch_to_context(host, ControlBarContext::OclTimer, Some(draw));
            } else if !obj.command_set.is_empty() {
                self.switch_to_context(host, ControlBarContext::Command, Some(draw));
            } else if obj.is_beacon {
                self.switch_to_context(host, ControlBarContext::Beacon, Some(draw));
            } else {
                self.switch_to_context(host, ControlBarContext::None, Some(draw));
            }
        }
    }

    // ------------------------------------------------------------------ switchToContext

    /// `ControlBar::switchToContext`.
    pub fn switch_to_context(
        &mut self,
        host: &mut dyn ControlBarHost,
        context: ControlBarContext,
        draw: Option<DrawableId>,
    ) {
        let obj_id = draw.and_then(|d| host.object_of_drawable(d));
        self.portrait = obj_id;
        host.radius_cursor_none();
        self.current_drawable = draw;
        let mut parents = Parents::default();
        match context {
            ControlBarContext::None => {
                for s in &mut self.slots {
                    s.flashing = false;
                }
                self.portrait = obj_id;
                self.rally_point = None;
            }
            ControlBarContext::Command => {
                parents.command = true;
                self.parents = parents;
                if let Some(obj) = obj_id.and_then(|o| host.object(o)) {
                    self.populate_command(host, &obj);
                    if obj
                        .production
                        .as_ref()
                        .is_some_and(|p| !p.entries.is_empty())
                    {
                        self.parents.build_queue = true;
                        self.populate_build_queue(host, &obj);
                        self.portrait = None;
                    } else {
                        self.portrait = Some(obj.id);
                    }
                }
                self.context = context;
                return;
            }
            ControlBarContext::StructureInventory => {
                parents.command = true;
                self.parents = parents;
                if let Some(obj) = obj_id.and_then(|o| host.object(o)) {
                    self.populate_structure_inventory(host, &obj);
                }
                self.context = context;
                return;
            }
            ControlBarContext::Beacon => {
                parents.beacon = true;
                self.parents = parents;
                if let Some(obj) = obj_id.and_then(|o| host.object(o)) {
                    self.portrait = Some(obj.id);
                    self.beacon.shown = obj.locally_controlled;
                    self.beacon.text = obj.caption.clone();
                }
                self.context = context;
                return;
            }
            ControlBarContext::UnderConstruction => {
                parents.under_construction = true;
                self.parents = parents;
                if let Some(obj) = obj_id.and_then(|o| host.object(o)) {
                    self.populate_under_construction(host, &obj);
                }
                self.context = context;
                return;
            }
            ControlBarContext::OclTimer => {
                parents.ocl_timer = true;
                self.parents = parents;
                if let Some(obj) = obj_id.and_then(|o| host.object(o)) {
                    self.populate_ocl_timer(host, &obj);
                }
                self.context = context;
                return;
            }
            ControlBarContext::MultiSelect => {
                parents.command = true;
                self.parents = parents;
                self.populate_multi_select(host);
                self.context = context;
                return;
            }
            ControlBarContext::ObserverList => parents.observer_list = true,
            ControlBarContext::ObserverInfo => parents.observer_info = true,
        }
        self.parents = parents;
        self.context = context;
    }

    // ------------------------------------------------------------------ populateCommand

    fn hide_all_slots(&mut self) {
        for s in &mut self.slots {
            s.hidden = true;
        }
    }

    fn set_control_command(&mut self, slot: usize, button: Option<ButtonId>) {
        let s = &mut self.slots[slot];
        s.command = button;
        s.images_from = None;
    }

    /// `ControlBar::populateCommand`.
    pub fn populate_command(&mut self, host: &mut dyn ControlBarHost, obj: &CbObject) {
        self.reset_contain_data();
        self.reset_build_queue_data();
        let Some(set) = host.command_set(&obj.command_set) else {
            self.hide_all_slots();
            return;
        };
        if obj
            .contain
            .as_ref()
            .is_some_and(|c| c.displayed_on_control_bar)
        {
            self.do_transport_inventory_ui(host, obj, &set);
        }
        for i in 0..MAX_COMMANDS_PER_SET {
            let Some(bid) = set[i] else {
                self.slots[i].hidden = true;
                continue;
            };
            let Some(button) = host.button(bid) else {
                self.slots[i].hidden = true;
                continue;
            };
            if button.has(opt::SCRIPT_ONLY) {
                self.slots[i].hidden = true;
                continue;
            }
            if button.command == GuiCommandType::ExitContainer {
                continue;
            }
            self.slots[i].hidden = false;
            self.slots[i].enabled = true;
            self.set_control_command(i, Some(bid));
            if !button.has(opt::NEED_SPECIAL_POWER_SCIENCE) {
                continue;
            }
            if button.power_required_science == SCIENCE_INVALID {
                continue;
            }
            if matches!(
                button.command,
                GuiCommandType::PurchaseScience
                    | GuiCommandType::PlayerUpgrade
                    | GuiCommandType::ObjectUpgrade
            ) {
                continue;
            }
            if !host.local_has_science(button.power_required_science) {
                self.slots[i].hidden = true;
                continue;
            }
            // The best science of the chain the player has: the first gap ends the walk.
            let mut best: Option<usize> = None;
            for (k, &science) in button.sciences.iter().enumerate() {
                if host.local_has_science(science) {
                    best = Some(k);
                } else {
                    break;
                }
            }
            if let Some(k) = best {
                self.slots[i].images_from = host.purchase_button_for_science(button.sciences[k]);
            }
        }
        self.show_rally_point(obj.rally_point.filter(|_| obj.has_exit_interface));
        self.update_context_command(host);
    }

    /// `showRallyPoint`: the bar remembers the point the world shows.
    pub fn show_rally_point(&mut self, loc: Option<Coord3D>) {
        self.rally_point = loc;
    }

    fn reset_contain_data(&mut self) {
        for s in &mut self.slots {
            s.contained = None;
        }
    }

    fn reset_build_queue_data(&mut self) {
        for q in &mut self.queue {
            *q = QueueSlot::default();
        }
    }

    /// `ControlBar::doTransportInventoryUI`.
    fn do_transport_inventory_ui(
        &mut self,
        host: &mut dyn ControlBarHost,
        transport: &CbObject,
        set: &[Option<ButtonId>; MAX_COMMANDS_PER_SET],
    ) {
        let Some(contain) = &transport.contain else {
            return;
        };
        let transport_max = contain.contain_max - contain.extra_slots_in_use;
        let mut first: Option<usize> = None;
        let mut last: Option<usize> = None;
        let mut count = 0;
        for i in 0..MAX_COMMANDS_PER_SET {
            let Some(bid) = set[i] else { continue };
            let Some(button) = host.button(bid) else {
                continue;
            };
            if button.command != GuiCommandType::ExitContainer {
                continue;
            }
            first.get_or_insert(i);
            last = Some(i);
            count += 1;
            let s = &mut self.slots[i];
            s.hidden = false;
            s.enabled = false;
            s.overlay = Overlay::None;
            if transport.unmanned {
                s.hidden = true;
            }
            if count > transport_max {
                s.hidden = true;
            }
            self.set_control_command(i, Some(bid));
        }
        if let (Some(first), Some(last)) = (first, last) {
            let mut at = first;
            for c in &contain.contained {
                if at > last {
                    break; // "not enough GUI slots" in the C++ (an assertion)
                }
                let s = &mut self.slots[at];
                s.contained = Some(c.id);
                s.overlay = Overlay::from_level(c.veterancy);
                s.enabled = true;
                at += 1;
            }
        }
        self.last_recorded_inventory_count = contain.contain_count;
    }

    // ------------------------------------------------------------------ build queue

    /// `ControlBar::populateBuildQueue`.
    pub fn populate_build_queue(&mut self, host: &mut dyn ControlBarHost, producer: &CbObject) {
        let cancel_unit = host.find_button("Command_CancelUnitCreate");
        let cancel_upgrade = host.find_button("Command_CancelUpgradeCreate");
        self.reset_build_queue_data();
        let Some(pu) = &producer.production else {
            return;
        };
        for (i, entry) in pu.entries.iter().enumerate() {
            if i >= MAX_BUILD_QUEUE_BUTTONS {
                break;
            }
            let q = &mut self.queue[i];
            match entry {
                CbProduction::Unit {
                    production_id,
                    thing,
                    ..
                } => {
                    q.command = cancel_unit;
                    q.kind = QueueKind::Unit;
                    q.production_id = Some(*production_id);
                    q.enabled = true;
                    q.use_overlay_states = true;
                    q.image_thing = Some(*thing);
                    q.overlay = Self::overlay_for_thing(host, *thing);
                }
                CbProduction::Upgrade { upgrade, .. } => {
                    q.command = cancel_upgrade;
                    q.kind = QueueKind::Upgrade;
                    q.upgrade = Some(*upgrade);
                    q.enabled = true;
                    q.use_overlay_states = true;
                    q.image_upgrade = Some(*upgrade);
                }
            }
        }
        self.displayed_queue_count = pu.entries.len() as Int;
    }

    // ------------------------------------------------------------------ overlays

    /// `calculateVeterancyOverlayForThing`: the highest starting level of the template's
    /// `VeterancyGainCreate` modules the local player has the science for.
    pub fn overlay_for_thing(host: &dyn ControlBarHost, thing: ThingId) -> Overlay {
        let mut level = 0;
        for (starting, science) in host.thing_veterancy_gains(thing) {
            if (science == SCIENCE_INVALID || host.local_has_science(science)) && starting > level {
                level = starting;
            }
        }
        Overlay::from_level(level)
    }

    // ------------------------------------------------------------------ updateContextCommand

    /// `ControlBar::updateContextCommand`.
    pub fn update_context_command(&mut self, host: &mut dyn ControlBarHost) {
        let obj = self.current_object(host);
        if let Some(o) = &obj {
            if let Some(c) = &o.contain {
                if c.contain_max > 0 && self.last_recorded_inventory_count != c.contain_count {
                    self.last_recorded_inventory_count = c.contain_count;
                    self.evaluate_context_ui(host);
                }
            }
        }
        let has_first = obj
            .as_ref()
            .and_then(|o| o.production.as_ref())
            .is_some_and(|p| !p.entries.is_empty());
        if !self.parents.build_queue {
            if has_first {
                self.portrait = None;
                self.parents.build_queue = true;
                if let Some(o) = &obj {
                    self.populate_build_queue(host, o);
                }
            }
        } else if obj.as_ref().and_then(|o| o.production.as_ref()).is_some() && !has_first {
            self.parents.build_queue = false;
            self.portrait = obj.as_ref().map(|o| o.id);
        }
        if self.parents.build_queue {
            self.portrait = None;
            if let Some(pu) = obj.as_ref().and_then(|o| o.production.as_ref()) {
                if pu.entries.len() as Int != self.displayed_queue_count {
                    self.populate_build_queue(host, obj.as_ref().unwrap());
                }
                if let Some(first) = pu.entries.first() {
                    let pct = match first {
                        CbProduction::Unit { percent, .. }
                        | CbProduction::Upgrade { percent, .. } => *percent,
                    };
                    self.queue[0].clock_percent = Some(pct);
                }
            }
        }
        for i in 0..MAX_COMMANDS_PER_SET {
            if self.slots[i].hidden {
                continue;
            }
            let Some(bid) = self.slots[i].command else {
                continue;
            };
            let Some(button) = host.button(bid) else {
                continue;
            };
            self.slots[i].not_ready = false;
            self.slots[i].always_color = false;
            let (availability, clock) =
                self.get_command_availability(host, &button, obj.as_ref(), false);
            if clock.is_some() {
                self.slots[i].clock_percent = clock;
            }
            self.apply_availability(i, availability);
            if button.command != GuiCommandType::ExitContainer {
                self.slots[i].overlay = match button.thing {
                    Some(t) => Self::overlay_for_thing(host, t),
                    None => Overlay::None,
                };
            }
            if button.has(opt::CHECK_LIKE) {
                self.slots[i].checked = availability == CommandAvailability::Active;
            }
        }
    }

    fn apply_availability(&mut self, i: usize, availability: CommandAvailability) {
        let s = &mut self.slots[i];
        match availability {
            CommandAvailability::Hidden => s.hidden = true,
            CommandAvailability::Restricted => s.enabled = false,
            CommandAvailability::NotReady => {
                s.enabled = false;
                s.not_ready = true;
            }
            CommandAvailability::CantAfford => {
                s.enabled = false;
                s.always_color = true;
            }
            _ => s.enabled = true,
        }
    }

    // ------------------------------------------------------------------ getCommandAvailability

    /// `ControlBar::getCommandAvailability`, plus the percent of the inverse clock it draws on
    /// the button (`GadgetButtonDrawInverseClock`), when it draws one.
    pub fn get_command_availability(
        &self,
        host: &dyn ControlBarHost,
        command: &CbButton,
        obj: Option<&CbObject>,
        force_disabled_evaluation: bool,
    ) -> (CommandAvailability, Option<Int>) {
        use CommandAvailability as A;
        use GuiCommandType as G;
        let shortcut_obj;
        let mut obj = obj;
        if matches!(
            command.command,
            G::SpecialPowerFromShortcut | G::SpecialPowerConstructFromShortcut
        ) {
            shortcut_obj = host
                .shortcut_power_object(command)
                .and_then(|o| host.object(o));
            obj = shortcut_obj.as_ref();
        }
        let Some(obj) = obj else {
            return (A::Hidden, None);
        };
        if obj.script_disabled_or_unpowered || obj.unmanned {
            return (A::Hidden, None);
        }
        if obj.single_use_used {
            return (A::Restricted, None);
        }
        if command.has(opt::MUST_BE_STOPPED) && obj.has_ai && obj.ai_moving {
            return (A::Restricted, None);
        }
        let mut disabled = obj.disabled;
        if disabled && command.has(opt::IGNORES_UNDERPOWERED) && obj.only_underpowered {
            disabled = false;
        }
        if disabled && !force_disabled_evaluation {
            if !matches!(
                command.command,
                G::Sell
                    | G::Evacuate
                    | G::ExitContainer
                    | G::BeaconDelete
                    | G::SetRallyPoint
                    | G::Stop
                    | G::SwitchWeapon
            ) {
                let (again, _) = self.get_command_availability(host, command, Some(obj), true);
                if again == A::Hidden {
                    return (A::Hidden, None);
                }
                return (A::Restricted, None);
            }
        }
        if command.has(opt::NEED_UPGRADE) {
            if let Some(up) = command.upgrade {
                if host.upgrade_is_player_type(up) {
                    if !host.local_has_upgrade_complete(up) {
                        return (A::Restricted, None);
                    }
                } else if !host.object_has_upgrade(obj.id, up) {
                    return (A::Restricted, None);
                }
            }
        }
        let pu = obj.production.as_ref();
        if pu.is_some_and(|p| !p.entries.is_empty()) && command.has(opt::NOT_QUEUEABLE) {
            return (A::Restricted, None);
        }
        let queue_maxed = pu.is_some_and(|p| p.entries.len() == MAX_BUILD_QUEUE_BUTTONS);
        let buildable_hidden = |thing: Option<ThingId>| {
            thing.is_some_and(|t| {
                let b = host.buildable(t);
                b == Buildable::No || (b == Buildable::OnlyByAi && !obj.controller_is_computer)
            })
        };
        match command.command {
            G::DozerConstruct => {
                if buildable_hidden(command.thing) {
                    return (A::Hidden, None);
                }
                if !obj.is_kind_of(KindOfType::Dozer) {
                    return (A::Restricted, None);
                }
                if !obj.has_ai || !obj.has_dozer_ai || obj.dozer_build_pending {
                    return (A::Restricted, None);
                }
                if let Some(t) = command.thing {
                    if !host.local_can_build(t) || !host.local_can_afford_build(t) {
                        return (A::Restricted, None);
                    }
                }
            }
            G::Sell => {
                if obj.script_unsellable {
                    return (A::Hidden, None);
                }
                if obj.subdued {
                    return (A::Restricted, None);
                }
            }
            G::UnitBuild => {
                if buildable_hidden(command.thing) {
                    return (A::Hidden, None);
                }
                if queue_maxed {
                    return (A::Restricted, None);
                }
                if let Some(t) = command.thing {
                    if !host.local_can_build(t) {
                        return (A::Restricted, None);
                    }
                    match host.can_make_unit(obj.id, t) {
                        CanMakeType::MaxedOutForPlayer
                        | CanMakeType::ParkingPlacesFull
                        | CanMakeType::NoMoney => return (A::Restricted, None),
                        _ => {}
                    }
                }
            }
            G::PlayerUpgrade => {
                if queue_maxed {
                    return (A::Restricted, None);
                }
                if let Some(up) = command.upgrade {
                    if host.local_has_upgrade_complete(up)
                        || host.local_has_upgrade_in_production(up)
                    {
                        return (A::CantAfford, None);
                    }
                    if !host.can_afford_upgrade(up) {
                        return (A::Restricted, None);
                    }
                }
                if command.sciences.iter().any(|&s| !host.local_has_science(s)) {
                    return (A::Restricted, None);
                }
            }
            G::ObjectUpgrade => {
                if queue_maxed {
                    return (A::Restricted, None);
                }
                if pu.is_none() {
                    return (A::Restricted, None);
                }
                if let Some(up) = command.upgrade {
                    if host.object_has_upgrade(obj.id, up)
                        || host.upgrade_in_queue(obj.id, up)
                        || !host.object_affected_by_upgrade(obj.id, up)
                    {
                        return (A::CantAfford, None);
                    }
                    if !host.can_afford_upgrade(up) {
                        return (A::Restricted, None);
                    }
                }
                if command.sciences.iter().any(|&s| !host.local_has_science(s)) {
                    return (A::Restricted, None);
                }
            }
            G::FireWeapon => {
                if !obj.has_ai {
                    return (A::Restricted, None);
                }
                let w = host.weapon(obj.id, command.weapon_slot);
                if w.present && w.no_clip_reload {
                    return (A::Available, None);
                }
                if !w.present || !w.ready_to_fire || w.next_shot_now {
                    if w.present {
                        return (A::NotReady, w.reloading_clip);
                    }
                    if command.has(opt::USES_MINE_CLEARING_WEAPONSET) && !w.mine_clearing_detail {
                        return (A::Available, None);
                    }
                    return (A::Restricted, None);
                }
            }
            G::CombatDrop => {
                let rappellers = obj.contain.as_ref().map_or(0, |c| c.rappellers);
                if rappellers <= 0 {
                    return (A::Restricted, None);
                }
            }
            G::ExitContainer => {
                if obj.subdued {
                    return (A::Restricted, None);
                }
            }
            G::Evacuate => {
                if obj.contain.as_ref().map_or(true, |c| c.contain_count <= 0) {
                    return (A::Restricted, None);
                }
                if obj.subdued {
                    return (A::Restricted, None);
                }
            }
            G::ExecuteRailedTransport => {
                if !obj.dock_open {
                    return (A::Restricted, None);
                }
            }
            G::SpecialPower
            | G::SpecialPowerFromShortcut
            | G::SpecialPowerConstruct
            | G::SpecialPowerConstructFromShortcut => match host.power_state(obj.id, command) {
                PowerState::NotReady(percent) => return (A::NotReady, Some(percent)),
                PowerState::AbilityInUse => return (A::Restricted, None),
                PowerState::BattlePlanActive => return (A::Active, None),
                PowerState::NoModule | PowerState::AbilityIdle | PowerState::Ready => {}
            },
            G::ToggleOvercharge => {
                if obj.overcharge_active {
                    return (A::Active, None);
                }
            }
            G::SwitchWeapon => {
                if !host.weapon(obj.id, command.weapon_slot).present {
                    return (A::Restricted, None);
                }
                for d in host.selected_drawables() {
                    let Some(oid) = host.object_of_drawable(d) else {
                        continue;
                    };
                    if let Some(slot) = host.current_weapon_slot(oid) {
                        if slot != command.weapon_slot {
                            return (A::Available, None);
                        }
                    }
                }
                return (A::Active, None);
            }
            G::HackInternet => {
                if obj.has_ai && host.is_hacking_or_packing(obj.id) {
                    return (A::Restricted, None);
                }
                return (A::Available, None);
            }
            G::Stop => {
                if !command.has(opt::OPTION_ONE) {
                    return (A::Available, None);
                }
                if host.battle_plan_not_bombardment(obj.id) == Some(true) {
                    return (A::Restricted, None);
                }
                return (A::Available, None);
            }
            G::SelectAllUnitsOfType => return (A::Available, None),
            _ => {}
        }
        (A::Available, None)
    }

    // ------------------------------------------------------------------ multi select

    /// `ControlBar::addCommonCommands`.
    fn add_common_commands(&mut self, host: &mut dyn ControlBarHost, obj: &CbObject, first: bool) {
        if obj.is_kind_of(KindOfType::IgnoredInGui) {
            return;
        }
        let Some(set) = host.command_set(&obj.command_set) else {
            for i in 0..MAX_COMMANDS_PER_SET {
                self.common_commands[i] = None;
                self.slots[i].hidden = true;
            }
            return;
        };
        if first {
            for i in 0..MAX_COMMANDS_PER_SET {
                let Some(bid) = set[i] else { continue };
                let Some(command) = host.button(bid) else {
                    continue;
                };
                if command.has(opt::OK_FOR_MULTI_SELECT) {
                    self.common_commands[i] = Some(bid);
                    self.slots[i].hidden = false;
                    self.slots[i].enabled = true;
                    self.set_control_command(i, Some(bid));
                }
            }
        } else {
            for i in 0..MAX_COMMANDS_PER_SET {
                let command = set[i];
                let is_attack_move = |b: Option<ButtonId>| {
                    b.and_then(|b| host.button(b))
                        .is_some_and(|b| b.command == GuiCommandType::AttackMove)
                };
                let attack_move =
                    is_attack_move(command) || is_attack_move(self.common_commands[i]);
                if attack_move && self.common_commands[i].is_none() {
                    self.common_commands[i] = command;
                    self.slots[i].hidden = false;
                    self.slots[i].enabled = true;
                    self.set_control_command(i, command);
                } else if command != self.common_commands[i] && !attack_move {
                    self.common_commands[i] = None;
                    self.slots[i].hidden = true;
                }
            }
        }
    }

    /// `ControlBar::populateMultiSelect`.
    pub fn populate_multi_select(&mut self, host: &mut dyn ControlBarHost) {
        // resetCommonCommandData
        for i in 0..MAX_COMMANDS_PER_SET {
            self.common_commands[i] = None;
            self.slots[i].overlay = Overlay::None;
        }
        self.hide_all_slots();
        let mut first = true;
        let mut portrait_obj: Option<ObjectId> = None;
        for d in host.selected_drawables() {
            let Some(oid) = host.object_of_drawable(d) else {
                continue;
            };
            let Some(obj) = host.object(oid) else {
                continue;
            };
            if obj.is_kind_of(KindOfType::IgnoredInGui) {
                continue;
            }
            if !obj.sold {
                self.add_common_commands(host, &obj, first);
                first = false;
                if portrait_obj.is_none() {
                    portrait_obj = Some(obj.id);
                }
            }
        }
        self.portrait = portrait_obj;
    }

    /// `ControlBar::updateContextMultiSelect`.
    pub fn update_context_multi_select(&mut self, host: &mut dyn ControlBarHost) {
        let mut can_do = [0i32; MAX_COMMANDS_PER_SET];
        for d in host.selected_drawables() {
            let Some(oid) = host.object_of_drawable(d) else {
                continue;
            };
            let Some(obj) = host.object(oid) else {
                continue;
            };
            if obj.is_kind_of(KindOfType::IgnoredInGui) {
                continue;
            }
            for i in 0..MAX_COMMANDS_PER_SET {
                if self.slots[i].hidden {
                    continue;
                }
                let Some(bid) = self.slots[i].command else {
                    continue;
                };
                let Some(button) = host.button(bid) else {
                    continue;
                };
                let (availability, _) =
                    self.get_command_availability(host, &button, Some(&obj), false);
                self.slots[i].not_ready = false;
                self.slots[i].always_color = false;
                self.apply_availability(i, availability);
                if button.has(opt::CHECK_LIKE) {
                    self.slots[i].checked = availability == CommandAvailability::Active;
                }
                if matches!(
                    availability,
                    CommandAvailability::Available | CommandAvailability::Active
                ) {
                    can_do[i] += 1;
                }
            }
        }
        for i in 0..MAX_COMMANDS_PER_SET {
            if self.slots[i].hidden || self.common_commands[i].is_none() {
                continue;
            }
            self.slots[i].enabled = can_do[i] > 0;
        }
    }

    // ------------------------------------------------------------------ other contexts

    /// `ControlBar::populateUnderConstruction`.
    fn populate_under_construction(&mut self, host: &mut dyn ControlBarHost, obj: &CbObject) {
        // the cancel button, `ControlBar.wnd:ButtonCancelConstruction`, lives in the context parent
        self.cancel_construction_button = host.find_button("Command_CancelConstruction");
        self.update_construction_text(obj);
        self.portrait = Some(obj.id);
        if obj.has_exit_interface {
            self.show_rally_point(obj.rally_point);
        }
    }

    /// `updateConstructionTextDisplay`.
    fn update_construction_text(&mut self, obj: &CbObject) {
        self.displayed_construct_percent = obj.construction_percent;
    }

    /// `ControlBar::updateContextUnderConstruction`.
    pub fn update_context_under_construction(&mut self, host: &mut dyn ControlBarHost) {
        let Some(obj) = self.current_object(host) else {
            return;
        };
        if !obj.under_construction {
            self.evaluate_context_ui(host);
            return;
        }
        if self.displayed_construct_percent != obj.construction_percent {
            self.update_construction_text(&obj);
        }
    }

    /// `ControlBar::populateOCLTimer`.
    fn populate_ocl_timer(&mut self, host: &mut dyn ControlBarHost, obj: &CbObject) {
        let tech = obj.is_kind_of(KindOfType::TechBuilding);
        self.ocl_button = if !tech {
            host.find_button("Command_Sell")
        } else if obj.is_kind_of(KindOfType::AutoRallyPoint) {
            self.show_rally_point(obj.rally_point.filter(|_| obj.has_exit_interface));
            host.find_button("Command_SetRallyPoint")
        } else {
            None
        };
        self.update_context_ocl_timer(host);
        self.portrait = Some(obj.id);
    }

    /// `ControlBar::updateContextOCLTimer`.
    pub fn update_context_ocl_timer(&mut self, host: &mut dyn ControlBarHost) {
        let Some(obj) = self.current_object(host) else {
            return;
        };
        let seconds = obj.ocl_remaining_frames / LOGIC_FRAMES_PER_SECOND;
        if self.displayed_ocl_seconds != seconds {
            self.displayed_ocl_seconds = seconds;
            self.ocl_timer = Some((seconds, obj.ocl_percent));
        }
    }

    /// `ControlBar::populateStructureInventory`.
    fn populate_structure_inventory(&mut self, host: &mut dyn ControlBarHost, building: &CbObject) {
        self.reset_contain_data();
        self.hide_all_slots();
        let Some(contain) = &building.contain else {
            return;
        };
        let evacuate = host.find_button("Command_Evacuate");
        let stop = host.find_button("Command_Stop");
        let exit = host.find_button("Command_StructureExit");
        self.set_control_command(STRUCTURE_EVACUATE_SLOT, evacuate);
        self.slots[STRUCTURE_EVACUATE_SLOT].enabled = false;
        self.set_control_command(STRUCTURE_STOP_SLOT, stop);
        self.slots[STRUCTURE_STOP_SLOT].enabled = false;
        for i in 0..MAX_STRUCTURE_INVENTORY_BUTTONS {
            let s = &mut self.slots[i];
            s.hidden = false;
            s.enabled = false;
            s.always_color = true;
            s.not_ready = false;
            s.overlay = Overlay::None;
            s.command = exit;
            if (i as Int) + 1 > contain.contain_max {
                s.hidden = true;
            }
        }
        self.slots[STRUCTURE_EVACUATE_SLOT].hidden = false;
        self.slots[STRUCTURE_STOP_SLOT].hidden = false;
        if contain.contain_count != 0 {
            self.slots[STRUCTURE_EVACUATE_SLOT].enabled = true;
            self.slots[STRUCTURE_STOP_SLOT].enabled = true;
        }
        for (k, c) in contain.contained.iter().enumerate() {
            if k >= MAX_STRUCTURE_INVENTORY_BUTTONS {
                break;
            }
            let s = &mut self.slots[k];
            s.contained = Some(c.id);
            s.overlay = Overlay::from_level(c.veterancy);
            s.enabled = true;
        }
        self.last_recorded_inventory_count = contain.contain_count;
    }

    /// `ControlBar::updateContextStructureInventory`.
    pub fn update_context_structure_inventory(&mut self, host: &mut dyn ControlBarHost) {
        let Some(source) = self.current_object(host) else {
            return;
        };
        if !source.locally_controlled && source.relationship != Some(Relation::Neutral) {
            if let Some(d) = source.drawable {
                host.deselect_drawable(d);
            }
            return;
        }
        if let Some(c) = &source.contain {
            if self.last_recorded_inventory_count != c.contain_count {
                self.populate_structure_inventory(host, &source);
            }
        }
    }

    // ------------------------------------------------------------------ update

    /// The per-frame part of `ControlBar::update` that decides what the bar shows: the flash,
    /// a dirty bar and the update of the current context (`frame` is `TheGameClient->getFrame()`).
    pub fn update(&mut self, host: &mut dyn ControlBarHost, client_frame: UnsignedInt) {
        if self.flash {
            for i in 0..MAX_COMMANDS_PER_SET {
                let Some(bid) = self.slots[i].command else {
                    continue;
                };
                let count = host.flash_count(bid);
                if count > 0 && client_frame % 10 == 0 {
                    host.set_flash_count(bid, count - 1);
                    if count % 2 == 0 {
                        self.slots[i].flashing = true;
                    } else {
                        self.slots[i].flashing = false;
                        if count - 1 == 0 {
                            self.flash = false;
                        }
                    }
                }
            }
        }
        if self.ui_dirty {
            self.evaluate_context_ui(host);
        }
        if self.context == ControlBarContext::MultiSelect {
            self.update_context_multi_select(host);
            return;
        }
        if self.current_drawable.is_none() {
            return;
        }
        if self.current_object(host).is_none() {
            self.switch_to_context(host, ControlBarContext::None, None);
            return;
        }
        match self.context {
            ControlBarContext::Command => self.update_context_command(host),
            ControlBarContext::StructureInventory => self.update_context_structure_inventory(host),
            ControlBarContext::UnderConstruction => self.update_context_under_construction(host),
            ControlBarContext::OclTimer => self.update_context_ocl_timer(host),
            _ => {}
        }
    }
}
