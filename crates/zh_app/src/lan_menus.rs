//! The LAN screens: `LanLobbyMenu.wnd` and `LanGameOptionsMenu.wnd`, over `zh_net`'s [`LanApi`].
//!
//! The lobby shows the games heard of, the players in the lobby and the chat, and hosts, joins and
//! renames. The game options screen shows the eight slots of the game the player is in, the map,
//! the starting cash and the superweapon limit. The host changes the slots, the map and the rules
//! and starts the game; a joiner changes its own slot and accepts. [`pump`] runs the lobby's
//! update (`LANAPI::update`) and turns its [`LanEvent`]s into what the screens show. A started
//! game leaves as [`ShellEvent::StartLan`] for the application to hand over to the network game.
//!
//! References: `GameClient/GUI/GUICallbacks/Menus/LanLobbyMenu.cpp` and
//! `LanGameOptionsMenu.cpp` under `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/`, and
//! `Core/GameEngine/Source/GameNetwork/LANAPICallbacks.cpp` for what each event shows.
//!
//! Not done: the map select list of the LAN screen (the skirmish list is reused, without a
//! preview), the countdown before the start, the direct
//! connect screen, the map transfer, the tooltips of the game list and the slot rows, the
//! remembered player name between runs, and the message boxes of a refused join (the reason goes
//! to the chat list).

use zh_client_core::gadget::{
    Handled, Msg, GBM_SELECTED, GCM_SELECTED, GEM_EDIT_DONE, GLM_DOUBLE_CLICKED, GWM_INPUT_FOCUS,
};
use zh_client_core::window::{LayoutId, WinId, WindowManager};
use zh_common::io::recorder::{slot_state, ReplayRules as _, MAX_SLOTS};
use zh_net::lan::game_info::{set_player_template, wstr, wstr_to_string, LocalWho};
use zh_net::lan::{ChatType, LanApi, LanEvent, LanGameStart, LanReturn};

use crate::lan_net::LanNet;
use crate::map_cache::MapInfo;
use crate::shell_menus::{index_of, short, Cmd, Host, Overlay, ShellEvent};

const LOBBY: &str = "LanLobbyMenu.wnd";
const GAME: &str = "LanGameOptionsMenu.wnd";
const WHITE: u32 = 0xFFFF_FFFF;
const SYSTEM_COLOR: u32 = 0xFFFF_FF00;

/// The lobby of this machine: the API and the sockets it was made over.
pub struct LanSide {
    pub api: LanApi,
    pub net: LanNet,
}

/// Makes the lobby over `net`, knowing the multiplayer maps.
pub type LanFactory = Box<dyn Fn(Vec<MapInfo>, LanNet) -> Result<LanSide, String>>;

/// A started game, as a shell event.
#[derive(Debug, Clone)]
pub struct LanStartEvent(pub Box<LanGameStart>);

impl PartialEq for LanStartEvent {
    fn eq(&self, other: &Self) -> bool {
        self.0.seed == other.0.seed && self.0.local_slot == other.0.local_slot
    }
}

/// What the two screens keep between callbacks.
#[derive(Default)]
pub struct LanMenus {
    /// The game options screen is the one in front.
    pub in_game_screen: bool,
    /// The combo boxes are being filled, so their messages are not choices.
    pub updating: bool,
    pub button_pushed: bool,
    /// Why the lobby could not open.
    pub error: Option<String>,
    /// Every chat line shown, in order.
    pub chat: Vec<String>,
    /// The multiplayer maps.
    pub maps: Vec<MapInfo>,
}

/// The game list's text for a game: the name after the address and seed the reference prefixes.
fn game_label(name: &[u32]) -> String {
    let s = wstr_to_string(name);
    if s.len() > 16 && s.is_char_boundary(16) && s[..16].chars().all(|c| c.is_ascii_hexdigit()) {
        s[16..].to_owned()
    } else {
        s
    }
}

fn who(api: &LanApi) -> LocalWho {
    LocalWho {
        ip: api.local_ip(),
        name: api.my_name().clone(),
    }
}

/// The slot the local player is in, in the game it is in.
pub fn local_slot(api: &LanApi) -> Option<usize> {
    let g = api.my_game()?;
    usize::try_from(g.local_slot_num(&who(api))).ok()
}

// ---------------------------------------------------------------------------------------------
// The lobby.
// ---------------------------------------------------------------------------------------------

/// `LanLobbyMenuInit`.
pub fn lobby_init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    h.menus.lan.in_game_screen = false;
    h.menus.lan.button_pushed = false;
    h.menus.lan.error = None;
    if h.data.lan.is_none() {
        let maps = h.data.skirmish_maps();
        h.menus.lan.maps = maps.clone();
        let net = h.data.lan_net.unwrap_or(LanNet::Real);
        match h.data.lan_factory.as_ref().map(|f| f(maps, net)) {
            Some(Ok(side)) => h.data.lan = Some(side),
            Some(Err(e)) => h.menus.lan.error = Some(e),
            None => h.menus.lan.error = Some("LAN games are not available".to_owned()),
        }
    }
    let name = h.data.lan_name.clone();
    let now = h.time_ms;
    if let Some(side) = h.data.lan.as_mut() {
        side.api.set_now(now);
        side.api.init();
        side.api.request_set_name(&wstr(&name));
        side.api.request_locations();
    }
    set_entry(h, mgr, &format!("{LOBBY}:TextEntryPlayerName"), &name);
    set_entry(h, mgr, &format!("{LOBBY}:TextEntryChat"), "");
    for list in ["ListboxPlayers", "ListboxGames"] {
        if let Some(w) = h.find(mgr, &format!("{LOBBY}:{list}")) {
            mgr.list_box_reset(h, w);
        }
    }
    refresh_games(h, mgr);
    refresh_players(h, mgr);
    mgr.layout_hide(layout, false);
    mgr.layout_bring_forward(layout);
}

fn refresh_games(h: &mut Host, mgr: &mut WindowManager) {
    let names: Vec<String> = h.data.lan.as_ref().map_or_else(Vec::new, |s| {
        s.api.games().iter().map(|g| game_label(&g.name)).collect()
    });
    if let Some(w) = h.find(mgr, &format!("{LOBBY}:ListboxGames")) {
        mgr.list_box_reset(h, w);
        for n in names {
            mgr.list_box_add_entry_text(h, w, &n, WHITE, -1, 0, true);
        }
    }
}

fn refresh_players(h: &mut Host, mgr: &mut WindowManager) {
    let names: Vec<String> = h.data.lan.as_ref().map_or_else(Vec::new, |s| {
        s.api
            .lobby_players()
            .iter()
            .map(|p| wstr_to_string(&p.name))
            .collect()
    });
    if let Some(w) = h.find(mgr, &format!("{LOBBY}:ListboxPlayers")) {
        mgr.list_box_reset(h, w);
        for n in names {
            mgr.list_box_add_entry_text(h, w, &n, WHITE, -1, 0, true);
        }
    }
}

/// A line in the chat list of the screen in front (`GadgetListBoxAddEntryText`).
fn chat_line(h: &mut Host, mgr: &mut WindowManager, text: &str, color: u32) {
    h.menus.lan.chat.push(text.to_owned());
    let list = if h.menus.lan.in_game_screen {
        format!("{GAME}:ListboxChatWindowLanGame")
    } else {
        format!("{LOBBY}:ListboxChatWindowLanLobby")
    };
    if let Some(w) = h.find(mgr, &list) {
        mgr.list_box_add_entry_text(h, w, text, color, -1, 0, true);
    }
}

/// `GadgetTextEntrySetText`.
fn set_entry(h: &mut Host, mgr: &mut WindowManager, name: &str, text: &str) {
    if let Some(w) = h.find(mgr, name) {
        mgr.text_entry_set_text(h, w, text);
    }
}

/// The player's name from its entry, given to the lobby when it changed
/// (`GEM_UPDATE_TEXT` of `textEntryPlayerName`).
fn apply_name(h: &mut Host, mgr: &mut WindowManager) {
    let Some(w) = h.find(mgr, &format!("{LOBBY}:TextEntryPlayerName")) else {
        return;
    };
    let text: String = mgr
        .text_entry_get_text(w)
        .trim()
        .chars()
        .filter(|c| !matches!(c, ',' | ':' | ';'))
        .collect();
    if text.is_empty() {
        return;
    }
    h.data.lan_name = text.clone();
    let now = h.time_ms;
    if let Some(side) = h.data.lan.as_mut() {
        if wstr_to_string(side.api.my_name()) != text {
            side.api.set_now(now);
            side.api.request_set_name(&wstr(&text));
        }
    }
}

/// The text typed in a chat entry, sent and cleared (`RequestPlayerChat`).
fn send_chat(h: &mut Host, mgr: &mut WindowManager, entry: &str) {
    let Some(w) = h.find(mgr, entry) else { return };
    let text = mgr.text_entry_get_text(w).trim().to_owned();
    mgr.text_entry_set_text(h, w, "");
    if text.is_empty() {
        return;
    }
    let now = h.time_ms;
    if let Some(side) = h.data.lan.as_mut() {
        side.api.set_now(now);
        side.api.request_player_chat(&wstr(&text));
    }
}

fn join_selected(h: &mut Host, mgr: &mut WindowManager, row: Option<i32>) {
    let row = row.or_else(|| {
        let w = h.find(mgr, &format!("{LOBBY}:ListboxGames"))?;
        mgr.list_box_get_selected(w).first().copied()
    });
    let now = h.time_ms;
    let Some(row) = row.filter(|&r| r >= 0) else {
        chat_line(h, mgr, "Select a game to join.", SYSTEM_COLOR);
        return;
    };
    if let Some(side) = h.data.lan.as_mut() {
        let name = side
            .api
            .lookup_game_by_list_offset(row)
            .map(|g| g.name.clone());
        if let Some(name) = name {
            side.api.set_now(now);
            side.api.request_game_join(Some(&name), 0);
        }
    }
}

/// `LanLobbyMenuSystem`.
pub fn lobby_system(h: &mut Host, mgr: &mut WindowManager, _win: WinId, msg: &mut Msg) -> Handled {
    if h.menus.lan.button_pushed && msg.msg != GWM_INPUT_FOCUS {
        return Handled::Handled;
    }
    match msg.msg {
        GWM_INPUT_FOCUS => {
            if msg.d1 != 0 {
                msg.d2 = 1;
            }
            Handled::Handled
        }
        GLM_DOUBLE_CLICKED => {
            let row = msg.d2 as i32;
            if row >= 0 {
                join_selected(h, mgr, Some(row));
            }
            Handled::Handled
        }
        GEM_EDIT_DONE => {
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            match short(mgr, from).as_str() {
                "TextEntryChat" => send_chat(h, mgr, &format!("{LOBBY}:TextEntryChat")),
                "TextEntryPlayerName" => apply_name(h, mgr),
                _ => {}
            }
            Handled::Handled
        }
        GBM_SELECTED => {
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            let now = h.time_ms;
            match short(mgr, from).as_str() {
                "ButtonBack" => {
                    h.menus.lan.button_pushed = true;
                    if let Some(mut side) = h.data.lan.take() {
                        side.api.set_now(now);
                        side.api.request_lobby_leave(true);
                    }
                    h.cmds.push(Cmd::Pop);
                }
                "ButtonHost" => {
                    apply_name(h, mgr);
                    if let Some(side) = h.data.lan.as_mut() {
                        side.api.set_now(now);
                        side.api.request_game_create(&[], false);
                    }
                }
                "ButtonJoin" => {
                    apply_name(h, mgr);
                    join_selected(h, mgr, None);
                }
                "ButtonEmote" => send_chat(h, mgr, &format!("{LOBBY}:TextEntryChat")),
                "ButtonClear" => set_entry(h, mgr, &format!("{LOBBY}:TextEntryPlayerName"), ""),
                _ => {}
            }
            Handled::Handled
        }
        _ => Handled::Ignored,
    }
}

// ---------------------------------------------------------------------------------------------
// The game options.
// ---------------------------------------------------------------------------------------------

fn slot_win(h: &mut Host, mgr: &WindowManager, what: &str, i: usize) -> Option<WinId> {
    h.find(mgr, &format!("{GAME}:{what}{i}"))
}

/// The team choices: no team, and teams 0 to 3.
const TEAM_ROWS: i32 = 5;

/// `InitLanGameGadgets`: the combo boxes that do not change with the game.
fn game_fill(h: &mut Host, mgr: &mut WindowManager) {
    let t = h.data.text.clone();
    h.menus.lan.updating = true;
    for i in 0..MAX_SLOTS {
        if let Some(w) = slot_win(h, mgr, "ComboBoxColor", i) {
            mgr.combo_box_reset(h, w);
            h.combo_add(mgr, w, &t.text("GUI:???"), WHITE, -1);
            for (c, (name, argb)) in h.data.colors.clone().iter().enumerate() {
                h.combo_add(mgr, w, name, *argb, c as isize);
            }
        }
        if let Some(w) = slot_win(h, mgr, "ComboBoxPlayerTemplate", i) {
            mgr.combo_box_reset(h, w);
            h.combo_add(mgr, w, &t.text("GUI:Random"), WHITE, -1);
            for (n, name) in h.data.factions.clone() {
                h.combo_add(mgr, w, &name, WHITE, n as isize);
            }
        }
        if let Some(w) = slot_win(h, mgr, "ComboBoxTeam", i) {
            mgr.combo_box_reset(h, w);
            h.combo_add(mgr, w, &t.text("Team:0"), WHITE, -1);
            for team in 0..TEAM_ROWS - 1 {
                h.combo_add(
                    mgr,
                    w,
                    &t.text(&format!("Team:{}", team + 1)),
                    WHITE,
                    team as isize,
                );
            }
        }
    }
    if let Some(w) = h.find(mgr, &format!("{GAME}:ComboBoxStartingCash")) {
        mgr.combo_box_reset(h, w);
        for m in h.data.money.clone() {
            h.combo_add(mgr, w, &format!("${m}"), WHITE, m as isize);
        }
    }
    h.menus.lan.updating = false;
}

/// `lanUpdateSlotList` and `updateGameOptions`: the screen shows the game as the API has it.
pub fn game_sync(h: &mut Host, mgr: &mut WindowManager) {
    let Some(side) = h.data.lan.as_ref() else {
        return;
    };
    let Some(game) = side.api.my_game().cloned() else {
        return;
    };
    let host = side.api.am_i_host();
    let me = local_slot(&side.api);
    let t = h.data.text.clone();
    let factions: Vec<i32> = h.data.factions.iter().map(|f| f.0).collect();
    h.menus.lan.updating = true;
    for i in 0..MAX_SLOTS {
        let s = game.opts.slots[i].clone();
        let playing = s.is_human() || s.is_ai();
        let own = me == Some(i);
        if let Some(w) = slot_win(h, mgr, "ComboBoxPlayer", i) {
            mgr.combo_box_reset(h, w);
            let labels = [
                "GUI:Open",
                "GUI:Closed",
                "GUI:EasyAI",
                "GUI:MediumAI",
                "GUI:HardAI",
            ];
            for (state, label) in labels.iter().enumerate() {
                h.combo_add(mgr, w, &t.text(label), WHITE, state as isize);
            }
            let who = if s.is_human() {
                wstr_to_string(&s.name)
            } else {
                t.text("GUI:Player")
            };
            h.combo_add(mgr, w, &who, WHITE, slot_state::PLAYER as isize);
            h.combo_select(mgr, w, s.state);
            mgr.win_enable(w, host && i != 0 && !own);
        }
        let faction_row = factions
            .iter()
            .position(|&n| n == s.player_template)
            .map_or(0, |p| p as i32 + 1);
        for (what, at) in [
            ("ComboBoxColor", s.color + 1),
            ("ComboBoxPlayerTemplate", faction_row),
            ("ComboBoxTeam", s.team_number + 1),
        ] {
            if let Some(w) = slot_win(h, mgr, what, i) {
                mgr.win_hide(w, !playing);
                h.combo_select(mgr, w, at);
                mgr.win_enable(w, own || (host && s.is_ai()));
            }
        }
        if let Some(w) = slot_win(h, mgr, "ButtonAccept", i) {
            mgr.win_hide(w, !(s.is_human() && s.accepted));
        }
    }
    let map_name = game_map_name(&game.opts.map);
    let shown = h
        .menus
        .lan
        .maps
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(&map_name))
        .map_or(map_name, |m| m.display_name.clone());
    h.set_text_of(mgr, &format!("{GAME}:TextEntryMapDisplay"), &shown);
    let info = h
        .menus
        .lan
        .maps
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(&game_map_name(&game.opts.map)))
        .cloned();
    crate::map_preview::position_start_spots(h, mgr, GAME, info.as_ref());
    if let Some(w) = h.find(mgr, &format!("{GAME}:ComboBoxStartingCash")) {
        let at = h
            .data
            .money
            .iter()
            .position(|&m| m == game.opts.starting_cash)
            .unwrap_or(0);
        h.combo_select(mgr, w, at as i32);
        mgr.win_enable(w, host);
    }
    if let Some(w) = h.find(mgr, &format!("{GAME}:CheckboxLimitSuperweapons")) {
        mgr.check_box_set_checked(h, w, game.opts.superweapon_restriction != 0);
        mgr.win_enable(w, host);
    }
    if let Some(w) = h.find(mgr, &format!("{GAME}:ButtonSelectMap")) {
        mgr.win_enable(w, host);
    }
    h.menus.lan.updating = false;
}

/// `Maps\Name\Name.map` is `Name`.
fn game_map_name(map: &[u8]) -> String {
    let s = String::from_utf8_lossy(map).replace('\\', "/");
    s.rsplit('/')
        .next()
        .and_then(|f| f.rsplit_once('.').map(|(n, _)| n.to_owned()))
        .unwrap_or_default()
}

/// `LanGameOptionsMenuInit`.
pub fn game_init(h: &mut Host, mgr: &mut WindowManager, layout: LayoutId) {
    h.menus.lan.in_game_screen = true;
    h.menus.lan.button_pushed = false;
    // The host's game opens as many slots as its map has start spots
    // (`GameInfo::adjustSlotsForMap`).
    let now = h.time_ms;
    if let Some(side) = h.data.lan.as_mut() {
        side.api.set_now(now);
        if side.api.am_i_host() {
            if let Some(map) = side.api.my_game().map(|g| g.opts.map.clone()) {
                side.api.host_set_map(&map, 0, 0);
            }
        }
    }
    game_fill(h, mgr);
    if let Some(w) = h.find(mgr, &format!("{GAME}:ListboxChatWindowLanGame")) {
        mgr.list_box_reset(h, w);
    }
    set_entry(h, mgr, &format!("{GAME}:TextEntryChat"), "");
    game_sync(h, mgr);
    // `LANEnableStartButton`: a game that starts is not started twice.
    if let Some(w) = h.find(mgr, &format!("{GAME}:ButtonStart")) {
        mgr.win_enable(w, true);
    }
    if let Some(side) = h.data.lan.as_mut() {
        side.api.set_now(now);
        side.api.request_has_map();
    }
    mgr.layout_hide(layout, false);
    mgr.layout_bring_forward(layout);
}

/// `Game` options from the screen: the host edits its own slot or an AI's, a joiner its own.
fn slot_value(h: &mut Host, i: usize, key: &str, value: i32) {
    let now = h.time_ms;
    let Some(side) = h.data.lan.as_mut() else {
        return;
    };
    side.api.set_now(now);
    let me = local_slot(&side.api);
    if side.api.am_i_host() {
        let taken = side.api.my_game().is_some_and(|g| match key {
            "Color" => value != -1 && g.is_color_taken(value, Some(i)),
            "StartPos" => value != -1 && g.is_start_position_taken(value, Some(i)),
            _ => false,
        });
        let Some(g) = side.api.my_game_mut() else {
            return;
        };
        let s = &mut g.opts.slots[i];
        if !s.is_human() && !s.is_ai() {
            return;
        }
        match key {
            "Color" if !taken => s.color = value,
            "StartPos" if !taken => s.start_pos = value,
            "PlayerTemplate" => set_player_template(s, value),
            "Team" => s.team_number = value,
            _ => return,
        }
        g.un_accept_all();
        let opts = side.api.generate_game_options_string();
        side.api.request_game_options(&opts, true, 0);
    } else if me == Some(i) {
        side.api.request_slot_value(key, value);
    }
}

/// `StartPressed`, for the host; a joiner's button accepts.
fn start_pressed(h: &mut Host, mgr: &mut WindowManager) {
    let now = h.time_ms;
    let maps = h.menus.lan.maps.clone();
    let Some(side) = h.data.lan.as_mut() else {
        return;
    };
    side.api.set_now(now);
    if !side.api.am_i_host() {
        side.api.request_accept();
        return;
    }
    let Some(g) = side.api.my_game_mut() else {
        return;
    };
    g.opts.slots[0].accepted = true;
    let players = g
        .opts
        .slots
        .iter()
        .filter(|s| s.is_human() || s.is_ai())
        .count() as i32;
    let spots = maps
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(&game_map_name(&g.opts.map)))
        .map_or(0, |m| m.num_players);
    let ready = g.opts.slots.iter().all(|s| !s.is_human() || s.accepted);
    if players > spots {
        let text = format!("The map has only {spots} start spots.");
        chat_line(h, mgr, &text, SYSTEM_COLOR);
        return;
    }
    if !ready {
        side.api.request_accept();
        chat_line(
            h,
            mgr,
            "The players are told you want to start.",
            SYSTEM_COLOR,
        );
        return;
    }
    // The open slots close, and everybody is told, before the game starts.
    if let Some(g) = side.api.my_game_mut() {
        for s in g.opts.slots.iter_mut() {
            if s.state == slot_state::OPEN {
                s.state = slot_state::CLOSED;
            }
        }
    }
    let opts = side.api.generate_game_options_string();
    side.api.request_game_options(&opts, true, 0);
    side.api.request_game_start();
    if let Some(w) = h.find(mgr, &format!("{GAME}:ButtonStart")) {
        mgr.win_enable(w, false);
    }
}

/// The map the host picked (`MapSelect`'s accept).
pub fn set_map(h: &mut Host, mgr: &mut WindowManager, name: &str) {
    let now = h.time_ms;
    let Some(side) = h.data.lan.as_mut() else {
        return;
    };
    side.api.set_now(now);
    let map = format!("Maps\\{name}\\{name}.map").into_bytes();
    side.api.host_set_map(&map, 0, 0);
    game_sync(h, mgr);
}

/// `LanGameOptionsMenuSystem`.
pub fn game_system(h: &mut Host, mgr: &mut WindowManager, _win: WinId, msg: &mut Msg) -> Handled {
    match msg.msg {
        GWM_INPUT_FOCUS => {
            if msg.d1 != 0 {
                msg.d2 = 1;
            }
            Handled::Handled
        }
        GCM_SELECTED => {
            if h.menus.lan.updating || h.menus.lan.button_pushed {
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
            let now = h.time_ms;
            if name.starts_with("ComboBoxPlayerTemplate") {
                slot_value(h, i, "PlayerTemplate", data);
            } else if name.starts_with("ComboBoxPlayer") {
                if let Some(side) = h.data.lan.as_mut() {
                    if side.api.am_i_host() && data != slot_state::PLAYER {
                        side.api.set_now(now);
                        side.api.host_set_slot(i, data);
                    }
                }
            } else if name.starts_with("ComboBoxColor") {
                slot_value(h, i, "Color", data);
            } else if name.starts_with("ComboBoxTeam") {
                slot_value(h, i, "Team", data);
            } else if name == "ComboBoxStartingCash" {
                if let Some(side) = h.data.lan.as_mut() {
                    side.api.set_now(now);
                    let limit = side
                        .api
                        .my_game()
                        .map_or(0, |g| g.opts.superweapon_restriction);
                    side.api.host_set_rules(limit, data as u32);
                }
            }
            // A refused choice shows the slot as it was.
            game_sync(h, mgr);
            Handled::Handled
        }
        GEM_EDIT_DONE => {
            if msg.from.is_some_and(|f| short(mgr, f) == "TextEntryChat") {
                send_chat(h, mgr, &format!("{GAME}:TextEntryChat"));
            }
            Handled::Handled
        }
        GBM_SELECTED => {
            if h.menus.lan.button_pushed {
                return Handled::Handled;
            }
            let Some(from) = msg.from else {
                return Handled::Handled;
            };
            let now = h.time_ms;
            match short(mgr, from).as_str() {
                "ButtonBack" => {
                    h.menus.lan.button_pushed = true;
                    h.menus.lan.in_game_screen = false;
                    if let Some(side) = h.data.lan.as_mut() {
                        side.api.set_now(now);
                        side.api.request_game_leave();
                    }
                    h.cmds.push(Cmd::Pop);
                }
                "ButtonStart" => start_pressed(h, mgr),
                "ButtonEmote" => send_chat(h, mgr, &format!("{GAME}:TextEntryChat")),
                "ButtonSelectMap" => h.cmds.push(Cmd::OpenOverlay(Overlay::MapSelect)),
                "CheckboxLimitSuperweapons" => {
                    if !h.menus.lan.updating {
                        let on = mgr.check_box_is_checked(from);
                        if let Some(side) = h.data.lan.as_mut() {
                            side.api.set_now(now);
                            let cash = side.api.my_game().map_or(0, |g| g.opts.starting_cash);
                            side.api.host_set_rules(on as u16, cash);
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
// The lobby's update.
// ---------------------------------------------------------------------------------------------

/// `LANAPI::update` and what its callbacks show (`LANAPICallbacks.cpp`).
pub fn pump(h: &mut Host, mgr: &mut WindowManager) {
    let now = h.time_ms;
    let Some(side) = h.data.lan.as_mut() else {
        return;
    };
    side.api.update(now);
    let events = side.api.take_events();
    let start = side.api.take_game_start();
    for e in events {
        event(h, mgr, e);
    }
    if let Some(start) = start {
        h.data.lan = None;
        h.cmds
            .push(Cmd::Event(ShellEvent::StartLan(LanStartEvent(Box::new(
                start,
            )))));
    }
}

fn event(h: &mut Host, mgr: &mut WindowManager, e: LanEvent) {
    match e {
        LanEvent::GameList => refresh_games(h, mgr),
        LanEvent::PlayerList | LanEvent::NameChange { .. } => refresh_players(h, mgr),
        LanEvent::Chat {
            player,
            message,
            kind,
            ..
        } => {
            let who = wstr_to_string(&player);
            let text = wstr_to_string(&message);
            let line = match kind {
                ChatType::Emote => format!("* {who} {text}"),
                ChatType::System => text,
                _ => format!("[{who}] {text}"),
            };
            chat_line(h, mgr, &line, WHITE);
        }
        LanEvent::GameCreate(ret) => {
            if ret == LanReturn::Ok {
                h.push("Menus/LanGameOptionsMenu.wnd");
            } else {
                chat_line(
                    h,
                    mgr,
                    &format!("The game could not be made: {ret:?}"),
                    SYSTEM_COLOR,
                );
            }
        }
        LanEvent::GameJoin { ret, .. } => {
            if ret == LanReturn::Ok {
                h.push("Menus/LanGameOptionsMenu.wnd");
            } else {
                chat_line(
                    h,
                    mgr,
                    &format!("The game was not joined: {ret:?}"),
                    SYSTEM_COLOR,
                );
            }
        }
        LanEvent::HostLeave => {
            if h.menus.lan.in_game_screen {
                h.menus.lan.in_game_screen = false;
                h.menus.lan.button_pushed = true;
                h.cmds.push(Cmd::Pop);
            }
        }
        LanEvent::PlayerLeave(name) => {
            let mine = h
                .data
                .lan
                .as_ref()
                .is_some_and(|s| s.api.my_name() == &name);
            if mine && h.menus.lan.in_game_screen {
                h.menus.lan.in_game_screen = false;
                h.menus.lan.button_pushed = true;
                h.cmds.push(Cmd::Pop);
            } else {
                game_sync(h, mgr);
            }
        }
        LanEvent::PlayerJoin { .. }
        | LanEvent::Accept { .. }
        | LanEvent::HasMap { .. }
        | LanEvent::SlotListChanged
        | LanEvent::OptionsChanged => {
            if h.menus.lan.in_game_screen {
                game_sync(h, mgr);
            }
        }
        LanEvent::StartButton(on) => {
            if let Some(w) = h.find(mgr, &format!("{GAME}:ButtonStart")) {
                mgr.win_enable(w, on);
            }
        }
        LanEvent::GameStart | LanEvent::GameStartTimer(_) => {}
    }
}

// ---------------------------------------------------------------------------------------------
// What the lobby asks of the game's data.
// ---------------------------------------------------------------------------------------------

/// The game's rules and maps, as `LANAPI` asks for them (`TheMapCache->findMap`, the colour and
/// faction counts of the options string).
pub struct AppLanRules {
    pub base: zh_logic::gamelogic::game_logic::ReplayGameRules,
    pub maps: Vec<MapInfo>,
}

impl zh_common::io::recorder::ReplayRules for AppLanRules {
    fn num_colors(&self) -> i32 {
        self.base.num_colors()
    }
    fn player_template_count(&self) -> i32 {
        self.base.player_template_count()
    }
    fn default_starting_cash(&self) -> u32 {
        self.base.default_starting_cash()
    }
    fn real_map_path(&self, portable: &[u8]) -> Option<Vec<u8>> {
        self.base.real_map_path(portable)
    }
    fn portable_map_path(&self, real: &[u8]) -> Vec<u8> {
        self.base.portable_map_path(real)
    }
}

impl zh_net::lan::LanRules for AppLanRules {
    fn find_map(&self, map: &[u8]) -> Option<zh_net::lan::MapMeta> {
        let name = game_map_name(map);
        let m = self
            .maps
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case(&name))?;
        Some(zh_net::lan::MapMeta {
            // The map's CRC and size are not computed: every peer reads the same archives.
            crc: 0,
            size: 0,
            num_players: m.num_players,
            is_official: true,
            available: true,
            display_name: wstr(&m.display_name),
        })
    }
}

/// The factory of the lobby over the game's rules.
pub fn factory(rules: zh_logic::gamelogic::game_logic::ReplayGameRules) -> LanFactory {
    Box::new(move |maps, net| {
        let socket = net
            .open_lobby()
            .map_err(|e| format!("the LAN lobby socket did not open: {e}"))?;
        let preferred = maps
            .iter()
            .find(|m| m.name.eq_ignore_ascii_case("Tournament Desert"))
            .or_else(|| maps.first())
            .map(|m| format!("Maps\\{0}\\{0}.map", m.name).into_bytes());
        let rules = AppLanRules {
            base: zh_logic::gamelogic::game_logic::ReplayGameRules {
                num_colors: rules.num_colors,
                player_template_count: rules.player_template_count,
                default_starting_cash: rules.default_starting_cash,
            },
            maps,
        };
        let mut api = LanApi::new(socket, Box::new(rules), net.local_ip());
        api.set_user_host_names(b"player", b"host");
        api.set_subnet_broadcasts(net.subnet_broadcasts(false));
        api.set_discovery_broadcasts(net.subnet_broadcasts(true));
        api.set_own_addresses(net.own_addresses());
        if let Some(map) = preferred {
            api.preferred_map = map;
        }
        Ok(LanSide { api, net })
    })
}
