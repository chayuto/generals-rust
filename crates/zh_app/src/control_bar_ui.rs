//! The control bar's windows on screen: `Window\ControlBar.wnd` made into a window tree by
//! `zh_client_core::window_script` (the reference's `winCreateFromScript`), and each window drawn
//! as quads over the 3D frame: its image from the parsed `MappedImage` set (the texture file
//! through the same TGA and DDS loaders the models use) or its fill colour.
//!
//! The drawing follows the shape of the reference's window draw functions
//! (`vendor/GeneralsX/Core/GameEngineDevice/Source/W3DDevice/GameClient/GUI/Gadget/W3DPushButton.cpp`,
//! `W3DGadgetPushButtonImageDrawOne`): a button picks its image by state (disabled, highlighted,
//! selected), a window whose draw function is `W3DNoDraw` draws nothing itself, children are
//! drawn over their parent. The other gadgets (text, lists, sliders, the radar) draw their image
//! or colour only.
//!
//! The bar is alive: [`ControlBarUi::update`] runs `zh_client_core::control_bar::ControlBar::update`
//! over the simulation each frame ([`crate::bar_host::BarHost`]) and applies what the bar decided
//! to the windows, as the reference's `populate*` and `updateContext*` do: the context's parent
//! windows shown or hidden, each of the 18 command buttons and 9 build queue buttons hidden or
//! shown, enabled or disabled, with the image of its `CommandButton` (`ButtonImage`), the
//! veterancy chevron, the build-progress clock and the check mark. A click goes through the window
//! manager (`winProcessMouseEvent`) to the push button, which tells its owner chain
//! `GBM_SELECTED` until `ControlBarSystem`, and then `ControlBar::processCommandUI` turns it into
//! `GameMessage`s or a pending placement. The money and the power bar are drawn as plain shapes
//! (a seven segment digit set), as there is no font renderer yet.
//!
//! The general's windows, the shortcut bar and the idle worker, beacon and upgrade cameo buttons
//! are in [`crate::general_ui`]. Not done: button borders by command type and the video buffers.
//! A window that takes input (`get_window_under_cursor`) swallows the mouse, so a click on the bar
//! does not order the units behind it.

use std::collections::BTreeMap;

use zh_assets::client_ini::image::ImageCollection;
use zh_assets::client_ini::ui::ControlBarScheme;
use zh_assets::wnd;
use zh_client_core::control_bar::{ControlBar, Overlay, QueueKind, MAX_BUILD_QUEUE_BUTTONS};
use zh_client_core::control_bar_cmd::ClickTarget;
use zh_client_core::gadget::{GuiHost, Handled, Msg, GBM_SELECTED, GWM_LEFT_DOWN, GWM_LEFT_UP};
use zh_client_core::window::{
    DrawData, GameWindow, WinId, WindowManager, GWS_PUSH_BUTTON, WIN_STATE_HILITED,
    WIN_STATE_SELECTED, WIN_STATUS_ENABLED, WIN_STATUS_HIDDEN,
};
use zh_client_core::window_script::{create_layout, FunctionLexicon};
use zh_common::core::name_key_generator::NameKeyGenerator;
use zh_common::types::ObjectId;
use zh_logic::gamelogic::message_stream::GameMessage;
use zh_logic::rules::command_button::MAX_COMMANDS_PER_SET;
use zh_logic::sim::SimContext;
use zh_render::{Image, OverlayQuad, OverlayTexture, TextFormat, TextStyle, TEXT_ATLAS_ID};

use crate::text_ui::{self, GameText, TextUi};

/// `WIN_STATUS_SEE_THRU` (the WND file's `SEE_THRU`): bit 16 of `WindowStatusNames`.
const WIN_STATUS_SEE_THRU: u32 = 1 << 16;

use crate::bar_host::{BarHost, ButtonArt};
use crate::host::UiState;
use crate::render::FileReader;

/// Where the layout lives in the game's archives.
pub const CONTROL_BAR_WND: &str = "Window\\ControlBar.wnd";

/// What one button window shows this frame (what `populateCommand` and `updateContextCommand`
/// set on the window).
#[derive(Debug, Clone, Default)]
pub(crate) struct ButtonLook {
    /// The `MappedImage` of the button's art.
    pub(crate) image: Option<String>,
    pub(crate) enabled: bool,
    pub(crate) overlay: Overlay,
    pub(crate) clock_percent: Option<i32>,
    pub(crate) checked: bool,
    /// `WIN_STATUS_ALWAYS_COLOR`: drawn in colour although disabled.
    pub(crate) always_color: bool,
}

/// The `ControlBarSystem` of the layout: it hears `GBM_SELECTED` from the push buttons under it.
struct BarGui<'a> {
    selected: Vec<WinId>,
    /// The measuring hooks of the window system.
    text: &'a mut TextUi,
}

impl GuiHost for BarGui<'_> {
    fn text_width(&mut self, win: &GameWindow, text: &str) -> i32 {
        self.text.text_width(win, text)
    }
    fn font_height(&mut self, font: &zh_client_core::window::FontSpec) -> i32 {
        GuiHost::font_height(self.text, font)
    }
    fn default_font(&mut self) -> zh_client_core::window::FontSpec {
        self.text.default_font()
    }
    fn text_height(&mut self, text: &str, word_wrap: i32) -> i32 {
        GuiHost::text_height(self.text, text, word_wrap)
    }
    fn system(&mut self, _mgr: &mut WindowManager, _win: WinId, msg: &mut Msg) -> Handled {
        if msg.msg == GBM_SELECTED {
            if let Some(from) = msg.from {
                self.selected.push(from);
            }
            return Handled::Handled;
        }
        Handled::Ignored
    }
}

/// `HotKeyManager::searchHotKey`: the character after the first `&` of a label's text, in lower
/// case (the manager lower-cases the key it stores and looks up).
fn hot_key_of(text: &str) -> Option<String> {
    let at = text.find('&')?;
    let c = text[at + 1..].chars().next()?;
    Some(c.to_lowercase().collect())
}

/// The windows of the layout the bar works on, found once by name.
#[derive(Debug, Default, Clone)]
pub(crate) struct BarWindows {
    pub(crate) command: [Option<WinId>; MAX_COMMANDS_PER_SET],
    pub(crate) queue: [Option<WinId>; MAX_BUILD_QUEUE_BUTTONS],
    pub(crate) command_parent: Option<WinId>,
    pub(crate) queue_parent: Option<WinId>,
    pub(crate) beacon_parent: Option<WinId>,
    /// `EditBeaconText`, `StaticTextBeaconLabel`, `ButtonClearBeaconText` and
    /// `ButtonDeleteBeacon`.
    pub(crate) beacon_edit: Option<WinId>,
    pub(crate) beacon_label: Option<WinId>,
    pub(crate) beacon_clear: Option<WinId>,
    pub(crate) beacon_delete: Option<WinId>,
    pub(crate) construction_parent: Option<WinId>,
    pub(crate) ocl_parent: Option<WinId>,
    pub(crate) observer_info: Option<WinId>,
    pub(crate) observer_list: Option<WinId>,
    pub(crate) unit_selected: Option<WinId>,
    /// The unit-attack button window (a black square until its art is wired).
    pub(crate) attack_button: Option<WinId>,
    pub(crate) money: Option<WinId>,
    pub(crate) power: Option<WinId>,
    /// `ControlBar.wnd:LeftHUD`, the radar's window.
    pub(crate) radar: Option<WinId>,
    /// `ControlBar.wnd:CameoWindow`, the unit portrait.
    pub(crate) cameo: Option<WinId>,
    pub(crate) general: Option<WinId>,
    pub(crate) idle_worker: Option<WinId>,
    pub(crate) beacon_button: Option<WinId>,
    pub(crate) options: Option<WinId>,
    pub(crate) upgrade: [Option<WinId>; 5],
    pub(crate) cancel_construction: Option<WinId>,
    pub(crate) construction_desc: Option<WinId>,
    pub(crate) ocl_sell: Option<WinId>,
    pub(crate) ocl_progress: Option<WinId>,
    pub(crate) ocl_text: Option<WinId>,
    pub(crate) exp_bar: Option<WinId>,
}

/// What the bar shows of the local player besides its buttons.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PlayerReadout {
    pub money: u32,
    pub power_production: i32,
    pub power_consumption: i32,
}

/// A mouse event for the bar's windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarMouse {
    LeftDown,
    LeftUp,
}

/// The control bar's window tree for a display size, and the images it has loaded.
pub struct ControlBarUi {
    pub(crate) mgr: WindowManager,
    pub(crate) images: ImageCollection,
    pub(crate) read: FileReader,
    /// The texture files read so far (`None`: not found), with the overlay id each one has.
    pub(crate) textures: BTreeMap<String, (u64, Option<Image>)>,
    pub(crate) file: wnd::WndFile,
    pub(crate) lexicon: FunctionLexicon,
    pub(crate) names: NameKeyGenerator,
    pub(crate) size: (i32, i32),
    /// `TheControlBar`: the context and what each button slot shows.
    pub bar: ControlBar,
    pub(crate) art: ButtonArt,
    pub(crate) schemes: BTreeMap<String, ControlBarScheme>,
    pub(crate) windows: BarWindows,
    pub(crate) looks: BTreeMap<WinId, ButtonLook>,
    pub(crate) last_selected: Vec<ObjectId>,
    pub readout: PlayerReadout,
    /// The first selected object's `SelectPortrait` image and veterancy level
    /// (`ControlBar::setPortraitByObject`).
    pub portrait: Option<(String, i32)>,
    /// The local player's side, which picks the scheme (`setControlBarSchemeByPlayer`).
    pub(crate) side: String,
    /// The fonts, the string table and the text drawing of the window system.
    pub text: TextUi,
    /// The mouse position, for the tooltip of the button under it.
    pub(crate) hover: Option<(i32, i32)>,
    /// The client clock at the last hover, the window whose tooltip is waiting or up, and when
    /// the mouse came to it.
    pub(crate) hover_now: u32,
    pub(crate) tip_target: Option<WinId>,
    pub(crate) tip_since: u32,
    /// What each command button's tooltip says, from the last update.
    pub(crate) tips: [Option<Tip>; MAX_COMMANDS_PER_SET],
    /// `HotKeyManager::m_hotKeyMap`: the letter after the `&` of a command button's label to the
    /// slot's window. The first window to ask has the key (`addHotKey` keeps the first), and
    /// the map stays until the game is over.
    pub(crate) hot_keys: BTreeMap<String, usize>,
    /// The money text the window was last given.
    pub(crate) money_text: String,
    /// `TheInGameUI`'s message list and military caption, which the bar draws with the other
    /// text. The messages come from `UiState::messages` (`messages_seen` of them are in).
    pub in_game_ui: zh_client_core::in_game_ui::InGameUi,
    pub(crate) messages_seen: usize,
    /// The generals' promotions, the shortcut bar and the buttons beside the radar.
    pub(crate) gen: crate::general_ui::GeneralUi,
    /// The game is a LAN game: a beacon may be placed.
    pub multiplayer: bool,
    /// The beacon's text entry is shown and has the keyboard.
    pub(crate) beacon_editing: bool,
    /// The beacon whose caption the entry was filled with.
    pub(crate) beacon_drawable: Option<zh_common::types::DrawableId>,
    /// Where a click made the view look (the idle worker button).
    pub pending_look_at: Option<zh_common::math::Coord3D>,
    /// The observer bar's state (`ControlBarObserver.cpp`).
    pub observer: crate::observer_ui::Observer,
    /// `TheFramePacer->getBaseOverUpdateFpsRatio()`, for the window animations.
    pub frame_ratio: f32,
    /// The tooltips of the promotion and shortcut buttons that show (`ControlBar::showBuildTooltipLayout`
    /// for a window whose command button the window holds).
    pub(crate) win_tips: BTreeMap<WinId, Tip>,
    pub(crate) observer_windows: crate::observer_ui::ObserverWindows,
    /// The popup message window of a script that is up.
    pub(crate) popup: Option<crate::popup_ui::PopupWindows>,
    /// The victory, defeat or game over window of the scripts that is up, with its parent window.
    pub(crate) end_window: Option<(WinId, crate::end_window_ui::EndWindow)>,
}

/// A command button's tooltip (`ControlBar::populateBuildTooltipLayout`): the labels of the
/// string table and the cost of the thing it builds.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Tip {
    pub(crate) name_label: String,
    pub(crate) description_label: String,
    pub(crate) cost: Option<u32>,
}

/// The image a window of a state draws, from its three draw sets
/// (`W3DGadgetPushButtonImageDrawOne`: enabled and disabled 0, selected 1, hilited 0, 1).
fn pick_draw(w: &GameWindow) -> &DrawData {
    let selected = w.state & WIN_STATE_SELECTED != 0;
    let hilited = w.state & WIN_STATE_HILITED != 0;
    let i = usize::from(selected);
    if !w.has_status(WIN_STATUS_ENABLED) {
        &w.disabled_draw[i]
    } else if hilited {
        &w.hilite_draw[i]
    } else if selected {
        // An enabled, selected button shows its hilited selected image.
        &w.hilite_draw[1]
    } else {
        &w.enabled_draw[0]
    }
}

/// Whether a window's draw function is one of the control bar's own (the radar, the power bar,
/// the command grid, the background and foreground markers, `W3DNoDraw`), which this slice does
/// not port: such a window draws nothing itself. The default and the gadget draw functions
/// (`W3DGameWinDefaultDraw`, `W3DGadget*`) and the windows with none are drawn.
fn custom_draw(name: &str) -> bool {
    name.starts_with("W3D") && name != "W3DGameWinDefaultDraw" && !name.starts_with("W3DGadget")
}

/// The segments of the digits 0 to 9 (a seven segment display): top, upper left, upper right,
/// middle, lower left, lower right, bottom.
const SEGMENTS: [[bool; 7]; 10] = [
    [true, true, true, false, true, true, true],
    [false, false, true, false, false, true, false],
    [true, false, true, true, true, false, true],
    [true, false, true, true, false, true, true],
    [false, true, true, true, false, true, false],
    [true, true, false, true, false, true, true],
    [true, true, false, true, true, true, true],
    [true, false, true, false, false, true, false],
    [true, true, true, true, true, true, true],
    [true, true, true, true, false, true, true],
];

/// A number as seven segment digits centred in `(x, y, w, h)`, drawn where the money text goes.
fn digits(
    value: u32,
    (x, y, w, h): (f32, f32, f32, f32),
    color: [f32; 4],
    out: &mut Vec<OverlayQuad>,
) {
    let text = value.to_string();
    let dh = (h * 0.8).max(5.0);
    let dw = dh * 0.5;
    let gap = dw * 0.4;
    let total = text.len() as f32 * (dw + gap) - gap;
    let t = (dh / 9.0).max(1.0);
    let mut cx = x + (w - total) / 2.0;
    let cy = y + (h - dh) / 2.0;
    for c in text.bytes() {
        let seg = SEGMENTS[(c - b'0') as usize];
        let half = dh / 2.0;
        let rects = [
            (cx, cy, dw, t),
            (cx, cy, t, half),
            (cx + dw - t, cy, t, half),
            (cx, cy + half - t / 2.0, dw, t),
            (cx, cy + half, t, half),
            (cx + dw - t, cy + half, t, half),
            (cx, cy + dh - t, dw, t),
        ];
        for (on, (rx, ry, rw, rh)) in seg.iter().zip(rects) {
            if *on {
                out.push(OverlayQuad::fill(rx, ry, rw, rh, color));
            }
        }
        cx += dw + gap;
    }
}

use crate::text_ui::argb;

impl ControlBarUi {
    /// Reads and creates the control bar's windows for a `width` by `height` display.
    pub fn new(
        read: FileReader,
        images: ImageCollection,
        width: i32,
        height: i32,
    ) -> Result<Self, String> {
        let bytes = read(CONTROL_BAR_WND).ok_or("no Window\\ControlBar.wnd")?;
        let file = wnd::parse(&bytes).map_err(|e| format!("ControlBar.wnd: {e}"))?;
        let lexicon = FunctionLexicon::engine_tables();
        let mut names = NameKeyGenerator::new();
        names.init();
        let text_read = std::sync::Arc::clone(&read);
        let mut ui = Self {
            mgr: WindowManager::new(width, height),
            images,
            read,
            textures: BTreeMap::new(),
            file,
            lexicon,
            names,
            size: (width, height),
            bar: ControlBar::new(),
            art: ButtonArt::default(),
            schemes: BTreeMap::new(),
            windows: BarWindows::default(),
            looks: BTreeMap::new(),
            last_selected: Vec::new(),
            readout: PlayerReadout::default(),
            portrait: None,
            side: String::new(),
            text: TextUi::new(
                GameText::load(&*text_read),
                Default::default(),
                (width, height),
            ),
            hover: None,
            hover_now: 0,
            tip_target: None,
            tip_since: 0,
            tips: Default::default(),
            hot_keys: BTreeMap::new(),
            money_text: String::new(),
            in_game_ui: Default::default(),
            messages_seen: 0,
            gen: Default::default(),
            multiplayer: false,
            beacon_editing: false,
            beacon_drawable: None,
            observer: Default::default(),
            frame_ratio: 1.0,
            win_tips: BTreeMap::new(),
            observer_windows: Default::default(),
            pending_look_at: None,
            popup: None,
            end_window: None,
        };
        ui.rebuild(width, height)?;
        Ok(ui)
    }

    /// Gives the window system the language data (fonts) and the header templates.
    pub fn with_language(
        mut self,
        language: zh_assets::client_ini::game::GlobalLanguage,
        headers: BTreeMap<String, zh_assets::client_ini::ui::HeaderTemplate>,
    ) -> Self {
        self.text.language = language;
        self.text.header_templates = headers;
        let _ = self.rebuild(self.size.0, self.size.1);
        self
    }

    /// `InGameUI::message` of a label of the string table, with the one name it takes (the
    /// player of `GUI:BeaconPlaced`) filled in.
    pub fn in_game_message(&mut self, label: &str, name: Option<&str>, frame: u32) {
        let text = match name {
            Some(n) => self.text.text.format_one(label, "%ls", n),
            None => self.text.text.fetch(label),
        };
        self.in_game_ui.message(&text, frame);
    }

    /// `ProductionUpdate`'s `UPGRADE:UpgradeComplete` message with the upgrade's display name.
    pub fn upgrade_complete_message(&mut self, display_name_label: &str, frame: u32) {
        let name = self.text.text.fetch(display_name_label);
        self.in_game_message("UPGRADE:UpgradeComplete", Some(&name), frame);
    }

    /// The named timer part of the in game UI for one frame: the scripts' timer actions since the
    /// last call (`addNamedTimer` with `TheGameText->fetch` of the label, `removeNamedTimer`,
    /// `showNamedTimerDisplay`), then each line from its counter (`counter` is
    /// `ScriptEngine::getCounter(name)->value`, 0 for a counter that does not exist).
    pub fn run_named_timers(
        &mut self,
        commands: Vec<crate::script_ui::TimerCommand>,
        logic_frame: u32,
        counter: &dyn Fn(&str) -> i32,
    ) {
        use crate::script_ui::TimerCommand;
        for command in commands {
            match command {
                TimerCommand::Add {
                    name,
                    label,
                    countdown,
                } => {
                    let text = self.text.text.fetch(&label);
                    self.in_game_ui.add_named_timer(&name, &text, countdown);
                }
                TimerCommand::Remove(name) => self.in_game_ui.remove_named_timer(&name),
                TimerCommand::Show(show) => self.in_game_ui.show_named_timer_display(show),
            }
        }
        self.in_game_ui.update_named_timers(logic_frame, counter);
    }

    /// The `InGameUI` INI block's named timer values (position, flash, fonts), when the block was
    /// read.
    pub fn with_in_game_ui_ini(mut self, ini: &zh_assets::client_ini::InGameUi) -> Self {
        let c = &mut self.in_game_ui.config;
        if !ini.named_timer_normal_font.is_empty() {
            c.named_timer_position = (ini.named_timer_position.x, ini.named_timer_position.y);
            c.named_timer_flash_duration = ini.named_timer_flash_duration;
            c.named_timer_flash_color = ini.named_timer_flash_color;
            c.named_timer_normal_color = ini.named_timer_normal_color;
            c.named_timer_normal_font = (
                ini.named_timer_normal_font.clone(),
                ini.named_timer_normal_point_size,
                ini.named_timer_normal_bold,
            );
            c.named_timer_ready_font = (
                ini.named_timer_ready_font.clone(),
                ini.named_timer_ready_point_size,
                ini.named_timer_ready_bold,
            );
        }
        self
    }

    /// `InGameUI::message` for the labels the UI has queued since the last call (`TheGameText`
    /// text, as `UI::message` fetches it), and `InGameUI::update`'s fading of the older ones.
    pub fn feed_messages(&mut self, labels: &[String], frame: u32) {
        for label in labels.iter().skip(self.messages_seen) {
            let text = self.text.text.fetch(label);
            self.in_game_ui.message(&text, frame);
        }
        self.messages_seen = labels.len();
        self.in_game_ui.update_messages(frame);
    }

    /// The mouse position over the display, for tooltips (`None`: not over it).
    pub fn set_hover(&mut self, at: Option<(i32, i32)>) {
        self.hover = at;
    }

    /// [`set_hover`](Self::set_hover) with the client clock in milliseconds, which a tooltip's
    /// delay counts against.
    pub fn set_hover_at(&mut self, at: Option<(i32, i32)>, now_ms: u32) {
        self.hover = at;
        self.hover_now = now_ms;
    }

    /// Gives the bar the art of the command buttons and the control bar schemes (the panel).
    pub fn with_art(mut self, art: ButtonArt, schemes: BTreeMap<String, ControlBarScheme>) -> Self {
        self.art = art;
        self.schemes = schemes;
        self
    }

    /// The art of the command buttons.
    pub fn art(&self) -> &ButtonArt {
        &self.art
    }

    /// The window of a command button slot, for a test to find where to click.
    pub fn command_button_rect(&self, slot: usize) -> Option<(i32, i32, i32, i32)> {
        let id = (*self.windows.command.get(slot)?)?;
        let (x, y) = self.mgr.win_get_screen_position(id);
        let (w, h) = self.mgr.window(id).size;
        Some((x, y, w, h))
    }

    /// The window of a build queue button.
    pub fn queue_button_rect(&self, slot: usize) -> Option<(i32, i32, i32, i32)> {
        let id = (*self.windows.queue.get(slot)?)?;
        let (x, y) = self.mgr.win_get_screen_position(id);
        let (w, h) = self.mgr.window(id).size;
        Some((x, y, w, h))
    }

    /// Whether a command button window is shown and enabled.
    pub fn command_button_state(&self, slot: usize) -> Option<(bool, bool)> {
        let id = (*self.windows.command.get(slot)?)?;
        let w = self.mgr.window(id);
        Some((
            !w.has_status(WIN_STATUS_HIDDEN),
            w.has_status(WIN_STATUS_ENABLED),
        ))
    }

    /// The image a command button slot shows this frame.
    pub fn command_button_image(&self, slot: usize) -> Option<&str> {
        let id = (*self.windows.command.get(slot)?)?;
        self.looks.get(&id)?.image.as_deref()
    }

    /// Makes the window tree again for a new display size (the layout scales its rectangles from
    /// its creation resolution when it is made).
    fn rebuild(&mut self, width: i32, height: i32) -> Result<(), String> {
        let mut mgr = WindowManager::new(width, height);
        create_layout(
            &mut mgr,
            CONTROL_BAR_WND,
            &self.file,
            &self.lexicon,
            &mut self.names,
        )?;
        self.create_exp_layout(&mut mgr);
        text_ui::resolve_labels(&mut mgr, &mut self.text);
        self.text.set_display((width, height));
        self.mgr = mgr;
        self.popup = None;
        // The layouts are made again for the new size, so is the end window that was up.
        let end = self.end_window.take().map(|(_, which)| which);
        self.size = (width, height);
        if let Some(which) = end {
            self.show_end_window(which);
        }
        self.money_text.clear();
        self.find_windows();
        Ok(())
    }

    /// The windows `ControlBar::init` looks up by name.
    fn find_windows(&mut self) {
        let mut found = BarWindows::default();
        let mut observer = crate::observer_ui::ObserverWindows::default();
        let mut stack: Vec<WinId> = self.mgr.top_level().to_vec();
        while let Some(id) = stack.pop() {
            let w = self.mgr.window(id);
            stack.extend(w.children.iter().copied());
            let Some(name) = w.name.strip_prefix("ControlBar.wnd:") else {
                continue;
            };
            let number = |prefix: &str| -> Option<usize> {
                name.strip_prefix(prefix)?
                    .parse::<usize>()
                    .ok()?
                    .checked_sub(1)
            };
            if let Some(i) = number("ButtonCommand").filter(|&i| i < MAX_COMMANDS_PER_SET) {
                found.command[i] = Some(id);
            } else if let Some(i) = number("ButtonQueue").filter(|&i| i < MAX_BUILD_QUEUE_BUTTONS) {
                found.queue[i] = Some(id);
            } else if let Some(i) = number("UnitUpgrade").filter(|&i| i < 5) {
                found.upgrade[i] = Some(id);
            }
            let slot = match name {
                "CommandWindow" => &mut found.command_parent,
                "ProductionQueueWindow" => &mut found.queue_parent,
                "BeaconWindow" => &mut found.beacon_parent,
                "EditBeaconText" => &mut found.beacon_edit,
                "StaticTextBeaconLabel" => &mut found.beacon_label,
                "ButtonClearBeaconText" => &mut found.beacon_clear,
                "ButtonDeleteBeacon" => &mut found.beacon_delete,
                "UnderConstructionWindow" => &mut found.construction_parent,
                "OCLTimerWindow" => &mut found.ocl_parent,
                "ObserverPlayerInfoWindow" => &mut found.observer_info,
                "ObserverPlayerListWindow" => &mut found.observer_list,
                "WinUnitSelected" => &mut found.unit_selected,
                "WinUAttack" => &mut found.attack_button,
                "MoneyDisplay" => &mut found.money,
                "PowerWindow" => &mut found.power,
                "LeftHUD" => &mut found.radar,
                "CameoWindow" => &mut found.cameo,
                "ButtonGeneral" => &mut found.general,
                "ButtonIdleWorker" => &mut found.idle_worker,
                "ButtonPlaceBeacon" => &mut found.beacon_button,
                "ButtonOptions" => &mut found.options,
                "ButtonCancelConstruction" => &mut found.cancel_construction,
                "UnderConstructionDesc" => &mut found.construction_desc,
                "OCLTimerSellButton" => &mut found.ocl_sell,
                "OCLTimerProgressBar" => &mut found.ocl_progress,
                "OCLTimerStaticText" => &mut found.ocl_text,
                "ExpBarForeground" => &mut found.exp_bar,
                _ => {
                    observer.find(name, id);
                    continue;
                }
            };
            *slot = Some(id);
        }
        self.windows = found;
        self.observer_windows = observer;
        self.looks.clear();
        self.find_general_windows();
    }

    /// The window manager, for the translators of the window input.
    pub fn windows(&self) -> &WindowManager {
        &self.mgr
    }

    /// The portrait window's rectangle `(x, y, width, height)`.
    pub fn portrait_rect(&self) -> Option<(i32, i32, i32, i32)> {
        let id = self.windows.cameo?;
        let (x, y) = self.mgr.win_get_screen_position(id);
        let w = self.mgr.window(id);
        Some((x, y, w.size.0, w.size.1))
    }

    /// The radar window's rectangle `(x, y, width, height)` when it shows.
    pub fn radar_rect(&self) -> Option<(i32, i32, i32, i32)> {
        let id = self.windows.radar?;
        let w = self.mgr.window(id);
        if w.has_status(WIN_STATUS_HIDDEN) {
            return None;
        }
        let (x, y) = self.mgr.win_get_screen_position(id);
        Some((x, y, w.size.0, w.size.1))
    }

    /// The money window's rectangle `(x, y, width, height)` and the text it shows.
    pub fn money_display(&self) -> Option<((i32, i32, i32, i32), String)> {
        let id = self.windows.money?;
        let w = self.mgr.window(id);
        let (x, y) = self.mgr.win_get_screen_position(id);
        Some(((x, y, w.size.0, w.size.1), self.mgr.static_text_get_text(id)))
    }

    /// The top-level windows' count (a layout loaded and made).
    pub fn window_count(&self) -> usize {
        self.mgr.top_level().len()
    }

    /// Whether a window that takes input is at the pixel (`GameWindowManager::getWindowUnderCursor`):
    /// the mouse over it is the interface's, not the world's.
    pub fn takes_mouse_at(&self, x: i32, y: i32) -> bool {
        let Some(id) = self.mgr.get_window_under_cursor(x, y, false) else {
            return false;
        };
        // A `SEE_THRU` window with no input callback of its own (the generals' powers shortcut
        // column, which runs the height of the right edge of the screen, and the experience
        // window) is not a click target where no button of it is: the click goes to the map.
        let w = self.mgr.window(id);
        let see_thru = w.status & WIN_STATUS_SEE_THRU != 0
            && w.callbacks.input.as_deref().map_or(true, |n| n.eq_ignore_ascii_case("[None]"));
        !see_thru
    }

    /// The name, position and size of the window of the bar that takes the mouse at the pixel
    /// (for diagnosing a window that covers the map).
    pub fn window_name_at(&self, x: i32, y: i32) -> Option<(String, (i32, i32), (i32, i32))> {
        let id = self.mgr.get_window_under_cursor(x, y, false)?;
        Some((
            self.mgr.window(id).name.clone(),
            self.mgr.win_get_screen_position(id),
            self.mgr.window(id).size,
        ))
    }

    /// Whether a mouse event at the pixel is the bar's: a window that takes input is there, or a
    /// button of the bar holds the mouse (it was pressed and the cursor has left it).
    pub fn wants_mouse(&self, x: i32, y: i32) -> bool {
        self.takes_mouse_at(x, y) || self.mgr.win_get_grab_window().is_some()
    }

    /// `ControlBar::update`, once per client frame: the bar decides its context from the
    /// selection and the simulation, and its windows take what it decided.
    pub fn update(&mut self, sim: &SimContext, ui: &mut UiState, client_frame: u32) {
        if ui.selected != self.last_selected {
            self.last_selected = ui.selected.clone();
            self.bar.on_drawable_selected();
            // `ControlBar::onDrawableSelected` clears the GUI command.
            ui.gui_command = None;
        }
        // `onDrawableDeselected`: a placement whose builder is no longer selected is over.
        if ui
            .pending_build
            .is_some_and(|p| !ui.selected.contains(&p.source))
        {
            ui.pending_build = None;
            ui.place_start = None;
        }
        {
            self.check_observer(sim);
            // An observer's bar does not evaluate the selection (`ControlBar::update`).
            if !self.observer.bar {
                let mut host = BarHost {
                    sim,
                    ui,
                    art: &self.art,
                };
                self.bar.update(&mut host, client_frame);
            }
        }
        self.apply(sim);
        ui.hot_keys = self
            .hot_keys
            .iter()
            .map(|(k, &slot)| {
                let ok = self
                    .command_button_state(slot)
                    .is_some_and(|(shown, enabled)| shown && enabled);
                (k.clone(), (slot, ok))
            })
            .collect();
        self.portrait = ui.selected.first().and_then(|&id| {
            let rec = sim.world.objects.slot_by_id(id).and_then(|s| sim.world.objects.get(s))?;
            let t = rec.thing.get_template(&sim.rules.thing_factory);
            let name = &t.selected_portrait_image_name;
            (!name.is_empty() && !name.eq_ignore_ascii_case("None")).then(|| {
                (
                    name.clone(),
                    rec.experience_tracker.get_veterancy_level() as i32,
                )
            })
        });
        let local = sim.world.players.local_player();
        if let Some(p) = sim.world.players.player(local) {
            self.side = p.side.clone();
            self.readout = PlayerReadout {
                money: p.money.count_money(),
                power_production: p.energy.get_production(sim.world.frame),
                power_consumption: p.energy.get_consumption(),
            };
        }
        // `InGameUI::updateMoneyDisplay`: the money window's text.
        if let Some(m) = self.windows.money {
            let text = self.text.text.format_one(
                "GUI:ControlBarMoneyDisplay",
                "$ %d",
                &self.readout.money.to_string(),
            );
            if text != self.money_text {
                self.mgr
                    .gadget_set_text(&mut zh_client_core::gadget::NoHost, m, &text);
                self.money_text = text;
            }
        }
        self.update_general(sim, ui, client_frame);
        self.update_observer(sim);
        self.refresh_window_tips(sim);
    }

    pub(crate) fn show(&mut self, window: Option<WinId>, shown: bool) {
        if let Some(w) = window {
            if self.mgr.window(w).has_status(WIN_STATUS_HIDDEN) == shown {
                self.mgr.win_hide(w, !shown);
            }
        }
    }

    pub(crate) fn set_button(&mut self, window: Option<WinId>, shown: bool, enabled: bool, look: ButtonLook) {
        let Some(w) = window else { return };
        self.show(Some(w), shown);
        if self.mgr.window(w).has_status(WIN_STATUS_ENABLED) != enabled {
            self.mgr.win_enable(w, enabled);
        }
        self.looks.insert(w, ButtonLook { enabled, ..look });
    }

    /// What the bar decided, put on the windows (`populateCommand`, `populateBuildQueue`,
    /// `switchToContext`: show and hide the context parents, and set each button's state).
    fn apply(&mut self, sim: &SimContext) {
        let parents = self.bar.parents;
        let w = self.windows.clone();
        self.show(w.command_parent, parents.command);
        self.show(w.queue_parent, parents.build_queue);
        self.show(w.beacon_parent, parents.beacon);
        // `populateBeacon`: the text of a beacon is edited by the player whose it is, who has the
        // keyboard until the context changes.
        let editing = parents.beacon && self.bar.beacon.shown;
        for win in [w.beacon_edit, w.beacon_label, w.beacon_clear] {
            self.show(win, editing);
        }
        // `populateBeacon` runs for each beacon selected: the entry starts with its caption.
        let beacon = self.bar.current_drawable.filter(|_| editing);
        if editing != self.beacon_editing || beacon != self.beacon_drawable {
            self.beacon_editing = editing;
            self.beacon_drawable = beacon;
            if let Some(entry) = w.beacon_edit.filter(|_| editing) {
                let text = self.bar.beacon.text.clone();
                self.mgr.text_entry_set_text(&mut zh_client_core::gadget::NoHost, entry, &text);
                self.mgr.win_set_focus(Some(entry), &mut |_, _, _| true);
            }
        }
        self.show(w.construction_parent, parents.under_construction);
        self.show(w.ocl_parent, parents.ocl_timer);
        self.show(w.observer_info, parents.observer_info);
        self.show(w.observer_list, parents.observer_list);
        self.show(w.unit_selected, self.bar.portrait.is_some());
        self.show(w.attack_button, false);
        let store = &sim.rules.command_store;
        for i in 0..MAX_COMMANDS_PER_SET {
            let s = self.bar.slots[i].clone();
            let image = s
                .images_from
                .or(s.command)
                .and_then(|b| store.button(b))
                .and_then(|b| self.art.image(&b.name))
                .map(str::to_owned);
            let look = ButtonLook {
                image,
                overlay: s.overlay,
                clock_percent: s.clock_percent,
                checked: s.checked,
                ..ButtonLook::default()
            };
            let shown = parents.command && !s.hidden && s.command.is_some();
            // `ControlBar::setControlCommand`: `searchHotKey` of the label, `addHotKey`.
            if let Some(b) = s.command.and_then(|b| store.button(b)) {
                if let Some((label, _)) = self.art.labels(&b.name) {
                    if let Some(key) = self.text.text.get(label).and_then(hot_key_of) {
                        self.hot_keys.entry(key).or_insert(i);
                    }
                }
            }
            self.tips[i] = s.command.and_then(|b| store.button(b)).map(|b| {
                let (name_label, description_label) = self
                    .art
                    .labels(&b.name)
                    .map(|(t, d)| (t.to_owned(), d.to_owned()))
                    .unwrap_or_default();
                let cost = (!b.object.is_empty())
                    .then(|| sim.rules.thing_factory.find_template_final(&b.object))
                    .flatten()
                    .map(|t| t.build_cost as u32)
                    .filter(|c| *c > 0);
                Tip {
                    name_label,
                    description_label,
                    cost,
                }
            });
            self.set_button(w.command[i], shown, s.enabled && !s.not_ready, look);
        }
        for i in 0..MAX_BUILD_QUEUE_BUTTONS {
            let q = self.bar.queue[i].clone();
            let image = match q.kind {
                QueueKind::Unit => q
                    .image_thing
                    .and_then(|t| {
                        sim.rules
                            .thing_factory
                            .find_by_template_id_final(t as zh_common::types::UnsignedShort)
                    })
                    .map(|t| t.button_image_name.clone())
                    .filter(|n| !n.is_empty()),
                QueueKind::Upgrade => q.image_upgrade.and_then(|u| {
                    (0..store.button_count())
                        .filter_map(|b| store.button(b))
                        .find(|b| {
                            !b.upgrade.is_empty()
                                && sim
                                    .rules
                                    .name_keys
                                    .lookup_key(&b.upgrade)
                                    .map(|k| k.0 as u32)
                                    == Some(u)
                        })
                        .and_then(|b| self.art.image(&b.name))
                        .map(str::to_owned)
                }),
                QueueKind::Invalid => None,
            };
            let look = ButtonLook {
                image,
                overlay: q.overlay,
                clock_percent: q.clock_percent,
                ..ButtonLook::default()
            };
            let shown = parents.build_queue && q.kind != QueueKind::Invalid;
            self.set_button(w.queue[i], shown, q.enabled, look);
        }
    }

    /// `ControlBar::processCommandUI` for a window of the bar that was clicked.
    fn target_of(&self, window: WinId) -> Option<ClickTarget> {
        if let Some(i) = self.windows.command.iter().position(|w| *w == Some(window)) {
            return Some(ClickTarget::Slot(i));
        }
        self.windows
            .queue
            .iter()
            .position(|w| *w == Some(window))
            .map(ClickTarget::Queue)
    }

    /// A left button event for the bar: through the window manager (`winProcessMouseEvent`) to the
    /// push button under the cursor, which says `GBM_SELECTED` up its owners to the layout's
    /// `ControlBarSystem`, which runs `processCommandUI`. The messages that makes are returned,
    /// in the order the reference appends them to the message stream.
    pub fn mouse_event(
        &mut self,
        sim: &SimContext,
        ui: &mut UiState,
        event: BarMouse,
        x: i32,
        y: i32,
    ) -> Vec<GameMessage> {
        let mut gui = BarGui {
            selected: Vec::new(),
            text: &mut self.text,
        };
        let msg = match event {
            BarMouse::LeftDown => GWM_LEFT_DOWN,
            BarMouse::LeftUp => GWM_LEFT_UP,
        };
        self.mgr
            .win_process_mouse_event(&mut gui, msg, (x, y), (0, 0));
        let selected = gui.selected;
        self.windows_selected(sim, ui, selected)
    }

    /// The button of a command slot pressed by its hot key (`executeHotKey` sends `GBM_SELECTED`
    /// from the window): what a click on it does.
    pub fn press_slot(&mut self, sim: &SimContext, ui: &mut UiState, slot: usize) -> Vec<GameMessage> {
        let Some(Some(window)) = self.windows.command.get(slot).copied() else {
            return Vec::new();
        };
        self.windows_selected(sim, ui, vec![window])
    }

    /// `ControlBarSystem`: what the windows that said `GBM_SELECTED` make.
    fn windows_selected(
        &mut self,
        sim: &SimContext,
        ui: &mut UiState,
        selected: Vec<WinId>,
    ) -> Vec<GameMessage> {
        let mut out = Vec::new();
        for window in selected {
            if self.observer_click(sim, window) {
                continue;
            }
            if self.popup_click(window) {
                continue;
            }
            if let Some(messages) = self.general_click(sim, ui, window) {
                out.extend(messages);
                continue;
            }
            let Some(target) = self.target_of(window) else {
                continue;
            };
            let mut host = BarHost {
                sim,
                ui,
                art: &self.art,
            };
            out.extend(self.bar.process_command_ui(&mut host, target).messages);
        }
        out
    }

    fn texture(&mut self, filename: &str) -> Option<u64> {
        if !self.textures.contains_key(filename) {
            let image = crate::render::texture_image(&*self.read, filename);
            let id = self.textures.len() as u64;
            self.textures.insert(filename.to_owned(), (id, image));
        }
        let (id, image) = &self.textures[filename];
        image.as_ref().map(|_| *id)
    }

    /// The `HeroReticle` image the radar draws over a hero (`W3DRadar::drawHeroIcon`): its quad
    /// (texture and uv) and its size in pixels.
    pub fn hero_reticle(&mut self) -> Option<(OverlayQuad, (i32, i32))> {
        let size = self.images.find("HeroReticle").map(|i| (i.image_size.x, i.image_size.y))?;
        let quad = self.image_quad("HeroReticle", [0.0; 4], [1.0; 4])?;
        Some((quad, size))
    }

    /// One mapped image as a quad over `rect`.
    pub(crate) fn image_quad(&mut self, name: &str, rect: [f32; 4], color: [f32; 4]) -> Option<OverlayQuad> {
        let img = self.images.find(name).cloned()?;
        let tex = self.texture(&img.filename)?;
        let (lo, hi) = (img.uv_coords.lo, img.uv_coords.hi);
        Some(OverlayQuad {
            rect,
            uv: [lo.x, lo.y, hi.x, hi.y],
            color,
            texture: Some(tex),
            // `IMAGE_STATUS_ROTATED_90_CLOCKWISE`.
            rotated: img.status & 1 != 0,
        })
    }

    /// A command or queue button: its art (greyed when disabled), the veterancy chevron, the
    /// build-progress clock (`GadgetButtonDrawInverseClock`) and the check mark.
    fn draw_button(
        &mut self,
        look: &ButtonLook,
        (x, y, w, h): (i32, i32, i32, i32),
        out: &mut Vec<OverlayQuad>,
    ) {
        let (fx, fy, fw, fh) = (x as f32, y as f32, w as f32, h as f32);
        let tint = if look.enabled || look.always_color {
            [1.0; 4]
        } else {
            [0.4, 0.4, 0.4, 1.0]
        };
        let art = look
            .image
            .as_deref()
            .and_then(|name| self.image_quad(name, [fx, fy, fx + fw, fy + fh], tint));
        match art {
            Some(q) => out.push(q),
            None => out.push(OverlayQuad::fill(fx, fy, fw, fh, [0.08, 0.1, 0.14, 0.85])),
        }
        let chevron = match look.overlay {
            Overlay::None => None,
            Overlay::Veteran => Some("SSChevron1L"),
            Overlay::Elite => Some("SSChevron2L"),
            Overlay::Heroic => Some("SSChevron3L"),
        };
        if let Some(name) = chevron {
            let r = [fx + 2.0, fy + 2.0, fx + 2.0 + fw * 0.3, fy + 2.0 + fh * 0.3];
            out.extend(self.image_quad(name, r, [1.0; 4]));
        }
        if let Some(pct) = look.clock_percent {
            let left = (1.0 - pct.clamp(0, 100) as f32 / 100.0) * fh;
            if left > 0.0 {
                out.push(OverlayQuad::fill(fx, fy, fw, left, [0.0, 0.0, 0.0, 0.55]));
            }
        }
        let border = if look.checked {
            [1.0, 0.9, 0.3, 1.0]
        } else {
            [0.0, 0.0, 0.0, 0.8]
        };
        out.extend(OverlayQuad::open(fx, fy, fw, fh, 1.0, border));
    }

    /// The power bar as plain shapes: the produced power as a green bar (red when it falls short
    /// of the consumption), and a tick where the consumption is.
    fn draw_power(&self, (x, y, w, h): (i32, i32, i32, i32), out: &mut Vec<OverlayQuad>) {
        let (fx, fy, fw, fh) = (x as f32, y as f32, w as f32, h as f32);
        out.push(OverlayQuad::fill(fx, fy, fw, fh, [0.05, 0.05, 0.08, 0.85]));
        let r = self.readout;
        let scale = r.power_production.max(r.power_consumption).max(1) as f32;
        let produced = r.power_production.max(0) as f32 / scale;
        let colour = if r.power_production >= r.power_consumption {
            [0.2, 0.85, 0.3, 1.0]
        } else {
            [0.9, 0.2, 0.15, 1.0]
        };
        out.push(OverlayQuad::fill(fx, fy, fw * produced, fh, colour));
        let tick = fx + fw * (r.power_consumption.max(0) as f32 / scale);
        out.push(OverlayQuad::fill(tick - 1.0, fy, 2.0, fh, [1.0; 4]));
        out.extend(OverlayQuad::open(fx, fy, fw, fh, 1.0, [0.0, 0.0, 0.0, 0.9]));
    }

    /// The images of the player's `ControlBarScheme` (the panel), scaled from the resolution the
    /// scheme was made for to the display's (`ControlBarScheme::drawBackground`). The scheme is
    /// the one of the player's side, else the default one.
    fn draw_scheme(&mut self, out: &mut Vec<OverlayQuad>) {
        let scheme = self
            .schemes
            .values()
            .find(|s| !s.side.is_empty() && s.side.eq_ignore_ascii_case(&self.side))
            .or_else(|| self.schemes.get("default"))
            .cloned();
        let Some(scheme) = scheme else { return };
        let (res_x, res_y) = (
            scheme.screen_creation_res.x.max(1) as f32,
            scheme.screen_creation_res.y.max(1) as f32,
        );
        let (sx, sy) = (self.size.0 as f32 / res_x, self.size.1 as f32 / res_y);
        // The back layers first: a higher layer number is further back.
        let mut images: Vec<_> = scheme.images.iter().collect();
        images.sort_by_key(|i| std::cmp::Reverse(i.layer));
        for i in images {
            let (x, y) = (i.position.x as f32 * sx, i.position.y as f32 * sy);
            let rect = [x, y, x + i.size.x as f32 * sx, y + i.size.y as f32 * sy];
            out.extend(self.image_quad(&i.image, rect, [1.0; 4]));
        }
    }

    fn draw_window(&mut self, id: WinId, out: &mut Vec<OverlayQuad>) {
        let w = self.mgr.window(id).clone();
        if w.has_status(WIN_STATUS_HIDDEN) {
            return;
        }
        let (x, y) = self.mgr.win_get_screen_position(id);
        let (width, height) = w.size;
        if let Some(look) = self.looks.get(&id).cloned() {
            self.draw_button(&look, (x, y, width, height), out);
            text_ui::draw_window_text(&self.mgr, id, &mut self.text, out);
            return;
        }
        if self.draw_general_window(id, (x, y, width, height), out) {
            return;
        }
        if Some(id) == self.windows.cameo {
            if let Some((name, level)) = self.portrait.clone() {
                let r = [x as f32, y as f32, (x + width) as f32, (y + height) as f32];
                match self.image_quad(&name, r, [1.0; 4]) {
                    Some(q) => out.push(q),
                    None => out.push(OverlayQuad::fill(
                        x as f32,
                        y as f32,
                        width as f32,
                        height as f32,
                        [0.1, 0.12, 0.16, 0.9],
                    )),
                }
                let chevron = match level {
                    1 => Some("SSChevron1L"),
                    2 => Some("SSChevron2L"),
                    3 => Some("SSChevron3L"),
                    _ => None,
                };
                if let Some(c) = chevron {
                    let (fw, fh) = (width as f32 * 0.2, height as f32 * 0.3);
                    let r = [x as f32 + 2.0, y as f32 + 2.0, x as f32 + 2.0 + fw, y as f32 + 2.0 + fh];
                    out.extend(self.image_quad(c, r, [1.0; 4]));
                }
            }
            return;
        }
        if Some(id) == self.windows.money {
            let before = out.len();
            let gold = [1.0, 0.85, 0.2, 1.0];
            text_ui::draw_window_text_or(&self.mgr, id, &mut self.text, Some(gold), out);
            if out.len() == before {
                // No system font: the seven segment digits.
                let area = (x as f32, y as f32, width as f32, height as f32);
                digits(self.readout.money, area, gold, out);
            }
            return;
        }
        if Some(id) == self.windows.power {
            self.draw_power((x, y, width, height), out);
            return;
        }
        let no_draw = w.callbacks.draw.as_deref().is_some_and(custom_draw);
        if !no_draw {
            let data = pick_draw(&w);
            let image = data
                .image
                .as_deref()
                .and_then(|name| self.images.find(name).cloned());
            let mut drew = false;
            if let Some(img) = image {
                if let Some(tex) = self.texture(&img.filename) {
                    let (ox, oy) = w.image_offset;
                    let (lo, hi) = (img.uv_coords.lo, img.uv_coords.hi);
                    out.push(OverlayQuad {
                        rect: [
                            (x + ox) as f32,
                            (y + oy) as f32,
                            (x + ox + width) as f32,
                            (y + oy + height) as f32,
                        ],
                        uv: [lo.x, lo.y, hi.x, hi.y],
                        color: [1.0; 4],
                        texture: Some(tex),
                        rotated: false,
                    });
                    drew = true;
                }
            }
            // A window with no image shows its fill colour, when it has one. A push button never
            // does: its image draw function draws nothing without an image, and the images of the
            // command buttons come from the control bar's context (not wired here), so the
            // layout's placeholder colours stay unseen.
            let button = w.style & GWS_PUSH_BUTTON != 0;
            if !drew
                && !button
                && data.color != wnd::WIN_COLOR_UNDEFINED
                && (data.color as u32) >> 24 != 0
            {
                out.push(OverlayQuad::fill(
                    x as f32,
                    y as f32,
                    width as f32,
                    height as f32,
                    argb(data.color),
                ));
            }
            if !button
                && data.border_color != wnd::WIN_COLOR_UNDEFINED
                && (data.border_color as u32) >> 24 != 0
            {
                out.extend(OverlayQuad::open(
                    x as f32,
                    y as f32,
                    width as f32,
                    height as f32,
                    1.0,
                    argb(data.border_color),
                ));
            }
        }
        if w.name.ends_with(":ControlBarParent") {
            self.draw_scheme(out);
        }
        text_ui::draw_window_text(&self.mgr, id, &mut self.text, out);
        // `children` is front first: the back ones are drawn first.
        for &child in w.children.iter().rev() {
            self.draw_window(child, out);
        }
    }

    /// Resizes the tree for the display, and returns the quads of the bar (back to front) with
    /// the textures they name.
    pub fn quads(&mut self, width: i32, height: i32) -> Vec<OverlayQuad> {
        if (width, height) != self.size && width > 0 && height > 0 {
            let _ = self.rebuild(width, height);
        }
        let mut out = Vec::new();
        let tops: Vec<WinId> = self.mgr.top_level().to_vec();
        for id in tops.into_iter().rev() {
            self.draw_window(id, &mut out);
        }
        self.draw_tooltip(&mut out);
        text_ui::draw_in_game_ui_text(&self.in_game_ui, &mut self.text, (10, 10), &mut out);
        out
    }

    /// The tooltip of the command button, the money display or the power bar under the mouse
    /// (`ControlBar::populateBuildTooltipLayout`): its name, its cost and its description, on a
    /// dark panel above the window.
    fn draw_tooltip(&mut self, out: &mut Vec<OverlayQuad>) {
        let Some((mx, my)) = self.hover else { return };
        let inside = |mgr: &WindowManager, id: WinId| {
            let w = mgr.window(id);
            let (x, y) = mgr.win_get_screen_position(id);
            !w.has_status(WIN_STATUS_HIDDEN)
                && mx >= x
                && my >= y
                && mx < x + w.size.0
                && my < y + w.size.1
        };
        // (name, cost, description) and the window's top edge.
        let mut tip: Option<(String, Option<String>, String, WinId)> = None;
        let t = &self.text.text;
        for (i, win) in self.windows.command.iter().enumerate() {
            let (Some(win), Some(info)) = (win, &self.tips[i]) else {
                continue;
            };
            if info.name_label.is_empty() || !inside(&self.mgr, *win) {
                continue;
            }
            let cost = info.cost.map(|c| t.format_one("TOOLTIP:Cost", "Cost: $%d", &c.to_string()));
            let description = if info.description_label.is_empty() {
                String::new()
            } else {
                t.fetch(&info.description_label)
            };
            let name = t.fetch(&info.name_label).replace('&', "");
            tip = Some((name, cost, description, *win));
            break;
        }
        if tip.is_none() {
            for (win, name, desc) in [
                (self.windows.money, "CONTROLBAR:Money", "CONTROLBAR:MoneyDescription"),
                (self.windows.power, "CONTROLBAR:Power", "CONTROLBAR:PowerDescription"),
            ] {
                let Some(win) = win else { continue };
                if !inside(&self.mgr, win) {
                    continue;
                }
                let mut description = t.fetch(desc);
                if name.ends_with("Power") {
                    // The description holds two numbers: the production and the consumption.
                    let r = self.readout;
                    for v in [r.power_production, r.power_consumption] {
                        if let Some(at) = description.find("%d") {
                            description.replace_range(at..at + 2, &v.to_string());
                        }
                    }
                }
                tip = Some((t.fetch(name), None, description, win));
                break;
            }
        }
        if tip.is_none() {
            for (win, info) in &self.win_tips {
                if !inside(&self.mgr, *win) {
                    continue;
                }
                let description = if info.description_label.is_empty() {
                    String::new()
                } else {
                    t.fetch(&info.description_label)
                };
                let name = t.fetch(&info.name_label).replace('&', "");
                tip = Some((name, None, description, *win));
                break;
            }
        }
        if tip.is_none() {
            if let Some((name, win)) = self.observer_tip_at(mx, my) {
                tip = Some((name, None, String::new(), win));
            }
        }
        let Some((name, cost, description, target)) = tip else {
            self.tip_target = None;
            return;
        };
        // `showBuildTooltipLayout`: the layout waits for the window's `TOOLTIPDELAY` (ms) from the
        // first frame the mouse is over it; a delay of -1 (the retail buttons') is passed by the
        // next call, which is the next frame.
        if self.tip_target != Some(target) {
            self.tip_target = Some(target);
            self.tip_since = self.hover_now;
            return;
        }
        let delay = self.mgr.window(target).tooltip_delay;
        if delay >= 0 && self.tip_since.saturating_add(delay as u32) >= self.hover_now {
            return;
        }
        let mut spec = {
            let d = &self.text.language.tooltip_font;
            if d.name.is_empty() || d.size <= 0 {
                self.text.default_font()
            } else {
                zh_client_core::window::FontSpec {
                    name: d.name.clone(),
                    size: self.text.adjust_font_size(d.size),
                    bold: d.bold as i32,
                }
            }
        };
        // `ControlBarPopupDescription.wnd` (800 x 600): the panel is 224 wide, its bottom edge at
        // 401, the name centred on the first 20 rows, the cost on the next 20 and the
        // description below, word wrapped 10 inside the panel. The panel is 60 tall and grows
        // upward with the description (`populateBuildTooltipLayout`: at least 102 in all).
        let (sx, sy) = (self.size.0 as f32 / 800.0, self.size.1 as f32 / 600.0);
        let panel_w = (224.0 * sx).round() as i32;
        let line_h = (20.0 * sy).round() as i32;
        let wrap = (panel_w - 10).max(40);
        spec.bold = 0;
        let (_, desc_h) = if description.is_empty() {
            (0, 0)
        } else {
            self.text.size_of(&spec, &description, wrap)
        };
        let base_h = (60.0 * sy).round() as i32;
        let grow = (desc_h - (19.0 * sy).round() as i32).max(((102 - 60) as f32 * sy).round() as i32);
        let panel_h = base_h + grow;
        let bottom = (401.0 * sy).round() as i32;
        let (bx, by) = (0, (bottom - panel_h).max(0));
        out.push(OverlayQuad::fill(
            bx as f32,
            by as f32,
            panel_w as f32,
            panel_h as f32,
            [0.04, 0.05, 0.09, 0.94],
        ));
        let white = [1.0, 1.0, 1.0, 1.0];
        let shadow = Some([0.0, 0.0, 0.0, 1.0]);
        let row = |text: &str, y: i32, color: [f32; 4], this: &mut Self, out: &mut Vec<OverlayQuad>| {
            let style = TextStyle::new(bx + 5, y, color, shadow);
            let fmt = TextFormat {
                word_wrap: wrap,
                ..Default::default()
            };
            this.text.draw(&spec, text, fmt, &style, out);
        };
        // The name is centred in the panel (`CENTERED: 1`).
        let (name_w, _) = self.text.size_of(&spec, &name, wrap);
        let centre = ((panel_w - name_w) / 2 - 5).max(0);
        let style = TextStyle::new(bx + 5 + centre, by, white, shadow);
        let fmt = TextFormat {
            word_wrap: wrap,
            ..Default::default()
        };
        self.text.draw(&spec, &name, fmt, &style, out);
        if let Some(c) = cost {
            row(&c, by + line_h, [1.0, 0.85, 0.2, 1.0], self, out);
        }
        if !description.is_empty() {
            row(&description, by + 2 * line_h, [0.85, 0.9, 1.0, 1.0], self, out);
        }
    }

    /// The floating cash texts over the world (`InGameUI::drawFloatingText`).
    pub fn floating_text_quads(
        &mut self,
        view: &crate::view::TacticalView,
        out: &mut Vec<OverlayQuad>,
    ) {
        text_ui::draw_floating_text(&self.in_game_ui, &mut self.text, view, out);
    }

    /// The textures the quads of the last [`quads`](Self::quads) used.
    pub fn overlay_textures(&self) -> Vec<OverlayTexture<'_>> {
        let (atlas, version) = self.text.lib.atlas();
        let glyphs = (version > 0).then_some(OverlayTexture {
            id: TEXT_ATLAS_ID,
            version,
            image: atlas,
        });
        self.textures
            .values()
            .filter_map(|(id, image)| {
                image
                    .as_ref()
                    .map(|image| OverlayTexture { id: *id, version: 0, image })
            })
            .chain(glyphs)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_stay_inside_their_area_and_one_has_two_segments() {
        let area = (100.0, 50.0, 126.0, 23.0);
        let mut quads = Vec::new();
        digits(1, area, [1.0; 4], &mut quads);
        assert_eq!(quads.len(), 2, "a one is two segments");
        let mut all = Vec::new();
        digits(8_675_309, area, [1.0; 4], &mut all);
        assert!(all.len() > 20);
        for q in &all {
            assert!(q.rect[0] >= area.0 - 0.01 && q.rect[2] <= area.0 + area.2 + 0.01);
            assert!(q.rect[1] >= area.1 - 0.01 && q.rect[3] <= area.1 + area.3 + 0.01);
        }
    }

    #[test]
    fn every_digit_lights_at_least_two_segments() {
        for (d, seg) in SEGMENTS.iter().enumerate() {
            assert!(seg.iter().filter(|&&on| on).count() >= 2, "digit {d}");
        }
    }

    /// `HotKeyManager::searchHotKey`: the character after the `&`, lower case.
    #[test]
    fn the_hot_key_is_the_letter_after_the_ampersand() {
        assert_eq!(super::hot_key_of("&Attack Move").as_deref(), Some("a"));
        assert_eq!(super::hot_key_of("Guar&d").as_deref(), Some("d"));
        assert_eq!(super::hot_key_of("Stop"), None);
        assert_eq!(super::hot_key_of(""), None);
        assert_eq!(super::hot_key_of("trailing &"), None);
    }
}
