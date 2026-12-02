//! Gadget behaviour and window input routing (slice U2 of `docs/CLIENT_ARCHITECTURE_PLAN.md`;
//! no packet: device code, golden test in `tests/golden_gadgets.rs`).
//!
//! Counterparts (`vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/`):
//! `Gadget/Gadget{PushButton,CheckBox,RadioButton,HorizontalSlider,VerticalSlider,
//! ProgressBar,StaticText,TextEntry,TabControl}.cpp`, the `gogoGadget*` creators of
//! `GameWindowManager.cpp`, and `GameWindowManager::winProcessMouseEvent`, `winProcessKey`,
//! `winSetFocus`, `winNextTab`, `winPrevTab`.
//!
//! A window has a system and an input callback. Those of the gadgets and of the generic
//! pass-through functions are [`Builtin`]s run here; any other name the layout gave
//! (`MainMenuSystem` and so on) belongs to a screen and is handed to the [`GuiHost`]. A
//! message is a [`Msg`]: the engine packs a window pointer into the first data word, which
//! is `from` here, so an integer never looks like a window. `GWM_INPUT_FOCUS` answers
//! through `d2` as the engine does through its `Bool*`.
//!
//! Left out: drawing, fonts and the audio (a click asks the host to play `GUIClick`), the
//! tooltips, and the IME. The list box and the combo box are in [`crate::gadget_list`].

use crate::window::*;

// ---- messages (`GameWindow.h`, `Gadget.h`) -----------------------------------------------

pub const GWM_CREATE: u32 = 1;
pub const GWM_DESTROY: u32 = 2;
pub const GWM_ACTIVATE: u32 = 3;
pub const GWM_ENABLE: u32 = 4;
pub const GWM_LEFT_DOWN: u32 = 5;
pub const GWM_LEFT_UP: u32 = 6;
pub const GWM_LEFT_DOUBLE_CLICK: u32 = 7;
pub const GWM_LEFT_DRAG: u32 = 8;
pub const GWM_MIDDLE_DOWN: u32 = 9;
pub const GWM_MIDDLE_UP: u32 = 10;
pub const GWM_MIDDLE_DOUBLE_CLICK: u32 = 11;
pub const GWM_MIDDLE_DRAG: u32 = 12;
pub const GWM_RIGHT_DOWN: u32 = 13;
pub const GWM_RIGHT_UP: u32 = 14;
pub const GWM_RIGHT_DOUBLE_CLICK: u32 = 15;
pub const GWM_RIGHT_DRAG: u32 = 16;
pub const GWM_MOUSE_ENTERING: u32 = 17;
pub const GWM_MOUSE_LEAVING: u32 = 18;
pub const GWM_WHEEL_UP: u32 = 19;
pub const GWM_WHEEL_DOWN: u32 = 20;
pub const GWM_CHAR: u32 = 21;
pub const GWM_SCRIPT_CREATE: u32 = 22;
pub const GWM_INPUT_FOCUS: u32 = 23;
pub const GWM_MOUSE_POS: u32 = 24;
pub const GWM_IME_CHAR: u32 = 25;
pub const GWM_IME_STRING: u32 = 26;

const G: u32 = 16384;
pub const GGM_LEFT_DRAG: u32 = G;
pub const GGM_SET_LABEL: u32 = G + 1;
pub const GGM_GET_LABEL: u32 = G + 2;
pub const GGM_FOCUS_CHANGE: u32 = G + 3;
pub const GGM_RESIZED: u32 = G + 4;
pub const GGM_CLOSE: u32 = G + 5;
pub const GBM_MOUSE_ENTERING: u32 = G + 6;
pub const GBM_MOUSE_LEAVING: u32 = G + 7;
pub const GBM_SELECTED: u32 = G + 8;
pub const GBM_SELECTED_RIGHT: u32 = G + 9;
pub const GBM_SET_SELECTION: u32 = G + 10;
pub const GSM_SLIDER_TRACK: u32 = G + 11;
pub const GSM_SET_SLIDER: u32 = G + 12;
pub const GSM_SET_MIN_MAX: u32 = G + 13;
pub const GSM_SLIDER_DONE: u32 = G + 14;
pub const GLM_ADD_ENTRY: u32 = G + 15;
pub const GLM_DEL_ENTRY: u32 = G + 16;
pub const GLM_DEL_ALL: u32 = G + 17;
pub const GLM_SELECTED: u32 = G + 18;
pub const GLM_DOUBLE_CLICKED: u32 = G + 19;
pub const GLM_RIGHT_CLICKED: u32 = G + 20;
pub const GLM_SET_SELECTION: u32 = G + 21;
pub const GLM_GET_SELECTION: u32 = G + 22;
pub const GLM_TOGGLE_MULTI_SELECTION: u32 = G + 23;
pub const GLM_GET_TEXT: u32 = G + 24;
pub const GLM_SET_UP_BUTTON: u32 = G + 25;
pub const GLM_SET_DOWN_BUTTON: u32 = G + 26;
pub const GLM_SET_SLIDER: u32 = G + 27;
pub const GLM_SCROLL_BUFFER: u32 = G + 28;
pub const GLM_UPDATE_DISPLAY: u32 = G + 29;
pub const GLM_GET_ITEM_DATA: u32 = G + 30;
pub const GLM_SET_ITEM_DATA: u32 = G + 31;
pub const GCM_ADD_ENTRY: u32 = G + 32;
pub const GCM_DEL_ENTRY: u32 = G + 33;
pub const GCM_DEL_ALL: u32 = G + 34;
pub const GCM_SELECTED: u32 = G + 35;
pub const GCM_GET_TEXT: u32 = G + 36;
pub const GCM_SET_TEXT: u32 = G + 37;
pub const GCM_EDIT_DONE: u32 = G + 38;
pub const GCM_GET_ITEM_DATA: u32 = G + 39;
pub const GCM_SET_ITEM_DATA: u32 = G + 40;
pub const GCM_GET_SELECTION: u32 = G + 41;
pub const GCM_SET_SELECTION: u32 = G + 42;
pub const GCM_UPDATE_TEXT: u32 = G + 43;
pub const GEM_GET_TEXT: u32 = G + 44;
pub const GEM_SET_TEXT: u32 = G + 45;
pub const GEM_EDIT_DONE: u32 = G + 46;
pub const GEM_UPDATE_TEXT: u32 = G + 47;
pub const GPM_SET_PROGRESS: u32 = G + 48;

// `KeyDefs.h`: the DirectInput scan codes of the retail game (the macOS build of the
// reference numbers its keys by its own enum), and the key state bits.
pub const KEY_A: i32 = 0x1E;
pub const KEY_ESC: i32 = 0x01;
pub const KEY_BACKSPACE: i32 = 0x0E;
pub const KEY_TAB: i32 = 0x0F;
pub const KEY_ENTER: i32 = 0x1C;
pub const KEY_CAPS: i32 = 0x3A;
pub const KEY_F1: i32 = 0x3B;
pub const KEY_F10: i32 = 0x44;
pub const KEY_SPACE: i32 = 0x39;
pub const KEY_F11: i32 = 0x57;
pub const KEY_F12: i32 = 0x58;
pub const KEY_KPENTER: i32 = 0x9C;
pub const KEY_HOME: i32 = 0xC7;
pub const KEY_UP: i32 = 0xC8;
pub const KEY_PGUP: i32 = 0xC9;
pub const KEY_LEFT: i32 = 0xCB;
pub const KEY_RIGHT: i32 = 0xCD;
pub const KEY_END: i32 = 0xCF;
pub const KEY_DOWN: i32 = 0xD0;
pub const KEY_PGDN: i32 = 0xD1;
pub const KEY_DEL: i32 = 0xD3;
pub const KEY_STATE_UP: i32 = 0x0001;
pub const KEY_STATE_DOWN: i32 = 0x0002;
pub const KEY_STATE_CONTROL: i32 = 0x000C;
pub const KEY_STATE_ALT: i32 = 0x00C0;

/// `Gadget.h` sizes.
pub const GADGET_SIZE: i32 = 16;
pub const HORIZONTAL_SLIDER_THUMB_WIDTH: i32 = 13;
pub const HORIZONTAL_SLIDER_THUMB_HEIGHT: i32 = 16;
pub const HORIZONTAL_SLIDER_THUMB_POSITION: i32 = HORIZONTAL_SLIDER_THUMB_HEIGHT * 2 / 3;
pub const ENTRY_TEXT_LEN: i32 = 256;
pub const NUM_TAB_PANES: usize = 8;

// `TabControl` placement enums (`GadgetTabControl.h`).
pub const TP_CENTER: i32 = 0;
pub const TP_TOPLEFT: i32 = 1;
pub const TP_BOTTOMRIGHT: i32 = 2;
pub const TP_TOP_SIDE: i32 = 3;
pub const TP_RIGHT_SIDE: i32 = 4;
pub const TP_LEFT_SIDE: i32 = 5;
pub const TP_BOTTOM_SIDE: i32 = 6;

/// `WindowMsgHandledType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handled {
    Ignored,
    Handled,
}

/// A window message: `mData1` and `mData2`, with the window pointer the engine packs into
/// the first as `from`, and `text` for the `UnicodeString*` some messages carry.
#[derive(Clone, Debug, Default)]
pub struct Msg {
    pub msg: u32,
    pub d1: isize,
    pub d2: isize,
    pub from: Option<WinId>,
    pub text: String,
    /// What a callback that answers with a number returns (`GLM_ADD_ENTRY` and
    /// `GCM_ADD_ENTRY` the row, `GLM_GET_TEXT` the colour, `GLM_GET_ITEM_DATA` the data).
    pub ret: isize,
    /// The `AddMessageStruct` of `GLM_ADD_ENTRY`.
    pub add: Option<crate::gadget_list::ListAdd>,
    /// The selection list of `GLM_SET_SELECTION` and the one `GLM_GET_SELECTION` answers.
    pub list: Vec<i32>,
}

impl Msg {
    pub fn new(msg: u32, d1: isize, d2: isize) -> Self {
        Msg {
            msg,
            d1,
            d2,
            ..Msg::default()
        }
    }
    pub fn from_window(msg: u32, from: WinId, d2: isize) -> Self {
        Msg {
            msg,
            from: Some(from),
            d2,
            ..Msg::default()
        }
    }
}

/// `SHORTTOLONG`.
pub fn pack_coords(x: i32, y: i32) -> isize {
    ((x as u16 as u32) | ((y as u16 as u32) << 16)) as isize
}

/// `LOLONGTOSHORT` and `HILONGTOSHORT`.
pub fn unpack_x(d: isize) -> i32 {
    (d as u32 & 0xFFFF) as i32
}
pub fn unpack_y(d: isize) -> i32 {
    ((d as u32 & 0xFFFF_0000) >> 16) as i32
}

/// The callbacks that are code of this crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    /// `GameWinDefaultSystem` / `GameWinDefaultInput`: ignore everything.
    Default,
    PushButton,
    CheckBox,
    RadioButton,
    HorzSlider,
    VertSlider,
    ListBox,
    /// `GadgetListBoxMultiInput`.
    ListBoxMulti,
    ComboBox,
    ProgressBar,
    StaticText,
    TextEntry,
    TabControl,
    /// `PassSelectedButtonsToParentSystem`.
    PassSelectedButtonsToParent,
    /// `PassMessagesToParentSystem`.
    PassMessagesToParent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Callback {
    Builtin(Builtin),
    /// A function of a screen, by the name the layout gave.
    Named(String),
}

impl Callback {
    /// The callback a lexicon name stands for.
    pub fn from_name(name: &str) -> Callback {
        use Builtin::*;
        let b = match name {
            "GameWinDefaultSystem" | "GameWinDefaultInput" => Default,
            "GadgetPushButtonSystem" | "GadgetPushButtonInput" => PushButton,
            "GadgetCheckBoxSystem" | "GadgetCheckBoxInput" => CheckBox,
            "GadgetRadioButtonSystem" | "GadgetRadioButtonInput" => RadioButton,
            "GadgetHorizontalSliderSystem" | "GadgetHorizontalSliderInput" => HorzSlider,
            "GadgetVerticalSliderSystem" | "GadgetVerticalSliderInput" => VertSlider,
            "GadgetListBoxSystem" | "GadgetListBoxInput" => ListBox,
            "GadgetListBoxMultiInput" => ListBoxMulti,
            "GadgetComboBoxSystem" | "GadgetComboBoxInput" => ComboBox,
            "GadgetProgressBarSystem" => ProgressBar,
            "GadgetStaticTextSystem" | "GadgetStaticTextInput" => StaticText,
            "GadgetTextEntrySystem" | "GadgetTextEntryInput" => TextEntry,
            "GadgetTabControlSystem" | "GadgetTabControlInput" => TabControl,
            "PassSelectedButtonsToParentSystem" => PassSelectedButtonsToParent,
            "PassMessagesToParentSystem" => PassMessagesToParent,
            _ => return Callback::Named(name.to_string()),
        };
        Callback::Builtin(b)
    }
}

/// What a gadget keeps in `winGetUserData`.
#[derive(Clone, Debug, Default)]
pub enum UserData {
    #[default]
    None,
    Slider(SliderData),
    Radio {
        group: i32,
        screen: i32,
    },
    Progress(i32),
    Text(String),
    Entry(EntryState),
    Tab(TabState),
    List(Box<crate::gadget_list::ListData>),
    Combo(Box<crate::gadget_list::ComboData>),
}

#[derive(Clone, Debug, Default)]
pub struct SliderData {
    pub min_val: i32,
    pub max_val: i32,
    pub num_ticks: f32,
    pub position: i32,
}

/// `EntryData`: the text is a vector of UTF-16 code units' worth of `char`s.
#[derive(Clone, Debug, Default)]
pub struct EntryState {
    pub text: Vec<char>,
    /// `sText`: as many `*` as `text` has characters.
    pub secret: Vec<char>,
    pub secret_text: bool,
    pub numerical_only: bool,
    pub alpha_numerical_only: bool,
    pub ascii_only: bool,
    pub max_text_len: i32,
    pub char_pos: i32,
    pub con_char_pos: i32,
}

#[derive(Clone, Debug, Default)]
pub struct TabState {
    pub tab_orientation: i32,
    pub tab_edge: i32,
    pub tab_width: i32,
    pub tab_height: i32,
    pub tab_count: i32,
    pub pane_border: i32,
    pub sub_pane_disabled: [bool; NUM_TAB_PANES],
    pub sub_panes: [Option<WinId>; NUM_TAB_PANES],
    pub active_tab: i32,
    pub tabs_left: i32,
    pub tabs_right: i32,
    pub tabs_top: i32,
    pub tabs_bottom: i32,
}

/// The caller of the window system: the screens' own callbacks, text measurement and sound.
pub trait GuiHost {
    /// A system message for a window whose callback is a screen function.
    fn system(&mut self, _mgr: &mut WindowManager, _win: WinId, _msg: &mut Msg) -> Handled {
        Handled::Ignored
    }
    /// An input message for such a window.
    fn input(&mut self, _mgr: &mut WindowManager, _win: WinId, _msg: &mut Msg) -> Handled {
        Handled::Ignored
    }
    /// `DisplayString::getWidth`: the width of `text` in the window's font.
    fn text_width(&mut self, _win: &GameWindow, _text: &str) -> i32 {
        0
    }
    /// An audio event by name (`GUIClick`).
    fn sound(&mut self, _name: &str) {}
    /// `timeGetTime`, in milliseconds. The default is a fixed late time, so the first click
    /// on a list box is never a double click and one soon after it always is.
    fn time_ms(&mut self) -> u32 {
        1_000_000
    }
    /// `GetDoubleClickTime`.
    fn double_click_ms(&mut self) -> u32 {
        500
    }
    /// `GameWindowManager::winFontHeight`; the dummy font library of the reference answers
    /// the point size.
    fn font_height(&mut self, font: &FontSpec) -> i32 {
        font.size
    }
    /// The font a gadget gets when its layout names none (`assignDefaultGadgetLook`).
    fn default_font(&mut self) -> FontSpec {
        FontSpec {
            name: "Times New Roman".to_string(),
            size: 14,
            bold: 0,
        }
    }
    /// `DisplayString::getSize` height of `text` wrapped at `word_wrap` pixels (0: no
    /// wrapping); the dummy display strings of the reference answer 0.
    fn text_height(&mut self, _text: &str, _word_wrap: i32) -> i32 {
        0
    }
    /// The characters the key `key` types, over the shift states
    /// (`Keyboard::getPrintableKey`).
    fn printable_chars(&mut self, _key: i32) -> Vec<char> {
        Vec::new()
    }
}

/// A host that ignores everything.
pub struct NoHost;
impl GuiHost for NoHost {}

fn bit(v: u32, b: u32) -> bool {
    v & b != 0
}

impl WindowManager {
    // ---- dispatch ------------------------------------------------------------------

    /// `winSendSystemMsg`.
    pub fn send_system_msg(
        &mut self,
        host: &mut dyn GuiHost,
        win: Option<WinId>,
        m: &mut Msg,
    ) -> Handled {
        let Some(w) = win else {
            return Handled::Ignored;
        };
        if m.msg != GWM_DESTROY && self.windows[w.0].has_status(WIN_STATUS_DESTROYED) {
            return Handled::Ignored;
        }
        let cb = self.windows[w.0].system.clone();
        match cb {
            Callback::Named(_) => host.system(self, w, m),
            Callback::Builtin(b) => self.builtin_system(host, b, w, m),
        }
    }

    /// `winSendInputMsg`.
    pub fn send_input_msg(
        &mut self,
        host: &mut dyn GuiHost,
        win: Option<WinId>,
        m: &mut Msg,
    ) -> Handled {
        let Some(w) = win else {
            return Handled::Ignored;
        };
        if m.msg != GWM_DESTROY && self.windows[w.0].has_status(WIN_STATUS_DESTROYED) {
            return Handled::Ignored;
        }
        let cb = self.windows[w.0].input.clone();
        match cb {
            Callback::Named(_) => host.input(self, w, m),
            Callback::Builtin(b) => self.builtin_input(host, b, w, m),
        }
    }

    /// Shorthand for a system message with the sender as the window word.
    pub(crate) fn sys(
        &mut self,
        host: &mut dyn GuiHost,
        to: Option<WinId>,
        msg: u32,
        from: WinId,
        d2: isize,
    ) -> Handled {
        self.send_system_msg(host, to, &mut Msg::from_window(msg, from, d2))
    }

    /// A system message of two integers.
    pub(crate) fn sys_i(
        &mut self,
        host: &mut dyn GuiHost,
        to: Option<WinId>,
        msg: u32,
        d1: isize,
        d2: isize,
    ) -> Handled {
        self.send_system_msg(host, to, &mut Msg::new(msg, d1, d2))
    }

    fn builtin_system(
        &mut self,
        host: &mut dyn GuiHost,
        b: Builtin,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        use Builtin::*;
        match b {
            Default => Handled::Ignored,
            PushButton => self.push_button_system(host, w, m),
            CheckBox => self.check_box_system(host, w, m),
            RadioButton => self.radio_button_system(host, w, m),
            HorzSlider => self.horz_slider_system(host, w, m),
            VertSlider => self.vert_slider_system(host, w, m),
            ProgressBar => self.progress_bar_system(w, m),
            StaticText => self.static_text_system(w, m),
            TextEntry => self.text_entry_system(host, w, m),
            TabControl => self.tab_control_system(host, w, m),
            ListBox | ListBoxMulti => self.list_box_system(host, w, m),
            ComboBox => self.combo_box_system(host, w, m),
            PassSelectedButtonsToParent => {
                if matches!(
                    m.msg,
                    GBM_SELECTED
                        | GBM_SELECTED_RIGHT
                        | GBM_MOUSE_ENTERING
                        | GBM_MOUSE_LEAVING
                        | GEM_EDIT_DONE
                ) {
                    if let Some(p) = self.windows[w.0].parent {
                        return self.send_system_msg(host, Some(p), m);
                    }
                }
                Handled::Ignored
            }
            PassMessagesToParent => match self.windows[w.0].parent {
                Some(p) => self.send_system_msg(host, Some(p), m),
                None => Handled::Ignored,
            },
        }
    }

    fn builtin_input(
        &mut self,
        host: &mut dyn GuiHost,
        b: Builtin,
        w: WinId,
        m: &mut Msg,
    ) -> Handled {
        use Builtin::*;
        match b {
            PushButton => self.push_button_input(host, w, m),
            CheckBox => self.check_box_input(host, w, m),
            RadioButton => self.radio_button_input(host, w, m),
            HorzSlider => self.horz_slider_input(host, w, m),
            VertSlider => self.vert_slider_input(host, w, m),
            StaticText => self.static_text_input(w, m),
            TextEntry => self.text_entry_input(host, w, m),
            TabControl => self.tab_control_input(host, w, m),
            ListBox => self.list_box_input(host, w, m),
            ListBoxMulti => self.list_box_multi_input(host, w, m),
            ComboBox => self.combo_box_input(host, w, m),
            Default | ProgressBar | PassSelectedButtonsToParent | PassMessagesToParent => {
                Handled::Ignored
            }
        }
    }

    // ---- small helpers ---------------------------------------------------------------

    pub(crate) fn owner_of(&self, w: WinId) -> Option<WinId> {
        self.windows[w.0].owner
    }

    pub(crate) fn st(&self, w: WinId) -> u32 {
        self.windows[w.0].state
    }

    pub(crate) fn set_state(&mut self, w: WinId, bits: u32) {
        self.windows[w.0].state |= bits;
    }

    pub(crate) fn clear_state(&mut self, w: WinId, bits: u32) {
        self.windows[w.0].state &= !bits;
    }

    /// `winGetChild`: the front child.
    pub(crate) fn first_child(&self, w: WinId) -> Option<WinId> {
        self.windows[w.0].children.first().copied()
    }

    /// `GameWindow::winIsChild`: `w` is an ancestor of `child`.
    pub fn win_is_child(&self, w: WinId, child: Option<WinId>) -> bool {
        let mut c = child;
        while let Some(x) = c {
            if self.windows[x.0].parent == Some(w) {
                return true;
            }
            c = self.windows[x.0].parent;
        }
        false
    }

    /// `winSetText`.
    pub fn win_set_text(&mut self, win: WinId, text: &str) {
        self.windows[win.0].text = text.to_string();
    }

    // ---- tab list, focus ---------------------------------------------------------------

    /// `registerTabList`.
    pub fn register_tab_list(&mut self, list: Vec<WinId>) {
        self.tab_list = list;
    }

    /// `clearTabList`.
    pub fn clear_tab_list(&mut self) {
        self.tab_list.clear();
    }

    /// `GameWindowManager::winNextTab`.
    pub fn win_next_tab(&mut self, host: &mut dyn GuiHost, window: WinId) {
        if self.tab_list.is_empty() || !self.modal.is_empty() {
            return;
        }
        let list = self.tab_list.clone();
        let target = match list.iter().position(|&w| w == window) {
            Some(i) if i + 1 < list.len() => list[i + 1],
            _ => list[0],
        };
        self.win_set_focus_msg(host, Some(target));
        self.win_set_lone_window_msg(host, None);
    }

    /// `GameWindowManager::winPrevTab`.
    pub fn win_prev_tab(&mut self, host: &mut dyn GuiHost, window: WinId) {
        if self.tab_list.is_empty() || !self.modal.is_empty() {
            return;
        }
        let list = self.tab_list.clone();
        let target = match list.iter().position(|&w| w == window) {
            Some(i) if i > 0 => list[i - 1],
            _ => *list.last().unwrap(),
        };
        self.win_set_focus_msg(host, Some(target));
        self.win_set_lone_window_msg(host, None);
    }

    /// `winSetLoneWindow`: the old lone window is sent `GGM_CLOSE`.
    pub fn win_set_lone_window_msg(&mut self, host: &mut dyn GuiHost, win: Option<WinId>) {
        if let Some(old) = self.win_set_lone_window(win) {
            self.send_system_msg(host, Some(old), &mut Msg::new(GGM_CLOSE, 0, 0));
        }
    }

    /// `winSetFocus` with the windows' own `GWM_INPUT_FOCUS` handling.
    pub fn win_set_focus_msg(&mut self, host: &mut dyn GuiHost, window: Option<WinId>) -> bool {
        if let Some(w) = window {
            if self.windows[w.0].has_status(WIN_STATUS_NO_FOCUS) {
                return false;
            }
        }
        if let Some(old) = self.focus {
            if Some(old) != window {
                self.send_system_msg(host, Some(old), &mut Msg::new(GWM_INPUT_FOCUS, 0, 0));
            }
        }
        self.focus = window;
        let mut wants = false;
        let mut cur = window;
        if self.focus.is_some() {
            while let Some(w) = cur {
                let mut m = Msg::new(GWM_INPUT_FOCUS, 1, 0);
                self.send_system_msg(host, Some(w), &mut m);
                if m.d2 != 0 {
                    wants = true;
                }
                if wants {
                    break;
                }
                cur = self.windows[w.0].parent;
            }
        }
        if !wants {
            self.focus = None;
        }
        true
    }

    // ---- input routing -------------------------------------------------------------------

    /// `winProcessKey`: the key goes to the focus window and up its parents until one
    /// handles it. True when it was used.
    pub fn win_process_key(&mut self, host: &mut dyn GuiHost, key: i32, state: i32) -> bool {
        let Some(mut win) = self.focus else {
            return false;
        };
        if key == 0 {
            return false;
        }
        loop {
            let mut m = Msg::new(GWM_CHAR, key as isize, state as isize);
            if self.send_input_msg(host, Some(win), &mut m) == Handled::Handled {
                return true;
            }
            match self.windows[win.0].parent {
                Some(p) => win = p,
                None => return false,
            }
        }
    }

    fn mouse_msg(
        &mut self,
        host: &mut dyn GuiHost,
        win: Option<WinId>,
        msg: u32,
        packed: isize,
    ) -> Handled {
        self.send_input_msg(host, win, &mut Msg::new(msg, packed, 0))
    }

    /// `winProcessMouseEvent`. `delta` is the mouse movement a drag event carries. True when
    /// the event was used. Tooltips are not run.
    pub fn win_process_mouse_event(
        &mut self,
        host: &mut dyn GuiHost,
        msg: u32,
        pos: (i32, i32),
        delta: (i32, i32),
    ) -> bool {
        let mut used = false;
        let packed = pack_coords(pos.0, pos.1);
        let mut window: Option<WinId> = None;
        let mut clear_grab = false;
        if let Some(captor) = self.captor {
            self.grab = None;
            window = Some(self.win_point_in_child(captor, pos.0, pos.1, false));
            let mut win = window;
            while let Some(wn) = win {
                if self.mouse_msg(host, Some(wn), msg, packed) == Handled::Handled {
                    used = true;
                    break;
                }
                if wn == captor {
                    break;
                }
                win = self.windows[wn.0].parent;
            }
        } else if let Some(grab) = self.grab {
            match msg {
                GWM_LEFT_UP => {
                    self.windows[grab.0].status &= !WIN_STATUS_ACTIVE;
                    if self.win_point_in_window(grab, pos.0, pos.1)
                        || self.windows[grab.0].has_status(WIN_STATUS_DRAGGABLE)
                    {
                        self.mouse_msg(host, Some(grab), GWM_LEFT_UP, packed);
                    }
                    clear_grab = true;
                }
                GWM_LEFT_DRAG | 0 => {
                    if self.windows[grab.0].has_status(WIN_STATUS_DRAGGABLE) {
                        let (mut dx, mut dy) = delta;
                        let g = &self.windows[grab.0];
                        if let Some(p) = g.parent {
                            let ps = self.windows[p.0].size;
                            if g.region.0 .0 + dx < 0 {
                                dx = -g.region.0 .0;
                            } else if g.region.1 .0 + dx > ps.0 {
                                dx = ps.0 - g.region.1 .0;
                            }
                            if g.region.0 .1 + dy < 0 {
                                dy = -g.region.0 .1;
                            } else if g.region.1 .1 + dy > ps.1 {
                                dy = ps.1 - g.region.1 .1;
                            }
                        }
                        let size = self.windows[grab.0].size;
                        let mut lo = self.windows[grab.0].region.0;
                        lo.0 += dx;
                        lo.1 += dy;
                        lo.0 = lo.0.max(0);
                        lo.1 = lo.1.max(0);
                        let (dw, dh) = self.display_size();
                        let hi = ((lo.0 + size.0).min(dw), (lo.1 + size.1).min(dh));
                        let lo = (hi.0 - size.0, hi.1 - size.1);
                        self.win_set_position(grab, lo.0, lo.1);
                    }
                    self.mouse_msg(host, Some(grab), msg, packed);
                }
                _ => {}
            }
            used = true;
        } else {
            if let Some(&head) = self.modal.first() {
                window = Some(self.win_point_in_child(head, pos.0, pos.1, false));
            } else {
                window =
                    self.find_window_under_mouse(pos.0, pos.1, WIN_STATUS_ABOVE, WIN_STATUS_HIDDEN);
                if window.is_none() {
                    window = self.find_window_under_mouse(
                        pos.0,
                        pos.1,
                        0,
                        WIN_STATUS_ABOVE | WIN_STATUS_BELOW | WIN_STATUS_HIDDEN,
                    );
                }
                if window.is_none() {
                    window = self.find_window_under_mouse(
                        pos.0,
                        pos.1,
                        WIN_STATUS_BELOW,
                        WIN_STATUS_HIDDEN,
                    );
                }
            }
            if let Some(wn) = window {
                if self.windows[wn.0].has_status(WIN_STATUS_NO_INPUT) {
                    window = match self.windows[wn.0].parent {
                        Some(p) if bit(self.windows[p.0].style, GWS_COMBO_BOX) => Some(p),
                        _ => None,
                    };
                }
            }
            if let Some(wn) = window {
                let mut temp = Some(wn);
                let old_lone = self.lone;
                while let Some(t) = temp {
                    if self.mouse_msg(host, Some(t), msg, packed) != Handled::Ignored {
                        break;
                    }
                    temp = self.windows[t.0].parent;
                }
                if self.lone.is_some()
                    && self.lone == old_lone
                    && (msg == GWM_LEFT_UP
                        || msg == GWM_MIDDLE_UP
                        || msg == GWM_RIGHT_UP
                        || temp.is_some())
                {
                    let lone = self.lone.unwrap();
                    if !self.win_is_child(lone, temp) {
                        self.win_set_lone_window_msg(host, None);
                    }
                }
                if let Some(t) = temp {
                    if msg == GWM_LEFT_DOWN {
                        self.grab = Some(t);
                    }
                    used = true;
                }
            }
        }
        if self.grab.is_none() && window != self.curr_mouse_rgn {
            if let Some(captor) = self.captor {
                if self.win_is_child(captor, self.curr_mouse_rgn) {
                    let c = self.curr_mouse_rgn;
                    self.mouse_msg(host, c, GWM_MOUSE_LEAVING, packed);
                }
            } else if self.curr_mouse_rgn.is_some() {
                let c = self.curr_mouse_rgn;
                self.mouse_msg(host, c, GWM_MOUSE_LEAVING, packed);
            }
            if window.is_some() {
                self.mouse_msg(host, window, GWM_MOUSE_ENTERING, packed);
            }
            self.curr_mouse_rgn = window;
        }
        if clear_grab {
            self.grab = None;
        }
        used
    }
}

// ---- gadget creation (`gogoGadget*`) -----------------------------------------------------

impl WindowManager {
    /// What `gogoGadget*` does to a window `winCreate` made: the callbacks of its kind, the
    /// owner, the user data and the windows it builds inside itself. `style` and `status`
    /// are already on the window; `radio_screen` is the name key of the layout file for a
    /// radio button. The callbacks the layout names replace these afterwards, in the loader.
    pub fn init_gadget(&mut self, win: WinId, radio_screen: i32) {
        let parent = self.windows[win.0].parent;
        let style = self.windows[win.0].style;
        let (sys, inp) = if bit(style, GWS_PUSH_BUTTON) {
            (Builtin::PushButton, Some(Builtin::PushButton))
        } else if bit(style, GWS_RADIO_BUTTON) {
            (Builtin::RadioButton, Some(Builtin::RadioButton))
        } else if bit(style, GWS_CHECK_BOX) {
            (Builtin::CheckBox, Some(Builtin::CheckBox))
        } else if bit(style, GWS_TAB_CONTROL) {
            (Builtin::TabControl, Some(Builtin::TabControl))
        } else if bit(style, GWS_HORZ_SLIDER) {
            (Builtin::HorzSlider, Some(Builtin::HorzSlider))
        } else if bit(style, GWS_VERT_SLIDER) {
            (Builtin::VertSlider, Some(Builtin::VertSlider))
        } else if bit(style, GWS_SCROLL_LISTBOX) {
            (Builtin::ListBox, Some(Builtin::ListBox))
        } else if bit(style, GWS_COMBO_BOX) {
            (Builtin::ComboBox, Some(Builtin::ComboBox))
        } else if bit(style, GWS_PROGRESS_BAR) {
            (Builtin::ProgressBar, None)
        } else if bit(style, GWS_STATIC_TEXT) {
            (Builtin::StaticText, Some(Builtin::StaticText))
        } else if bit(style, GWS_ENTRY_FIELD) {
            (Builtin::TextEntry, Some(Builtin::TextEntry))
        } else {
            return;
        };
        {
            let w = &mut self.windows[win.0];
            w.system = Callback::Builtin(sys);
            w.input = Callback::Builtin(inp.unwrap_or(Builtin::Default));
            // `winSetOwner( parent )`: a window with no parent owns itself.
            w.owner = Some(parent.unwrap_or(win));
        }
        let gadget = self.windows[win.0].gadget.clone();
        match sys {
            Builtin::RadioButton => {
                let group = match gadget {
                    GadgetData::RadioButton { group } => group,
                    _ => 0,
                };
                self.windows[win.0].user = UserData::Radio {
                    group,
                    screen: radio_screen,
                };
            }
            Builtin::HorzSlider | Builtin::VertSlider => self.create_slider(win, &gadget),
            Builtin::TabControl => self.create_tab_control(win, &gadget),
            Builtin::StaticText => {
                // The script clears TAB_STOP from a static text's style (never its status).
                self.windows[win.0].style &= !GWS_TAB_STOP;
                self.windows[win.0].user = UserData::Text(String::new());
            }
            Builtin::TextEntry => {
                let e = match gadget {
                    GadgetData::TextEntry(d) => d,
                    _ => zh_assets::wnd::EntryData {
                        max_text_len: 0,
                        secret_text: false,
                        numerical_only: false,
                        alpha_numerical_only: false,
                        ascii_only: false,
                    },
                };
                self.windows[win.0].user = UserData::Entry(EntryState {
                    secret_text: e.secret_text,
                    numerical_only: e.numerical_only,
                    alpha_numerical_only: e.alpha_numerical_only,
                    ascii_only: e.ascii_only,
                    max_text_len: (e.max_text_len as i32).min(ENTRY_TEXT_LEN),
                    ..EntryState::default()
                });
            }
            Builtin::ProgressBar => self.windows[win.0].user = UserData::Progress(0),
            Builtin::ListBox => self.create_list_box(win, &gadget),
            Builtin::ComboBox => self.create_combo_box(win, &gadget),
            _ => {}
        }
    }

    /// `gogoGadgetSlider` after the slider window: the thumb button and the tick count.
    fn create_slider(&mut self, slider: WinId, gadget: &GadgetData) {
        let (min_val, max_val) = match gadget {
            GadgetData::Slider { min_val, max_val } => (*min_val, *max_val),
            _ => (0, 0),
        };
        self.create_slider_parts(slider, min_val, max_val);
    }

    /// The thumb and the data of a slider (`gogoGadgetSlider`), also for the one inside a
    /// list box.
    pub(crate) fn create_slider_parts(&mut self, slider: WinId, min_val: i32, mut max_val: i32) {
        self.windows[slider.0].status |= WIN_STATUS_TAB_STOP;
        let style = self.windows[slider.0].style;
        let status = self.windows[slider.0].status;
        let (width, height) = self.windows[slider.0].size;
        let horz = bit(style, GWS_HORZ_SLIDER);
        let thumb_status =
            (status | WIN_STATUS_ENABLED | WIN_STATUS_DRAGGABLE) & !WIN_STATUS_HIDDEN;
        let thumb_style = GWS_PUSH_BUTTON | (style & GWS_MOUSE_TRACK);
        let thumb = if horz {
            self.win_create(
                Some(slider),
                thumb_status,
                0,
                HORIZONTAL_SLIDER_THUMB_POSITION,
                HORIZONTAL_SLIDER_THUMB_WIDTH,
                HORIZONTAL_SLIDER_THUMB_HEIGHT,
            )
        } else {
            self.win_create(Some(slider), thumb_status, 0, 0, width, width + 1)
        };
        {
            let t = &mut self.windows[thumb.0];
            t.style = thumb_style;
            t.owner = Some(slider);
            t.system = Callback::Builtin(Builtin::PushButton);
            t.input = Callback::Builtin(Builtin::PushButton);
        }
        if max_val == min_val {
            max_val = min_val + 1;
        }
        let num_ticks = if horz {
            (width - HORIZONTAL_SLIDER_THUMB_WIDTH) as f32 / (max_val - min_val) as f32
        } else {
            (height - GADGET_SIZE) as f32 / (max_val - min_val) as f32
        };
        self.windows[slider.0].user = UserData::Slider(SliderData {
            min_val,
            max_val,
            num_ticks,
            position: 0,
        });
    }
}
