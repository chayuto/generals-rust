//! The client's `MessageStream` with its translator chain and the first translators
//! (slice U3 of `docs/CLIENT_ARCHITECTURE_PLAN.md`).
//!
//! Reference: `vendor/GeneralsX/Core/GameEngine/Source/Common/MessageStream.cpp`
//! (`attachTranslator` priority order, `propagateMessages`) and, under `GameClient/MessageStream/`,
//! `MetaEvent.cpp` (`MetaEventTranslator`, `MetaMap`), `HotKey.cpp` (`HotKeyTranslator`) and
//! `HintSpy.cpp` (`HintSpyTranslator`).
//!
//! `zh_logic::gamelogic::message_stream::MessageStream` already ports the stream for the
//! logic side (PKT-444), but its translators only see `&GameMessage`. The C++ translators
//! also append and insert messages while the chain runs and ask the game for answers, so
//! the client chain here hands each translator a [`XlatCtx`]: the live message list, the
//! keyboard and mouse, and a [`ClientHost`] that answers the `TheGameClient` /
//! `TheInGameUI` / `TheGameLogic` questions. Messages a translator inserts after the one
//! it is looking at are visited by the same translator next, as in the C++ loop.
//!
//! No packet. Compared with the reference by `tests/golden_input_xlat.rs`.

use std::collections::BTreeMap;

use zh_assets::client_ini::command_map::{self, MetaMapRec as IniMetaMapRec};
use zh_common::math::{ICoord2D, IRegion2D};
use zh_common::types::{Int, UnsignedInt};
use zh_logic::gamelogic::message_stream::{
    GameMessage, GameMessageDisposition, GameMessageList, GameMessageType, MessageId, MessageStream,
};

use crate::input::{
    Keyboard, Mouse, KEY_NONE, KEY_STATE_ALT, KEY_STATE_AUTOREPEAT, KEY_STATE_CONTROL,
    KEY_STATE_DOWN, KEY_STATE_LALT, KEY_STATE_LCONTROL, KEY_STATE_LSHIFT, KEY_STATE_SHIFT,
    KEY_STATE_UP,
};
use crate::look_at::ViewHost;
use crate::meta_tables::{KEY_CODES, META_DEFAULTS, META_TYPE_NAMES};

pub const MOD_NONE: i32 = 0;
pub const MOD_CTRL: i32 = KEY_STATE_LCONTROL as i32;
pub const MOD_ALT: i32 = KEY_STATE_LALT as i32;
pub const MOD_SHIFT: i32 = KEY_STATE_LSHIFT as i32;
pub const MOD_CTRL_ALT: i32 = MOD_CTRL | MOD_ALT;
pub const MOD_SHIFT_CTRL: i32 = MOD_SHIFT | MOD_CTRL;
pub const MOD_SHIFT_ALT: i32 = MOD_SHIFT | MOD_ALT;
pub const MOD_SHIFT_ALT_CTRL: i32 = MOD_SHIFT | MOD_ALT | MOD_CTRL;

/// `ModifierNames` order of `MetaEvent.h`, as values.
pub const MODIFIER_VALUES: [i32; 8] = [
    MOD_NONE,
    MOD_CTRL,
    MOD_ALT,
    MOD_SHIFT,
    MOD_CTRL_ALT,
    MOD_SHIFT_CTRL,
    MOD_SHIFT_ALT,
    MOD_SHIFT_ALT_CTRL,
];

pub const USABLE_NONE: u32 = 0;
pub const USABLE_SHELL: u32 = 1;
pub const USABLE_GAME: u32 = 2;
pub const USABLE_OBSERVER: u32 = 4;
pub const USABLE_EVERYWHERE: u32 = !0;

/// `MetaEventTranslator` and `HotKeyTranslator` use `Transition` values `DOWN`, `UP`.
pub const TRANSITION_DOWN: i32 = 0;
pub const TRANSITION_UP: i32 = 1;

/// Priorities of `GameClient::init`.
pub const PRIORITY_WINDOW: UnsignedInt = 10;
pub const PRIORITY_META_EVENT: UnsignedInt = 20;
pub const PRIORITY_HOT_KEY: UnsignedInt = 25;
pub const PRIORITY_PLACE_EVENT: UnsignedInt = 30;
pub const PRIORITY_GUI_COMMAND: UnsignedInt = 40;
pub const PRIORITY_SELECTION: UnsignedInt = 50;
pub const PRIORITY_LOOK_AT: UnsignedInt = 60;
pub const PRIORITY_COMMAND: UnsignedInt = 70;
pub const PRIORITY_HINT_SPY: UnsignedInt = 100;

/// Which `TheInGameUI` hint call a `HintSpyTranslator` makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiHint {
    Mouseover,
    Command,
    BeginAreaSelect,
    EndAreaSelect,
    Move,
    Attack,
    ForceAttack,
    Garrison,
}

/// What the translators ask of the rest of the client and of the game (`TheGameClient`,
/// `TheGameLogic`, `ThePlayerList`, `TheShell`, `TheInGameUI`, `TheMouse`). The client
/// answers these later; the defaults are an idle, running game.
pub trait ClientHost:
    ViewHost
    + crate::select_xlat::SelectionHost
    + crate::place_xlat::PlaceHost
    + crate::command_xlat::CommandHost
{
    /// `TheGameClient->getFrame()`.
    fn client_frame(&self) -> UnsignedInt {
        1
    }
    /// `TheShell && TheShell->isShellActive()`.
    fn shell_active(&self) -> bool {
        false
    }
    /// `ThePlayerList->getLocalPlayer()->isPlayerActive()`.
    fn local_player_active(&self) -> bool {
        true
    }
    /// `TheGameLogic->isInReplayGame()`.
    fn is_in_replay_game(&self) -> bool {
        false
    }
    /// The `TiVO` fast-forward toggle of `MetaEventTranslator` (message and flag).
    fn toggle_fast_forward(&mut self) {}
    /// `TheHotKeyManager->executeHotKey`.
    fn execute_hot_key(&mut self, _key: &str) -> bool {
        false
    }
    /// A `TheInGameUI` hint call of `HintSpyTranslator`.
    fn ui_hint(&mut self, _hint: UiHint, _msg: &GameMessage) {}
}

/// A host with the default answers.
#[derive(Debug, Default)]
pub struct DefaultHost;
impl ViewHost for DefaultHost {}
impl crate::select_xlat::SelectionHost for DefaultHost {}
impl crate::place_xlat::PlaceHost for DefaultHost {}
impl crate::command_xlat::CommandHost for DefaultHost {}
impl ClientHost for DefaultHost {}

/// What a translator can reach: the stream, the input devices and the host.
pub struct XlatCtx<'a> {
    pub list: &'a mut GameMessageList,
    pub keyboard: &'a Keyboard,
    pub mouse: &'a Mouse,
    pub host: &'a mut dyn ClientHost,
}

impl XlatCtx<'_> {
    /// `TheMessageStream->appendMessage`.
    pub fn append_message(&mut self, t: GameMessageType) -> MessageId {
        self.list.append_message(GameMessage::new(t, 0))
    }
    /// `TheMessageStream->insertMessage(type, after)`.
    pub fn insert_message(&mut self, t: GameMessageType, after: MessageId) -> MessageId {
        self.list
            .insert_message_after(GameMessage::new(t, 0), after)
            .unwrap_or(MessageId(0))
    }
}

impl XlatCtx<'_> {
    /// `TheInGameUI->deselectAllDrawables()`: when anything was selected the UI appends
    /// `MSG_DESTROY_SELECTED_GROUP`.
    pub fn deselect_all_drawables(&mut self) {
        if self.host.ui_deselect_all_drawables() {
            self.append_message(GameMessageType::MsgDestroySelectedGroup);
        }
    }
}

/// `GameMessageTranslator` with a context.
pub trait ClientTranslator {
    fn translate_game_message(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition;
}

struct Entry {
    id: u32,
    priority: UnsignedInt,
    translator: Box<dyn ClientTranslator>,
}

/// `MessageStream` of the client: the pending list and the translators by priority.
#[derive(Default)]
pub struct ClientStream {
    pub list: GameMessageList,
    translators: Vec<Entry>,
    next_id: u32,
}

impl ClientStream {
    pub fn new() -> Self {
        Self {
            list: GameMessageList::new(),
            translators: Vec::new(),
            next_id: 1,
        }
    }

    /// `MessageStream::attachTranslator`: after every translator of lower or equal priority.
    pub fn attach_translator(
        &mut self,
        translator: Box<dyn ClientTranslator>,
        priority: UnsignedInt,
    ) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        let at = self
            .translators
            .iter()
            .position(|e| e.priority > priority)
            .unwrap_or(self.translators.len());
        self.translators.insert(
            at,
            Entry {
                id,
                priority,
                translator,
            },
        );
        id
    }

    pub fn translator_ids(&self) -> Vec<u32> {
        self.translators.iter().map(|e| e.id).collect()
    }

    /// `MessageStream::propagateMessages`, up to the hand-over to `TheCommandList`: returns the
    /// messages that survived, in order.
    pub fn propagate_messages(
        &mut self,
        keyboard: &Keyboard,
        mouse: &Mouse,
        host: &mut dyn ClientHost,
    ) -> Vec<GameMessage> {
        for e in self.translators.iter_mut() {
            let mut index = 0usize;
            while index < self.list.messages().len() {
                let msg = self.list.messages()[index].clone();
                let disp = {
                    let mut ctx = XlatCtx {
                        list: &mut self.list,
                        keyboard,
                        mouse,
                        host: &mut *host,
                    };
                    e.translator.translate_game_message(&msg, &mut ctx)
                };
                if disp == GameMessageDisposition::DestroyMessage {
                    self.list.remove_message(msg.id());
                } else {
                    index += 1;
                }
            }
        }
        let all = self.list.messages().to_vec();
        self.list.reset();
        // TheSuperHackers: the redundant network messages never reach `TheCommandList`
        (0..all.len())
            .filter(|&i| !MessageStream::is_redundant_network_message(&all, i))
            .map(|i| all[i].clone())
            .collect()
    }
}

// ---------------------------------------------------------------- MetaMap

/// `MetaMapRec`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaMapRecord {
    pub meta: GameMessageType,
    pub key: u8,
    pub transition: i32,
    pub mod_state: i32,
    pub usable_in: u32,
}

/// `MetaMap`: the key bindings. The reference keeps the records in a list that new records
/// join at the front; [`MetaMap::records`] has the same order (last created first).
#[derive(Debug, Default, Clone)]
pub struct MetaMap {
    records: Vec<MetaMapRecord>,
}

fn find_key_index(name: &str) -> Option<usize> {
    command_map::KEY_NAMES.iter().position(|n| *n == name)
}

impl MetaMap {
    pub fn new() -> Self {
        Self {
            records: Vec::new(),
        }
    }

    pub fn records(&self) -> &[MetaMapRecord] {
        &self.records
    }

    /// `MetaMap::findGameMessageMetaType`: case-insensitive.
    pub fn find_game_message_meta_type(name: &str) -> Option<GameMessageType> {
        META_TYPE_NAMES
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, t)| *t)
    }

    /// `MetaMap::getMetaMapRec`: finds the record of a message or creates it, unbound.
    pub fn get_meta_map_rec(&mut self, t: GameMessageType) -> &mut MetaMapRecord {
        if let Some(i) = self.records.iter().position(|r| r.meta == t) {
            return &mut self.records[i];
        }
        self.records.insert(
            0,
            MetaMapRecord {
                meta: t,
                key: KEY_NONE,
                transition: TRANSITION_DOWN,
                mod_state: MOD_NONE,
                usable_in: USABLE_NONE,
            },
        );
        &mut self.records[0]
    }

    /// `MetaMap::parseMetaMap` for every `CommandMap` block of the INI, then `generateMetaMap`.
    /// `order` is the order the blocks first appeared in the files
    /// (`ClientIni::command_map_order`).
    pub fn from_command_map(blocks: &BTreeMap<String, IniMetaMapRec>, order: &[String]) -> Self {
        let mut map = Self::new();
        for name in order {
            let Some(rec) = blocks.get(name) else {
                continue;
            };
            let Some(t) = Self::find_game_message_meta_type(name) else {
                continue;
            };
            let r = map.get_meta_map_rec(t);
            r.key = KEY_CODES.get(rec.key as usize).copied().unwrap_or(KEY_NONE);
            r.transition = rec.transition;
            r.mod_state = MODIFIER_VALUES
                .get(rec.mod_state as usize)
                .copied()
                .unwrap_or(0);
            r.usable_in = rec.usable_in;
        }
        map.generate_meta_map();
        map
    }

    /// `MetaMap::generateMetaMap`: default bindings for messages the INI left unbound.
    pub fn generate_meta_map(&mut self) {
        for (t, key, transition, mod_state, usable) in META_DEFAULTS {
            let code = find_key_index(key)
                .map(|i| KEY_CODES[i])
                .unwrap_or(KEY_NONE);
            let r = self.get_meta_map_rec(t);
            if r.key == KEY_NONE {
                r.key = code;
                r.transition = transition;
                r.mod_state = mod_state;
                r.usable_in = usable;
            }
        }
    }
}

// ---------------------------------------------------------------- MetaEventTranslator

const NUM_MOUSE_BUTTONS: usize = 3;

/// `MetaEventTranslator`: raw keys that match a binding become the binding's meta message;
/// raw button releases become click messages.
pub struct MetaEventTranslator {
    map: MetaMap,
    last_key_down: u8,
    last_mod_state: i32,
    mouse_down_position: [ICoord2D; NUM_MOUSE_BUTTONS],
    next_up_should_create_double_click: [bool; NUM_MOUSE_BUTTONS],
    /// `TheMouse->m_dragTolerance`.
    pub drag_tolerance: Int,
}

impl MetaEventTranslator {
    pub fn new(map: MetaMap, drag_tolerance: Int) -> Self {
        Self {
            map,
            last_key_down: KEY_NONE,
            last_mod_state: 0,
            mouse_down_position: [ICoord2D { x: 0, y: 0 }; NUM_MOUSE_BUTTONS],
            next_up_should_create_double_click: [false; NUM_MOUSE_BUTTONS],
            drag_tolerance,
        }
    }

    pub fn last_key_down(&self) -> u8 {
        self.last_key_down
    }

    fn is_message_usable(usable_in: u32, host: &dyn ClientHost) -> bool {
        if host.client_frame() == 0 {
            return false;
        }
        let shell_active = host.shell_active();
        let observing = !host.local_player_active();
        if usable_in & USABLE_SHELL != 0 && shell_active {
            return true;
        }
        if usable_in & USABLE_GAME != 0 && !shell_active {
            return true;
        }
        usable_in & USABLE_OBSERVER != 0 && observing
    }

    fn on_mouse_event(&mut self, msg: &GameMessage, ctx: &mut XlatCtx<'_>) {
        use GameMessageType as T;
        let t = msg.message_type();
        let (index, kind) = match t {
            T::MsgRawMouseLeftButtonDown => (0, 0),
            T::MsgRawMouseMiddleButtonDown => (1, 0),
            T::MsgRawMouseRightButtonDown => (2, 0),
            T::MsgRawMouseLeftDoubleClick => (0, 1),
            T::MsgRawMouseMiddleDoubleClick => (1, 1),
            T::MsgRawMouseRightDoubleClick => (2, 1),
            T::MsgRawMouseLeftButtonUp => (0, 2),
            T::MsgRawMouseMiddleButtonUp => (1, 2),
            T::MsgRawMouseRightButtonUp => (2, 2),
            _ => return,
        };
        match kind {
            0 => {
                self.mouse_down_position[index] = pixel_of(msg);
                self.next_up_should_create_double_click[index] = false;
            }
            1 => self.next_up_should_create_double_click[index] = true,
            _ => {
                let single = [
                    T::MsgMouseLeftClick,
                    T::MsgMouseMiddleClick,
                    T::MsgMouseRightClick,
                ];
                let double = [
                    T::MsgMouseLeftDoubleClick,
                    T::MsgMouseMiddleDoubleClick,
                    T::MsgMouseRightDoubleClick,
                ];
                let location = pixel_of(msg);
                let t = if self.next_up_should_create_double_click[index] {
                    double[index]
                } else {
                    single[index]
                };
                let new_id = ctx.insert_message(t, msg.id());
                let mut region = build_region(self.mouse_down_position[index], location);
                if (region.hi.x.wrapping_sub(region.lo.x)).abs() < self.drag_tolerance
                    && (region.hi.y.wrapping_sub(region.lo.y)).abs() < self.drag_tolerance
                {
                    region.hi = region.lo;
                }
                if let Some(m) = ctx.list.get_message_mut(new_id) {
                    m.append_pixel_region_argument(region);
                    m.append_integer_argument(msg.get_argument(1).integer);
                }
            }
        }
    }

    fn on_key_event(&mut self, msg: &GameMessage, ctx: &mut XlatCtx<'_>) -> GameMessageDisposition {
        let mut disp = GameMessageDisposition::KeepMessage;
        let system_key = msg.get_argument(0).integer;
        let state = msg.get_argument(1).integer;
        let key = system_key as u8;
        let mut new_mod_state = 0i32;
        if state & KEY_STATE_CONTROL as Int != 0 {
            new_mod_state |= MOD_CTRL;
        }
        if state & KEY_STATE_SHIFT as Int != 0 {
            new_mod_state |= MOD_SHIFT;
        }
        if state & KEY_STATE_ALT as Int != 0 {
            new_mod_state |= MOD_ALT;
        }
        for map in self.map.records() {
            if !Self::is_message_usable(map.usable_in, &*ctx.host) {
                continue;
            }
            if map.key == KEY_NONE
                && new_mod_state != self.last_mod_state
                && ((map.transition == TRANSITION_UP && map.mod_state == self.last_mod_state)
                    || (map.transition == TRANSITION_DOWN && map.mod_state == new_mod_state))
            {
                // A change of the modifiers alone (`BEGIN_WAYPOINTS` while alt is held).
                ctx.append_message(map.meta);
                disp = GameMessageDisposition::DestroyMessage;
                break;
            }
            if map.key == key
                && map.mod_state == new_mod_state
                && ((map.transition == TRANSITION_UP && state & KEY_STATE_UP as Int != 0)
                    || (map.transition == TRANSITION_DOWN && state & KEY_STATE_DOWN as Int != 0))
            {
                if state & KEY_STATE_AUTOREPEAT as Int == 0 {
                    if map.meta == GameMessageType::MsgMetaToggleFastForwardReplay {
                        if ctx.host.is_in_replay_game() {
                            ctx.host.toggle_fast_forward();
                        }
                        disp = GameMessageDisposition::KeepMessage;
                        break;
                    }
                    ctx.append_message(map.meta);
                }
                disp = GameMessageDisposition::DestroyMessage;
                break;
            }
        }
        if msg.message_type() == GameMessageType::MsgRawKeyDown {
            self.last_key_down = key;
        }
        self.last_mod_state = new_mod_state;
        disp
    }
}

fn pixel_of(msg: &GameMessage) -> ICoord2D {
    msg.get_argument(0).pixel
}

/// `buildRegion`.
pub fn build_region(a: ICoord2D, b: ICoord2D) -> IRegion2D {
    IRegion2D {
        lo: ICoord2D {
            x: a.x.min(b.x),
            y: a.y.min(b.y),
        },
        hi: ICoord2D {
            x: a.x.max(b.x),
            y: a.y.max(b.y),
        },
    }
}

impl ClientTranslator for MetaEventTranslator {
    fn translate_game_message(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        let t = msg.message_type();
        if t == GameMessageType::MsgRawKeyDown || t == GameMessageType::MsgRawKeyUp {
            return self.on_key_event(msg, ctx);
        }
        let v = t.as_i32();
        if v > GameMessageType::MsgRawMouseBegin.as_i32()
            && v < GameMessageType::MsgRawMouseEnd.as_i32()
        {
            self.on_mouse_event(msg, ctx);
        }
        GameMessageDisposition::KeepMessage
    }
}

// ---------------------------------------------------------------- HotKeyTranslator

/// `HotKeyTranslator`: a plain key release with no modifier presses the window bound to it.
#[derive(Debug, Default)]
pub struct HotKeyTranslator;

impl ClientTranslator for HotKeyTranslator {
    fn translate_game_message(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        if msg.message_type() != GameMessageType::MsgRawKeyUp {
            return GameMessageDisposition::KeepMessage;
        }
        let key_state = msg.get_argument(1).integer;
        if key_state & (KEY_STATE_CONTROL | KEY_STATE_SHIFT | KEY_STATE_ALT) as Int != 0 {
            return GameMessageDisposition::KeepMessage;
        }
        let ch = ctx
            .keyboard
            .get_printable_key(msg.get_argument(0).integer as u8, 0);
        // `AsciiString::translate` of a wide character: the narrow characters pass.
        let s: String = if ch == 0 {
            String::new()
        } else {
            char::from_u32(ch as u32)
                .map(String::from)
                .unwrap_or_default()
        };
        if ctx.host.execute_hot_key(&s) {
            GameMessageDisposition::DestroyMessage
        } else {
            GameMessageDisposition::KeepMessage
        }
    }
}

// ---------------------------------------------------------------- HintSpyTranslator

/// `HintSpyTranslator`: the hint messages go to `TheInGameUI` and, for the pure hints, are eaten.
#[derive(Debug, Default)]
pub struct HintSpyTranslator;

impl ClientTranslator for HintSpyTranslator {
    fn translate_game_message(
        &mut self,
        msg: &GameMessage,
        ctx: &mut XlatCtx<'_>,
    ) -> GameMessageDisposition {
        use GameMessageType as T;
        let (hint, eat) = match msg.message_type() {
            T::MsgMouseoverDrawableHint | T::MsgMouseoverLocationHint => (UiHint::Mouseover, true),
            T::MsgDefectorHint
            | T::MsgDoMovetoHint
            | T::MsgDoAttackmovetoHint
            | T::MsgDoAttackObjectHint
            | T::MsgDoAttackObjectAfterMovingHint
            | T::MsgDoForceAttackObjectHint
            | T::MsgDoForceAttackGroundHint
            | T::MsgAddWaypointHint
            | T::MsgGetRepairedHint
            | T::MsgDockHint
            | T::MsgGetHealedHint
            | T::MsgDoRepairHint
            | T::MsgResumeConstructionHint
            | T::MsgEnterHint
            | T::MsgHijackHint
            | T::MsgSabotageHint
            | T::MsgConvertToCarbombHint
            | T::MsgValidGuicommandHint
            | T::MsgInvalidGuicommandHint
            | T::MsgCapturebuildingHint
            | T::MsgHackHint
            | T::MsgSetRallyPointHint
            | T::MsgImpossibleAttackHint
            | T::MsgDoSpecialPowerOverrideDestinationHint
            | T::MsgDoSalvageHint
            | T::MsgDoInvalidHint => (UiHint::Command, true),
            T::MsgBeginAreaSelectionHint => (UiHint::BeginAreaSelect, true),
            T::MsgEndAreaSelectionHint => (UiHint::EndAreaSelect, true),
            T::MsgDoMoveto | T::MsgDoAttackmoveto | T::MsgDoForcemoveto | T::MsgAddWaypoint => {
                (UiHint::Move, false)
            }
            T::MsgDoAttackObject => (UiHint::Attack, false),
            T::MsgDoForceAttackGround | T::MsgDoForceAttackObject => (UiHint::ForceAttack, false),
            T::MsgEnter => (UiHint::Garrison, false),
            _ => return GameMessageDisposition::KeepMessage,
        };
        ctx.host.ui_hint(hint, msg);
        if eat {
            GameMessageDisposition::DestroyMessage
        } else {
            GameMessageDisposition::KeepMessage
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{MouseButtonState, MouseIO, KEY_A, KEY_LCTRL};

    #[derive(Default)]
    struct Host {
        hot_keys: Vec<String>,
        eat: bool,
    }
    impl ViewHost for Host {}
    impl crate::select_xlat::SelectionHost for Host {}
    impl crate::place_xlat::PlaceHost for Host {}
    impl crate::command_xlat::CommandHost for Host {}
    impl ClientHost for Host {
        fn execute_hot_key(&mut self, key: &str) -> bool {
            self.hot_keys.push(key.to_string());
            self.eat
        }
    }

    fn key_up(key: u8, state: u16) -> GameMessage {
        let mut m = GameMessage::new(GameMessageType::MsgRawKeyUp, 0);
        m.append_integer_argument(key as Int);
        m.append_integer_argument(state as Int);
        m
    }

    /// Inserts a message after the first raw key up it sees, once.
    struct Tag(GameMessageType, bool);
    impl ClientTranslator for Tag {
        fn translate_game_message(
            &mut self,
            msg: &GameMessage,
            ctx: &mut XlatCtx<'_>,
        ) -> GameMessageDisposition {
            if msg.message_type() == GameMessageType::MsgRawKeyUp && !self.1 {
                self.1 = true;
                ctx.insert_message(self.0, msg.id());
            }
            GameMessageDisposition::KeepMessage
        }
    }

    #[test]
    fn translators_run_by_priority_and_see_what_earlier_ones_insert() {
        let mut stream = ClientStream::new();
        let a = stream.attach_translator(Box::new(Tag(GameMessageType::MsgMetaOptions, false)), 50);
        let b = stream.attach_translator(Box::new(HintSpyTranslator), 100);
        let c = stream.attach_translator(Box::new(HotKeyTranslator), 25);
        assert_eq!(stream.translator_ids(), vec![c, a, b]);
        stream.list.append_message(key_up(KEY_LCTRL, KEY_STATE_UP));
        let (kb, mouse) = (Keyboard::new(), Mouse::new());
        let mut host = Host::default();
        let out = stream.propagate_messages(&kb, &mouse, &mut host);
        let types: Vec<_> = out.iter().map(|m| m.message_type()).collect();
        assert_eq!(
            types,
            vec![
                GameMessageType::MsgRawKeyUp,
                GameMessageType::MsgMetaOptions
            ]
        );
    }

    #[test]
    fn hot_key_needs_a_plain_key_up_and_is_eaten_when_pressed() {
        let kb = Keyboard::new();
        let mouse = Mouse::new();
        let mut host = Host {
            eat: true,
            ..Host::default()
        };
        let mut list = GameMessageList::new();
        let mut hk = HotKeyTranslator;
        let mut ctx = XlatCtx {
            list: &mut list,
            keyboard: &kb,
            mouse: &mouse,
            host: &mut host,
        };
        assert_eq!(
            hk.translate_game_message(&key_up(KEY_A, KEY_STATE_UP), &mut ctx),
            GameMessageDisposition::DestroyMessage
        );
        assert_eq!(
            hk.translate_game_message(&key_up(KEY_A, KEY_STATE_UP | KEY_STATE_LCONTROL), &mut ctx),
            GameMessageDisposition::KeepMessage
        );
        assert_eq!(host.hot_keys, vec!["a".to_string()]);
    }

    #[test]
    fn a_held_key_repeats_after_the_delay_and_then_every_interval() {
        let mut kb = Keyboard::new();
        let mut list = GameMessageList::new();
        kb.push_device_key(KEY_A, KEY_STATE_DOWN);
        kb.update(1000, &mut list);
        kb.create_stream_messages(&mut list);
        assert_eq!(list.messages().len(), 1);
        for (now, count) in [(1332u32, 1usize), (1333, 2), (1350, 2), (1366, 3)] {
            kb.update(now, &mut list);
            kb.create_stream_messages(&mut list);
            assert_eq!(list.messages().len(), count, "at {now}");
        }
        let last = list.messages().last().unwrap();
        assert_eq!(
            last.get_argument(1).integer as u16,
            KEY_STATE_DOWN | KEY_STATE_AUTOREPEAT
        );
    }

    #[test]
    fn mouse_drag_and_wheel_messages() {
        let mut mouse = Mouse::new();
        mouse.max_x = 799;
        mouse.max_y = 599;
        mouse.input_moves_absolute = true;
        let io = |x, y, left, wheel| MouseIO {
            pos: ICoord2D { x, y },
            time: 7,
            wheel_pos: wheel,
            left_state: left,
            right_state: MouseButtonState::None,
            middle_state: MouseButtonState::None,
            ..MouseIO::default()
        };
        let mut list = GameMessageList::new();
        mouse.push_device_event(io(10, 20, MouseButtonState::Down, 0));
        mouse.update();
        mouse.create_stream_messages(0, &mut list);
        mouse.push_device_event(io(900, 20, MouseButtonState::None, 120));
        mouse.update();
        mouse.create_stream_messages(0, &mut list);
        let types: Vec<_> = list.messages().iter().map(|m| m.message_type()).collect();
        use GameMessageType as T;
        assert_eq!(
            types,
            vec![
                T::MsgRawMousePosition,
                T::MsgRawMouseLeftButtonDown,
                T::MsgRawMousePosition,
                T::MsgRawMouseLeftDrag,
                T::MsgRawMouseWheel
            ]
        );
        // The pointer is held at the right limit and the wheel is a number of notches.
        assert_eq!(list.messages()[3].get_argument(0).pixel.x, 799);
        assert_eq!(list.messages()[4].get_argument(1).real, 1.0);
    }

    #[test]
    fn click_messages_collapse_a_region_inside_the_drag_tolerance() {
        let (kb, mouse) = (Keyboard::new(), Mouse::new());
        let mut stream = ClientStream::new();
        stream.attach_translator(
            Box::new(MetaEventTranslator::new(MetaMap::new(), 8)),
            PRIORITY_META_EVENT,
        );
        let mk = |t, x, y| {
            let mut m = GameMessage::new(t, 0);
            m.append_pixel_argument(ICoord2D { x, y });
            m.append_integer_argument(0);
            m.append_integer_argument(0);
            m
        };
        stream
            .list
            .append_message(mk(GameMessageType::MsgRawMouseLeftButtonDown, 100, 100));
        stream
            .list
            .append_message(mk(GameMessageType::MsgRawMouseLeftButtonUp, 103, 99));
        stream
            .list
            .append_message(mk(GameMessageType::MsgRawMouseRightButtonDown, 100, 100));
        stream
            .list
            .append_message(mk(GameMessageType::MsgRawMouseRightButtonUp, 140, 90));
        let out = stream.propagate_messages(&kb, &mouse, &mut Host::default());
        let clicks: Vec<_> = out
            .iter()
            .filter(|m| {
                matches!(
                    m.message_type(),
                    GameMessageType::MsgMouseLeftClick | GameMessageType::MsgMouseRightClick
                )
            })
            .collect();
        assert_eq!(clicks.len(), 2);
        let left = clicks[0].get_argument(0).pixel_region;
        assert_eq!(
            (left.lo, left.hi),
            (ICoord2D { x: 100, y: 99 }, ICoord2D { x: 100, y: 99 })
        );
        let right = clicks[1].get_argument(0).pixel_region;
        assert_eq!(
            (right.lo, right.hi),
            (ICoord2D { x: 100, y: 90 }, ICoord2D { x: 140, y: 100 })
        );
    }
}
