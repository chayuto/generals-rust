//! `GameWindow` and the `GameWindowManager` window tree (slice U1 of
//! `docs/CLIENT_ARCHITECTURE_PLAN.md`; no packet: device code, golden test in
//! `tests/golden_window_layout.rs`).
//!
//! Counterparts: `GameClient/GUI/GameWindow.cpp` and `GameWindowManager.cpp`
//! (`vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/`). The C++ keeps windows
//! on intrusive `m_next`/`m_prev`/`m_child` lists, front of the list on top. Here every
//! window lives in an arena slot named by a [`WinId`] and the lists are `Vec`s with the
//! front at index 0, so list order is z-order exactly as in the engine.
//!
//! What is here: creation and linking (modal windows keep the front of the top-level
//! list), enable / hide / bring-to-top, position and size, hit testing
//! (`getWindowUnderCursor`, `winPointInChild`, `winPointInAnyChild`), lookup by id,
//! destruction, mouse capture, the grab window, the modal stack, keyboard focus, and
//! window layouts (`WindowLayout.cpp`). What is not: the behaviour of gadgets (system and
//! input callbacks are slice U2, so focus asks the caller whether a window takes it),
//! drawing, display strings and fonts.

use std::collections::BTreeMap;

use zh_assets::wnd::{Color, DrawEntry, WIN_COLOR_UNDEFINED};

// `WindowStatus`, one bit per name of `WindowStatusNames` (`GameWindow.h`).
pub const WIN_STATUS_ACTIVE: u32 = 0x0000_0001;
pub const WIN_STATUS_TOGGLE: u32 = 0x0000_0002;
pub const WIN_STATUS_DRAGGABLE: u32 = 0x0000_0004;
pub const WIN_STATUS_ENABLED: u32 = 0x0000_0008;
pub const WIN_STATUS_HIDDEN: u32 = 0x0000_0010;
pub const WIN_STATUS_ABOVE: u32 = 0x0000_0020;
pub const WIN_STATUS_BELOW: u32 = 0x0000_0040;
pub const WIN_STATUS_IMAGE: u32 = 0x0000_0080;
pub const WIN_STATUS_TAB_STOP: u32 = 0x0000_0100;
pub const WIN_STATUS_NO_INPUT: u32 = 0x0000_0200;
pub const WIN_STATUS_NO_FOCUS: u32 = 0x0000_0400;
pub const WIN_STATUS_DESTROYED: u32 = 0x0000_0800;
pub const WIN_STATUS_NO_FLUSH: u32 = 0x0000_8000;
pub const WIN_STATUS_RIGHT_CLICK: u32 = 0x0002_0000;
pub const WIN_STATUS_CHECK_LIKE: u32 = 0x0008_0000;
pub const WIN_STATUS_ON_MOUSE_DOWN: u32 = 0x0200_0000;
/// `WinInstanceData::m_state`.
pub const WIN_STATE_HILITED: u32 = 0x0000_0002;
pub const WIN_STATE_SELECTED: u32 = 0x0000_0004;

// `GameWindowStyle`, one bit per name of `WindowStyleNames`.
pub const GWS_PUSH_BUTTON: u32 = 1 << 0;
pub const GWS_RADIO_BUTTON: u32 = 1 << 1;
pub const GWS_CHECK_BOX: u32 = 1 << 2;
pub const GWS_VERT_SLIDER: u32 = 1 << 3;
pub const GWS_HORZ_SLIDER: u32 = 1 << 4;
pub const GWS_SCROLL_LISTBOX: u32 = 1 << 5;
pub const GWS_ENTRY_FIELD: u32 = 1 << 6;
pub const GWS_STATIC_TEXT: u32 = 1 << 7;
pub const GWS_PROGRESS_BAR: u32 = 1 << 8;
pub const GWS_USER_WINDOW: u32 = 1 << 9;
pub const GWS_MOUSE_TRACK: u32 = 1 << 10;
pub const GWS_ANIMATED: u32 = 1 << 11;
pub const GWS_TAB_STOP: u32 = 1 << 12;
pub const GWS_TAB_CONTROL: u32 = 1 << 13;
pub const GWS_TAB_PANE: u32 = 1 << 14;
pub const GWS_COMBO_BOX: u32 = 1 << 15;

/// `MAX_DRAW_DATA`.
pub const MAX_DRAW_DATA: usize = 9;

/// A window: an index into the manager's arena. Slots are never reused, so an id of a
/// destroyed window stays valid (it reads back with `WIN_STATUS_DESTROYED` set).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WinId(pub usize);

/// A layout: an index into the manager's layouts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayoutId(pub usize);

/// `WinDrawData`: the image is kept by its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawData {
    pub image: Option<String>,
    pub color: Color,
    pub border_color: Color,
}

impl Default for DrawData {
    fn default() -> Self {
        DrawData {
            image: None,
            color: WIN_COLOR_UNDEFINED,
            border_color: WIN_COLOR_UNDEFINED,
        }
    }
}

impl From<&DrawEntry> for DrawData {
    fn from(e: &DrawEntry) -> Self {
        DrawData {
            image: e.image.clone(),
            color: e.color,
            border_color: e.border_color,
        }
    }
}

/// `TextDrawData`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextDraw {
    pub color: Color,
    pub border_color: Color,
}

impl Default for TextDraw {
    fn default() -> Self {
        TextDraw {
            color: WIN_COLOR_UNDEFINED,
            border_color: WIN_COLOR_UNDEFINED,
        }
    }
}

/// A font as the layout file asks for it; the font library is a later slice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontSpec {
    pub name: String,
    pub size: i32,
    pub bold: i32,
}

/// The four callbacks of a window, by the name the `.wnd` gave. `resolved` says whether
/// the function lexicon knew the name, which is when the engine sets the callback.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallbackNames {
    pub system: Option<String>,
    pub input: Option<String>,
    pub tooltip: Option<String>,
    pub draw: Option<String>,
    pub system_resolved: bool,
    pub input_resolved: bool,
    pub tooltip_resolved: bool,
    pub draw_resolved: bool,
}

/// The data a gadget kind keeps beside the instance data, as the `.wnd` states it.
/// Gadget behaviour (slice U2) reads and changes these.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum GadgetData {
    #[default]
    None,
    ListBox(zh_assets::wnd::ListboxData),
    ComboBox(zh_assets::wnd::ComboBoxData),
    Slider {
        min_val: i32,
        max_val: i32,
    },
    RadioButton {
        group: i32,
    },
    StaticText {
        centered: bool,
    },
    TextEntry(zh_assets::wnd::EntryData),
    TabControl(zh_assets::wnd::TabControlData),
}

/// `GameWindow` with its `WinInstanceData`.
#[derive(Clone, Debug)]
pub struct GameWindow {
    pub status: u32,
    pub style: u32,
    /// `winGetWindowId`: the name key of `name`.
    pub id: i32,
    /// `m_decoratedNameString`.
    pub name: String,
    /// `m_size`.
    pub size: (i32, i32),
    /// `m_region`: relative to the parent, `lo` is the window's position.
    pub region: ((i32, i32), (i32, i32)),
    pub parent: Option<WinId>,
    /// Front (topmost) first.
    pub children: Vec<WinId>,
    pub layout: Option<LayoutId>,
    pub text_label: String,
    pub tooltip_label: String,
    pub tooltip_delay: i32,
    pub header_template: String,
    pub font: Option<FontSpec>,
    pub image_offset: (i32, i32),
    pub enabled_draw: [DrawData; MAX_DRAW_DATA],
    pub disabled_draw: [DrawData; MAX_DRAW_DATA],
    pub hilite_draw: [DrawData; MAX_DRAW_DATA],
    /// The draw data of the parts a gadget has inside (list box buttons, slider thumb,
    /// combo box parts), by the script token.
    pub part_draw: BTreeMap<String, Vec<DrawData>>,
    pub enabled_text: TextDraw,
    pub disabled_text: TextDraw,
    pub hilite_text: TextDraw,
    pub callbacks: CallbackNames,
    pub gadget: GadgetData,
    /// `WinInstanceData::m_state` (`WIN_STATE_*`).
    pub state: u32,
    /// `m_instData.m_owner`: where a gadget sends its messages.
    pub owner: Option<WinId>,
    /// `m_instData.m_text`.
    pub text: String,
    /// The window's system and input callbacks (slice U2, `gadget`).
    pub system: crate::gadget::Callback,
    pub input: crate::gadget::Callback,
    /// `winGetUserData`: what a gadget keeps beside the instance data.
    pub user: crate::gadget::UserData,
}

impl GameWindow {
    fn new() -> Self {
        GameWindow {
            status: 0,
            style: 0,
            id: 0,
            name: String::new(),
            size: (0, 0),
            region: ((0, 0), (0, 0)),
            parent: None,
            children: Vec::new(),
            layout: None,
            text_label: String::new(),
            tooltip_label: String::new(),
            tooltip_delay: -1,
            header_template: String::new(),
            font: None,
            image_offset: (0, 0),
            enabled_draw: Default::default(),
            disabled_draw: Default::default(),
            hilite_draw: Default::default(),
            part_draw: BTreeMap::new(),
            enabled_text: TextDraw::default(),
            disabled_text: TextDraw::default(),
            hilite_text: TextDraw::default(),
            callbacks: CallbackNames::default(),
            gadget: GadgetData::None,
            state: 0,
            owner: None,
            text: String::new(),
            system: crate::gadget::Callback::Builtin(crate::gadget::Builtin::Default),
            input: crate::gadget::Callback::Builtin(crate::gadget::Builtin::Default),
            user: crate::gadget::UserData::None,
        }
    }

    /// `BitIsSet( m_status, bits )`: any of the bits.
    pub fn has_status(&self, bits: u32) -> bool {
        self.status & bits != 0
    }

    /// `normalizeWindowRegion`.
    fn normalize_region(&mut self) {
        if self.region.0 .0 > self.region.1 .0 {
            std::mem::swap(&mut self.region.0 .0, &mut self.region.1 .0);
        }
        if self.region.0 .1 > self.region.1 .1 {
            std::mem::swap(&mut self.region.0 .1, &mut self.region.1 .1);
        }
    }
}

/// `WindowLayout`: the windows of one `.wnd` file.
#[derive(Clone, Debug, Default)]
pub struct WindowLayout {
    pub filename: String,
    /// `m_windowList` front first: the last window added is first.
    pub windows: Vec<WinId>,
    pub hidden: bool,
    pub init: Option<String>,
    pub update: Option<String>,
    pub shutdown: Option<String>,
}

/// `GameWindowManager`'s window state.
#[derive(Debug)]
pub struct WindowManager {
    pub(crate) windows: Vec<GameWindow>,
    /// `m_windowList`: top-level windows, front first.
    pub(crate) list: Vec<WinId>,
    /// `m_modalHead`: the modal stack, head first.
    pub(crate) modal: Vec<WinId>,
    /// `m_destroyList`.
    pub(crate) destroyed: Vec<WinId>,
    layouts: Vec<WindowLayout>,
    pub(crate) focus: Option<WinId>,
    pub(crate) captor: Option<WinId>,
    pub(crate) grab: Option<WinId>,
    pub(crate) lone: Option<WinId>,
    /// `m_currMouseRgn`: the window the mouse was last found over.
    pub(crate) curr_mouse_rgn: Option<WinId>,
    /// `m_tabList`.
    pub(crate) tab_list: Vec<WinId>,
    /// `TheDisplay`'s size, which the layout loader scales to.
    display: (i32, i32),
}

impl WindowManager {
    pub fn new(display_width: i32, display_height: i32) -> Self {
        WindowManager {
            windows: Vec::new(),
            list: Vec::new(),
            modal: Vec::new(),
            destroyed: Vec::new(),
            layouts: Vec::new(),
            focus: None,
            captor: None,
            grab: None,
            lone: None,
            curr_mouse_rgn: None,
            tab_list: Vec::new(),
            display: (display_width, display_height),
        }
    }

    /// `m_currMouseRgn`: the window the mouse is in.
    pub fn mouse_region(&self) -> Option<WinId> {
        self.curr_mouse_rgn
    }

    pub fn display_size(&self) -> (i32, i32) {
        self.display
    }

    pub fn window(&self, id: WinId) -> &GameWindow {
        &self.windows[id.0]
    }

    pub fn window_mut(&mut self, id: WinId) -> &mut GameWindow {
        &mut self.windows[id.0]
    }

    /// `winGetWindowList`: the top-level windows, front first.
    pub fn top_level(&self) -> &[WinId] {
        &self.list
    }

    pub fn destroyed(&self) -> &[WinId] {
        &self.destroyed
    }

    pub fn layout(&self, id: LayoutId) -> &WindowLayout {
        &self.layouts[id.0]
    }

    pub fn layout_mut(&mut self, id: LayoutId) -> &mut WindowLayout {
        &mut self.layouts[id.0]
    }

    pub fn modal_stack(&self) -> &[WinId] {
        &self.modal
    }

    // ---- creation and linking ------------------------------------------------------

    /// `winCreate` without the instance data: a window at `x, y` (relative to `parent`)
    /// of `width` by `height`, linked as the front child of `parent` or, with none, the
    /// front of the top-level list behind any modal windows.
    pub fn win_create(
        &mut self,
        parent: Option<WinId>,
        status: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> WinId {
        let id = WinId(self.windows.len());
        self.windows.push(GameWindow::new());
        match parent {
            Some(p) => self.add_window_to_parent(id, p),
            None => self.link_window(id),
        }
        let w = &mut self.windows[id.0];
        w.status = status;
        w.size = (width, height);
        w.region = ((x, y), (x + width, y + height));
        w.normalize_region();
        id
    }

    /// `linkWindow`: the front of the top-level list, or just behind the last modal
    /// window on it.
    pub fn link_window(&mut self, window: WinId) {
        let mut last_modal = None;
        for (i, &tmp) in self.list.iter().enumerate() {
            if self.modal.iter().any(|&m| m == tmp && m != window) {
                last_modal = Some(i);
            }
        }
        match last_modal {
            None => self.list.insert(0, window),
            Some(i) => self.list.insert(i + 1, window),
        }
    }

    /// `unlinkWindow`.
    pub fn unlink_window(&mut self, window: WinId) {
        self.list.retain(|&w| w != window);
    }

    /// `addWindowToParent`: the new front child.
    pub fn add_window_to_parent(&mut self, window: WinId, parent: WinId) {
        self.windows[parent.0].children.insert(0, window);
        self.windows[window.0].parent = Some(parent);
    }

    /// `addWindowToParentAtEnd`.
    pub fn add_window_to_parent_at_end(&mut self, window: WinId, parent: WinId) {
        self.windows[parent.0].children.push(window);
        self.windows[window.0].parent = Some(parent);
    }

    /// `unlinkChildWindow`.
    pub fn unlink_child_window(&mut self, window: WinId) {
        if let Some(p) = self.windows[window.0].parent.take() {
            self.windows[p.0].children.retain(|&c| c != window);
        }
    }

    /// `insertWindowAheadOf`: `window` goes just before `ahead_of` in its list, and takes
    /// its parent; with no `ahead_of` it is linked at the top level.
    pub fn insert_window_ahead_of(&mut self, window: WinId, ahead_of: Option<WinId>) {
        let Some(a) = ahead_of else {
            self.link_window(window);
            return;
        };
        match self.windows[a.0].parent {
            None => {
                let i = self.list.iter().position(|&w| w == a).unwrap_or(0);
                self.list.insert(i, window);
            }
            Some(p) => {
                let i = self.windows[p.0]
                    .children
                    .iter()
                    .position(|&w| w == a)
                    .unwrap_or(0);
                self.windows[p.0].children.insert(i, window);
                self.windows[window.0].parent = Some(p);
            }
        }
    }

    // ---- state ---------------------------------------------------------------------

    /// `GameWindowManager::isEnabled`: the window and every ancestor enabled.
    pub fn is_enabled(&self, win: WinId) -> bool {
        let mut cur = Some(win);
        while let Some(w) = cur {
            if !self.windows[w.0].has_status(WIN_STATUS_ENABLED) {
                return false;
            }
            cur = self.windows[w.0].parent;
        }
        true
    }

    /// `GameWindowManager::isHidden`: the window or any ancestor hidden.
    pub fn is_hidden(&self, win: WinId) -> bool {
        let mut cur = Some(win);
        while let Some(w) = cur {
            if self.windows[w.0].has_status(WIN_STATUS_HIDDEN) {
                return true;
            }
            cur = self.windows[w.0].parent;
        }
        false
    }

    /// `winEnable`: the window and all below it.
    pub fn win_enable(&mut self, win: WinId, enable: bool) {
        let w = &mut self.windows[win.0];
        if enable {
            w.status |= WIN_STATUS_ENABLED;
        } else {
            w.status &= !WIN_STATUS_ENABLED;
        }
        for c in self.windows[win.0].children.clone() {
            self.win_enable(c, enable);
        }
    }

    /// `winHide`: hiding drops focus, modality and mouse capture of the window and its
    /// children (`windowHiding`).
    pub fn win_hide(&mut self, win: WinId, hide: bool) {
        if hide {
            self.windows[win.0].status |= WIN_STATUS_HIDDEN;
            self.window_hiding(win);
        } else {
            self.windows[win.0].status &= !WIN_STATUS_HIDDEN;
        }
    }

    fn window_hiding(&mut self, win: WinId) {
        if self.focus == Some(win) {
            self.focus = None;
        }
        self.win_unset_modal(win);
        if self.captor == Some(win) {
            self.captor = None;
        }
        for c in self.windows[win.0].children.clone() {
            self.window_hiding(c);
        }
    }

    /// `winSetStatus`: sets the bits and returns the status before.
    pub fn win_set_status(&mut self, win: WinId, status: u32) -> u32 {
        let w = &mut self.windows[win.0];
        let old = w.status;
        w.status |= status;
        old
    }

    /// `winClearStatus`: clears the bits and returns the status before.
    pub fn win_clear_status(&mut self, win: WinId, status: u32) -> u32 {
        let w = &mut self.windows[win.0];
        let old = w.status;
        w.status &= !status;
        old
    }

    /// `hideWindowsInRange`.
    pub fn hide_windows_in_range(
        &mut self,
        base: Option<WinId>,
        first: i32,
        last: i32,
        hide: bool,
    ) {
        for i in first..=last {
            if let Some(w) = self.win_get_window_from_id(base, i) {
                self.win_hide(w, hide);
            }
        }
    }

    /// `enableWindowsInRange`.
    pub fn enable_windows_in_range(
        &mut self,
        base: Option<WinId>,
        first: i32,
        last: i32,
        enable: bool,
    ) {
        for i in first..=last {
            if let Some(w) = self.win_get_window_from_id(base, i) {
                self.win_enable(w, enable);
            }
        }
    }

    // ---- geometry ------------------------------------------------------------------

    /// `winSetPosition`.
    pub fn win_set_position(&mut self, win: WinId, x: i32, y: i32) {
        let w = &mut self.windows[win.0];
        w.region = ((x, y), (x + w.size.0, y + w.size.1));
        w.normalize_region();
    }

    /// `winSetSize` (the resize message to the system callback is slice U2).
    pub fn win_set_size(&mut self, win: WinId, width: i32, height: i32) {
        let w = &mut self.windows[win.0];
        w.size = (width, height);
        w.region.1 = (w.region.0 .0 + width, w.region.0 .1 + height);
    }

    /// `winGetScreenPosition`: the position summed up the parent chain.
    pub fn win_get_screen_position(&self, win: WinId) -> (i32, i32) {
        let w = &self.windows[win.0];
        let (mut x, mut y) = w.region.0;
        let mut p = w.parent;
        while let Some(pw) = p {
            let pw = &self.windows[pw.0];
            x += pw.region.0 .0;
            y += pw.region.0 .1;
            p = pw.parent;
        }
        (x, y)
    }

    /// `winPointInWindow`: inside the window's screen rectangle, edges included.
    pub fn win_point_in_window(&self, win: WinId, x: i32, y: i32) -> bool {
        let (wx, wy) = self.win_get_screen_position(win);
        let (w, h) = self.windows[win.0].size;
        x >= wx && x <= wx + w && y >= wy && y <= wy + h
    }

    // ---- ids -----------------------------------------------------------------------

    /// `winGetWindowFromId`: from `window` (or the front of the top-level list) on, each
    /// window then its subtree, then the next sibling.
    pub fn win_get_window_from_id(&self, window: Option<WinId>, id: i32) -> Option<WinId> {
        let (siblings, start) = match window {
            None => (&self.list, 0),
            Some(w) => match self.windows[w.0].parent {
                None => (&self.list, self.list.iter().position(|&x| x == w)?),
                Some(p) => {
                    let ch = &self.windows[p.0].children;
                    (ch, ch.iter().position(|&x| x == w)?)
                }
            },
        };
        for &w in &siblings[start..] {
            let win = &self.windows[w.0];
            if win.id == id {
                return Some(w);
            }
            if let Some(&first) = win.children.first() {
                if let Some(found) = self.win_get_window_from_id(Some(first), id) {
                    return Some(found);
                }
            }
        }
        None
    }

    // ---- z-order -------------------------------------------------------------------

    /// `winBringToTop`: to the front of its siblings (or of the top-level list), and to
    /// the front of its layout. A top-level window that is not in the list is refused.
    pub fn win_bring_to_top(&mut self, win: WinId) -> bool {
        match self.windows[win.0].parent {
            Some(p) => {
                self.unlink_child_window(win);
                self.add_window_to_parent(win, p);
            }
            None => {
                if !self.list.contains(&win) {
                    return false;
                }
                self.unlink_window(win);
                self.link_window(win);
            }
        }
        if let Some(l) = self.windows[win.0].layout {
            self.layout_remove_window(l, win);
            self.layout_add_window(l, win);
        }
        true
    }

    /// `winActivate`: to the top, active and shown.
    pub fn win_activate(&mut self, win: WinId) -> bool {
        if !self.win_bring_to_top(win) {
            return false;
        }
        self.windows[win.0].status |= WIN_STATUS_ACTIVE;
        self.win_hide(win, false);
        true
    }

    // ---- hit testing ---------------------------------------------------------------

    fn origin_of(&self, child: WinId) -> (i32, i32) {
        let c = &self.windows[child.0];
        let (mut x, mut y) = c.region.0;
        let mut p = c.parent;
        while let Some(pw) = p {
            let pw = &self.windows[pw.0];
            x += pw.region.0 .0;
            y += pw.region.0 .1;
            p = pw.parent;
        }
        (x, y)
    }

    /// `GameWindow::winPointInChild`: the deepest window under the point, going down
    /// through the first child (front first) that holds the point, is shown and, unless
    /// `ignore_enable_check`, enabled; `win` itself when none does. The engine plays a
    /// click sound for a disabled child here; the sound is not part of this.
    pub fn win_point_in_child(
        &self,
        win: WinId,
        x: i32,
        y: i32,
        ignore_enable_check: bool,
    ) -> WinId {
        for &c in &self.windows[win.0].children {
            let (ox, oy) = self.origin_of(c);
            let cw = &self.windows[c.0];
            if x >= ox && x <= ox + cw.size.0 && y >= oy && y <= oy + cw.size.1 {
                let enabled = ignore_enable_check || cw.has_status(WIN_STATUS_ENABLED);
                let hidden = cw.has_status(WIN_STATUS_HIDDEN);
                if !hidden && enabled {
                    return self.win_point_in_child(c, x, y, ignore_enable_check);
                }
            }
        }
        win
    }

    /// `GameWindow::winPointInAnyChild`.
    pub fn win_point_in_any_child(
        &self,
        win: WinId,
        x: i32,
        y: i32,
        ignore_hidden: bool,
        ignore_enable_check: bool,
    ) -> WinId {
        for &c in &self.windows[win.0].children {
            let (ox, oy) = self.origin_of(c);
            let cw = &self.windows[c.0];
            if x >= ox
                && x <= ox + cw.size.0
                && y >= oy
                && y <= oy + cw.size.1
                && !(ignore_hidden && cw.has_status(WIN_STATUS_HIDDEN))
            {
                return self.win_point_in_child(c, x, y, ignore_enable_check);
            }
        }
        win
    }

    fn in_region(&self, w: WinId, x: i32, y: i32) -> bool {
        let r = self.windows[w.0].region;
        x >= r.0 .0 && x <= r.1 .0 && y >= r.0 .1 && y <= r.1 .1
    }

    /// `GameWindowManager::getWindowUnderCursor`: the window that gets the mouse at
    /// `x, y`. The mouse captor, the grab window and the topmost modal window each
    /// take it whole; otherwise the top-level list is searched three times, for ABOVE
    /// windows, plain ones and BELOW ones, and a hit window with NO_INPUT (or, with
    /// `ignore_enabled`, one that is not enabled) gives nothing.
    pub fn get_window_under_cursor(&self, x: i32, y: i32, ignore_enabled: bool) -> Option<WinId> {
        if let Some(c) = self.captor {
            return Some(self.win_point_in_child(c, x, y, ignore_enabled));
        }
        if let Some(g) = self.grab {
            return Some(self.win_point_in_child(g, x, y, ignore_enabled));
        }
        if let Some(&m) = self.modal.first() {
            return Some(self.win_point_in_child(m, x, y, ignore_enabled));
        }
        let pass = |want: u32, forbid: u32, need_all: bool| -> Option<WinId> {
            for &w in &self.list {
                let win = &self.windows[w.0];
                let status_ok = if need_all {
                    win.has_status(want) && !win.has_status(forbid)
                } else {
                    !win.has_status(forbid)
                };
                if status_ok
                    && self.in_region(w, x, y)
                    && (win.has_status(WIN_STATUS_ENABLED) || ignore_enabled)
                {
                    return Some(self.win_point_in_child(w, x, y, ignore_enabled));
                }
            }
            None
        };
        let mut found = pass(WIN_STATUS_ABOVE, WIN_STATUS_HIDDEN, true);
        if found.is_none() {
            found = pass(
                0,
                WIN_STATUS_ABOVE | WIN_STATUS_BELOW | WIN_STATUS_HIDDEN,
                false,
            );
        }
        if found.is_none() {
            found = pass(WIN_STATUS_BELOW, WIN_STATUS_HIDDEN, true);
        }
        let w = found?;
        let win = &self.windows[w.0];
        if win.has_status(WIN_STATUS_NO_INPUT) {
            return None;
        }
        if ignore_enabled && !win.has_status(WIN_STATUS_ENABLED) {
            return None;
        }
        Some(w)
    }

    /// `GameWindowManager::findWindowUnderMouse` without the tooltip window: the first
    /// enabled top-level window whose region holds the point and that has all of the
    /// `required` status bits (any, when 0) and none of the `forbidden` ones, then the
    /// deepest enabled child under the point.
    pub fn find_window_under_mouse(
        &self,
        x: i32,
        y: i32,
        required: u32,
        forbidden: u32,
    ) -> Option<WinId> {
        for &w in &self.list {
            let win = &self.windows[w.0];
            if (win.has_status(required) || required == 0)
                && !win.has_status(forbidden)
                && self.in_region(w, x, y)
                && win.has_status(WIN_STATUS_ENABLED)
            {
                return Some(self.win_point_in_child(w, x, y, false));
            }
        }
        None
    }

    // ---- destruction ---------------------------------------------------------------

    /// `winDestroy`: marks the window and its children destroyed, drops them from the
    /// lists, the focus, the capture, the modal stack, the grab and their layout, and
    /// queues them on the destroy list.
    pub fn win_destroy(&mut self, win: WinId) {
        if self.windows[win.0].has_status(WIN_STATUS_DESTROYED) {
            return;
        }
        self.windows[win.0].status |= WIN_STATUS_DESTROYED;
        if self.captor == Some(win) {
            self.captor = None;
        }
        if self.focus == Some(win) {
            self.focus = None;
        }
        self.win_unset_modal(win);
        if self.grab == Some(win) {
            self.grab = None;
        }
        for c in self.windows[win.0].children.clone() {
            self.win_destroy(c);
        }
        if self.windows[win.0].parent.is_none() {
            self.unlink_window(win);
        } else {
            self.unlink_child_window(win);
        }
        self.destroyed.insert(0, win);
        if let Some(l) = self.windows[win.0].layout {
            self.layout_remove_window(l, win);
        }
    }

    /// `winDestroyAll`: every top-level window.
    pub fn win_destroy_all(&mut self) {
        for w in self.list.clone() {
            self.win_destroy(w);
        }
    }

    // ---- capture, grab, modal, focus ------------------------------------------------

    /// `winCapture`: fails (false) when a window already has the mouse.
    pub fn win_capture(&mut self, win: Option<WinId>) -> bool {
        if self.captor.is_some() {
            return false;
        }
        self.captor = win;
        true
    }

    /// `winRelease`.
    pub fn win_release(&mut self, win: WinId) {
        if self.captor == Some(win) {
            self.captor = None;
        }
    }

    pub fn win_get_capture(&self) -> Option<WinId> {
        self.captor
    }

    pub fn win_get_grab_window(&self) -> Option<WinId> {
        self.grab
    }

    pub fn win_set_grab_window(&mut self, win: Option<WinId>) {
        self.grab = win;
    }

    pub fn win_get_lone_window(&self) -> Option<WinId> {
        self.lone
    }

    /// `winSetLoneWindow`; the close message the engine sends the old lone window is
    /// slice U2, so the old one is returned to the caller.
    pub fn win_set_lone_window(&mut self, win: Option<WinId>) -> Option<WinId> {
        if self.lone == win {
            return None;
        }
        let old = self.lone;
        self.lone = win;
        old
    }

    /// `winSetModal`: only top-level windows go modal; one already on the stack moves
    /// to the head.
    pub fn win_set_modal(&mut self, win: WinId) -> bool {
        if self.windows[win.0].parent.is_some() {
            return false;
        }
        self.modal.retain(|&m| m != win);
        self.modal.insert(0, win);
        true
    }

    /// `winUnsetModal`: false when the window was not on the stack.
    pub fn win_unset_modal(&mut self, win: WinId) -> bool {
        match self.modal.iter().position(|&m| m == win) {
            Some(i) => {
                self.modal.remove(i);
                true
            }
            None => false,
        }
    }

    pub fn win_get_focus(&self) -> Option<WinId> {
        self.focus
    }

    /// `winSetFocus`. The engine sends `GWM_INPUT_FOCUS` to the old focus (losing) and
    /// then to the window and up its parents until one wants it; the callback stands for
    /// those system messages: `wants_focus(window, gained)` and, for `gained`, its
    /// answer says whether the window takes the focus. A window with NO_FOCUS is refused
    /// (false); setting `None` clears the focus.
    pub fn win_set_focus(
        &mut self,
        window: Option<WinId>,
        wants_focus: &mut dyn FnMut(&WindowManager, WinId, bool) -> bool,
    ) -> bool {
        if let Some(w) = window {
            if self.windows[w.0].has_status(WIN_STATUS_NO_FOCUS) {
                return false;
            }
        }
        if let Some(old) = self.focus {
            if Some(old) != window {
                wants_focus(self, old, false);
            }
        }
        self.focus = window;
        let mut taken = false;
        let mut cur = window;
        while let Some(w) = cur {
            if wants_focus(self, w, true) {
                taken = true;
                break;
            }
            cur = self.windows[w.0].parent;
        }
        if !taken {
            self.focus = None;
        }
        true
    }

    // ---- layouts -------------------------------------------------------------------

    /// A new, empty layout.
    pub fn new_layout(&mut self, filename: &str) -> LayoutId {
        self.layouts.push(WindowLayout {
            filename: filename.to_string(),
            ..WindowLayout::default()
        });
        LayoutId(self.layouts.len() - 1)
    }

    /// `WindowLayout::addWindow`: the new front of the layout's list, once.
    pub fn layout_add_window(&mut self, layout: LayoutId, window: WinId) {
        if self.layouts[layout.0].windows.contains(&window) {
            return;
        }
        self.layouts[layout.0].windows.insert(0, window);
        self.windows[window.0].layout = Some(layout);
    }

    /// `WindowLayout::removeWindow`.
    pub fn layout_remove_window(&mut self, layout: LayoutId, window: WinId) {
        let l = &mut self.layouts[layout.0];
        if let Some(i) = l.windows.iter().position(|&w| w == window) {
            l.windows.remove(i);
            self.windows[window.0].layout = None;
        }
    }

    /// `WindowLayout::hide`.
    pub fn layout_hide(&mut self, layout: LayoutId, hide: bool) {
        for w in self.layouts[layout.0].windows.clone() {
            self.win_hide(w, hide);
        }
        self.layouts[layout.0].hidden = hide;
    }

    /// `WindowLayout::bringForward`: every window to the top, last of the layout first,
    /// which leaves the layout's first window on top.
    pub fn layout_bring_forward(&mut self, layout: LayoutId) {
        let wins = self.layouts[layout.0].windows.clone();
        for &w in wins.iter().rev() {
            self.win_bring_to_top(w);
        }
    }

    /// `WindowLayout::destroyWindows`.
    pub fn layout_destroy_windows(&mut self, layout: LayoutId) {
        while let Some(&w) = self.layouts[layout.0].windows.first() {
            self.layout_remove_window(layout, w);
            self.win_destroy(w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: u32 = WIN_STATUS_ENABLED;

    #[test]
    fn new_top_level_windows_go_to_the_front() {
        let mut m = WindowManager::new(800, 600);
        let a = m.win_create(None, EN, 0, 0, 10, 10);
        let b = m.win_create(None, EN, 0, 0, 10, 10);
        assert_eq!(m.top_level(), &[b, a]);
        m.win_bring_to_top(a);
        assert_eq!(m.top_level(), &[a, b]);
    }

    #[test]
    fn modal_windows_keep_the_front() {
        let mut m = WindowManager::new(800, 600);
        let a = m.win_create(None, EN, 0, 0, 10, 10);
        assert!(m.win_set_modal(a));
        let b = m.win_create(None, EN, 0, 0, 10, 10);
        assert_eq!(m.top_level(), &[a, b]);
        m.win_bring_to_top(b);
        assert_eq!(m.top_level(), &[a, b]);
        assert!(m.win_unset_modal(a));
        m.win_bring_to_top(b);
        assert_eq!(m.top_level(), &[b, a]);
    }

    #[test]
    fn children_are_relative_and_hit_tests_take_the_front_child() {
        let mut m = WindowManager::new(800, 600);
        let root = m.win_create(None, EN, 100, 100, 200, 200);
        let c1 = m.win_create(Some(root), EN, 10, 10, 50, 50);
        let c2 = m.win_create(Some(root), EN, 20, 20, 50, 50);
        assert_eq!(m.window(root).children, vec![c2, c1]);
        assert_eq!(m.win_get_screen_position(c2), (120, 120));
        assert!(m.win_point_in_window(c1, 110, 110));
        // Both hold (130, 130): the later child is in front.
        assert_eq!(m.get_window_under_cursor(130, 130, false), Some(c2));
        assert_eq!(m.get_window_under_cursor(112, 112, false), Some(c1));
        assert_eq!(m.get_window_under_cursor(105, 105, false), Some(root));
        assert_eq!(m.get_window_under_cursor(5, 5, false), None);
        // A hidden child is skipped, a disabled one too unless ignored.
        m.win_hide(c2, true);
        assert_eq!(m.get_window_under_cursor(130, 130, false), Some(c1));
        m.win_hide(c2, false);
        m.win_enable(c2, false);
        assert_eq!(m.get_window_under_cursor(130, 130, false), Some(c1));
        // `ignore_enabled` looks past disabled children, but a disabled result is
        // then dropped (the engine's last check).
        assert_eq!(m.get_window_under_cursor(130, 130, true), None);
    }

    #[test]
    fn above_and_below_windows_are_searched_in_three_passes() {
        let mut m = WindowManager::new(800, 600);
        let below = m.win_create(None, EN | WIN_STATUS_BELOW, 0, 0, 100, 100);
        let plain = m.win_create(None, EN, 0, 0, 100, 100);
        let above = m.win_create(None, EN | WIN_STATUS_ABOVE, 0, 0, 100, 100);
        // `above` was linked last so it is first, but even if it were not it would win.
        m.win_bring_to_top(plain);
        assert_eq!(m.get_window_under_cursor(50, 50, false), Some(above));
        m.win_hide(above, true);
        assert_eq!(m.get_window_under_cursor(50, 50, false), Some(plain));
        m.win_hide(plain, true);
        assert_eq!(m.get_window_under_cursor(50, 50, false), Some(below));
        m.win_set_status(below, WIN_STATUS_NO_INPUT);
        assert_eq!(m.get_window_under_cursor(50, 50, false), None);
    }

    #[test]
    fn capture_and_modal_take_the_mouse() {
        let mut m = WindowManager::new(800, 600);
        let a = m.win_create(None, EN, 0, 0, 100, 100);
        let b = m.win_create(None, EN, 200, 200, 100, 100);
        assert!(m.win_capture(Some(a)));
        assert!(!m.win_capture(Some(b)));
        assert_eq!(m.get_window_under_cursor(250, 250, false), Some(a));
        m.win_release(a);
        assert!(m.win_set_modal(b));
        assert_eq!(m.get_window_under_cursor(50, 50, false), Some(b));
    }

    #[test]
    fn lookup_by_id_walks_each_window_then_its_subtree() {
        let mut m = WindowManager::new(800, 600);
        let a = m.win_create(None, EN, 0, 0, 10, 10);
        let b = m.win_create(None, EN, 0, 0, 10, 10);
        let c = m.win_create(Some(a), EN, 0, 0, 5, 5);
        m.window_mut(a).id = 1;
        m.window_mut(b).id = 2;
        m.window_mut(c).id = 3;
        assert_eq!(m.win_get_window_from_id(None, 3), Some(c));
        assert_eq!(m.win_get_window_from_id(None, 2), Some(b));
        assert_eq!(m.win_get_window_from_id(Some(a), 2), None);
        assert_eq!(m.win_get_window_from_id(None, 9), None);
    }

    #[test]
    fn hiding_drops_focus_capture_and_modality() {
        let mut m = WindowManager::new(800, 600);
        let a = m.win_create(None, EN, 0, 0, 10, 10);
        let c = m.win_create(Some(a), EN, 0, 0, 5, 5);
        assert!(m.win_set_focus(Some(c), &mut |_, _, gained| gained));
        assert_eq!(m.win_get_focus(), Some(c));
        m.win_capture(Some(c));
        m.win_set_modal(a);
        m.win_hide(a, true);
        assert_eq!(m.win_get_focus(), None);
        assert_eq!(m.win_get_capture(), None);
        assert!(m.modal_stack().is_empty());
        // Focus goes up the parents until one wants it, and is dropped if none does.
        m.win_hide(a, false);
        assert!(m.win_set_focus(Some(c), &mut |_, w, gained| gained && w == a));
        assert_eq!(m.win_get_focus(), Some(c));
        assert!(m.win_set_focus(Some(c), &mut |_, _, _| false));
        assert_eq!(m.win_get_focus(), None);
        m.win_set_status(c, WIN_STATUS_NO_FOCUS);
        assert!(!m.win_set_focus(Some(c), &mut |_, _, _| true));
    }

    #[test]
    fn destroying_a_window_unlinks_it_and_its_children() {
        let mut m = WindowManager::new(800, 600);
        let a = m.win_create(None, EN, 0, 0, 10, 10);
        let c = m.win_create(Some(a), EN, 0, 0, 5, 5);
        let l = m.new_layout("x.wnd");
        m.layout_add_window(l, a);
        m.win_capture(Some(a));
        m.win_destroy(a);
        assert!(m.top_level().is_empty());
        assert!(m.window(c).has_status(WIN_STATUS_DESTROYED));
        assert_eq!(m.win_get_capture(), None);
        assert!(m.layout(l).windows.is_empty());
        assert_eq!(m.destroyed(), &[a, c]);
    }

    #[test]
    fn layouts_list_the_last_added_window_first() {
        let mut m = WindowManager::new(800, 600);
        let a = m.win_create(None, EN, 0, 0, 10, 10);
        let b = m.win_create(None, EN, 0, 0, 10, 10);
        let l = m.new_layout("x.wnd");
        m.layout_add_window(l, a);
        m.layout_add_window(l, b);
        m.layout_add_window(l, b);
        assert_eq!(m.layout(l).windows, vec![b, a]);
        m.layout_bring_forward(l);
        assert_eq!(m.top_level(), &[b, a]);
        m.layout_hide(l, true);
        assert!(m.is_hidden(a) && m.is_hidden(b));
    }
}
