//! `Keyboard` and `Mouse` raw-to-message conversion (slice U3 of
//! `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/Input/Keyboard.cpp`
//! (`updateKeys`, `checkKeyRepeat`, `translateKey`, `createStreamMessages`, `resetKeys`) and
//! `Mouse.cpp` (`updateMouseData`, `processMouseEvent`, `checkForDrag`, `isClick`,
//! `createStreamMessages`). The device layer (`getKey`, `getMouseEvent`) is a queue the
//! caller fills; every time the C++ reads `timeGetTime()` is a `now` parameter here.
//!
//! No packet. Compared with the reference by `tests/golden_input_xlat.rs`
//! (`docs/golden_vectors/InputXlat.json`, oracle `tests/cpp_harness/gen_input_xlat.cpp`).
//! Left out: the cursor, tooltip, capture and drawing parts of `Mouse`, which do not
//! touch the message stream, and the non-US key name tables of `initKeyNames`.

use std::collections::VecDeque;

use zh_common::math::{Coord3D, ICoord2D};
use zh_common::types::{Int, Real, UnsignedInt};
use zh_logic::gamelogic::message_stream::{
    GameMessage, GameMessageList, GameMessageType, MessageId,
};

// ---------------------------------------------------------------- keys (`KeyDefs.h`)

// The values of this build's `KeyDefs.h`: `DIK_*` come from the compat `dinput.h` enum (the
// order of its names, from 0), not from DirectInput; `KEY_KP0` is 0 as `KEY_NONE` is.
pub const KEY_NONE: u8 = 0;
pub const KEY_LOST: u8 = 255;
pub const KEY_ESC: u8 = 14;
pub const KEY_BACKSPACE: u8 = 15;
pub const KEY_TAB: u8 = 18;
pub const KEY_ENTER: u8 = 16;
pub const KEY_LCTRL: u8 = 82;
pub const KEY_LSHIFT: u8 = 84;
pub const KEY_RSHIFT: u8 = 85;
pub const KEY_LALT: u8 = 83;
pub const KEY_SPACE: u8 = 17;
pub const KEY_CAPS: u8 = 79;
pub const KEY_RCTRL: u8 = 91;
pub const KEY_RALT: u8 = 90;
pub const KEY_UP: u8 = 86;
pub const KEY_LEFT: u8 = 88;
pub const KEY_RIGHT: u8 = 89;
pub const KEY_DOWN: u8 = 87;
pub const KEY_DEL: u8 = 97;
pub const KEY_A: u8 = 31;
pub const KEY_Q: u8 = 47;
pub const KEY_F1: u8 = 19;
pub const KEY_COUNT: usize = 256;
/// `Keyboard::NUM_KEYS`.
pub const NUM_KEYS: usize = 256;

pub const KEY_STATE_NONE: u16 = 0x0000;
pub const KEY_STATE_UP: u16 = 0x0001;
pub const KEY_STATE_DOWN: u16 = 0x0002;
pub const KEY_STATE_LCONTROL: u16 = 0x0004;
pub const KEY_STATE_RCONTROL: u16 = 0x0008;
pub const KEY_STATE_LSHIFT: u16 = 0x0010;
pub const KEY_STATE_RSHIFT: u16 = 0x0020;
pub const KEY_STATE_LALT: u16 = 0x0040;
pub const KEY_STATE_RALT: u16 = 0x0080;
pub const KEY_STATE_AUTOREPEAT: u16 = 0x0100;
pub const KEY_STATE_CAPSLOCK: u16 = 0x0200;
pub const KEY_STATE_SHIFT2: u16 = 0x0400;
pub const KEY_STATE_CONTROL: u16 = KEY_STATE_LCONTROL | KEY_STATE_RCONTROL;
pub const KEY_STATE_SHIFT: u16 = KEY_STATE_LSHIFT | KEY_STATE_RSHIFT | KEY_STATE_SHIFT2;
pub const KEY_STATE_ALT: u16 = KEY_STATE_LALT | KEY_STATE_RALT;

/// `Keyboard::KEY_REPEAT_DELAY_MSEC` and `KEY_REPEAT_INTERVAL_MSEC`.
pub const KEY_REPEAT_DELAY_MSEC: u32 = 333;
pub const KEY_REPEAT_INTERVAL_MSEC: u32 = 33;

pub const STATUS_UNUSED: u8 = 0;
pub const STATUS_USED: u8 = 1;

/// `KeyboardIO`: one keyboard event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct KeyboardIO {
    pub key: u8,
    pub status: u8,
    pub state: u16,
}

#[derive(Debug, Clone, Copy, Default)]
struct KeyName {
    std_key: u16,
    shifted: u16,
    shifted2: u16,
}

/// The Win32 `Keyboard`: the key buffer of one frame, the status of every key and the modifiers.
#[derive(Debug, Clone)]
pub struct Keyboard {
    keys: [KeyboardIO; NUM_KEYS],
    key_status: [KeyboardIO; KEY_COUNT],
    key_repeat_time_msec: [u32; KEY_COUNT],
    modifiers: u16,
    shift2_key: u8,
    key_names: [KeyName; KEY_COUNT],
    device: VecDeque<KeyboardIO>,
    caps_state: bool,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new()
    }
}

impl Keyboard {
    /// `Keyboard::Keyboard` followed by `init` (`initKeyNames`, US layout).
    pub fn new() -> Self {
        let mut kb = Self {
            keys: [KeyboardIO::default(); NUM_KEYS],
            key_status: [KeyboardIO::default(); KEY_COUNT],
            key_repeat_time_msec: [0; KEY_COUNT],
            modifiers: KEY_STATE_NONE,
            shift2_key: KEY_NONE,
            key_names: [KeyName::default(); KEY_COUNT],
            device: VecDeque::new(),
            caps_state: false,
        };
        kb.init_key_names();
        kb
    }

    /// What `getCapsState` answers (the device).
    pub fn set_caps_state(&mut self, down: bool) {
        self.caps_state = down;
    }

    /// The device layer: an event for `getKey` to hand out.
    pub fn push_device_key(&mut self, key: u8, state: u16) {
        self.device.push_back(KeyboardIO {
            key,
            status: STATUS_UNUSED,
            state,
        });
    }

    /// Test hook: makes every held key due for a repeat at the next `update`.
    pub fn expire_repeat_timers(&mut self) {
        self.key_repeat_time_msec = [0; KEY_COUNT];
    }

    fn get_key(&mut self) -> KeyboardIO {
        self.device.pop_front().unwrap_or_default()
    }

    pub fn modifier_flags(&self) -> Int {
        self.modifiers as Int
    }

    pub fn is_shift(&self) -> bool {
        self.modifiers & (KEY_STATE_LSHIFT | KEY_STATE_RSHIFT | KEY_STATE_SHIFT2) != 0
    }

    pub fn is_ctrl(&self) -> bool {
        self.modifiers & (KEY_STATE_LCONTROL | KEY_STATE_RCONTROL) != 0
    }

    pub fn is_alt(&self) -> bool {
        self.modifiers & (KEY_STATE_LALT | KEY_STATE_RALT) != 0
    }

    pub fn key_status(&self, key: u8) -> KeyboardIO {
        self.key_status[key as usize]
    }

    /// `Keyboard::update` (`updateKeys`); `now` stands for `timeGetTime()`.
    pub fn update(&mut self, now: u32, list: &mut GameMessageList) {
        let mut index = 0usize;
        loop {
            // `do { getKey; if LOST { resetKeys; index = 0 } } while( m_keys[index].key == KEY_LOST )`:
            // after a reset the entry tested is the cleared first one, so a lost key ends the
            // frame's reading and the keys queued behind it wait for the next `update`.
            loop {
                self.keys[index] = self.get_key();
                if self.keys[index].key == KEY_LOST {
                    self.reset_keys(list);
                    index = 0;
                }
                if self.keys[index].key != KEY_LOST {
                    break;
                }
            }
            let key = self.keys[index].key;
            if key == KEY_NONE || index + 1 >= NUM_KEYS {
                if key != KEY_NONE {
                    self.keys[index + 1] = KeyboardIO::default();
                }
                break;
            }
            index += 1;
        }
        index = 0;
        while self.keys[index].key != KEY_NONE {
            let k = self.keys[index];
            let ks = &mut self.key_status[k.key as usize];
            ks.state = k.state as u16;
            ks.status = k.status;
            if k.state & KEY_STATE_DOWN != 0 {
                self.key_repeat_time_msec[k.key as usize] = now.wrapping_add(KEY_REPEAT_DELAY_MSEC);
            }
            if k.key == KEY_TAB {
                if self.key_status[KEY_LALT as usize].state & KEY_STATE_DOWN != 0
                    || self.key_status[KEY_RALT as usize].state & KEY_STATE_DOWN != 0
                {
                    self.keys[index].status = STATUS_USED;
                }
            } else if matches!(
                k.key,
                KEY_CAPS | KEY_LCTRL | KEY_RCTRL | KEY_LSHIFT | KEY_RSHIFT | KEY_LALT | KEY_RALT
            ) {
                self.translate_key(k.key as u16);
            }
            index += 1;
        }
        self.check_key_repeat(now);
        if self.modifiers != 0 {
            index = 0;
            while self.keys[index].key != KEY_NONE {
                self.keys[index].state |= self.modifiers;
                index += 1;
            }
        }
    }

    /// `Keyboard::checkKeyRepeat`.
    fn check_key_repeat(&mut self, now: u32) -> bool {
        let mut index = 0usize;
        while self.keys[index].key != KEY_NONE {
            index += 1;
        }
        for key in 0..KEY_COUNT {
            if self.key_status[key].state & KEY_STATE_DOWN != 0 {
                let msec_until_repeat = self.key_repeat_time_msec[key].wrapping_sub(now) as i32;
                if msec_until_repeat <= 0 {
                    self.keys[index] = KeyboardIO {
                        key: key as u8,
                        state: KEY_STATE_DOWN | KEY_STATE_AUTOREPEAT,
                        status: STATUS_UNUSED,
                    };
                    if index + 1 < NUM_KEYS {
                        self.keys[index + 1].key = KEY_NONE;
                    }
                    for t in self.key_repeat_time_msec.iter_mut() {
                        *t = now.wrapping_add(KEY_REPEAT_DELAY_MSEC);
                    }
                    self.key_repeat_time_msec[key] = now.wrapping_add(KEY_REPEAT_INTERVAL_MSEC);
                    return true;
                }
            }
        }
        false
    }

    /// `Keyboard::resetKeys`.
    pub fn reset_keys(&mut self, list: &mut GameMessageList) {
        for key in [
            KEY_LCTRL, KEY_RCTRL, KEY_LSHIFT, KEY_RSHIFT, KEY_LALT, KEY_RALT,
        ] {
            if self.key_status[key as usize].state & KEY_STATE_DOWN != 0 {
                let mut msg = GameMessage::new(GameMessageType::MsgRawKeyUp, 0);
                msg.append_integer_argument(key as Int);
                msg.append_integer_argument(KEY_STATE_UP as Int);
                list.append_message(msg);
            }
        }
        self.keys = [KeyboardIO::default(); NUM_KEYS];
        self.key_status = [KeyboardIO::default(); KEY_COUNT];
        self.key_repeat_time_msec = [0; KEY_COUNT];
        self.modifiers = KEY_STATE_NONE;
        if self.caps_state {
            self.modifiers |= KEY_STATE_CAPSLOCK;
        }
    }

    /// `Keyboard::createStreamMessages`.
    pub fn create_stream_messages(&mut self, list: &mut GameMessageList) {
        let mut index = 0usize;
        let mut msg_id: Option<MessageId> = None;
        while self.keys[index].key != KEY_NONE {
            let k = self.keys[index];
            if k.state & KEY_STATE_DOWN != 0 {
                msg_id =
                    Some(list.append_message(GameMessage::new(GameMessageType::MsgRawKeyDown, 0)));
            } else if k.state & KEY_STATE_UP != 0 {
                msg_id =
                    Some(list.append_message(GameMessage::new(GameMessageType::MsgRawKeyUp, 0)));
            }
            if let Some(id) = msg_id {
                if let Some(m) = list.get_message_mut(id) {
                    m.append_integer_argument(k.key as Int);
                    m.append_integer_argument(k.state as Int);
                }
            }
            self.keys[index].status = STATUS_USED;
            index += 1;
            if index >= NUM_KEYS {
                break;
            }
        }
    }

    /// `Keyboard::translateKey`: the printable character of a key, and the modifier bookkeeping.
    pub fn translate_key(&mut self, key_code: u16) -> u16 {
        if key_code > 0x00FF {
            return key_code;
        }
        let k = key_code as u8;
        let down = |s: &Self, key: u8| s.key_status[key as usize].state & KEY_STATE_DOWN != 0;
        let set = |m: &mut u16, bit: u16, on: bool| {
            if on {
                *m |= bit;
            } else {
                *m &= !bit;
            }
        };
        match k {
            KEY_CAPS => {
                if self.key_status[KEY_CAPS as usize].status == STATUS_UNUSED {
                    if down(self, KEY_CAPS) {
                        if self.modifiers & KEY_STATE_CAPSLOCK != 0 {
                            self.modifiers &= !KEY_STATE_CAPSLOCK;
                        } else {
                            self.modifiers |= KEY_STATE_CAPSLOCK;
                        }
                    }
                    self.key_status[KEY_CAPS as usize].status = STATUS_USED;
                }
                0
            }
            KEY_LSHIFT => {
                let on = down(self, k);
                set(&mut self.modifiers, KEY_STATE_LSHIFT, on);
                0
            }
            KEY_RSHIFT => {
                let on = down(self, k);
                set(&mut self.modifiers, KEY_STATE_RSHIFT, on);
                0
            }
            KEY_LCTRL => {
                let on = down(self, k);
                set(&mut self.modifiers, KEY_STATE_LCONTROL, on);
                0
            }
            KEY_RCTRL => {
                let on = down(self, k);
                set(&mut self.modifiers, KEY_STATE_RCONTROL, on);
                0
            }
            KEY_LALT => {
                let on = down(self, k);
                set(&mut self.modifiers, KEY_STATE_LALT, on);
                0
            }
            KEY_RALT => {
                let on = down(self, k);
                set(&mut self.modifiers, KEY_STATE_RALT, on);
                0
            }
            _ => {
                if k == self.shift2_key {
                    let on = down(self, k);
                    set(&mut self.modifiers, KEY_STATE_SHIFT2, on);
                    return 0;
                }
                if self.modifiers & KEY_STATE_SHIFT2 != 0 {
                    return self.key_names[k as usize].shifted2;
                }
                let std = self.key_names[k as usize].std_key;
                let alpha = char::from_u32(std as u32).map_or(false, |c| c.is_alphabetic());
                if self.is_shift() || (self.modifiers & KEY_STATE_CAPSLOCK != 0 && alpha) {
                    return self.key_names[k as usize].shifted;
                }
                std
            }
        }
    }

    /// `Keyboard::getPrintableKey`.
    pub fn get_printable_key(&self, key: u8, state: Int) -> u16 {
        if !(0..3).contains(&state) {
            return 0;
        }
        let n = &self.key_names[key as usize];
        match state {
            0 => n.std_key,
            1 => n.shifted,
            _ => n.shifted2,
        }
    }

    /// `Keyboard::initKeyNames`, the US branch (generated from the `_set_keyname_` calls).
    fn init_key_names(&mut self) {
        for (z, s, sh) in KEY_NAME_TABLE {
            self.key_names[z as usize] = KeyName {
                std_key: s,
                shifted: sh,
                shifted2: 0,
            };
        }
    }
}

/// `_set_keyname_` calls of `initKeyNames` in order: key, plain and shifted character.
const KEY_NAME_TABLE: [(u8, u16, u16); 100] = [
    (86, 0x0000, 0x0000), // KEY_UP
    (87, 0x0000, 0x0000), // KEY_DOWN
    (88, 0x0000, 0x0000), // KEY_LEFT
    (89, 0x0000, 0x0000), // KEY_RIGHT
    (92, 0x0000, 0x0000), // KEY_HOME
    (93, 0x0000, 0x0000), // KEY_END
    (94, 0x0000, 0x0000), // KEY_PGUP
    (95, 0x0000, 0x0000), // KEY_PGDN
    (96, 0x0000, 0x0000), // KEY_INS
    (97, 0x0008, 0x0008), // KEY_DEL
    (15, 0x0008, 0x0008), // KEY_BACKSPACE
    (14, 0x0000, 0x0000), // KEY_ESC
    (18, 0x0009, 0x0009), // KEY_TAB
    (79, 0x0000, 0x0000), // KEY_CAPS
    (16, 0x000A, 0x000A), // KEY_ENTER
    (90, 0x0000, 0x0000), // KEY_RALT
    (91, 0x0000, 0x0000), // KEY_RCTRL
    (85, 0x0000, 0x0000), // KEY_RSHIFT
    (83, 0x0000, 0x0000), // KEY_LALT
    (82, 0x0000, 0x0000), // KEY_LCTRL
    (84, 0x0000, 0x0000), // KEY_LSHIFT
    (80, 0x0000, 0x0000), // KEY_NUM
    (81, 0x0000, 0x0000), // KEY_SCROLL
    (78, 0x0000, 0x0000), // KEY_SYSREQ
    (19, 0x0000, 0x0000), // KEY_F1
    (20, 0x0000, 0x0000), // KEY_F2
    (21, 0x0000, 0x0000), // KEY_F3
    (22, 0x0000, 0x0000), // KEY_F4
    (23, 0x0000, 0x0000), // KEY_F5
    (24, 0x0000, 0x0000), // KEY_F6
    (25, 0x0000, 0x0000), // KEY_F7
    (26, 0x0000, 0x0000), // KEY_F8
    (27, 0x0000, 0x0000), // KEY_F9
    (28, 0x0000, 0x0000), // KEY_F10
    (29, 0x0000, 0x0000), // KEY_F11
    (30, 0x0000, 0x0000), // KEY_F12
    (1, 0x0031, 0x0031),  // KEY_KP1
    (2, 0x0032, 0x0032),  // KEY_KP2
    (3, 0x0033, 0x0033),  // KEY_KP3
    (4, 0x0034, 0x0034),  // KEY_KP4
    (5, 0x0035, 0x0035),  // KEY_KP5
    (6, 0x0036, 0x0036),  // KEY_KP6
    (7, 0x0037, 0x0037),  // KEY_KP7
    (8, 0x0038, 0x0038),  // KEY_KP8
    (9, 0x0039, 0x0039),  // KEY_KP9
    (0, 0x0030, 0x0030),  // KEY_KP0
    (17, 0x0020, 0x0020), // KEY_SPACE
    (12, 0x002D, 0x002D), // KEY_KPMINUS
    (13, 0x002B, 0x002B), // KEY_KPPLUS
    (98, 0x000A, 0x000A), // KEY_KPENTER
    (99, 0x002F, 0x002F), // KEY_KPSLASH
    (10, 0x002E, 0x002E), // KEY_KPDEL
    (11, 0x002A, 0x002A), // KEY_KPSTAR
    (31, 0x0061, 0x0041), // KEY_A
    (32, 0x0062, 0x0042), // KEY_B
    (33, 0x0063, 0x0043), // KEY_C
    (34, 0x0064, 0x0044), // KEY_D
    (35, 0x0065, 0x0045), // KEY_E
    (36, 0x0066, 0x0046), // KEY_F
    (37, 0x0067, 0x0047), // KEY_G
    (38, 0x0068, 0x0048), // KEY_H
    (39, 0x0069, 0x0049), // KEY_I
    (40, 0x006A, 0x004A), // KEY_J
    (41, 0x006B, 0x004B), // KEY_K
    (42, 0x006C, 0x004C), // KEY_L
    (43, 0x006D, 0x004D), // KEY_M
    (44, 0x006E, 0x004E), // KEY_N
    (45, 0x006F, 0x004F), // KEY_O
    (46, 0x0070, 0x0050), // KEY_P
    (47, 0x0071, 0x0051), // KEY_Q
    (48, 0x0072, 0x0052), // KEY_R
    (49, 0x0073, 0x0053), // KEY_S
    (50, 0x0074, 0x0054), // KEY_T
    (51, 0x0075, 0x0055), // KEY_U
    (52, 0x0076, 0x0056), // KEY_V
    (53, 0x0077, 0x0057), // KEY_W
    (54, 0x0078, 0x0058), // KEY_X
    (55, 0x0079, 0x0059), // KEY_Y
    (56, 0x007A, 0x005A), // KEY_Z
    (57, 0x0031, 0x0021), // KEY_1
    (58, 0x0032, 0x0040), // KEY_2
    (59, 0x0033, 0x0023), // KEY_3
    (60, 0x0034, 0x0024), // KEY_4
    (61, 0x0035, 0x0025), // KEY_5
    (62, 0x0036, 0x005E), // KEY_6
    (63, 0x0037, 0x0026), // KEY_7
    (64, 0x0038, 0x002A), // KEY_8
    (65, 0x0039, 0x0028), // KEY_9
    (66, 0x0030, 0x0029), // KEY_0
    (75, 0x002C, 0x003C), // KEY_COMMA
    (76, 0x002E, 0x003E), // KEY_PERIOD
    (77, 0x002F, 0x003F), // KEY_SLASH
    (69, 0x005B, 0x007B), // KEY_LBRACKET
    (70, 0x005D, 0x007D), // KEY_RBRACKET
    (71, 0x003B, 0x003A), // KEY_SEMICOLON
    (72, 0x0027, 0x0022), // KEY_APOSTROPHE
    (73, 0x0060, 0x007E), // KEY_TICK
    (74, 0x005C, 0x007C), // KEY_BACKSLASH
    (67, 0x002D, 0x005F), // KEY_MINUS
    (68, 0x003D, 0x002B), // KEY_EQUAL
];

// ---------------------------------------------------------------- mouse

/// `MOUSE_WHEEL_DELTA`.
pub const MOUSE_WHEEL_DELTA: Int = 120;
/// `Mouse::NUM_MOUSE_EVENTS`.
pub const NUM_MOUSE_EVENTS: usize = 256;

/// `MouseButtonState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum MouseButtonState {
    None = -1,
    Up = 0,
    Down = 1,
    DoubleClick = 2,
}

/// The `GWM_*_DOWN/UP/DRAG/DOUBLE_CLICK` events of one button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonEvent {
    None,
    Down,
    DoubleClick,
    Up,
    Drag,
}

/// `MouseIO`: what the device reports (`getMouseEvent`) and what the mouse keeps as its state.
#[derive(Debug, Clone, Copy)]
pub struct MouseIO {
    pub pos: ICoord2D,
    pub time: UnsignedInt,
    pub wheel_pos: Int,
    pub delta_pos: ICoord2D,
    pub left_state: MouseButtonState,
    pub left_event: ButtonEvent,
    pub right_state: MouseButtonState,
    pub right_event: ButtonEvent,
    pub middle_state: MouseButtonState,
    pub middle_event: ButtonEvent,
}

impl Default for MouseIO {
    fn default() -> Self {
        Self {
            pos: ICoord2D { x: 0, y: 0 },
            time: 0,
            wheel_pos: 0,
            delta_pos: ICoord2D { x: 0, y: 0 },
            left_state: MouseButtonState::Up,
            left_event: ButtonEvent::None,
            right_state: MouseButtonState::Up,
            right_event: ButtonEvent::None,
            middle_state: MouseButtonState::Up,
            middle_event: ButtonEvent::None,
        }
    }
}

/// The message stream half of `Mouse`.
#[derive(Debug, Clone)]
pub struct Mouse {
    events: Vec<MouseIO>,
    events_this_frame: usize,
    curr: MouseIO,
    prev: MouseIO,
    pub min_x: Int,
    pub max_x: Int,
    pub min_y: Int,
    pub max_y: Int,
    pub input_moves_absolute: bool,
    pub drag_tolerance: UnsignedInt,
    pub drag_tolerance_3d: UnsignedInt,
    pub drag_tolerance_ms: UnsignedInt,
    device: VecDeque<MouseIO>,
}

impl Default for Mouse {
    fn default() -> Self {
        Self::new()
    }
}

impl Mouse {
    pub fn new() -> Self {
        Self {
            events: vec![MouseIO::default(); NUM_MOUSE_EVENTS],
            events_this_frame: 0,
            curr: MouseIO::default(),
            prev: MouseIO::default(),
            min_x: 0,
            max_x: 0,
            min_y: 0,
            max_y: 0,
            input_moves_absolute: false,
            drag_tolerance: 0,
            drag_tolerance_3d: 0,
            drag_tolerance_ms: 0,
            device: VecDeque::new(),
        }
    }

    pub fn position(&self) -> ICoord2D {
        self.curr.pos
    }

    /// The device layer: an event for `getMouseEvent` to hand out.
    pub fn push_device_event(&mut self, ev: MouseIO) {
        self.device.push_back(ev);
    }

    /// `Mouse::moveMouse`.
    pub fn move_mouse(&mut self, x: Int, y: Int, absolute: bool) {
        if absolute {
            self.curr.pos.x = x;
            self.curr.pos.y = y;
        } else {
            self.curr.pos.x = self.curr.pos.x.wrapping_add(x);
            self.curr.pos.y = self.curr.pos.y.wrapping_add(y);
        }
        if self.curr.pos.x > self.max_x {
            self.curr.pos.x = self.max_x;
        } else if self.curr.pos.x < self.min_x {
            self.curr.pos.x = self.min_x;
        }
        if self.curr.pos.y > self.max_y {
            self.curr.pos.y = self.max_y;
        } else if self.curr.pos.y < self.min_y {
            self.curr.pos.y = self.min_y;
        }
    }

    /// `Mouse::update` (`updateMouseData`).
    pub fn update(&mut self) {
        let mut index = 0usize;
        loop {
            let (ev, got) = match self.device.pop_front() {
                Some(e) => (e, true),
                None => (MouseIO::default(), false),
            };
            self.events[index] = ev;
            index += 1;
            if !got || index >= NUM_MOUSE_EVENTS {
                break;
            }
        }
        self.events_this_frame = if index > 0 { index - 1 } else { 0 };
    }

    fn check_for_drag(&mut self) {
        if self.curr.left_state != MouseButtonState::Up
            && matches!(self.prev.left_event, ButtonEvent::Down | ButtonEvent::Drag)
        {
            self.curr.left_event = ButtonEvent::Drag;
        }
        if self.curr.right_state != MouseButtonState::Up
            && matches!(self.prev.right_event, ButtonEvent::Down | ButtonEvent::Drag)
        {
            self.curr.right_event = ButtonEvent::Drag;
        }
        if self.curr.middle_state != MouseButtonState::Up
            && matches!(
                self.prev.middle_event,
                ButtonEvent::Down | ButtonEvent::Drag
            )
        {
            self.curr.middle_event = ButtonEvent::Drag;
        }
    }

    fn button(
        new: MouseButtonState,
        state: &mut MouseButtonState,
        event: &mut ButtonEvent,
        prev_event: ButtonEvent,
    ) {
        if new != MouseButtonState::None {
            if *state != new {
                match new {
                    MouseButtonState::Down => {
                        *event = ButtonEvent::Down;
                        *state = MouseButtonState::Down;
                    }
                    MouseButtonState::DoubleClick => {
                        *event = ButtonEvent::DoubleClick;
                        *state = MouseButtonState::DoubleClick;
                    }
                    _ => {
                        *event = ButtonEvent::Up;
                        *state = MouseButtonState::Up;
                    }
                }
            }
        } else if *state != MouseButtonState::Up
            && matches!(prev_event, ButtonEvent::Down | ButtonEvent::Drag)
        {
            *event = ButtonEvent::Drag;
        }
    }

    /// `Mouse::processMouseEvent`.
    fn process_mouse_event(&mut self, index: usize) {
        self.curr.left_event = ButtonEvent::None;
        self.curr.right_event = ButtonEvent::None;
        self.curr.middle_event = ButtonEvent::None;
        self.curr.wheel_pos = 0;
        let ev = self.events[index];
        self.curr.time = ev.time;
        if index == 0 {
            self.check_for_drag();
        }
        self.move_mouse(ev.pos.x, ev.pos.y, self.input_moves_absolute);
        self.curr.wheel_pos = self.curr.wheel_pos.wrapping_add(ev.wheel_pos);
        let prev = self.prev;
        let c = &mut self.curr;
        Self::button(
            ev.left_state,
            &mut c.left_state,
            &mut c.left_event,
            prev.left_event,
        );
        Self::button(
            ev.right_state,
            &mut c.right_state,
            &mut c.right_event,
            prev.right_event,
        );
        Self::button(
            ev.middle_state,
            &mut c.middle_state,
            &mut c.middle_event,
            prev.middle_event,
        );
        c.delta_pos.x = c.pos.x.wrapping_sub(prev.pos.x);
        c.delta_pos.y = c.pos.y.wrapping_sub(prev.pos.y);
        self.prev = self.curr;
    }

    /// `Mouse::createStreamMessages`, without the tooltip timing.
    pub fn create_stream_messages(&mut self, modifiers: Int, list: &mut GameMessageList) {
        let mut msg = GameMessage::new(GameMessageType::MsgRawMousePosition, 0);
        msg.append_pixel_argument(self.curr.pos);
        msg.append_integer_argument(modifiers);
        list.append_message(msg);
        for i in 0..self.events_this_frame {
            self.process_mouse_event(i);
            let c = self.curr;
            use GameMessageType as T;
            let kinds = [
                (
                    c.left_event,
                    [
                        T::MsgRawMouseLeftButtonDown,
                        T::MsgRawMouseLeftDoubleClick,
                        T::MsgRawMouseLeftButtonUp,
                        T::MsgRawMouseLeftDrag,
                    ],
                ),
                (
                    c.middle_event,
                    [
                        T::MsgRawMouseMiddleButtonDown,
                        T::MsgRawMouseMiddleDoubleClick,
                        T::MsgRawMouseMiddleButtonUp,
                        T::MsgRawMouseMiddleDrag,
                    ],
                ),
                (
                    c.right_event,
                    [
                        T::MsgRawMouseRightButtonDown,
                        T::MsgRawMouseRightDoubleClick,
                        T::MsgRawMouseRightButtonUp,
                        T::MsgRawMouseRightDrag,
                    ],
                ),
            ];
            for (event, types) in kinds {
                let t = match event {
                    ButtonEvent::None => continue,
                    ButtonEvent::Down => types[0],
                    ButtonEvent::DoubleClick => types[1],
                    ButtonEvent::Up => types[2],
                    ButtonEvent::Drag => types[3],
                };
                let mut m = GameMessage::new(t, 0);
                m.append_pixel_argument(c.pos);
                if event == ButtonEvent::Drag {
                    m.append_pixel_argument(c.delta_pos);
                    m.append_integer_argument(modifiers);
                } else {
                    m.append_integer_argument(modifiers);
                    m.append_integer_argument(c.time as Int);
                }
                list.append_message(m);
            }
            if c.wheel_pos != 0 {
                let mut m = GameMessage::new(T::MsgRawMouseWheel, 0);
                m.append_pixel_argument(c.pos);
                m.append_real_argument(c.wheel_pos as f32 / MOUSE_WHEEL_DELTA as f32);
                m.append_integer_argument(modifiers);
                list.append_message(m);
            }
        }
    }

    /// `Mouse::isClick` (without the camera): a press and release close in time and place.
    pub fn is_click(
        &self,
        time0: UnsignedInt,
        time1: UnsignedInt,
        anchor0: ICoord2D,
        anchor1: ICoord2D,
    ) -> bool {
        let dx = anchor1.x.wrapping_sub(anchor0.x);
        let dy = anchor1.y.wrapping_sub(anchor0.y);
        let time_delta = time1.wrapping_sub(time0);
        let length_sqr = dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy));
        let tol = self.drag_tolerance as Int;
        !(time_delta > self.drag_tolerance_ms || length_sqr > tol.wrapping_mul(tol))
    }

    /// `Mouse::isClick` with the 3d drag tolerance: the camera may not have moved either.
    pub fn is_click_3d(
        &self,
        time0: UnsignedInt,
        time1: UnsignedInt,
        anchor0: ICoord2D,
        anchor1: ICoord2D,
        camera0: Coord3D,
        camera1: Coord3D,
    ) -> bool {
        if !self.is_click(time0, time1, anchor0, anchor1) {
            return false;
        }
        let (dx, dy, dz) = (camera1.x - camera0.x, camera1.y - camera0.y, camera1.z - camera0.z);
        let length_sqr = dx * dx + dy * dy + dz * dz;
        let tol = self.drag_tolerance_3d as Real;
        !(length_sqr > tol * tol)
    }
}
