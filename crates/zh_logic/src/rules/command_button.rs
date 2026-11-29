//! `CommandButton` and `CommandSet` (`GameClient/ControlBar.h`): the parts the
//! simulation reads. The game data loader (`gamelogic::game_engine`) fills the
//! store from the INI blocks.

use crate::object::weapon_set::WeaponSlotType;
use zh_common::types::{Int, UnsignedInt};

/// `MAX_COMMANDS_PER_SET`.
pub const MAX_COMMANDS_PER_SET: usize = 18;
/// `CONTEXTMODE_COMMAND` (`CommandOption`).
pub const CONTEXTMODE_COMMAND: UnsignedInt = 0x0000_0200;
/// `COMMAND_FIRED_BY_SCRIPT` (`CommandOption`).
pub const COMMAND_FIRED_BY_SCRIPT: UnsignedInt = 0x0004_0000;
/// `COMMAND_OPTION_NEED_OBJECT_TARGET`: an enemy, neutral or ally object.
pub const COMMAND_OPTION_NEED_OBJECT_TARGET: UnsignedInt = 0x0000_0007;

/// `TheCommandOptionNames`: bit `i` is the `i`th name.
pub const COMMAND_OPTION_NAMES: [&str; 24] = [
    "NEED_TARGET_ENEMY_OBJECT",
    "NEED_TARGET_NEUTRAL_OBJECT",
    "NEED_TARGET_ALLY_OBJECT",
    "unused-reserved",
    "ALLOW_SHRUBBERY_TARGET",
    "NEED_TARGET_POS",
    "NEED_UPGRADE",
    "NEED_SPECIAL_POWER_SCIENCE",
    "OK_FOR_MULTI_SELECT",
    "CONTEXTMODE_COMMAND",
    "CHECK_LIKE",
    "ALLOW_MINE_TARGET",
    "ATTACK_OBJECTS_POSITION",
    "OPTION_ONE",
    "OPTION_TWO",
    "OPTION_THREE",
    "NOT_QUEUEABLE",
    "SINGLE_USE_COMMAND",
    "---DO-NOT-USE---",
    "SCRIPT_ONLY",
    "IGNORES_UNDERPOWERED",
    "USES_MINE_CLEARING_WEAPONSET",
    "CAN_USE_WAYPOINTS",
    "MUST_BE_STOPPED",
];

/// `TheGuiCommandNames`, with each name's value.
pub const GUI_COMMANDS: [(&str, GuiCommandType); 35] = [
    ("NONE", GuiCommandType::None),
    ("DOZER_CONSTRUCT", GuiCommandType::DozerConstruct),
    ("DOZER_CONSTRUCT_CANCEL", GuiCommandType::DozerConstructCancel),
    ("UNIT_BUILD", GuiCommandType::UnitBuild),
    ("CANCEL_UNIT_BUILD", GuiCommandType::CancelUnitBuild),
    ("PLAYER_UPGRADE", GuiCommandType::PlayerUpgrade),
    ("OBJECT_UPGRADE", GuiCommandType::ObjectUpgrade),
    ("CANCEL_UPGRADE", GuiCommandType::CancelUpgrade),
    ("ATTACK_MOVE", GuiCommandType::AttackMove),
    ("GUARD", GuiCommandType::Guard),
    ("GUARD_WITHOUT_PURSUIT", GuiCommandType::GuardWithoutPursuit),
    ("GUARD_FLYING_UNITS_ONLY", GuiCommandType::GuardFlyingUnitsOnly),
    ("STOP", GuiCommandType::Stop),
    ("WAYPOINTS", GuiCommandType::Waypoints),
    ("EXIT_CONTAINER", GuiCommandType::ExitContainer),
    ("EVACUATE", GuiCommandType::Evacuate),
    ("EXECUTE_RAILED_TRANSPORT", GuiCommandType::ExecuteRailedTransport),
    ("BEACON_DELETE", GuiCommandType::BeaconDelete),
    ("SET_RALLY_POINT", GuiCommandType::SetRallyPoint),
    ("SELL", GuiCommandType::Sell),
    ("FIRE_WEAPON", GuiCommandType::FireWeapon),
    ("SPECIAL_POWER", GuiCommandType::SpecialPower),
    ("PURCHASE_SCIENCE", GuiCommandType::PurchaseScience),
    ("HACK_INTERNET", GuiCommandType::HackInternet),
    ("TOGGLE_OVERCHARGE", GuiCommandType::ToggleOvercharge),
    ("COMBATDROP", GuiCommandType::CombatDrop),
    ("SWITCH_WEAPON", GuiCommandType::SwitchWeapon),
    ("HIJACK_VEHICLE", GuiCommandType::HijackVehicle),
    ("CONVERT_TO_CARBOMB", GuiCommandType::ConvertToCarBomb),
    ("SABOTAGE_BUILDING", GuiCommandType::SabotageBuilding),
    ("PLACE_BEACON", GuiCommandType::PlaceBeacon),
    ("SPECIAL_POWER_FROM_SHORTCUT", GuiCommandType::SpecialPowerFromShortcut),
    ("SPECIAL_POWER_CONSTRUCT", GuiCommandType::SpecialPowerConstruct),
    (
        "SPECIAL_POWER_CONSTRUCT_FROM_SHORTCUT",
        GuiCommandType::SpecialPowerConstructFromShortcut,
    ),
    ("SELECT_ALL_UNITS_OF_TYPE", GuiCommandType::SelectAllUnitsOfType),
];

/// `GUICommandType`, without the `ALLOW_SURRENDER` entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum GuiCommandType {
    #[default]
    None = 0,
    DozerConstruct = 1,
    DozerConstructCancel = 2,
    UnitBuild = 3,
    CancelUnitBuild = 4,
    PlayerUpgrade = 5,
    ObjectUpgrade = 6,
    CancelUpgrade = 7,
    AttackMove = 8,
    Guard = 9,
    GuardWithoutPursuit = 10,
    GuardFlyingUnitsOnly = 11,
    Stop = 12,
    Waypoints = 13,
    ExitContainer = 14,
    Evacuate = 15,
    ExecuteRailedTransport = 16,
    BeaconDelete = 17,
    SetRallyPoint = 18,
    Sell = 19,
    FireWeapon = 20,
    SpecialPower = 21,
    PurchaseScience = 22,
    HackInternet = 23,
    ToggleOvercharge = 24,
    CombatDrop = 25,
    SwitchWeapon = 26,
    HijackVehicle = 27,
    ConvertToCarBomb = 28,
    SabotageBuilding = 29,
    PlaceBeacon = 30,
    SpecialPowerFromShortcut = 31,
    SpecialPowerConstruct = 32,
    SpecialPowerConstructFromShortcut = 33,
    SelectAllUnitsOfType = 34,
}

#[derive(Debug, Clone)]
pub struct CommandButton {
    pub name: String,
    pub command: GuiCommandType,
    pub options: UnsignedInt,
    /// `SpecialPowerTemplate::getID`; `None` without a `SpecialPower` entry.
    pub special_power_id: Option<UnsignedInt>,
    pub weapon_slot: WeaponSlotType,
    /// The `Object` template name; empty if absent.
    pub object: String,
    /// The `Upgrade` name; empty if absent.
    pub upgrade: String,
    /// `m_maxShotsToFire`.
    pub max_shots_to_fire: Int,
}

impl CommandButton {
    pub fn new(name: &str, command: GuiCommandType) -> Self {
        Self {
            name: name.to_owned(),
            command,
            options: 0,
            special_power_id: None,
            weapon_slot: WeaponSlotType::Primary,
            object: String::new(),
            upgrade: String::new(),
            max_shots_to_fire: 0x7fff_ffff,
        }
    }
}

/// Index of a button in the [`CommandStore`].
pub type CommandButtonId = usize;

#[derive(Debug, Clone)]
pub struct CommandSet {
    pub name: String,
    pub buttons: [Option<CommandButtonId>; MAX_COMMANDS_PER_SET],
}

/// The buttons and sets `TheControlBar` owns.
#[derive(Debug, Clone, Default)]
pub struct CommandStore {
    buttons: Vec<CommandButton>,
    sets: Vec<CommandSet>,
}

impl CommandStore {
    pub fn add_button(&mut self, button: CommandButton) -> CommandButtonId {
        self.buttons.push(button);
        self.buttons.len() - 1
    }

    /// A set defined again is parsed into the one there is: the slots it does not
    /// name keep their buttons.
    pub fn add_set(&mut self, name: &str, buttons: &[(usize, CommandButtonId)]) {
        let at = self.sets.iter().position(|s| s.name == name);
        let at = at.unwrap_or_else(|| {
            self.sets.push(CommandSet {
                name: name.to_owned(),
                buttons: [None; MAX_COMMANDS_PER_SET],
            });
            self.sets.len() - 1
        });
        for &(slot, id) in buttons {
            self.sets[at].buttons[slot] = Some(id);
        }
    }

    /// `ControlBar::findCommandButton`: the latest definition of the name.
    pub fn find_command_button(&self, name: &str) -> Option<CommandButtonId> {
        self.buttons.iter().rposition(|b| b.name == name)
    }

    pub fn button_count(&self) -> usize {
        self.buttons.len()
    }

    pub fn button(&self, id: CommandButtonId) -> Option<&CommandButton> {
        self.buttons.get(id)
    }

    /// `ControlBar::findCommandSet`.
    pub fn find_command_set(&self, name: &str) -> Option<&CommandSet> {
        self.sets.iter().find(|s| s.name == name)
    }
}

/// Key of `GameLogic::m_controlBarOverrides`.
pub type ControlBarOverrideKey = (String, Int);
