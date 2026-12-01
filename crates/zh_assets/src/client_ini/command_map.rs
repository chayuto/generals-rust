//! `CommandMap` (`TheMetaMapFieldParseTable`, `vendor/GeneralsX/Core/GameEngine/Source/
//! GameClient/MessageStream/MetaEvent.cpp` line 361, `MetaMap::parseMetaMap`). The lookup
//! members keep the index of the matched name in the reference table (`GameClient/
//! MetaEvent.h`): the same identity as its enumerator, without transcribing the
//! `KeyDefs.h` values. The name is not validated against the `GameMessage` list here.

use zh_common::types::{Int, UnsignedInt};

// vendor/GeneralsX/Core/GameEngine/Include/GameClient/MetaEvent.h:167
pub const KEY_NAMES: [&str; 91] = [
    "KEY_KP0",
    "KEY_KP1",
    "KEY_KP2",
    "KEY_KP3",
    "KEY_KP4",
    "KEY_KP5",
    "KEY_KP6",
    "KEY_KP7",
    "KEY_KP8",
    "KEY_KP9",
    "KEY_KPDEL",
    "KEY_KPSTAR",
    "KEY_KPMINUS",
    "KEY_KPPLUS",
    "KEY_KPENTER",
    "KEY_KPSLASH",
    "KEY_ESC",
    "KEY_BACKSPACE",
    "KEY_ENTER",
    "KEY_SPACE",
    "KEY_TAB",
    "KEY_F1",
    "KEY_F2",
    "KEY_F3",
    "KEY_F4",
    "KEY_F5",
    "KEY_F6",
    "KEY_F7",
    "KEY_F8",
    "KEY_F9",
    "KEY_F10",
    "KEY_F11",
    "KEY_F12",
    "KEY_A",
    "KEY_B",
    "KEY_C",
    "KEY_D",
    "KEY_E",
    "KEY_F",
    "KEY_G",
    "KEY_H",
    "KEY_I",
    "KEY_J",
    "KEY_K",
    "KEY_L",
    "KEY_M",
    "KEY_N",
    "KEY_O",
    "KEY_P",
    "KEY_Q",
    "KEY_R",
    "KEY_S",
    "KEY_T",
    "KEY_U",
    "KEY_V",
    "KEY_W",
    "KEY_X",
    "KEY_Y",
    "KEY_Z",
    "KEY_1",
    "KEY_2",
    "KEY_3",
    "KEY_4",
    "KEY_5",
    "KEY_6",
    "KEY_7",
    "KEY_8",
    "KEY_9",
    "KEY_0",
    "KEY_MINUS",
    "KEY_EQUAL",
    "KEY_LBRACKET",
    "KEY_RBRACKET",
    "KEY_SEMICOLON",
    "KEY_APOSTROPHE",
    "KEY_TICK",
    "KEY_BACKSLASH",
    "KEY_COMMA",
    "KEY_PERIOD",
    "KEY_SLASH",
    "KEY_UP",
    "KEY_DOWN",
    "KEY_LEFT",
    "KEY_RIGHT",
    "KEY_HOME",
    "KEY_END",
    "KEY_PGUP",
    "KEY_PGDN",
    "KEY_INS",
    "KEY_DEL",
    "KEY_NONE",
];

// vendor/GeneralsX/Core/GameEngine/Include/GameClient/MetaEvent.h:275
pub const TRANSITION_NAMES: [&str; 3] = ["DOWN", "UP", "DOUBLEDOWN"];

// vendor/GeneralsX/Core/GameEngine/Include/GameClient/MetaEvent.h:298
pub const MODIFIER_NAMES: [&str; 8] = [
    "NONE",
    "CTRL",
    "ALT",
    "SHIFT",
    "CTRL_ALT",
    "SHIFT_CTRL",
    "SHIFT_ALT",
    "SHIFT_ALT_CTRL",
];

// vendor/GeneralsX/Core/GameEngine/Include/GameClient/MetaEvent.h:328
pub const COMMAND_USABLE_IN_NAMES: [&str; 3] = ["SHELL", "GAME", "OBSERVER"];

// vendor/GeneralsX/Core/GameEngine/Include/GameClient/MetaEvent.h:48
pub const CATEGORY_NAMES: [&str; 8] = [
    "CONTROL",
    "INFORMATION",
    "INTERFACE",
    "SELECTION",
    "TAUNT",
    "TEAM",
    "MISC",
    "DEBUG",
];

ini_block! {
    /// `MetaMapRec`, one `CommandMap` block; `Description` and `DisplayName` are labels
    /// (`parseAndTranslateLabel`), kept untranslated.
    pub struct MetaMapRec {
        "Key" => key: Int = index(KEY_NAMES),
        "Transition" => transition: Int = index(TRANSITION_NAMES),
        "Modifiers" => mod_state: Int = index(MODIFIER_NAMES),
        "UseableIn" => usable_in: UnsignedInt = bits(COMMAND_USABLE_IN_NAMES),
        "Category" => category: Int = index(CATEGORY_NAMES),
        "Description" => description: String = string,
        "DisplayName" => display_name: String = string;
        name: String
    }
}
