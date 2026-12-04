//! The shell: the stack of menu screens the game starts in (`Shell`,
//! `vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/Shell/Shell.cpp`).
//!
//! Screens are layouts of the window system (`Window\Menus\*.wnd`) on a stack of at most 16
//! ([`MAX_SHELL_STACK`]). Only the top one is shown:
//! - [`Shell::push`] runs the shutdown of the top screen (the screen's own transitions play), and
//!   when that reports `shutdownComplete` the new screen is made, initialised and brought forward;
//! - [`Shell::pop`] runs the shutdown of the top and, when it is complete, destroys it and
//!   initialises the one below again;
//! - [`Shell::pop_immediate`] does the same without waiting;
//! - [`Shell::hide_shell`] shuts the top down but keeps the stack, to go into a game, and
//!   [`Shell::show_shell`] initialises the top again, to come back, pushing the main menu when the
//!   stack is empty.
//!
//! The transitions of a screen are `zh_client_core::transitions::TransitionsHandler`'s, run once
//! a frame by [`Shell::update`] with the frame's length.
//!
//! The screens that sit over the stack rather than on it (the map select, the options and the
//! in-game quit menu) are [`Overlay`]s: they take the mouse (the first window is modal) and are
//! closed by Escape.
//!
//! Not done: the shell map (the 3D scene behind the main menu), the `AnimateWindowManager`
//! (the reference's `m_animateWindowManager` is empty for these screens: their entrances are
//! `WindowTransition` groups), the IME and the GameSpy overlays.

use std::collections::BTreeMap;

use zh_assets::client_ini::image::ImageCollection;
use zh_assets::wnd::{self, WndFile};
use zh_client_core::gadget::{
    Msg, GBM_SELECTED, GWM_CHAR, GWM_LEFT_DOWN, GWM_LEFT_UP, GWM_MOUSE_POS, GWM_RIGHT_DOWN,
    GWM_RIGHT_UP, GWM_WHEEL_DOWN, GWM_WHEEL_UP,
};
use zh_client_core::transitions::TransitionsHandler;
use zh_client_core::window::{LayoutId, WinId, WindowManager};
use zh_client_core::window_script::{create_layout, FunctionLexicon};
use zh_common::core::name_key_generator::NameKeyGenerator;
use zh_render::{OverlayQuad, OverlayTexture};

use crate::render::FileReader;
use crate::shell_menus::{self as menus, Cmd, Host, Kind, Menus, Overlay, ShellData, ShellEvent};
use crate::window_paint::Painter;

/// `MAX_SHELL_STACK`.
pub const MAX_SHELL_STACK: usize = 16;

/// The screen the shell starts in (`Shell::showShell`).
pub const MAIN_MENU: &str = "Menus/MainMenu.wnd";

/// One screen of the stack or an overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    /// The name the screen was pushed with (`Menus/MainMenu.wnd`).
    pub file: String,
    pub layout: LayoutId,
    pub kind: Kind,
}

/// A mouse event for the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellMouse {
    Move,
    LeftDown,
    LeftUp,
    RightDown,
    RightUp,
    WheelUp,
    WheelDown,
}

/// The shell.
pub struct Shell {
    pub mgr: WindowManager,
    pub names: NameKeyGenerator,
    pub transitions: TransitionsHandler,
    pub menus: Menus,
    pub data: ShellData,
    lexicon: FunctionLexicon,
    read: FileReader,
    parsed: BTreeMap<String, Option<WndFile>>,
    stack: Vec<Screen>,
    overlays: Vec<(Overlay, Screen)>,
    pending_push: Option<String>,
    pending_pop: bool,
    /// `m_isShellActive`.
    pub is_active: bool,
    cmds: Vec<Cmd>,
    /// What the screens asked of the application since it last looked.
    pub events: Vec<ShellEvent>,
    time_ms: u32,
    size: (i32, i32),
    painter: Painter,
    /// The fonts and the string table the windows' text is drawn with (`None`: no text).
    pub text: Option<crate::text_ui::TextUi>,
    /// The mouse, the window whose tooltip waits or shows and when the mouse came to it.
    hover: Option<(i32, i32)>,
    tip_win: Option<WinId>,
    tip_since: u32,
}

impl Shell {
    pub fn new(
        read: FileReader,
        data: ShellData,
        images: ImageCollection,
        transitions: &BTreeMap<String, zh_assets::client_ini::ui::TransitionGroup>,
        size: (i32, i32),
    ) -> Self {
        let mut names = NameKeyGenerator::new();
        names.init();
        let mut handler = TransitionsHandler::new();
        handler.load(transitions);
        Self {
            mgr: WindowManager::new(size.0, size.1),
            names,
            transitions: handler,
            menus: Menus::default(),
            data,
            lexicon: FunctionLexicon::engine_tables(),
            painter: Painter::new(read.clone(), images),
            text: None,
            read,
            parsed: BTreeMap::new(),
            stack: Vec::new(),
            overlays: Vec::new(),
            pending_push: None,
            pending_pop: false,
            is_active: true,
            cmds: Vec::new(),
            events: Vec::new(),
            time_ms: 0,
            size,
            hover: None,
            tip_win: None,
            tip_since: 0,
        }
    }

    // ---- the stack ---------------------------------------------------------------------

    /// `getScreenCount`.
    pub fn screen_count(&self) -> usize {
        self.stack.len()
    }

    /// `top`.
    pub fn top(&self) -> Option<&Screen> {
        self.stack.last()
    }

    /// The files of the stack, bottom first.
    pub fn stack_files(&self) -> Vec<String> {
        self.stack.iter().map(|s| s.file.clone()).collect()
    }

    /// `findScreenByFilename`.
    pub fn find_screen(&self, file: &str) -> Option<&Screen> {
        self.stack
            .iter()
            .find(|s| s.file.eq_ignore_ascii_case(file))
    }

    fn layout_hidden(&self, layout: LayoutId) -> bool {
        self.mgr.layout(layout).hidden
    }

    /// `Shell::push`.
    pub fn push(&mut self, file: &str, shutdown_immediate: bool) -> bool {
        if file.is_empty() || self.stack.len() >= MAX_SHELL_STACK {
            return false;
        }
        self.pending_push = Some(file.to_owned());
        match self.stack.last().cloned() {
            Some(top) if !self.layout_hidden(top.layout) => {
                self.run_shutdown(&top, shutdown_immediate)
            }
            _ => self.shutdown_complete(None, false),
        }
        self.process();
        if self
            .stack
            .last()
            .is_some_and(|t| t.file.eq_ignore_ascii_case(file))
        {
            return true;
        }
        self.pending_push.is_some()
    }

    /// `Shell::pop`: the top shuts down, and is popped when that is complete.
    pub fn pop(&mut self) {
        let Some(top) = self.stack.last().cloned() else {
            return;
        };
        self.pending_pop = true;
        self.run_shutdown(&top, false);
        self.process();
    }

    /// `Shell::popImmediate`.
    pub fn pop_immediate(&mut self, run_new_top_init: bool) {
        let Some(top) = self.stack.last().cloned() else {
            return;
        };
        self.pending_pop = false;
        self.run_shutdown(&top, true);
        self.process();
        self.do_pop(false, run_new_top_init);
        self.process();
    }

    /// `Shell::showShell`.
    pub fn show_shell(&mut self, run_init: bool) {
        if run_init {
            if let Some(top) = self.stack.last().cloned() {
                self.run_init(&top);
            }
        }
        if self.stack.is_empty() {
            self.push(MAIN_MENU, false);
        }
        self.is_active = true;
        self.process();
    }

    /// `Shell::hideShell`: the top shuts down, the stack stays.
    pub fn hide_shell(&mut self) {
        while let Some((which, _)) = self.overlays.last().cloned() {
            self.close_overlay(which);
        }
        if let Some(top) = self.stack.last().cloned() {
            self.run_shutdown(&top, true);
        }
        self.is_active = false;
        self.process();
    }

    /// `Shell::reset`: pops everything.
    pub fn reset(&mut self) {
        while let Some((which, _)) = self.overlays.last().cloned() {
            self.close_overlay(which);
        }
        while !self.stack.is_empty() {
            self.pop_immediate(false);
        }
        self.transitions.reset();
    }

    /// `Shell::shutdownComplete`: the pending push or pop goes ahead.
    fn shutdown_complete(&mut self, screen: Option<LayoutId>, impending_push: bool) {
        if let Some(file) = self.pending_push.take() {
            self.do_push(&file, screen.is_some());
        } else if self.pending_pop {
            self.do_pop(impending_push, true);
            self.pending_pop = false;
        }
    }

    /// `Shell::doPush`.
    fn do_push(&mut self, file: &str, restore_top_on_fail: bool) -> bool {
        let Some(screen) = self.make_screen(file) else {
            if restore_top_on_fail {
                if let Some(top) = self.stack.last().cloned() {
                    self.run_init(&top);
                }
            }
            return false;
        };
        self.stack.push(screen.clone());
        self.run_init(&screen);
        self.mgr.layout_bring_forward(screen.layout);
        true
    }

    /// `Shell::doPop`.
    fn do_pop(&mut self, impending_push: bool, run_new_top_init: bool) {
        if let Some(top) = self.stack.pop() {
            self.destroy_screen(&top);
        }
        if let Some(new_top) = self.stack.last().cloned() {
            if !impending_push && run_new_top_init && self.is_active {
                self.run_init(&new_top);
            }
        }
    }

    // ---- layouts -----------------------------------------------------------------------

    /// The archive path of a layout (`Menus/X.wnd` is `Window\Menus\X.wnd`).
    fn path_of(file: &str) -> String {
        if file.to_ascii_lowercase().starts_with("window") {
            file.replace('/', "\\")
        } else {
            format!("Window\\{}", file.replace('/', "\\"))
        }
    }

    /// `winCreateLayout`: reads, parses and creates the layout of a file.
    fn make_screen(&mut self, file: &str) -> Option<Screen> {
        let path = Self::path_of(file);
        if !self.parsed.contains_key(&path) {
            let parsed = (self.read)(&path).and_then(|b| wnd::parse(&b).ok());
            self.parsed.insert(path.clone(), parsed);
        }
        let parsed = self.parsed.get(&path)?.as_ref()?;
        let layout =
            create_layout(&mut self.mgr, &path, parsed, &self.lexicon, &mut self.names).ok()?;
        // The labels the layout names become the windows' text, in the fonts it names.
        if let Some(text) = self.text.as_mut() {
            let roots = self.mgr.layout(layout).windows.clone();
            crate::text_ui::resolve_labels_from(&mut self.mgr, text, roots);
        }
        Some(Screen {
            file: file.to_owned(),
            layout,
            kind: Kind::of_file(file),
        })
    }

    /// `WindowLayout::destroyWindows`.
    fn destroy_screen(&mut self, screen: &Screen) {
        let mut all = Vec::new();
        fn collect(mgr: &WindowManager, id: WinId, out: &mut Vec<WinId>) {
            out.push(id);
            for &c in &mgr.window(id).children {
                collect(mgr, c, out);
            }
        }
        for &w in &self.mgr.layout(screen.layout).windows {
            collect(&self.mgr, w, &mut all);
        }
        for w in all {
            self.transitions.unlink_game_window(w);
        }
        self.mgr.layout_destroy_windows(screen.layout);
    }

    // ---- screen callbacks --------------------------------------------------------------

    fn host(&mut self) -> (Host<'_>, &mut WindowManager) {
        (
            Host {
                menus: &mut self.menus,
                names: &mut self.names,
                transitions: &mut self.transitions,
                cmds: &mut self.cmds,
                data: &mut self.data,
                time_ms: self.time_ms,
                text: self.text.as_mut(),
            },
            &mut self.mgr,
        )
    }

    /// `WindowLayout::runInit`.
    fn run_init(&mut self, screen: &Screen) {
        let layout = screen.layout;
        let (mut h, mgr) = self.host();
        match screen.kind {
            Kind::MainMenu => menus::main_init(&mut h, mgr, layout),
            Kind::Skirmish => menus::skirmish_init(&mut h, mgr, layout),
            Kind::MapSelect => menus::map_select_init(&mut h, mgr, layout),
            Kind::Options => menus::options_init(&mut h, mgr, layout),
            Kind::Score => menus::score_init(&mut h, mgr, layout),
            Kind::Quit => menus::quit_init(&mut h, mgr, layout),
            Kind::Disconnect => menus::disconnect_init(&mut h, mgr, layout),
            Kind::LanLobby => crate::lan_menus::lobby_init(&mut h, mgr, layout),
            Kind::LanGame => crate::lan_menus::game_init(&mut h, mgr, layout),
            Kind::Challenge => crate::campaign_menus::challenge_init(&mut h, mgr, layout),
            Kind::SaveLoad => crate::save_menus::init(&mut h, mgr, layout, false),
            Kind::SaveLoadPopup => crate::save_menus::init(&mut h, mgr, layout, true),
            Kind::Replay => crate::replay_menu::init(&mut h, mgr, layout),
            Kind::Briefing => crate::campaign_menus::briefing_init(&mut h, mgr, layout),
            Kind::Credits | Kind::Other => {
                mgr.layout_hide(layout, false);
                mgr.layout_bring_forward(layout);
            }
        }
    }

    /// `WindowLayout::runShutdown`: a screen with no shutdown function is complete at once.
    fn run_shutdown(&mut self, screen: &Screen, immediate: bool) {
        let layout = screen.layout;
        let (mut h, mgr) = self.host();
        match screen.kind {
            Kind::MainMenu => menus::main_shutdown(&mut h, mgr, layout, immediate),
            Kind::Skirmish => menus::skirmish_shutdown(&mut h, mgr, layout, immediate),
            _ => {
                mgr.layout_hide(layout, true);
                h.cmds.push(Cmd::ShutdownComplete(layout));
            }
        }
    }

    /// `WindowLayout::runUpdate` of every screen, top first.
    fn run_updates(&mut self) {
        // The LAN lobby's update runs whichever of its screens is in front.
        if self.data.lan.is_some() {
            let (mut h, mgr) = self.host();
            crate::lan_menus::pump(&mut h, mgr);
            self.process();
        }
        let screens: Vec<Screen> = self.stack.iter().rev().cloned().collect();
        for screen in screens {
            let layout = screen.layout;
            let (mut h, mgr) = self.host();
            match screen.kind {
                Kind::MainMenu => menus::main_update(&mut h, mgr, layout),
                Kind::Skirmish => menus::skirmish_update(&mut h, mgr, layout),
                _ => {}
            }
            self.process();
        }
    }

    /// Runs what the callbacks asked of the shell, and of the application.
    fn process(&mut self) {
        let mut guard = 0;
        while !self.cmds.is_empty() && guard < 256 {
            guard += 1;
            match self.cmds.remove(0) {
                Cmd::Push(file) => {
                    self.push(&file, false);
                }
                Cmd::Pop => self.pop(),
                Cmd::PopImmediate => self.pop_immediate(true),
                Cmd::ShutdownComplete(layout) => {
                    // Only the top screen's shutdown moves the stack.
                    if self.stack.last().is_some_and(|s| s.layout == layout) {
                        self.shutdown_complete(Some(layout), false);
                    }
                }
                Cmd::OpenOverlay(which) => self.open_overlay(which),
                Cmd::CloseOverlay(which) => self.close_overlay(which),
                Cmd::Event(e) => self.events.push(e),
                Cmd::MessageBox(spec) => self.open_message_box(*spec),
                Cmd::Action(action) => {
                    let (mut h, mgr) = self.host();
                    crate::message_box::run_action(&mut h, mgr, action);
                }
                Cmd::CloseBox(root) => self.close_message_box(root),
            }
        }
    }

    // ---- overlays ----------------------------------------------------------------------

    /// Whether any overlay is up (the in-game quit menu pauses the game).
    pub fn has_overlay(&self) -> bool {
        !self.overlays.is_empty()
    }

    pub fn overlay_open(&self, which: Overlay) -> bool {
        self.overlays.iter().any(|(o, _)| *o == which)
    }

    pub fn open_overlay(&mut self, which: Overlay) {
        if self.overlay_open(which) {
            return;
        }
        let file = match which {
            Overlay::MapSelect => "Menus/SkirmishMapSelectMenu.wnd",
            Overlay::Options => "Menus/OptionsMenu.wnd",
            Overlay::Quit if self.data.quit_is_replay => "Menus/QuitNoSave.wnd",
            Overlay::Quit => "Menus/QuitMenu.wnd",
            Overlay::Disconnect => "Menus/DisconnectScreen.wnd",
            Overlay::SaveLoad => "Menus/PopupSaveLoad.wnd",
            Overlay::MessageBox => return,
        };
        let Some(screen) = self.make_screen(file) else {
            return;
        };
        self.overlays.push((which, screen.clone()));
        self.run_init(&screen);
        if let Some(&first) = self.mgr.layout(screen.layout).windows.first() {
            self.mgr.win_set_modal(first);
        }
        // The group of a quit menu's entrance, when the data has one.
        if which == Overlay::Quit {
            let names = &mut self.names;
            let group = if file.ends_with("QuitNoSave.wnd") {
                "QuitNoSave"
            } else {
                "QuitFull"
            };
            self.transitions
                .set_group(&mut self.mgr, group, true, &mut |n| names.name_to_key(n).0);
        }
        self.process();
    }

    /// `gogoMessageBox`: the box's layout is made, arranged for the buttons asked, and made
    /// modal. It goes when a button is pressed.
    pub fn open_message_box(&mut self, spec: crate::message_box::MessageBoxSpec) {
        let Some(screen) = self.make_screen(spec.file()) else {
            return;
        };
        let Some(&root) = self.mgr.layout(screen.layout).windows.first() else {
            return;
        };
        crate::message_box::arrange(&mut self.mgr, root, &spec);
        self.overlays.push((Overlay::MessageBox, screen.clone()));
        self.data.boxes.open.push((root, spec));
        self.mgr.win_set_modal(root);
        self.mgr.layout_hide(screen.layout, false);
        self.mgr.layout_bring_forward(screen.layout);
        self.process();
    }

    /// The box whose first window is `root` goes.
    fn close_message_box(&mut self, root: WinId) {
        self.data.boxes.open.retain(|(r, _)| *r != root);
        let Some(at) = self
            .overlays
            .iter()
            .position(|(o, s)| *o == Overlay::MessageBox && self.mgr.layout(s.layout).windows.first() == Some(&root))
        else {
            return;
        };
        let (_, screen) = self.overlays.remove(at);
        self.mgr.win_unset_modal(root);
        self.destroy_screen(&screen);
    }

    /// Whether a message box is up.
    pub fn message_box_open(&self) -> bool {
        !self.data.boxes.open.is_empty()
    }

    /// Shows the disconnect manager's state on the disconnect screen, when it is up.
    pub fn sync_disconnect(&mut self, screen: &zh_net::DisconnectScreen) {
        if !self.overlay_open(Overlay::Disconnect) {
            return;
        }
        let (mut h, mgr) = self.host();
        menus::disconnect_sync(&mut h, mgr, screen);
    }

    pub fn close_overlay(&mut self, which: Overlay) {
        let Some(at) = self.overlays.iter().position(|(o, _)| *o == which) else {
            return;
        };
        let (_, screen) = self.overlays.remove(at);
        if let Some(&first) = self.mgr.layout(screen.layout).windows.first() {
            self.mgr.win_unset_modal(first);
        }
        self.destroy_screen(&screen);
        self.process();
    }

    // ---- frame -------------------------------------------------------------------------

    /// One client frame of `dt` seconds: the transitions, and every screen's update.
    pub fn update(&mut self, dt: f32) {
        self.time_ms = self.time_ms.wrapping_add((dt * 1000.0) as u32);
        // The transition frames run at 30 a second.
        self.transitions.update(&mut self.mgr, dt * 30.0);
        self.run_updates();
        self.process();
        // The window the mouse rests on, and since when (for its tooltip's delay).
        let target = self.tooltip_target();
        if target != self.tip_win {
            self.tip_win = target;
            self.tip_since = self.time_ms;
        }
    }

    /// Resizes the display: the layouts are made again for the new size, and initialised, as
    /// `Shell::recreateWindowLayouts` does.
    pub fn resize(&mut self, width: i32, height: i32) {
        if (width, height) == self.size || width <= 0 || height <= 0 {
            return;
        }
        let stack: Vec<String> = self.stack_files();
        let overlays: Vec<Overlay> = self
            .overlays
            .iter()
            .map(|(o, _)| *o)
            .filter(|o| *o != Overlay::MessageBox)
            .collect();
        self.data.boxes.open.clear();
        self.stack.clear();
        self.overlays.clear();
        self.mgr = WindowManager::new(width, height);
        self.transitions.reset();
        self.size = (width, height);
        if let Some(text) = self.text.as_mut() {
            text.set_display((width, height));
        }
        let active = self.is_active;
        for file in stack {
            if let Some(screen) = self.make_screen(&file) {
                self.stack.push(screen.clone());
                if active {
                    self.run_init(&screen);
                } else {
                    self.mgr.layout_hide(screen.layout, true);
                }
            }
        }
        for o in overlays {
            self.open_overlay(o);
        }
        self.process();
    }

    // ---- input -------------------------------------------------------------------------

    /// A mouse event at `(x, y)`; true when a window used it.
    pub fn mouse(&mut self, kind: ShellMouse, x: i32, y: i32) -> bool {
        self.hover = Some((x, y));
        let msg = match kind {
            ShellMouse::Move => GWM_MOUSE_POS,
            ShellMouse::LeftDown => GWM_LEFT_DOWN,
            ShellMouse::LeftUp => GWM_LEFT_UP,
            ShellMouse::RightDown => GWM_RIGHT_DOWN,
            ShellMouse::RightUp => GWM_RIGHT_UP,
            ShellMouse::WheelUp => GWM_WHEEL_UP,
            ShellMouse::WheelDown => GWM_WHEEL_DOWN,
        };
        // The credits roll until a click (`CreditsMenuInput`).
        if kind == ShellMouse::LeftDown
            && self.overlays.is_empty()
            && self.stack.last().is_some_and(|s| s.kind == Kind::Credits)
        {
            self.pop();
            return true;
        }
        let used = {
            let (mut h, mgr) = self.host();
            mgr.win_process_mouse_event(&mut h, msg, (x, y), (0, 0))
        };
        self.process();
        used
    }

    /// A key press (`KEY_*` of the keyboard translator): Escape closes the top overlay or goes
    /// back; the rest goes to the focus window.
    pub fn key(&mut self, key: i32) -> bool {
        if key == zh_client_core::input::KEY_ESC as i32 {
            return self.escape();
        }
        let used = {
            let (mut h, mgr) = self.host();
            mgr.win_process_key(&mut h, key, 0)
        };
        let _ = GWM_CHAR;
        self.process();
        used
    }

    /// Escape: the back button of the top overlay, else of the top screen.
    fn escape(&mut self) -> bool {
        let back = if let Some((which, _)) = self.overlays.last() {
            // A message box is answered with its buttons.
            if *which == Overlay::MessageBox {
                return true;
            }
            Some(match which {
                Overlay::Quit => "ButtonReturn",
                _ => "ButtonBack",
            })
        } else {
            match self.stack.last().map(|s| s.kind) {
                Some(Kind::Skirmish) => Some("ButtonBack"),
                Some(Kind::Credits) => {
                    self.pop();
                    return true;
                }
                Some(Kind::Score) => Some("ButtonOk"),
                Some(Kind::Challenge | Kind::SaveLoad | Kind::Replay) => Some("ButtonBack"),
                _ => None,
            }
        };
        match back {
            Some(name) => self.press_in_top(name),
            None => false,
        }
    }

    /// Presses the button of the top overlay or screen that ends in `:name`.
    pub fn press_in_top(&mut self, name: &str) -> bool {
        let layout = match self.overlays.last() {
            Some((_, s)) => s.layout,
            None => match self.stack.last() {
                Some(s) => s.layout,
                None => return false,
            },
        };
        let Some(button) = self.window_in_layout(layout, name) else {
            return false;
        };
        self.press(button)
    }

    /// A press of a button, as the push button sends it: `GBM_SELECTED` to its owner.
    pub fn press(&mut self, button: WinId) -> bool {
        let owner = self
            .mgr
            .window(button)
            .owner
            .or(self.mgr.window(button).parent);
        let Some(mut target) = owner else {
            return false;
        };
        let mut handled = false;
        {
            let (mut h, mgr) = self.host();
            loop {
                let mut m = Msg::from_window(GBM_SELECTED, button, 0);
                if mgr.send_system_msg(&mut h, Some(target), &mut m)
                    == zh_client_core::gadget::Handled::Handled
                {
                    handled = true;
                    break;
                }
                match mgr.window(target).parent {
                    Some(p) => target = p,
                    None => break,
                }
            }
        }
        self.process();
        handled
    }

    // ---- lookup (for tests and scripted input) -----------------------------------------

    /// The window of a layout whose name ends in `:name` (or is `name`).
    pub fn window_in_layout(&self, layout: LayoutId, name: &str) -> Option<WinId> {
        fn find(mgr: &WindowManager, id: WinId, name: &str) -> Option<WinId> {
            let w = mgr.window(id);
            if w.name == name || w.name.rsplit(':').next() == Some(name) {
                return Some(id);
            }
            w.children.iter().find_map(|&c| find(mgr, c, name))
        }
        self.mgr
            .layout(layout)
            .windows
            .iter()
            .find_map(|&w| find(&self.mgr, w, name))
    }

    /// A window anywhere on the stack or the overlays, by the name after the colon.
    pub fn find_window(&self, name: &str) -> Option<WinId> {
        let overlays = self.overlays.iter().rev().map(|(_, s)| s.layout);
        let stack = self.stack.iter().rev().map(|s| s.layout);
        overlays
            .chain(stack)
            .find_map(|l| self.window_in_layout(l, name))
    }

    /// The centre of a window on screen, whether it is shown or not.
    pub fn centre_of(&self, w: WinId) -> (i32, i32) {
        let (x, y) = self.mgr.win_get_screen_position(w);
        let (width, height) = self.mgr.window(w).size;
        (x + width / 2, y + height / 2)
    }

    /// Whether a window is shown (it and its parents are not hidden).
    pub fn is_shown(&self, w: WinId) -> bool {
        !self.mgr.is_hidden(w)
    }

    /// A click at the centre of the window `name`, as a left press and release.
    pub fn click(&mut self, name: &str) -> bool {
        let Some(w) = self.find_window(name) else {
            return false;
        };
        let (x, y) = self.centre_of(w);
        self.mouse(ShellMouse::Move, x, y);
        self.mouse(ShellMouse::LeftDown, x, y);
        self.mouse(ShellMouse::LeftUp, x, y);
        true
    }

    /// Chooses row `row` of the combo box `name`, as a click on its list would (its owner hears
    /// `GCM_SELECTED`).
    pub fn select_combo(&mut self, name: &str, row: i32) -> bool {
        let Some(w) = self.find_window(name) else {
            return false;
        };
        {
            let (mut h, mgr) = self.host();
            mgr.send_system_msg(
                &mut h,
                Some(w),
                &mut Msg::new(zh_client_core::gadget::GCM_SET_SELECTION, row as isize, 0),
            );
        }
        self.process();
        true
    }

    /// Chooses row `row` of the list box `name`.
    pub fn select_list_row(&mut self, name: &str, row: i32) -> bool {
        let Some(w) = self.find_window(name) else {
            return false;
        };
        {
            let (mut h, mgr) = self.host();
            mgr.list_box_set_selected(&mut h, w, row);
        }
        self.process();
        true
    }

    /// The text of a list box row (column 0).
    pub fn list_text(&self, name: &str, row: i32) -> Option<String> {
        let w = self.find_window(name)?;
        Some(self.mgr.list_box_get_text(w, row, 0).0)
    }

    /// Types `text` into the text entry `name`.
    pub fn set_text(&mut self, name: &str, text: &str) -> bool {
        let Some(w) = self.find_window(name) else {
            return false;
        };
        let (mut h, mgr) = self.host();
        mgr.text_entry_set_text(&mut h, w, text);
        true
    }

    /// What a combo box shows (its selected row's text).
    pub fn combo_text(&self, name: &str) -> Option<String> {
        Some(self.mgr.combo_box_get_text(self.find_window(name)?))
    }

    /// How many rows a list box has.
    pub fn list_rows(&self, name: &str) -> Option<i32> {
        Some(self.mgr.list_box_num_entries(self.find_window(name)?))
    }

    // ---- drawing -----------------------------------------------------------------------

    /// The shell's windows as quads, back to front, and their textures.
    pub fn quads(&mut self) -> Vec<OverlayQuad> {
        self.painter.previews = self.data.previews.clone();
        let mut out = self.painter.quads_with_text(&self.mgr, self.text.as_mut());
        self.tooltip_quads(&mut out);
        out
    }

    /// The label of the tooltip the mouse is over: the first window from the one under the
    /// cursor up that has tooltip text (`GameWindowManager::findWindowUnderMouse`).
    fn tooltip_target(&self) -> Option<WinId> {
        let (x, y) = self.hover?;
        let mut at = self.mgr.get_window_under_cursor(x, y, true);
        while let Some(id) = at {
            let w = self.mgr.window(id);
            if !w.tooltip_label.is_empty() {
                return Some(id);
            }
            at = w.parent;
        }
        None
    }

    /// The tooltip of a map preview's marker under the mouse (`MapSelectorTooltip`): the first
    /// window from the one under the cursor up that is a map preview decides. Its label, with a
    /// delay of 0 (`setCursorTooltip(text, -1)` takes the default).
    fn marker_tip(&self) -> Option<&'static str> {
        let (x, y) = self.hover?;
        let mut at = self.mgr.get_window_under_cursor(x, y, true);
        while let Some(id) = at {
            if let Some(view) = self.data.previews.get(&id) {
                let pos = self.mgr.win_get_screen_position(id);
                return crate::map_preview::marker_tooltip(view, pos, (x, y));
            }
            at = self.mgr.window(id).parent;
        }
        None
    }

    /// `GameWindowManager::winProcessMouseEvent` sets `TheMouse->setCursorTooltip` to the text the
    /// window's `TOOLTIPTEXT` names, after its `TOOLTIPDELAY`; `Mouse::drawTooltip` draws it in a
    /// box 20 pixels right of the cursor (left of it near the edge), the text in the tooltip font.
    fn tooltip_quads(&mut self, out: &mut Vec<OverlayQuad>) {
        let target = self.tooltip_target();
        if target != self.tip_win {
            self.tip_win = target;
            self.tip_since = self.time_ms;
        }
        let Some((mx, my)) = self.hover else {
            return;
        };
        let (label, delay) = match (target, self.marker_tip()) {
            (Some(id), _) => (
                self.mgr.window(id).tooltip_label.clone(),
                self.mgr.window(id).tooltip_delay.max(0) as u32,
            ),
            (None, Some(label)) => (label.to_owned(), 0),
            (None, None) => return,
        };
        if self.time_ms.wrapping_sub(self.tip_since) < delay {
            return;
        }
        let (width, height) = self.size;
        let Some(ui) = self.text.as_mut() else { return };
        let Some(text) = ui.text.get(&label).map(str::to_owned) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let spec = {
            let d = &ui.language.tooltip_font;
            if d.name.is_empty() || d.size <= 0 {
                ui.default_font()
            } else {
                zh_client_core::window::FontSpec {
                    name: d.name.clone(),
                    size: ui.adjust_font_size(d.size),
                    bold: d.bold as i32,
                }
            }
        };
        // `m_tooltipWidth`: a fraction of the display, at least 120 pixels.
        let wrap = ((width as f32 * 0.15) as i32).max(120).min(width);
        let (w, h) = ui.size_of(&spec, &text, wrap);
        let (mut x, mut y) = (mx + 20, my);
        if x + w + 4 > width {
            x -= 20 + w;
        }
        if y + h + 4 > height {
            y -= h;
        }
        out.push(OverlayQuad::fill(
            x as f32,
            y as f32,
            (w + 2) as f32,
            (h + 2) as f32,
            [0.0, 0.0, 0.0, 0.5],
        ));
        out.extend(OverlayQuad::open(
            x as f32,
            y as f32,
            (w + 2) as f32,
            (h + 2) as f32,
            1.0,
            [0.08, 0.08, 0.08, 1.0],
        ));
        let style = zh_render::TextStyle::new(x + 2, y + 1, [0.86, 0.86, 0.86, 1.0], Some([0.08, 0.08, 0.08, 0.5]));
        let fmt = zh_render::TextFormat {
            word_wrap: wrap,
            ..Default::default()
        };
        ui.draw(&spec, &text, fmt, &style, out);
    }

    /// The tooltip text the mouse shows now (for a test): `None` before its delay is up.
    pub fn tooltip_shown(&mut self) -> Option<String> {
        let target = self.tooltip_target();
        if target != self.tip_win {
            self.tip_win = target;
            self.tip_since = self.time_ms;
        }
        let (label, delay) = match (target, self.marker_tip()) {
            (Some(id), _) => (
                self.mgr.window(id).tooltip_label.clone(),
                self.mgr.window(id).tooltip_delay.max(0) as u32,
            ),
            (None, Some(label)) => (label.to_owned(), 0),
            (None, None) => return None,
        };
        if self.time_ms.wrapping_sub(self.tip_since) < delay {
            return None;
        }
        self.text.as_ref()?.text.get(&label).map(str::to_owned)
    }

    pub fn overlay_textures(&self) -> Vec<OverlayTexture<'_>> {
        let mut textures = self.painter.overlay_textures();
        if let Some(text) = &self.text {
            let (atlas, version) = text.lib.atlas();
            if version > 0 {
                textures.push(OverlayTexture {
                    id: zh_render::TEXT_ATLAS_ID,
                    version,
                    image: atlas,
                });
            }
        }
        textures
    }

    /// The display size the layouts were made for.
    pub fn size(&self) -> (i32, i32) {
        self.size
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A screen file: a parent with one push button, sending `GBM_SELECTED` up.
    fn screen_text(name: &str) -> String {
        format!(
            "FILE_VERSION = 2;\nSTARTLAYOUTBLOCK\n  LAYOUTINIT = [None];\n  LAYOUTUPDATE = [None];\n  LAYOUTSHUTDOWN = [None];\nENDLAYOUTBLOCK\nWINDOW\n  WINDOWTYPE = USER;\n  SCREENRECT = UPPERLEFT: 0 0,\n              BOTTOMRIGHT: 800 600,\n              CREATIONRESOLUTION: 800 600;\n  NAME = \"{name}.wnd:Root\";\n  STATUS = ENABLED;\n  STYLE = USER;\n  SYSTEMCALLBACK = \"PassMessagesToParentSystem\";\n  CHILD\n  WINDOW\n    WINDOWTYPE = PUSHBUTTON;\n    SCREENRECT = UPPERLEFT: 100 100,\n                BOTTOMRIGHT: 200 150,\n                CREATIONRESOLUTION: 800 600;\n    NAME = \"{name}.wnd:Button\";\n    STATUS = ENABLED;\n    STYLE = PUSHBUTTON+MOUSETRACK;\n    TEXT = \"GUI:OK\";\n  END\n  ENDALLCHILDREN\nEND\n"
        )
    }

    fn shell() -> Shell {
        let read: FileReader = Arc::new(|path: &str| {
            let lower = path.to_ascii_lowercase();
            let file = lower.rsplit('\\').next()?.to_owned();
            let name = file.strip_suffix(".wnd")?;
            // Only the screens the tests push exist.
            matches!(name, "a" | "b" | "c").then(|| screen_text(name).into_bytes())
        });
        Shell::new(
            read,
            ShellData::default(),
            ImageCollection::default(),
            &BTreeMap::new(),
            (800, 600),
        )
    }

    #[test]
    fn push_and_pop_keep_a_stack_and_show_only_the_top() {
        let mut s = shell();
        assert!(s.push("Menus/A.wnd", false));
        assert_eq!(s.stack_files(), ["Menus/A.wnd"]);
        assert!(s.push("Menus/B.wnd", false));
        assert_eq!(s.stack_files(), ["Menus/A.wnd", "Menus/B.wnd"]);
        // A was shut down (hidden) by the push; B is shown.
        let a = s.find_screen("menus/a.wnd").unwrap().layout;
        let b = s.top().unwrap().layout;
        assert!(s.mgr.layout(a).hidden);
        assert!(!s.mgr.layout(b).hidden);
        s.pop();
        assert_eq!(s.stack_files(), ["Menus/A.wnd"]);
        // The screen below is initialised again, so it is shown.
        let a = s.top().unwrap().layout;
        assert!(!s.mgr.layout(a).hidden);
        s.pop();
        assert_eq!(s.screen_count(), 0);
    }

    #[test]
    fn a_missing_screen_is_not_pushed_and_the_top_stays() {
        let mut s = shell();
        s.push("Menus/A.wnd", false);
        assert!(!s.push("Menus/Nothing.wnd", false) || s.stack_files() == ["Menus/A.wnd"]);
        assert_eq!(s.stack_files(), ["Menus/A.wnd"]);
        let a = s.top().unwrap().layout;
        assert!(
            !s.mgr.layout(a).hidden,
            "the top is restored when a push fails"
        );
    }

    #[test]
    fn the_stack_has_sixteen_places() {
        let mut s = shell();
        for i in 0..MAX_SHELL_STACK {
            let f = ["Menus/A.wnd", "Menus/B.wnd", "Menus/C.wnd"][i % 3];
            assert!(s.push(f, false), "push {i}");
        }
        assert_eq!(s.screen_count(), MAX_SHELL_STACK);
        assert!(!s.push("Menus/A.wnd", false));
        assert_eq!(s.screen_count(), MAX_SHELL_STACK);
    }

    #[test]
    fn hide_and_show_keep_the_stack() {
        let mut s = shell();
        s.push("Menus/A.wnd", false);
        s.push("Menus/B.wnd", false);
        s.hide_shell();
        assert!(!s.is_active);
        assert_eq!(s.screen_count(), 2);
        let b = s.top().unwrap().layout;
        assert!(s.mgr.layout(b).hidden);
        s.show_shell(true);
        assert!(s.is_active);
        assert_eq!(s.screen_count(), 2);
        assert!(!s.mgr.layout(b).hidden);
    }

    #[test]
    fn pop_immediate_removes_the_top_at_once() {
        let mut s = shell();
        s.push("Menus/A.wnd", false);
        s.push("Menus/B.wnd", false);
        s.pop_immediate(true);
        assert_eq!(s.stack_files(), ["Menus/A.wnd"]);
        s.reset();
        assert_eq!(s.screen_count(), 0);
    }

    #[test]
    fn a_click_on_a_button_reaches_the_window_under_it() {
        let mut s = shell();
        s.push("Menus/A.wnd", false);
        assert!(s.click("Button"));
    }

    /// A shell whose `MainMenu.wnd` is the sample screen, with one flash group on its button.
    fn shell_with_transition() -> Shell {
        use zh_assets::client_ini::ui::{TransitionGroup, TransitionWindow};
        let read: FileReader = Arc::new(|path: &str| {
            let lower = path.to_ascii_lowercase();
            let name = lower.rsplit('\\').next()?.strip_suffix(".wnd")?.to_owned();
            match name.as_str() {
                "mainmenu" => Some(screen_text("MainMenu").into_bytes()),
                "b" => Some(screen_text("b").into_bytes()),
                _ => None,
            }
        });
        let mut group = TransitionGroup {
            name: "Flash".into(),
            fire_once: 1,
            ..TransitionGroup::default()
        };
        group.windows.push(TransitionWindow {
            win_name: "MainMenu.wnd:Button".into(),
            style: 0,
            frame_delay: 0,
        });
        let mut blocks = BTreeMap::new();
        blocks.insert("Flash".to_owned(), group);
        Shell::new(
            read,
            ShellData::default(),
            ImageCollection::default(),
            &blocks,
            (800, 600),
        )
    }

    #[test]
    fn a_push_over_the_main_menu_waits_for_its_transitions() {
        let mut s = shell_with_transition();
        s.show_shell(false);
        assert_eq!(s.stack_files(), [MAIN_MENU]);
        // Run a transition on the menu's button, then push another screen over the menu.
        let names = &mut s.names;
        s.transitions
            .set_group(&mut s.mgr, "Flash", false, &mut |n| names.name_to_key(n).0);
        assert!(!s.transitions.is_finished());
        assert!(s.push("Menus/B.wnd", false));
        // The menu is shutting down: the new screen is not made until the transition is done.
        assert_eq!(s.stack_files(), [MAIN_MENU]);
        s.update(1.0 / 30.0);
        assert_eq!(s.stack_files(), [MAIN_MENU], "one frame is not enough");
        for _ in 0..40 {
            s.update(1.0 / 30.0);
        }
        assert_eq!(s.stack_files(), [MAIN_MENU, "Menus/B.wnd"]);
        let main = s.find_screen(MAIN_MENU).unwrap().layout;
        assert!(s.mgr.layout(main).hidden, "the menu was shut down");
        // Popping B shows the menu again.
        s.pop();
        assert_eq!(s.stack_files(), [MAIN_MENU]);
        assert!(!s.mgr.layout(main).hidden);
    }

    #[test]
    fn the_main_menu_exit_pops_it_and_asks_the_application_to_quit() {
        let mut s = shell_with_transition();
        s.show_shell(false);
        s.cmds.push(Cmd::Pop);
        s.cmds.push(Cmd::Event(ShellEvent::Quit));
        s.process();
        for _ in 0..5 {
            s.update(1.0 / 30.0);
        }
        assert_eq!(s.screen_count(), 0);
        assert_eq!(s.events, [ShellEvent::Quit]);
    }

    #[test]
    fn paths_of_layouts_are_in_the_window_directory() {
        assert_eq!(
            Shell::path_of("Menus/MainMenu.wnd"),
            "Window\\Menus\\MainMenu.wnd"
        );
        assert_eq!(
            Shell::path_of("Window\\Menus\\MainMenu.wnd"),
            "Window\\Menus\\MainMenu.wnd"
        );
    }
}
