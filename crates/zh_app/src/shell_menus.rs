//! The callbacks of the shell's screens (`GameClient/GUI/GUICallbacks/Menus/*.cpp`), over the
//! window system: the main menu, the skirmish game options and its map select, the options menu,
//! the score screen and the in-game quit menu.
//!
//! A screen's callbacks reach the [`Shell`](crate::shell::Shell) through [`Cmd`]s the host queues
//! (`TheShell->push(...)`, `pop()`, `shutdownComplete(...)`): the shell runs them after the
//! callback returns, where the reference calls the shell inside the callback. What the screens
//! decide for the application (start a game, quit) leaves as [`ShellEvent`]s.
//!
//! Ported from `MainMenu.cpp`, `SkirmishGameOptionsMenu.cpp`, `SkirmishMapSelectMenu.cpp`,
//! `OptionsMenu.cpp`, `ScoreScreen.cpp` and `QuitMenu.cpp` under
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameClient/GUI/GUICallbacks/Menus/`.
//!
//! Not done, by screen:
//! - Main menu: the faction logos shown while the cursor is over a button (the
//!   `MainMenuFaction*` groups), Generals Online, the update check and the resolution dialog. The transition styles
//!   `zh_client_core::transitions` does not port finish at once and move nothing, so the
//!   drop-down panels are switched by hiding the others where the reference's transitions slide
//!   them out.
//! - Skirmish options: the supply and tech markers on the map preview ([`crate::map_preview`]
//!   draws the picture and places the start spot buttons), the battle honours, the game speed slider's
//!   effect, tooltips, and the message boxes of a refused start (the reason is kept in
//!   [`SkirmishMenu::error`]).
//! - Options: the video, network and advanced display options; the values the audio will use
//!   are saved only.
//! - Quit menu: the surrender of a network game. (The save and load screens are in
//!   [`crate::save_menus`], the replay screen in [`crate::replay_menu`].)
//! - Score screen: the winner markers, the chat list, the war school advice and the replay
//!   button.

use std::collections::BTreeMap;

use zh_client_core::gadget::{
    GuiHost, Handled, Msg, GBM_SELECTED, GCM_GET_ITEM_DATA, GCM_GET_SELECTION, GCM_SELECTED,
    GCM_SET_ITEM_DATA, GCM_SET_SELECTION, GLM_DOUBLE_CLICKED, GLM_SELECTED, GSM_SET_SLIDER,
    GWM_INPUT_FOCUS,
};
use zh_client_core::transitions::TransitionsHandler;
use zh_client_core::window::{LayoutId, WinId, WindowManager, WIN_STATUS_HIDDEN};
use zh_common::core::name_key_generator::NameKeyGenerator;

use crate::map_cache::MapInfo;
use crate::menu_text::MenuText;
use crate::options::{Options, RESOLUTIONS};
use crate::skirmish::{AiLevel, SkirmishSetup};
use crate::slots::{SlotKind, SlotList, StartError};

/// What the screens ask of the application.
#[derive(Debug, Clone, PartialEq)]
pub enum ShellEvent {
    /// `TheGameEngine->setQuitting( TRUE )`.
    Quit,
    /// `reallyDoStart`: a skirmish game with these slots.
    StartSkirmish(SkirmishSetup),
    /// The quit menu's return, restart and exit.
    ResumeGame,
    RestartGame,
    ExitGame,
    /// The surrender of a network game (`surrenderQuitMenu`): the local player self-destructs.
    Surrender,
    /// The options were accepted: the application applies them.
    OptionsChanged(Options),
    /// The host started a LAN game: the application hands it to the network.
    StartLan(crate::lan_menus::LanStartEvent),
    /// The disconnect screen's quit button (`TheDisconnectMenu->quitGame()`).
    DisconnectQuit,
    /// A kick button of the disconnect screen: the position in the menu's list of the other
    /// players (`TheDisconnectMenu->voteForPlayer`).
    DisconnectVote(usize),
    /// A campaign or a challenge general was chosen: play the current mission (the briefing, then
    /// the game).
    StartCampaign,
    /// The score screen's continue after a mission: the next one, or the same after a loss.
    ContinueCampaign,
    /// The score screen's OK: `setCampaign( "" )`.
    LeaveCampaign,
    /// An audio event of a menu (`TheAudio->addAudioEvent`).
    PlaySound(String),
    /// The save screen's save: the game is saved under this name (`TheGameState->saveGame`).
    SaveGame(String),
    /// The load screen's load: the saved game at this path (`TheGameState->loadGame`).
    LoadGame(std::path::PathBuf),
    /// The replay screen's load: the replay at this path (`TheRecorder->playbackFile`).
    PlayReplay(std::path::PathBuf),
}

/// What a callback asks of the shell.
#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    Push(String),
    Pop,
    PopImmediate,
    /// `TheShell->shutdownComplete( layout )`.
    ShutdownComplete(LayoutId),
    OpenOverlay(Overlay),
    CloseOverlay(Overlay),
    Event(ShellEvent),
    /// `gogoMessageBox`.
    MessageBox(Box<crate::message_box::MessageBoxSpec>),
    /// What a button of a message box does.
    Action(crate::message_box::BoxAction),
    /// The message box whose first window this is goes (`winDestroy` after its callback).
    CloseBox(WinId),
}

/// The screens that are not on the shell's stack but over what is there
/// (`TheShell->getOptionsLayout`, `winCreateLayout` of the map select, `ToggleQuitMenu`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Overlay {
    MapSelect,
    Options,
    Quit,
    /// `DisconnectScreen.wnd`, over a network game that has stalled.
    Disconnect,
    /// `PopupSaveLoad.wnd`, over the quit menu of a game.
    SaveLoad,
    /// A message box (`gogoMessageBox`); several may be up.
    MessageBox,
}

/// Which screen a layout is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    MainMenu,
    Skirmish,
    MapSelect,
    Options,
    Score,
    Quit,
    Credits,
    LanLobby,
    LanGame,
    Disconnect,
    Challenge,
    /// The mission briefing, `SinglePlayerLoadScreen.wnd`.
    Briefing,
    /// `SaveLoad.wnd` (from the main menu) and `PopupSaveLoad.wnd` (over a game).
    SaveLoad,
    SaveLoadPopup,
    /// `ReplayMenu.wnd`.
    Replay,
    Other,
}

impl Kind {
    /// The screen of a layout file (`Menus/MainMenu.wnd`, with either slash, any case).
    pub fn of_file(file: &str) -> Kind {
        let f = file.to_ascii_lowercase();
        let base = f.rsplit(['/', '\\']).next().unwrap_or("");
        match base {
            "mainmenu.wnd" => Kind::MainMenu,
            "skirmishgameoptionsmenu.wnd" => Kind::Skirmish,
            "skirmishmapselectmenu.wnd" => Kind::MapSelect,
            "optionsmenu.wnd" => Kind::Options,
            "scorescreen.wnd" => Kind::Score,
            "quitmenu.wnd" | "quitnosave.wnd" => Kind::Quit,
            "creditsmenu.wnd" => Kind::Credits,
            "disconnectscreen.wnd" => Kind::Disconnect,
            "lanlobbymenu.wnd" => Kind::LanLobby,
            "langameoptionsmenu.wnd" => Kind::LanGame,
            "challengemenu.wnd" => Kind::Challenge,
            "singleplayerloadscreen.wnd" => Kind::Briefing,
            "saveload.wnd" => Kind::SaveLoad,
            "popupsaveload.wnd" => Kind::SaveLoadPopup,
            "replaymenu.wnd" => Kind::Replay,
            _ => Kind::Other,
        }
    }
}

/// One row of the score screen (`ScoreScreen.cpp` reads these off each player's `ScoreKeeper`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScoreRow {
    pub name: String,
    pub units_built: i32,
    pub units_lost: i32,
    pub units_destroyed: i32,
    pub buildings_built: i32,
    pub buildings_lost: i32,
    pub buildings_destroyed: i32,
    pub resources: i32,
}

/// What the screens read of the game's data.
#[derive(Default)]
pub struct ShellData {
    pub text: MenuText,
    pub options: Options,
    pub user_dir: String,
    /// The maps, read when the skirmish screen first needs them.
    pub maps: Vec<MapInfo>,
    pub maps_loaded: bool,
    pub map_loader: Option<Box<dyn Fn(&MenuText) -> Vec<MapInfo>>>,
    /// The playable factions: template number and display text.
    pub factions: Vec<(i32, String)>,
    /// The multiplayer colours: tooltip name and `0xAARRGGBB`.
    pub colors: Vec<(String, u32)>,
    /// The starting money choices and the default's position.
    pub money: Vec<u32>,
    pub default_money: usize,
    /// The scores the score screen shows.
    pub score: Vec<ScoreRow>,
    /// Whether the quit menu is for a game that can be restarted (a skirmish) or a replay.
    pub quit_is_replay: bool,
    /// What reading a replay's header needs of the game's rules (`None` when not loaded).
    pub replay_rules: Option<zh_logic::gamelogic::game_logic::ReplayGameRules>,
    /// Whether the game under the quit menu can be saved (a skirmish with its setup).
    pub quit_can_save: bool,
    /// Whether the game under the quit menu is a network game, where the restart button is the
    /// surrender button.
    pub quit_is_network: bool,
    /// Whether the local player is still in the game (a dead player cannot surrender).
    pub quit_player_active: bool,
    /// What a new save is called until the player types a name (the map's name).
    pub game_label: String,
    /// The LAN lobby of this machine, once the lobby screen has opened it.
    pub lan: Option<crate::lan_menus::LanSide>,
    /// How the lobby is made (it needs the game's rules and the maps).
    pub lan_factory: Option<crate::lan_menus::LanFactory>,
    /// How the LAN sockets are opened (`None`: the real network).
    pub lan_net: Option<crate::lan_net::LanNet>,
    /// The name the player has in the lobby.
    pub lan_name: String,
    /// Why the last LAN game could not start.
    pub lan_error: Option<String>,
    /// `TheCampaignManager`.
    pub campaign: crate::campaign::CampaignManager,
    /// The twelve generals of the challenge.
    pub generals: Vec<crate::campaign_menus::GeneralInfo>,
    /// What the briefing screen shows.
    pub briefing: Option<crate::campaign_menus::Briefing>,
    /// What the score screen shows of the campaign, when the game was a campaign mission.
    pub score_campaign: Option<crate::campaign_menus::ScoreCampaign>,
    /// The message boxes that are up.
    pub boxes: crate::message_box::MessageBoxState,
    /// The windows that draw a map's picture (`W3DDrawMapPreview`).
    pub previews: BTreeMap<WinId, crate::map_preview::PreviewView>,
}

impl ShellData {
    fn ensure_maps(&mut self) {
        if !self.maps_loaded {
            self.maps_loaded = true;
            if let Some(load) = &self.map_loader {
                self.maps = load(&self.text);
            }
        }
    }

    /// Every map the archives have.
    pub fn all_maps(&mut self) -> Vec<MapInfo> {
        self.ensure_maps();
        self.maps.clone()
    }

    /// The multiplayer maps, for the skirmish screens.
    pub fn skirmish_maps(&mut self) -> Vec<MapInfo> {
        self.ensure_maps();
        self.maps
            .iter()
            .filter(|m| m.is_multiplayer)
            .cloned()
            .collect()
    }
}

// ---------------------------------------------------------------------------------------------
// The host: what a callback can reach.
// ---------------------------------------------------------------------------------------------

/// The state of every screen, kept between callbacks (the `static`s of each menu file).
#[derive(Default)]
pub struct Menus {
    pub main: MainMenu,
    pub skirmish: SkirmishMenu,
    pub map_select: MapSelectMenu,
    pub options: OptionsMenu,
    pub quit: QuitMenu,
    pub lan: crate::lan_menus::LanMenus,
    pub challenge: crate::campaign_menus::ChallengeMenu,
    pub save_load: crate::save_menus::SaveLoadMenu,
    pub replay: crate::replay_menu::ReplayMenu,
    /// How many of the disconnect screen's log lines are in its list.
    pub disconnect_logged: usize,
    /// Layouts that are shutting down and wait for their transitions: the layout, and whether the
    /// shell shuts them down once the transition handler is finished.
    pub shutting_down: BTreeMap<LayoutId, ()>,
}

/// The `GuiHost` of the shell: routes the named callbacks of the windows to the screens.
pub struct Host<'a> {
    pub menus: &'a mut Menus,
    pub names: &'a mut NameKeyGenerator,
    pub transitions: &'a mut TransitionsHandler,
    pub cmds: &'a mut Vec<Cmd>,
    pub data: &'a mut ShellData,
    pub time_ms: u32,
    /// The fonts and the text measuring the lists and entries size their rows by.
    pub text: Option<&'a mut crate::text_ui::TextUi>,
}

impl GuiHost for Host<'_> {
    fn system(&mut self, mgr: &mut WindowManager, win: WinId, msg: &mut Msg) -> Handled {
        let name = mgr.window(win).callbacks.system.clone().unwrap_or_default();
        match name.as_str() {
            "MainMenuSystem" => main_system(self, mgr, win, msg),
            "SkirmishGameOptionsMenuSystem" => skirmish_system(self, mgr, win, msg),
            "SkirmishMapSelectMenuSystem" => map_select_system(self, mgr, win, msg),
            "OptionsMenuSystem" => options_system(self, mgr, win, msg),
            "ScoreScreenSystem" => score_system(self, mgr, win, msg),
            "QuitMenuSystem" => quit_system(self, mgr, win, msg),
            "DisconnectControlSystem" => disconnect_system(self, mgr, win, msg),
            "LanLobbyMenuSystem" => crate::lan_menus::lobby_system(self, mgr, win, msg),
            "LanGameOptionsMenuSystem" => crate::lan_menus::game_system(self, mgr, win, msg),
            "ChallengeMenuSystem" => crate::campaign_menus::challenge_system(self, mgr, win, msg),
            "SaveLoadMenuSystem" => crate::save_menus::system(self, mgr, win, msg),
            "ReplayMenuSystem" => crate::replay_menu::system(self, mgr, win, msg),
            "MessageBoxSystem" | "QuitMessageBoxSystem" => {
                crate::message_box::system(self, mgr, win, msg)
            }
            _ => Handled::Ignored,
        }
    }

    fn time_ms(&mut self) -> u32 {
        self.time_ms
    }

    fn text_width(&mut self, win: &zh_client_core::window::GameWindow, text: &str) -> i32 {
        self.text.as_deref_mut().map_or(0, |t| t.text_width(win, text))
    }

    fn font_height(&mut self, font: &zh_client_core::window::FontSpec) -> i32 {
        match self.text.as_deref_mut() {
            Some(t) => zh_client_core::gadget::GuiHost::font_height(t, font),
            None => font.size,
        }
    }

    fn default_font(&mut self) -> zh_client_core::window::FontSpec {
        match self.text.as_deref_mut() {
            Some(t) => crate::text_ui::TextUi::default_font(t),
            None => zh_client_core::window::FontSpec {
                name: "Arial".to_owned(),
                size: 12,
                bold: 0,
            },
        }
    }

    fn text_height(&mut self, text: &str, word_wrap: i32) -> i32 {
        self.text
            .as_deref_mut()
            .map_or(0, |t| zh_client_core::gadget::GuiHost::text_height(t, text, word_wrap))
    }
}

impl Host<'_> {
    /// `TheWindowManager->winGetWindowFromId( nullptr, nameToKey( name ) )`.
    pub fn find(&mut self, mgr: &WindowManager, name: &str) -> Option<WinId> {
        let key = self.names.name_to_key(name).0;
        mgr.win_get_window_from_id(None, key)
    }

    pub(crate) fn hide(&mut self, mgr: &mut WindowManager, name: &str, hide: bool) {
        if let Some(w) = self.find(mgr, name) {
            mgr.win_hide(w, hide);
        }
    }

    pub(crate) fn set_group(&mut self, mgr: &mut WindowManager, group: &str) {
        let names = &mut *self.names;
        self.transitions
            .set_group(mgr, group, false, &mut |n| names.name_to_key(n).0);
    }

    pub(crate) fn reverse_group(&mut self, mgr: &mut WindowManager, group: &str) {
        let names = &mut *self.names;
        self.transitions
            .reverse(mgr, group, &mut |n| names.name_to_key(n).0);
    }

    pub(crate) fn remove_group(&mut self, mgr: &mut WindowManager, group: &str) {
        self.transitions.remove(mgr, group, false);
    }

    pub(crate) fn set_text(&mut self, mgr: &mut WindowManager, w: WinId, text: &str) {
        mgr.gadget_set_text(self, w, text);
    }

    pub(crate) fn set_text_of(&mut self, mgr: &mut WindowManager, name: &str, text: &str) {
        if let Some(w) = self.find(mgr, name) {
            self.set_text(mgr, w, text);
        }
    }

    /// `GadgetComboBoxAddEntry` and `GadgetComboBoxSetItemData` of the new row.
    pub(crate) fn combo_add(
        &mut self,
        mgr: &mut WindowManager,
        w: WinId,
        text: &str,
        color: u32,
        data: isize,
    ) {
        let row = mgr.combo_box_add_entry(self, w, text, color);
        let mut m = Msg::new(GCM_SET_ITEM_DATA, row as isize, 0);
        m.ret = data;
        mgr.send_system_msg(self, Some(w), &mut m);
    }

    /// `GadgetComboBoxGetSelectedPos`.
    pub(crate) fn combo_selected(&mut self, mgr: &mut WindowManager, w: WinId) -> i32 {
        let mut m = Msg::new(GCM_GET_SELECTION, 0, 0);
        mgr.send_system_msg(self, Some(w), &mut m);
        m.d2 as i32
    }

    /// `GadgetComboBoxGetItemData`.
    pub(crate) fn combo_data(&mut self, mgr: &mut WindowManager, w: WinId, row: i32) -> isize {
        let mut m = Msg::new(GCM_GET_ITEM_DATA, row as isize, 0);
        mgr.send_system_msg(self, Some(w), &mut m);
        m.ret
    }

    /// `GadgetComboBoxSetSelectedPos`.
    pub(crate) fn combo_select(&mut self, mgr: &mut WindowManager, w: WinId, row: i32) {
        mgr.send_system_msg(
            self,
            Some(w),
            &mut Msg::new(GCM_SET_SELECTION, row as isize, 0),
        );
    }

    pub(crate) fn slider_set(&mut self, mgr: &mut WindowManager, w: WinId, pos: i32) {
        mgr.send_system_msg(
            self,
            Some(w),
            &mut Msg::new(GSM_SET_SLIDER, pos as isize, 0),
        );
    }

    pub(crate) fn push(&mut self, file: &str) {
        self.cmds.push(Cmd::Push(file.to_owned()));
    }
}

/// The part of a window's name after the layout's: `MainMenu.wnd:ButtonExit` is `ButtonExit`.
pub(crate) fn short(mgr: &WindowManager, w: WinId) -> String {
    let n = &mgr.window(w).name;
    n.rsplit(':').next().unwrap_or(n).to_owned()
}

// ---------------------------------------------------------------------------------------------
// The main menu.
// ---------------------------------------------------------------------------------------------

/// `DROPDOWN_*`: the panels of the right hand side, by the window that holds each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropDown {
    Single,
    Multiplayer,
    Main,
    LoadReplay,
    Difficulty,
}

impl DropDown {
    const ALL: [DropDown; 5] = [
        DropDown::Single,
        DropDown::Multiplayer,
        DropDown::Main,
        DropDown::LoadReplay,
        DropDown::Difficulty,
    ];

    fn window(self) -> &'static str {
        match self {
            DropDown::Single => "MainMenu.wnd:MapBorder",
            DropDown::Multiplayer => "MainMenu.wnd:MapBorder1",
            DropDown::Main => "MainMenu.wnd:MapBorder2",
            DropDown::LoadReplay => "MainMenu.wnd:MapBorder3",
            DropDown::Difficulty => "MainMenu.wnd:MapBorder4",
        }
    }
}

/// A faction button of the single player panel and the transition groups and window it moves.
#[derive(Debug, PartialEq, Eq)]
pub struct Side {
    pub button: &'static str,
    pub campaign: &'static str,
    pub window: &'static str,
    pub faction_group: &'static str,
    pub back_group: &'static str,
    pub difficulty_group: &'static str,
}

pub const SIDES: [Side; 4] = [
    Side {
        button: "ButtonUSA",
        campaign: "USA",
        window: "MainMenu.wnd:WinFactionUS",
        faction_group: "MainMenuFactionUS",
        back_group: "MainMenuSinglePlayerMenuBackUS",
        difficulty_group: "MainMenuDifficultyMenuUS",
    },
    Side {
        button: "ButtonGLA",
        campaign: "GLA",
        window: "MainMenu.wnd:WinFactionGLA",
        faction_group: "MainMenuFactionGLA",
        back_group: "MainMenuSinglePlayerMenuBackGLA",
        difficulty_group: "MainMenuDifficultyMenuGLA",
    },
    Side {
        button: "ButtonChina",
        campaign: "China",
        window: "MainMenu.wnd:WinFactionChina",
        faction_group: "MainMenuFactionChina",
        back_group: "MainMenuSinglePlayerMenuBackChina",
        difficulty_group: "MainMenuDifficultyMenuChina",
    },
    // The Generals Challenge: no campaign until a general is chosen.
    Side {
        button: "ButtonChallenge",
        campaign: "",
        window: "MainMenu.wnd:WinFactionTraining",
        faction_group: "MainMenuFactionTraining",
        back_group: "MainMenuSinglePlayerMenuBackTraining",
        difficulty_group: "MainMenuDifficultyMenuTraining",
    },
];

/// The statics of `MainMenu.cpp`.
#[derive(Default)]
pub struct MainMenu {
    pub button_pushed: bool,
    pub dont_allow_transitions: bool,
    pub campaign_selected: bool,
    /// `launchChallengeMenu`: the difficulty panel leads to the challenge's general screen.
    pub launch_challenge: bool,
    /// The faction panel the difficulty panel replaced (`showSide`), by its transition names.
    pub side: Option<&'static Side>,
    pub just_entered: bool,
    pub initial_gadget_delay: i32,
    pub is_shutting_down: bool,
    /// The panel shown (the reference's transitions slide the others out).
    pub shown: Option<DropDown>,
    /// The panel is to be made the only one shown when the transitions are done.
    pub settle: bool,
    pub layout: Option<LayoutId>,
}

/// Hides every panel but `which`: what the reference's reverse transitions end in.
fn show_drop_down(h: &mut Host, mgr: &mut WindowManager, which: DropDown) {
    apply_drop_down(h, mgr, which);
    h.menus.main.shown = Some(which);
    h.menus.main.settle = true;
}

fn show_descendants(mgr: &mut WindowManager, w: WinId) {
    let children = mgr.window(w).children.clone();
    for c in children {
        mgr.win_hide(c, false);
        show_descendants(mgr, c);
    }
}

fn apply_drop_down(h: &mut Host, mgr: &mut WindowManager, which: DropDown) {
    for d in DropDown::ALL {
        h.hide(mgr, d.window(), d != which);
    }
}

/// `MainMenuInit`.
pub fn main_init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    h.menus.main = MainMenu {
        layout: Some(layout),
        ..MainMenu::default()
    };
    show_drop_down(h, mgr, DropDown::Main);
    // `initialHide`: the faction logos and the grow marker start hidden.
    for n in [
        "WinFactionGLA",
        "WinFactionChina",
        "WinFactionUS",
        "WinGrowMarker",
        "WinFactionTraining",
        "WinFactionTrainingSmall",
        "WinFactionTrainingMedium",
        "WinFactionSkirmish",
        "WinFactionSkirmishSmall",
        "WinFactionSkirmishMedium",
        "WinFactionUSSmall",
        "WinFactionUSMedium",
        "WinFactionGLASmall",
        "WinFactionGLAMedium",
        "WinFactionChinaSmall",
        "WinFactionChinaMedium",
    ] {
        h.hide(mgr, &format!("MainMenu.wnd:{n}"), true);
    }
    // `showSelectiveButtons( SHOW_NONE )`.
    for n in [
        "ButtonUSARecentSave",
        "ButtonUSALoadGame",
        "ButtonGLARecentSave",
        "ButtonGLALoadGame",
        "ButtonChinaRecentSave",
        "ButtonChinaLoadGame",
    ] {
        h.hide(mgr, &format!("MainMenu.wnd:{n}"), true);
    }
    mgr.layout_hide(layout, false);
    h.menus.main.just_entered = true;
    h.menus.main.initial_gadget_delay = 2;
    h.hide(mgr, "MainMenu.wnd:MainMenuRuler", false);
    mgr.layout_bring_forward(layout);
    if let Some(p) = h.find(mgr, "MainMenu.wnd:MainMenuParent") {
        mgr.win_set_focus_msg(h, Some(p));
    }
}

/// `MainMenuShutdown`.
pub fn main_shutdown(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId, immediate: bool) {
    h.menus.main.is_shutting_down = true;
    if immediate {
        main_shutdown_complete(h, mgr, layout);
    }
    // Otherwise the update below completes it once the transitions are done
    // (`TheShell->reverseAnimatewindow()`).
}

fn main_shutdown_complete(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    h.menus.main.is_shutting_down = false;
    mgr.layout_hide(layout, true);
    h.cmds.push(Cmd::ShutdownComplete(layout));
}

/// `MainMenuUpdate`.
pub fn main_update(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    if h.menus.main.just_entered {
        if h.menus.main.initial_gadget_delay == 1 {
            h.set_group(mgr, "MainMenuDefaultMenuLogoFade");
            if let Some(p) = h.find(mgr, "MainMenu.wnd:MainMenuParent") {
                mgr.win_set_focus_msg(h, Some(p));
            }
            h.menus.main.initial_gadget_delay = 2;
            h.menus.main.just_entered = false;
        } else {
            h.menus.main.initial_gadget_delay -= 1;
        }
    }
    if h.menus.main.dont_allow_transitions && h.transitions.is_finished() {
        h.menus.main.dont_allow_transitions = false;
    }
    // Where the transitions of the reference end: the chosen panel shown, the others hidden. The
    // flash styles of the groups hide a panel they run backwards over, and the styles that are not
    // ported move nothing, so the end state is made here once the transitions are done.
    if h.menus.main.settle && h.transitions.is_finished() {
        h.menus.main.settle = false;
        if let Some(d) = h.menus.main.shown {
            apply_drop_down(h, mgr, d);
            // The button flash style that shows each button of a panel is not ported either.
            if let Some(panel) = h.find(mgr, d.window()) {
                show_descendants(mgr, panel);
            }
        }
    }
    if h.menus.main.is_shutting_down && h.transitions.is_finished() {
        main_shutdown_complete(h, mgr, layout);
    }
}

/// `MainMenuSystem`.
pub fn main_system(h: &mut Host, mgr: &mut WindowManager, _win: WinId, msg: &mut Msg) -> Handled {
    match msg.msg {
        GWM_INPUT_FOCUS => {
            // `if( mData1 == TRUE ) *(Bool *)mData2 = TRUE;`
            if msg.d1 != 0 {
                msg.d2 = 1;
            }
            Handled::Handled
        }
        GBM_SELECTED => {
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            let id = short(mgr, from);
            main_button(h, mgr, &id);
            Handled::Handled
        }
        _ => Handled::Ignored,
    }
}

fn main_button(h: &mut Host, mgr: &mut WindowManager, id: &str) {
    if h.menus.main.button_pushed {
        return;
    }
    let blocked = h.menus.main.dont_allow_transitions;
    match id {
        "ButtonSinglePlayer" => {
            if blocked {
                return;
            }
            h.menus.main.dont_allow_transitions = true;
            h.menus.main.button_pushed = false;
            show_drop_down(h, mgr, DropDown::Single);
            h.remove_group(mgr, "MainMenuDefaultMenu");
            h.reverse_group(mgr, "MainMenuDefaultMenuBack");
            h.set_group(mgr, "MainMenuSinglePlayerMenu");
        }
        "ButtonSingleBack" => {
            if h.menus.main.campaign_selected || blocked {
                return;
            }
            h.menus.main.button_pushed = false;
            show_drop_down(h, mgr, DropDown::Main);
            h.remove_group(mgr, "MainMenuSinglePlayerMenu");
            h.reverse_group(mgr, "MainMenuSinglePlayerMenuBack");
            h.set_group(mgr, "MainMenuDefaultMenu");
            h.menus.main.dont_allow_transitions = true;
        }
        "ButtonMultiplayer" => {
            if blocked {
                return;
            }
            h.menus.main.dont_allow_transitions = true;
            h.menus.main.button_pushed = false;
            show_drop_down(h, mgr, DropDown::Multiplayer);
            h.remove_group(mgr, "MainMenuDefaultMenu");
            h.reverse_group(mgr, "MainMenuDefaultMenuBack");
            h.set_group(mgr, "MainMenuMultiPlayerMenu");
        }
        "ButtonMultiBack" => {
            if blocked {
                return;
            }
            h.menus.main.dont_allow_transitions = true;
            h.menus.main.button_pushed = false;
            show_drop_down(h, mgr, DropDown::Main);
            h.remove_group(mgr, "MainMenuMultiPlayerMenu");
            h.reverse_group(mgr, "MainMenuMultiPlayerMenuReverse");
            h.set_group(mgr, "MainMenuDefaultMenu");
        }
        "ButtonLoadReplay" => {
            if blocked {
                return;
            }
            h.menus.main.dont_allow_transitions = true;
            h.menus.main.button_pushed = false;
            show_drop_down(h, mgr, DropDown::LoadReplay);
            h.remove_group(mgr, "MainMenuDefaultMenu");
            h.reverse_group(mgr, "MainMenuDefaultMenuBack");
            h.set_group(mgr, "MainMenuLoadReplayMenu");
        }
        "ButtonLoadReplayBack" => {
            if blocked {
                return;
            }
            h.menus.main.dont_allow_transitions = true;
            h.menus.main.button_pushed = false;
            show_drop_down(h, mgr, DropDown::Main);
            h.remove_group(mgr, "MainMenuLoadReplayMenu");
            h.reverse_group(mgr, "MainMenuLoadReplayMenuBack");
            h.set_group(mgr, "MainMenuDefaultMenu");
        }
        "ButtonCredits" => {
            if blocked {
                return;
            }
            h.menus.main.dont_allow_transitions = true;
            h.menus.main.button_pushed = true;
            h.push("Menus/CreditsMenu.wnd");
            show_drop_down(h, mgr, DropDown::Main);
            h.reverse_group(mgr, "MainMenuDefaultMenu");
        }
        "ButtonSkirmish" => {
            if h.menus.main.campaign_selected || blocked {
                return;
            }
            h.menus.main.button_pushed = true;
            h.menus.main.campaign_selected = true;
            show_drop_down(h, mgr, DropDown::Single);
            h.remove_group(mgr, "MainMenuFactionSkirmish");
            h.reverse_group(mgr, "MainMenuSinglePlayerMenuBackSkirmish");
            h.push("Menus/SkirmishGameOptionsMenu.wnd");
        }
        "ButtonNetwork" => {
            if blocked {
                return;
            }
            h.menus.main.dont_allow_transitions = true;
            h.menus.main.button_pushed = true;
            show_drop_down(h, mgr, DropDown::Multiplayer);
            h.reverse_group(mgr, "MainMenuMultiPlayerMenuTransitionToNext");
            h.push("Menus/LanLobbyMenu.wnd");
        }
        "ButtonOptions" => {
            if blocked {
                return;
            }
            h.menus.main.dont_allow_transitions = true;
            h.cmds.push(Cmd::OpenOverlay(Overlay::Options));
        }
        "ButtonExit" => {
            // The windowed game quits without asking (`TheGlobalData->m_windowed`).
            h.menus.main.button_pushed = true;
            h.cmds.push(Cmd::Pop);
            h.cmds.push(Cmd::Event(ShellEvent::Quit));
        }
        // A campaign (or the challenge) of the single player panel: the faction's picture goes
        // and the difficulty panel comes.
        _ if SIDES.iter().any(|s| s.button == id) => {
            if h.menus.main.campaign_selected || blocked {
                return;
            }
            let Some(side) = SIDES.iter().find(|s| s.button == id) else {
                return;
            };
            h.menus.main.launch_challenge = id == "ButtonChallenge";
            if !h.menus.main.launch_challenge {
                h.data.campaign.set_campaign(side.campaign);
            }
            h.menus.main.side = Some(side);
            h.menus.main.campaign_selected = true;
            show_drop_down(h, mgr, DropDown::Difficulty);
            h.set_group(mgr, side.faction_group);
            h.remove_group(mgr, side.faction_group);
            h.hide(mgr, side.window, true);
            h.reverse_group(mgr, side.back_group);
            h.set_group(mgr, side.difficulty_group);
        }
        // `prepareCampaignGame`: the difficulty is kept and the mission (or the general
        // screen of the challenge) comes next.
        "ButtonEasy" | "ButtonMedium" | "ButtonHard" => {
            if blocked || !h.menus.main.campaign_selected {
                return;
            }
            h.data.campaign.difficulty = match id {
                "ButtonEasy" => crate::campaign::Difficulty::Easy,
                "ButtonHard" => crate::campaign::Difficulty::Hard,
                _ => crate::campaign::Difficulty::Normal,
            };
            h.menus.main.dont_allow_transitions = true;
            h.menus.main.button_pushed = false;
            if h.menus.main.launch_challenge {
                h.push("Menus/ChallengeMenu.wnd");
            } else {
                h.cmds.push(Cmd::Event(ShellEvent::StartCampaign));
            }
        }
        "ButtonDiffBack" => {
            if blocked || !h.menus.main.campaign_selected {
                return;
            }
            h.data.campaign.set_campaign("");
            h.menus.main.campaign_selected = false;
            h.menus.main.launch_challenge = false;
            show_drop_down(h, mgr, DropDown::Single);
            if let Some(side) = h.menus.main.side.take() {
                h.remove_group(mgr, side.difficulty_group);
                h.hide(mgr, side.window, false);
            }
            h.set_group(mgr, "MainMenuSinglePlayerMenu");
        }
        "ButtonLoadGame" | "ButtonReplay" => {
            if blocked {
                return;
            }
            h.menus.main.dont_allow_transitions = true;
            h.menus.main.button_pushed = true;
            show_drop_down(h, mgr, DropDown::LoadReplay);
            h.reverse_group(mgr, "MainMenuLoadReplayMenuBackTransition");
            h.push(if id == "ButtonLoadGame" {
                "Menus/SaveLoad.wnd"
            } else {
                "Menus/ReplayMenu.wnd"
            });
        }
        // The other buttons (online) lead to screens the port does not have.
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------
// The skirmish game options.
// ---------------------------------------------------------------------------------------------

/// The statics of `SkirmishGameOptionsMenu.cpp` that matter here: the game info and the choices.
pub struct SkirmishMenu {
    pub slots: SlotList,
    pub map: String,
    pub map_players: Option<i32>,
    pub starting_cash: u32,
    pub limit_superweapons: bool,
    pub seed: i32,
    /// `EnableSlotListUpdates`: the combos are being filled, so their messages are not choices.
    pub updating: bool,
    pub is_shutting_down: bool,
    pub just_entered: bool,
    pub initial_gadget_delay: i32,
    pub button_pushed: bool,
    /// Why the last Start was refused.
    pub error: Option<StartError>,
    pub layout: Option<LayoutId>,
}

impl Default for SkirmishMenu {
    fn default() -> Self {
        Self {
            slots: SlotList::new(8, 0),
            map: String::new(),
            map_players: None,
            starting_cash: 10_000,
            limit_superweapons: false,
            seed: 1,
            updating: false,
            is_shutting_down: false,
            just_entered: false,
            initial_gadget_delay: 0,
            button_pushed: false,
            error: None,
            layout: None,
        }
    }
}

const SKIRMISH: &str = "SkirmishGameOptionsMenu.wnd";

fn skirmish_win(h: &mut Host, mgr: &WindowManager, what: &str, i: usize) -> Option<WinId> {
    h.find(mgr, &format!("{SKIRMISH}:{what}{i}"))
}

/// The team choices: no team, and teams 0 to 3 (`PopulateTeamComboBox`).
const TEAM_ROWS: i32 = 5;

const PLAYER_KINDS: [SlotKind; 5] = [
    SlotKind::Open,
    SlotKind::Closed,
    SlotKind::Ai(AiLevel::Easy),
    SlotKind::Ai(AiLevel::Medium),
    SlotKind::Ai(AiLevel::Hard),
];

/// `InitSkirmishGameGadgets`: fills the combo boxes.
fn skirmish_fill(h: &mut Host, mgr: &mut WindowManager) {
    let t = h.data.text.clone();
    let white = 0xFFFF_FFFFu32;
    for i in 0..8usize {
        if i != 0 {
            if let Some(w) = skirmish_win(h, mgr, "ComboBoxPlayer", i) {
                mgr.combo_box_reset(h, w);
                let labels = [
                    "GUI:Open",
                    "GUI:Closed",
                    "GUI:EasyAI",
                    "GUI:MediumAI",
                    "GUI:HardAI",
                ];
                for (k, label) in PLAYER_KINDS.iter().zip(labels) {
                    h.combo_add(mgr, w, &t.text(label), white, k.state() as isize);
                }
            }
        }
        if let Some(w) = skirmish_win(h, mgr, "ComboBoxColor", i) {
            mgr.combo_box_reset(h, w);
            h.combo_add(mgr, w, &t.text("GUI:???"), white, -1);
            let colors = h.data.colors.clone();
            for (c, (name, argb)) in colors.iter().enumerate() {
                h.combo_add(mgr, w, name, *argb, c as isize);
            }
        }
        if let Some(w) = skirmish_win(h, mgr, "ComboBoxPlayerTemplate", i) {
            mgr.combo_box_reset(h, w);
            h.combo_add(mgr, w, &t.text("GUI:Random"), white, -1);
            let factions = h.data.factions.clone();
            for (n, name) in factions {
                h.combo_add(mgr, w, &name, white, n as isize);
            }
        }
        if let Some(w) = skirmish_win(h, mgr, "ComboBoxTeam", i) {
            mgr.combo_box_reset(h, w);
            h.combo_add(mgr, w, &t.text("Team:0"), white, -1);
            for team in 0..TEAM_ROWS - 1 {
                h.combo_add(
                    mgr,
                    w,
                    &t.text(&format!("Team:{}", team + 1)),
                    white,
                    team as isize,
                );
            }
        }
    }
    if let Some(w) = h.find(mgr, &format!("{SKIRMISH}:ComboBoxStartingCash")) {
        mgr.combo_box_reset(h, w);
        let money = h.data.money.clone();
        for m in money {
            h.combo_add(mgr, w, &format!("${m}"), white, m as isize);
        }
    }
}

/// `skirmishUpdateSlotList`: the combo boxes show the slots.
fn skirmish_sync(h: &mut Host, mgr: &mut WindowManager) {
    h.menus.skirmish.updating = true;
    let slots = h.menus.skirmish.slots.clone();
    let factions: Vec<i32> = h.data.factions.iter().map(|f| f.0).collect();
    for (i, row) in slots.rows.iter().enumerate() {
        let playing = row.kind.is_playing();
        if i != 0 {
            if let Some(w) = skirmish_win(h, mgr, "ComboBoxPlayer", i) {
                let at = PLAYER_KINDS
                    .iter()
                    .position(|k| *k == row.kind)
                    .unwrap_or(0);
                h.combo_select(mgr, w, at as i32);
            }
        }
        let faction_row = factions
            .iter()
            .position(|&n| n == row.template)
            .map_or(0, |p| p as i32 + 1);
        for (what, at) in [
            ("ComboBoxColor", row.color + 1),
            ("ComboBoxPlayerTemplate", faction_row),
            ("ComboBoxTeam", row.team + 1),
        ] {
            if let Some(w) = skirmish_win(h, mgr, what, i) {
                mgr.win_hide(w, !playing && i != 0);
                h.combo_select(mgr, w, at);
            }
        }
    }
    h.menus.skirmish.updating = false;
}

/// `updateSkirmishGameOptions`: the map's name, the start spot buttons, the cash and the
/// superweapon limit.
fn skirmish_show_map(h: &mut Host, mgr: &mut WindowManager) {
    let name = h
        .data
        .maps
        .iter()
        .find(|m| m.name == h.menus.skirmish.map)
        .map(|m| m.display_name.clone())
        .unwrap_or_else(|| h.menus.skirmish.map.clone());
    h.set_text_of(mgr, &format!("{SKIRMISH}:TextEntryMapDisplay"), &name);
    let info = h
        .data
        .maps
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(&h.menus.skirmish.map))
        .cloned();
    crate::map_preview::position_start_spots(h, mgr, SKIRMISH, info.as_ref());
    if let Some(w) = h.find(mgr, &format!("{SKIRMISH}:ComboBoxStartingCash")) {
        let cash = h.menus.skirmish.starting_cash;
        let at = h.data.money.iter().position(|&m| m == cash).unwrap_or(0);
        h.menus.skirmish.updating = true;
        h.combo_select(mgr, w, at as i32);
        h.menus.skirmish.updating = false;
    }
    if let Some(w) = h.find(mgr, &format!("{SKIRMISH}:CheckboxLimitSuperweapons")) {
        let on = h.menus.skirmish.limit_superweapons;
        h.menus.skirmish.updating = true;
        mgr.check_box_set_checked(h, w, on);
        h.menus.skirmish.updating = false;
    }
}

/// Picks a map by name: the game's map and its start spot count.
pub fn skirmish_set_map(h: &mut Host, mgr: &mut WindowManager, name: &str) {
    let maps = h.data.skirmish_maps();
    let found = maps.iter().find(|m| m.name.eq_ignore_ascii_case(name));
    h.menus.skirmish.map = found.map_or_else(|| name.to_owned(), |m| m.name.clone());
    h.menus.skirmish.map_players = found.map(|m| m.num_players);
    skirmish_show_map(h, mgr);
}

/// `SkirmishGameOptionsMenuInit`.
pub fn skirmish_init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    let colors = h.data.colors.len() as i32;
    let default_money = h
        .data
        .money
        .get(h.data.default_money)
        .copied()
        .unwrap_or(10_000);
    let maps = h.data.skirmish_maps();
    let seed = h.menus.skirmish.seed.wrapping_add(1);
    h.menus.skirmish = SkirmishMenu {
        slots: SlotList::new(colors.max(1), h.data.factions.first().map_or(0, |f| f.0)),
        starting_cash: default_money,
        seed,
        layout: Some(layout),
        ..SkirmishMenu::default()
    };
    h.menus.skirmish.updating = true;
    skirmish_fill(h, mgr);
    h.menus.skirmish.updating = false;
    let preferred = maps
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case("Tournament Desert"))
        .or_else(|| maps.first())
        .map(|m| m.name.clone())
        .unwrap_or_default();
    skirmish_set_map(h, mgr, &preferred);
    let player = h.data.text.text("GUI:Player");
    h.set_text_of(mgr, &format!("{SKIRMISH}:TextEntryPlayerName"), &player);
    skirmish_sync(h, mgr);
    mgr.layout_hide(layout, false);
    if let Some(p) = h.find(mgr, &format!("{SKIRMISH}:SkirmishGameOptionsMenuParent")) {
        mgr.win_set_focus_msg(h, Some(p));
    }
    h.hide(mgr, &format!("{SKIRMISH}:SubParent"), false);
    h.menus.skirmish.just_entered = true;
    h.menus.skirmish.initial_gadget_delay = 2;
}

/// `SkirmishGameOptionsMenuShutdown`.
pub fn skirmish_shutdown(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId, immediate: bool) {
    h.menus.skirmish.is_shutting_down = true;
    if immediate {
        skirmish_shutdown_complete(h, mgr, layout);
        return;
    }
    h.reverse_group(mgr, "SkirmishGameOptionsMenuFade");
}

fn skirmish_shutdown_complete(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    h.menus.skirmish.is_shutting_down = false;
    mgr.layout_hide(layout, true);
    h.cmds.push(Cmd::ShutdownComplete(layout));
}

/// `SkirmishGameOptionsMenuUpdate`.
pub fn skirmish_update(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    if h.menus.skirmish.just_entered {
        if h.menus.skirmish.initial_gadget_delay == 1 {
            h.set_group(mgr, "SkirmishGameOptionsMenuFade");
            h.menus.skirmish.initial_gadget_delay = 2;
            h.menus.skirmish.just_entered = false;
        } else {
            h.menus.skirmish.initial_gadget_delay -= 1;
        }
    }
    if h.menus.skirmish.is_shutting_down && h.transitions.is_finished() {
        skirmish_shutdown_complete(h, mgr, layout);
    }
}

/// `startPressed`.
fn skirmish_start(h: &mut Host) {
    let s = &mut h.menus.skirmish;
    match s
        .slots
        .to_setup(&s.map, s.map_players, s.seed, s.starting_cash)
    {
        Ok(setup) => {
            s.error = None;
            h.cmds.push(Cmd::Event(ShellEvent::StartSkirmish(setup)));
        }
        Err(e) => {
            s.error = Some(e);
            s.button_pushed = false;
        }
    }
}

/// The index at the end of a window's name (`ComboBoxColor3` is 3).
pub(crate) fn index_of(name: &str) -> Option<usize> {
    let digits: String = name
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    digits.parse().ok()
}

/// `SkirmishGameOptionsMenuSystem`.
pub fn skirmish_system(
    h: &mut Host,
    mgr: &mut WindowManager,
    _win: WinId,
    msg: &mut Msg,
) -> Handled {
    match msg.msg {
        GWM_INPUT_FOCUS => {
            if msg.d1 != 0 {
                msg.d2 = 1;
            }
            Handled::Handled
        }
        GCM_SELECTED => {
            if h.menus.skirmish.updating {
                return Handled::Handled;
            }
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            let name = short(mgr, from);
            let row = h.combo_selected(mgr, from);
            if row < 0 {
                return Handled::Handled;
            }
            let data = h.combo_data(mgr, from, row) as i32;
            let i = index_of(&name).unwrap_or(0);
            let s = &mut h.menus.skirmish;
            if name.starts_with("ComboBoxPlayerTemplate") {
                s.slots.set_template(i, data);
            } else if name.starts_with("ComboBoxPlayer") {
                if let Some(k) = SlotKind::from_state(data) {
                    s.slots.set_kind(i, k);
                }
            } else if name.starts_with("ComboBoxColor") {
                s.slots.set_color(i, data);
            } else if name.starts_with("ComboBoxTeam") {
                s.slots.set_team(i, data);
            } else if name == "ComboBoxStartingCash" {
                s.starting_cash = data as u32;
            }
            // A refused choice shows the slot as it was.
            skirmish_sync(h, mgr);
            Handled::Handled
        }
        GBM_SELECTED => {
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            let name = short(mgr, from);
            match name.as_str() {
                "ButtonStart" => {
                    if !h.menus.skirmish.button_pushed {
                        h.menus.skirmish.button_pushed = true;
                        skirmish_start(h);
                    }
                }
                "ButtonBack" => {
                    h.menus.skirmish.button_pushed = true;
                    h.cmds.push(Cmd::Pop);
                }
                "ButtonSelectMap" => h.cmds.push(Cmd::OpenOverlay(Overlay::MapSelect)),
                "CheckboxLimitSuperweapons" => {
                    if !h.menus.skirmish.updating {
                        h.menus.skirmish.limit_superweapons = mgr.check_box_is_checked(from);
                    }
                }
                n if n.starts_with("ButtonMapStartPosition") => {
                    // A click on a start spot gives it to the human, as far as the rules allow.
                    if let Some(i) = index_of(n) {
                        if h.menus.skirmish.slots.set_start_pos(0, i as i32) {
                            skirmish_sync(h, mgr);
                        }
                    }
                }
                _ => {}
            }
            Handled::Handled
        }
        _ => Handled::Ignored,
    }
}

// ---------------------------------------------------------------------------------------------
// The map select.
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct MapSelectMenu {
    /// The maps of the list, in its order.
    pub listed: Vec<String>,
    pub layout: Option<LayoutId>,
}

const MAP_SELECT: &str = "SkirmishMapSelectMenu.wnd";

/// `SkirmishMapSelectMenuInit`: the list of the multiplayer maps, with the game's map selected.
pub fn map_select_init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    let maps = h.data.skirmish_maps();
    h.menus.map_select = MapSelectMenu {
        listed: maps.iter().map(|m| m.name.clone()).collect(),
        layout: Some(layout),
    };
    if let Some(list) = h.find(mgr, &format!("{MAP_SELECT}:ListboxMap")) {
        mgr.list_box_reset(h, list);
        for m in &maps {
            mgr.list_box_add_entry_text(h, list, &m.display_name, 0xFFFF_FFFF, -1, 0, true);
        }
        let current = h.menus.skirmish.map.clone();
        if let Some(at) = maps.iter().position(|m| m.name == current) {
            mgr.list_box_set_selected(h, list, at as i32);
        }
    }
    mgr.layout_hide(layout, false);
    mgr.layout_bring_forward(layout);
}

fn map_select_accept(h: &mut Host, mgr: &mut WindowManager) {
    let Some(list) = h.find(mgr, &format!("{MAP_SELECT}:ListboxMap")) else {
        return;
    };
    let selected = mgr.list_box_get_selected(list);
    if let Some(&row) = selected.first() {
        if let Some(name) = h.menus.map_select.listed.get(row as usize).cloned() {
            if h.menus.lan.in_game_screen {
                crate::lan_menus::set_map(h, mgr, &name);
            } else {
                skirmish_set_map(h, mgr, &name);
            }
        }
    }
    h.cmds.push(Cmd::CloseOverlay(Overlay::MapSelect));
}

/// `SkirmishMapSelectMenuSystem`.
pub fn map_select_system(
    h: &mut Host,
    mgr: &mut WindowManager,
    _win: WinId,
    msg: &mut Msg,
) -> Handled {
    match msg.msg {
        GWM_INPUT_FOCUS => {
            if msg.d1 != 0 {
                msg.d2 = 1;
            }
            Handled::Handled
        }
        GLM_DOUBLE_CLICKED => {
            map_select_accept(h, mgr);
            Handled::Handled
        }
        GLM_SELECTED => Handled::Handled,
        GBM_SELECTED => {
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            match short(mgr, from).as_str() {
                "ButtonOK" => map_select_accept(h, mgr),
                "ButtonBack" => h.cmds.push(Cmd::CloseOverlay(Overlay::MapSelect)),
                _ => {}
            }
            Handled::Handled
        }
        _ => Handled::Ignored,
    }
}

// ---------------------------------------------------------------------------------------------
// The options menu.
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct OptionsMenu {
    pub layout: Option<LayoutId>,
}

const OPTIONS: &str = "OptionsMenu.wnd";

fn options_show(h: &mut Host, mgr: &mut WindowManager, o: &Options) {
    for (name, v) in [
        ("SliderMusicVolume", o.music_volume),
        ("SliderSFXVolume", o.sfx_volume),
        ("SliderVoiceVolume", o.voice_volume),
        ("SliderScrollSpeed", o.scroll_speed),
    ] {
        if let Some(w) = h.find(mgr, &format!("{OPTIONS}:{name}")) {
            h.slider_set(mgr, w, v);
        }
    }
    for (name, v) in [
        ("CheckAlternateMouse", o.alternate_mouse),
        ("Retaliation", o.retaliation),
        ("CheckDoubleClickAttackMove", o.double_click_attack_move),
    ] {
        if let Some(w) = h.find(mgr, &format!("{OPTIONS}:{name}")) {
            mgr.check_box_set_checked(h, w, v);
        }
    }
    if let Some(w) = h.find(mgr, &format!("{OPTIONS}:ComboBoxResolution")) {
        mgr.combo_box_reset(h, w);
        for (x, y) in RESOLUTIONS {
            h.combo_add(
                mgr,
                w,
                &format!("{x}x{y}"),
                0xFFFF_FFFF,
                (x * 10_000 + y) as isize,
            );
        }
        let at = RESOLUTIONS
            .iter()
            .position(|&r| r == o.resolution)
            .unwrap_or(0);
        h.combo_select(mgr, w, at as i32);
    }
}

/// `OptionsMenuInit`.
pub fn options_init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    h.menus.options.layout = Some(layout);
    let o = h.data.options.clone();
    options_show(h, mgr, &o);
    mgr.layout_hide(layout, false);
    mgr.layout_bring_forward(layout);
}

/// `saveOptions`: the menu's values into the options, and the file.
fn options_accept(h: &mut Host, mgr: &mut WindowManager) {
    let mut o = h.data.options.clone();
    let slider = |h: &mut Host, mgr: &WindowManager, name: &str| {
        h.find(mgr, &format!("{OPTIONS}:{name}"))
            .map(|w| mgr.slider_position(w))
    };
    let check = |h: &mut Host, mgr: &WindowManager, name: &str| {
        h.find(mgr, &format!("{OPTIONS}:{name}"))
            .map(|w| mgr.check_box_is_checked(w))
    };
    if let Some(v) = slider(h, mgr, "SliderMusicVolume") {
        o.music_volume = v.clamp(0, 100);
    }
    if let Some(v) = slider(h, mgr, "SliderSFXVolume") {
        o.sfx_volume = v.clamp(0, 100);
    }
    if let Some(v) = slider(h, mgr, "SliderVoiceVolume") {
        o.voice_volume = v.clamp(0, 100);
    }
    if let Some(v) = slider(h, mgr, "SliderScrollSpeed") {
        // `if(val > 0)`.
        if v > 0 {
            o.scroll_speed = v.clamp(1, 100);
        }
    }
    if let Some(v) = check(h, mgr, "CheckAlternateMouse") {
        o.alternate_mouse = v;
    }
    if let Some(v) = check(h, mgr, "Retaliation") {
        o.retaliation = v;
    }
    if let Some(v) = check(h, mgr, "CheckDoubleClickAttackMove") {
        o.double_click_attack_move = v;
    }
    if let Some(w) = h.find(mgr, &format!("{OPTIONS}:ComboBoxResolution")) {
        let row = h.combo_selected(mgr, w);
        if let Some(&r) = RESOLUTIONS.get(row.max(0) as usize) {
            if row >= 0 {
                o.resolution = r;
            }
        }
    }
    if !h.data.user_dir.is_empty() {
        let _ = o.save(&h.data.user_dir);
    }
    h.data.options = o.clone();
    h.cmds.push(Cmd::Event(ShellEvent::OptionsChanged(o)));
    h.cmds.push(Cmd::CloseOverlay(Overlay::Options));
}

/// `OptionsMenuSystem`.
pub fn options_system(
    h: &mut Host,
    mgr: &mut WindowManager,
    _win: WinId,
    msg: &mut Msg,
) -> Handled {
    match msg.msg {
        GWM_INPUT_FOCUS => {
            if msg.d1 != 0 {
                msg.d2 = 1;
            }
            Handled::Handled
        }
        GBM_SELECTED => {
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            match short(mgr, from).as_str() {
                "ButtonAccept" => options_accept(h, mgr),
                "ButtonBack" => h.cmds.push(Cmd::CloseOverlay(Overlay::Options)),
                "ButtonDefaults" => {
                    let mut d = Options::default();
                    d.resolution = h.data.options.resolution;
                    options_show(h, mgr, &d);
                }
                _ => {}
            }
            Handled::Handled
        }
        _ => Handled::Ignored,
    }
}

// ---------------------------------------------------------------------------------------------
// The score screen.
// ---------------------------------------------------------------------------------------------

const SCORE: &str = "ScoreScreen.wnd";

/// `ScoreScreenInit`: one row a player.
pub fn score_init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    let rows = h.data.score.clone();
    for i in 0..8usize {
        let shown = i < rows.len();
        for field in [
            "StaticTextPlayer",
            "StaticTextUnitsBuilt",
            "StaticTextUnitsLost",
            "StaticTextUnitsDestroyed",
            "StaticTextBuildingsBuilt",
            "StaticTextBuildingsLost",
            "StaticTextBuildingsDestroyed",
            "StaticTextResources",
        ] {
            let name = format!("{SCORE}:{field}{i}");
            h.hide(mgr, &name, !shown);
            let Some(r) = rows.get(i) else { continue };
            let text = match field {
                "StaticTextPlayer" => r.name.clone(),
                "StaticTextUnitsBuilt" => r.units_built.to_string(),
                "StaticTextUnitsLost" => r.units_lost.to_string(),
                "StaticTextUnitsDestroyed" => r.units_destroyed.to_string(),
                "StaticTextBuildingsBuilt" => r.buildings_built.to_string(),
                "StaticTextBuildingsLost" => r.buildings_lost.to_string(),
                "StaticTextBuildingsDestroyed" => r.buildings_destroyed.to_string(),
                _ => r.resources.to_string(),
            };
            h.set_text_of(mgr, &name, &text);
        }
    }
    // The winner markers (`GameWindowWinner0..7`) are shown for the winning side only; the
    // winner is not worked out here.
    for i in 0..8 {
        h.hide(mgr, &format!("{SCORE}:GameWindowWinner{i}"), true);
    }
    // A campaign mission: Continue goes to the next mission, or retries after a loss.
    let campaign = h.data.score_campaign;
    h.hide(mgr, &format!("{SCORE}:ButtonContinue"), campaign.is_none());
    if let Some(c) = campaign {
        let label = match (c.victorious, c.finished) {
            (true, true) => "GUI:EndCampaign",
            (true, false) => "GUI:SaveAndContinue",
            (false, _) => "GUI:Retry",
        };
        let text = h.data.text.text(label);
        h.set_text_of(mgr, &format!("{SCORE}:ButtonContinue"), &text);
    }
    if let Some(c) = campaign {
        if let Some(general) = c.general {
            challenge_win_loss(h, mgr, general, c.victorious);
        }
    }
    h.hide(mgr, &format!("{SCORE}:ButtonSaveReplay"), true);
    h.hide(mgr, &format!("{SCORE}:ButtonBuddy"), true);
    // `initSkirmish` and `finishSinglePlayerInit`: the chat belongs to a network game, and the
    // academy's advice (`ListboxWarschoolAdvice`, its title) to nothing the port shows.
    for chat in [
        "TextEntryChat",
        "ButtonEmote",
        "ChatBoxBorder",
        "ListboxChatWindowScoreScreen",
    ] {
        h.hide(mgr, &format!("{SCORE}:{chat}"), true);
    }
    if campaign.is_some() {
        for academy in ["ListboxWarschoolAdvice", "StaticTextWarSchool"] {
            h.hide(mgr, &format!("{SCORE}:{academy}"), true);
        }
        // The buttons the final victory movie hid (`buttonOk`, `buttonContinue`) are back.
        h.hide(mgr, &format!("{SCORE}:ButtonOk"), false);
    }
    mgr.layout_hide(layout, false);
    mgr.layout_bring_forward(layout);
}

/// `displayChallengeWinLoss`: the page of a Generals Challenge mission. The statistics give way
/// to the general's portrait, a header and his remarks: the defeated general's after a win, the
/// victorious one's after a loss (`finishSinglePlayerInit`).
fn challenge_win_loss(h: &mut Host, mgr: &mut WindowManager, general: usize, victorious: bool) {
    let Some(info) = h.data.generals.get(general) else {
        return;
    };
    let persona = &info.persona;
    let (image, remarks_label, header_label, sound) = if victorious {
        (
            &persona.image_defeated,
            &persona.str_defeated,
            "GUI:ChallengeWinText",
            persona.str_win_sound.clone(),
        )
    } else {
        (
            &persona.image_victorious,
            &persona.str_victorious,
            "GUI:ChallengeLossText",
            persona.str_loss_sound.clone(),
        )
    };
    let (image, remarks) = (image.clone(), h.data.text.text(remarks_label));
    // `%s` (or `%ls`) of the header is the general's name.
    let name = h.data.text.text(&persona.str_bio_name);
    let template = h.data.text.text(header_label);
    let header = match template.find('%') {
        Some(at) => {
            let rest = &template[at + 1..];
            let skip = rest.chars().take_while(|c| c.is_ascii_alphabetic()).count().min(2);
            format!("{}{name}{}", &template[..at], &rest[skip..])
        }
        None => template,
    };
    h.hide(mgr, &format!("{SCORE}:MainBackdrop"), true);
    h.hide(mgr, &format!("{SCORE}:GadgetParent"), true);
    for shown in ["ChallengeWinLossText", "GeneralRemarks", "BigPortrait"] {
        h.hide(mgr, &format!("{SCORE}:{shown}"), false);
    }
    if let Some(w) = h.find(mgr, &format!("{SCORE}:ParentScoreScreen")) {
        mgr.window_mut(w).enabled_draw[0].image = Some("GeneralsChallengeWinLoss".into());
    }
    if let Some(w) = h.find(mgr, &format!("{SCORE}:BigPortrait")) {
        mgr.window_mut(w).enabled_draw[0].image = Some(image);
    }
    h.set_text_of(mgr, &format!("{SCORE}:ChallengeWinLossText"), &header);
    h.set_text_of(mgr, &format!("{SCORE}:GeneralRemarks"), &remarks);
    // The general's win sound after a win, his loss sound after a loss.
    h.cmds.push(Cmd::Event(ShellEvent::PlaySound(sound)));
}

/// `ScoreScreenSystem`.
pub fn score_system(h: &mut Host, mgr: &mut WindowManager, _win: WinId, msg: &mut Msg) -> Handled {
    match msg.msg {
        GWM_INPUT_FOCUS => {
            if msg.d1 != 0 {
                msg.d2 = 1;
            }
            Handled::Handled
        }
        GBM_SELECTED => {
            if let Some(from) = msg.from {
                match short(mgr, from).as_str() {
                    "ButtonOk" => {
                        h.cmds.push(Cmd::Pop);
                        if h.data.score_campaign.is_some() {
                            h.cmds.push(Cmd::Event(ShellEvent::LeaveCampaign));
                        }
                    }
                    "ButtonContinue" => match h.data.score_campaign {
                        Some(c) if c.victorious && c.finished => {
                            h.cmds.push(Cmd::Pop);
                            h.cmds.push(Cmd::Event(ShellEvent::LeaveCampaign));
                        }
                        Some(_) => h.cmds.push(Cmd::Event(ShellEvent::ContinueCampaign)),
                        None => {}
                    },
                    _ => {}
                }
            }
            Handled::Handled
        }
        _ => Handled::Ignored,
    }
}

// ---------------------------------------------------------------------------------------------
// The in-game quit menu.
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct QuitMenu {
    pub layout: Option<LayoutId>,
    pub is_replay: bool,
}

/// `ToggleQuitMenu`'s setup of the buttons: restart is not offered in a replay.
pub fn quit_init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    h.menus.quit.layout = Some(layout);
    let replay = h.data.quit_is_replay;
    h.menus.quit.is_replay = replay;
    for prefix in ["QuitMenu.wnd", "QuitNoSave.wnd"] {
        if let Some(w) = h.find(mgr, &format!("{prefix}:ButtonRestart")) {
            if h.data.quit_is_network && !replay {
                // `GUI:Surrender`, unless the player is out already.
                let text = h.data.text.text("GUI:Surrender");
                h.set_text(mgr, w, &text);
                let active = h.data.quit_player_active;
                mgr.win_enable(w, active);
            } else {
                mgr.win_enable(w, !replay);
            }
        }
        // Save and load are for a game with a setup to start again (a skirmish).
        if let Some(w) = h.find(mgr, &format!("{prefix}:ButtonSaveLoad")) {
            let can = h.data.quit_can_save;
            mgr.win_enable(w, can);
        }
    }
    mgr.layout_hide(layout, false);
    mgr.layout_bring_forward(layout);
}

/// `QuitMenuSystem`.
pub fn quit_system(h: &mut Host, mgr: &mut WindowManager, _win: WinId, msg: &mut Msg) -> Handled {
    match msg.msg {
        GBM_SELECTED => {
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            match short(mgr, from).as_str() {
                "ButtonReturn" => {
                    h.cmds.push(Cmd::CloseOverlay(Overlay::Quit));
                    h.cmds.push(Cmd::Event(ShellEvent::ResumeGame));
                }
                // `RestartConfirmationTitle` and `QuitPopupTitle` ask first; the answer
                // closes the menu (`restartMissionMenu`, `exitQuitMenu`).
                "ButtonRestart" => {
                    use crate::message_box::{BoxAction, MessageBoxSpec};
                    let t = |l: &str| h.data.text.text(l);
                    // In a network game the button surrenders (`SurrenderConfirmation`).
                    let spec = if h.data.quit_is_network {
                        MessageBoxSpec::yes_no(
                            &t("GUI:SurrenderConfirmationTitle"),
                            &t("GUI:SurrenderConfirmation"),
                            Some(BoxAction::Surrender),
                            None,
                        )
                    } else {
                        MessageBoxSpec::yes_no(
                            &t("GUI:RestartConfirmationTitle"),
                            &t("GUI:RestartConfirmation"),
                            Some(BoxAction::RestartGame),
                            None,
                        )
                    };
                    h.cmds.push(Cmd::MessageBox(Box::new(spec)));
                }
                "ButtonExit" => {
                    use crate::message_box::{BoxAction, MessageBoxSpec};
                    let t = |l: &str| h.data.text.text(l);
                    let spec = MessageBoxSpec::quit_yes_no(
                        &t("GUI:QuitPopupTitle"),
                        &t("GUI:QuitPopupMessage"),
                        Some(BoxAction::ExitGame),
                        None,
                    );
                    h.cmds.push(Cmd::MessageBox(Box::new(spec)));
                }
                "ButtonOptions" => h.cmds.push(Cmd::OpenOverlay(Overlay::Options)),
                "ButtonSaveLoad" => h.cmds.push(Cmd::OpenOverlay(Overlay::SaveLoad)),
                _ => {}
            }
            Handled::Handled
        }
        _ => Handled::Ignored,
    }
}

/// Whether a window is hidden (a test helper for the screens' tests).
pub fn is_hidden(mgr: &WindowManager, w: WinId) -> bool {
    mgr.window(w).has_status(WIN_STATUS_HIDDEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_are_told_apart_by_their_file() {
        assert_eq!(Kind::of_file("Menus/MainMenu.wnd"), Kind::MainMenu);
        assert_eq!(Kind::of_file("Window\\Menus\\MainMenu.wnd"), Kind::MainMenu);
        assert_eq!(
            Kind::of_file("menus/skirmishgameoptionsmenu.wnd"),
            Kind::Skirmish
        );
        assert_eq!(Kind::of_file("Menus/QuitNoSave.wnd"), Kind::Quit);
        assert_eq!(Kind::of_file("Menus/Whatever.wnd"), Kind::Other);
    }

    #[test]
    fn a_slot_index_ends_a_window_name() {
        assert_eq!(index_of("ComboBoxColor3"), Some(3));
        assert_eq!(index_of("ButtonMapStartPosition0"), Some(0));
        assert_eq!(index_of("ComboBoxStartingCash"), None);
    }
}

// ---------------------------------------------------------------------------------------------
// The disconnect screen.
// ---------------------------------------------------------------------------------------------

const DISCONNECT: &str = "DisconnectScreen.wnd";

/// `DisconnectMenu::showScreen` and `InitDisconnectWindow`: no player row shows until the
/// manager says so.
pub fn disconnect_init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    h.menus.disconnect_logged = 0;
    for i in 1..=7 {
        for what in ["StaticPlayer{}Name", "StaticPlayer{}Timeout", "ButtonKickPlayer{}", "StaticPlayer{}Votes"] {
            let name = what.replace("{}", &i.to_string());
            h.hide(mgr, &format!("{DISCONNECT}:{name}"), true);
        }
    }
    if let Some(w) = h.find(mgr, &format!("{DISCONNECT}:ListboxTextDisplay")) {
        mgr.list_box_reset(h, w);
    }
    if let Some(w) = h.find(mgr, &format!("{DISCONNECT}:ButtonQuitGame")) {
        mgr.win_enable(w, true);
    }
    mgr.layout_hide(layout, false);
    mgr.layout_bring_forward(layout);
}

/// What the manager's screen state shows: the names of the other players, the seconds before each
/// counts as gone, the votes against each and the list of those who left (`DisconnectMenu`'s
/// `setPlayerName`, `setPlayerTimeoutTime`, `updateVotes`, `showPlayerControls`, `removePlayer`).
pub fn disconnect_sync(
    h: &mut Host,
    mgr: &mut WindowManager,
    screen: &zh_net::DisconnectScreen,
) {
    for i in 0..7usize {
        let n = i + 1;
        let shown = screen.shown[i];
        for what in ["StaticPlayer{}Name", "StaticPlayer{}Timeout", "ButtonKickPlayer{}", "StaticPlayer{}Votes"] {
            let name = what.replace("{}", &n.to_string());
            h.hide(mgr, &format!("{DISCONNECT}:{name}"), !shown);
        }
        if shown {
            h.set_text_of(
                mgr,
                &format!("{DISCONNECT}:StaticPlayer{n}Name"),
                &screen.player_names[i],
            );
            let seconds = (screen.timeouts_ms[i].max(0) + 999) / 1000;
            h.set_text_of(
                mgr,
                &format!("{DISCONNECT}:StaticPlayer{n}Timeout"),
                &seconds.to_string(),
            );
            h.set_text_of(
                mgr,
                &format!("{DISCONNECT}:StaticPlayer{n}Votes"),
                &screen.votes[i].to_string(),
            );
        }
    }
    let logged = h.menus.disconnect_logged;
    if let Some(w) = h.find(mgr, &format!("{DISCONNECT}:ListboxTextDisplay")) {
        for line in screen.left_log.iter().skip(logged) {
            mgr.list_box_add_entry_text(h, w, line, 0xFFFF_FFFF, -1, -1, true);
        }
        h.menus.disconnect_logged = screen.left_log.len();
    }
}

/// `DisconnectControlSystem`.
pub fn disconnect_system(
    h: &mut Host,
    mgr: &mut WindowManager,
    _win: WinId,
    msg: &mut Msg,
) -> Handled {
    match msg.msg {
        GWM_INPUT_FOCUS => {
            if msg.d1 != 0 {
                msg.d2 = 1;
            }
            Handled::Handled
        }
        GBM_SELECTED => {
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            let name = short(mgr, from);
            if name == "ButtonQuitGame" {
                mgr.win_enable(from, false);
                h.cmds.push(Cmd::Event(ShellEvent::DisconnectQuit));
            } else if let Some(n) = name.strip_prefix("ButtonKickPlayer") {
                if let Ok(n) = n.parse::<usize>() {
                    h.cmds
                        .push(Cmd::Event(ShellEvent::DisconnectVote(n.saturating_sub(1))));
                }
            }
            Handled::Handled
        }
        _ => Handled::Ignored,
    }
}
