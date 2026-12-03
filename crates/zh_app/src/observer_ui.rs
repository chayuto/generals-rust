//! The observer's control bar: `ControlBarObserver.cpp` and the observer part of
//! `ControlBar::setControlBarSchemeByPlayer`, `rts::changeObservedPlayer` (`GameUtility.cpp`) and
//! `MSG_META_TOGGLE_PLAYER_OBSERVER` (`CommandXlat.cpp`).
//!
//! A game whose local player is not active (an observer, as a human who chose the observer
//! faction) shows the observer bar: the player list (`ButtonPlayer0..7` with the faction's
//! `EnabledImage` and `StaticTextPlayer0..7` with the name and the team, in the player's colour),
//! and a click on one shows that player's info (units, buildings, kills and losses, the name and
//! the faction's flag) and makes the player the observed one: the frame shows that player's
//! shroud and fog, and the selection is dropped (`changePlayerCommon`). The cancel button of the
//! info window goes back to the list and to the observer's own view.
//!
//! Tests: `tests/retail_observer.rs`. Not done: the string for a game with one human only
//! (`TheRecorder->isMultiplayer()` false lists the first human), the money and rank readout, and
//! the observer's own `GeneralsExp` display.

use zh_client_core::control_bar::ControlBarContext;
use zh_client_core::window::WinId;
use zh_common::types::Int;
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::sim::SimContext;

use crate::control_bar_ui::{ButtonLook, ControlBarUi};

/// `MAX_BUTTONS`.
pub const OBSERVER_BUTTONS: usize = 8;

/// The windows of the observer bar, found by name.
#[derive(Debug, Default, Clone)]
pub(crate) struct ObserverWindows {
    pub(crate) buttons: [Option<WinId>; OBSERVER_BUTTONS],
    pub(crate) texts: [Option<WinId>; OBSERVER_BUTTONS],
    pub(crate) units: Option<WinId>,
    pub(crate) buildings: Option<WinId>,
    pub(crate) killed: Option<WinId>,
    pub(crate) lost: Option<WinId>,
    pub(crate) name: Option<WinId>,
    pub(crate) flag: Option<WinId>,
    pub(crate) portrait: Option<WinId>,
    pub(crate) cancel: Option<WinId>,
}

impl ObserverWindows {
    /// Takes the window if its name (without `ControlBar.wnd:`) is one of the observer bar's.
    pub(crate) fn find(&mut self, name: &str, id: WinId) {
        for (prefix, list) in [
            ("ButtonPlayer", &mut self.buttons),
            ("StaticTextPlayer", &mut self.texts),
        ] {
            if let Some(i) = name
                .strip_prefix(prefix)
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|&i| i < OBSERVER_BUTTONS)
            {
                list[i] = Some(id);
                return;
            }
        }
        let slot = match name {
            "StaticTextNumberOfUnits" => &mut self.units,
            "StaticTextNumberOfBuildings" => &mut self.buildings,
            "StaticTextNumberOfUnitsKilled" => &mut self.killed,
            "StaticTextNumberOfUnitsLost" => &mut self.lost,
            "StaticTextPlayerName" => &mut self.name,
            "WinFlag" => &mut self.flag,
            "WinGeneralPortrait" => &mut self.portrait,
            "ButtonCancel" => &mut self.cancel,
            _ => return,
        };
        *slot = Some(id);
    }
}

/// What the observer bar knows: `m_isObserverCommandBar`, `m_observerLookAtPlayer` and
/// `m_observedPlayer`, and the list's players by button.
#[derive(Debug, Default, Clone)]
pub struct Observer {
    /// `m_isObserverCommandBar`.
    pub bar: bool,
    /// Whether the bar has asked once if the local player is an observer.
    pub(crate) checked: bool,
    /// `m_observerLookAtPlayer`: the player whose info shows.
    pub look_at: Option<Int>,
    /// `m_observedPlayer`: the player whose eyes the frame shows.
    pub observed: Option<Int>,
    /// The player of each list button, and the name its tooltip shows.
    pub list: Vec<Int>,
    pub names: Vec<String>,
    /// A change of the viewer the app has not taken yet: `Some(None)` is back to the observer's
    /// own view.
    pub(crate) viewer_change: Option<Option<Int>>,
    /// The logic frame the info was last counted at.
    info_frame: Option<u32>,
}

/// A player's count of objects of the kinds (`Player::countObjects`: every set kind and none
/// of the clear kinds).
fn count_objects(sim: &SimContext, player: Int, set: &[KindOfType], clear: &[KindOfType]) -> i32 {
    let w = &sim.world;
    let mut n = 0;
    for raw in 1..w.next_object_id {
        let Some(rec) = w
            .objects
            .slot_by_id(zh_common::types::ObjectId(raw))
            .and_then(|s| w.objects.get(s))
        else {
            continue;
        };
        if rec.is_effectively_dead() != 0
            || sim.player_of_team(rec.team_id).map(|p| p.index) != Some(player)
        {
            continue;
        }
        let t = rec.thing.get_template(&sim.rules.thing_factory);
        if set.iter().all(|&k| t.is_kind_of(k) != 0) && clear.iter().all(|&k| t.is_kind_of(k) == 0)
        {
            n += 1;
        }
    }
    n
}

/// `Player::isPlayerActive`: alive and not an observer.
pub fn player_is_active(sim: &SimContext, index: Int) -> bool {
    sim.world
        .players
        .player(index)
        .is_some_and(|p| !p.observer && !p.is_dead)
}

/// The players the list shows: every playing human or computer that is not an observer, in
/// player order, as many as the list has buttons (`populateObserverList`, the network branch).
pub fn list_players(sim: &SimContext) -> Vec<Int> {
    let players = &sim.world.players;
    (1..players.player_count())
        .filter(|&i| {
            players.player(i).is_some_and(|p| {
                !p.observer
                    && p.playable_side
                    && !p.name.is_empty()
                    && matches!(
                        p.player_type,
                        zh_logic::gamelogic::global_data::PlayerType::Human
                            | zh_logic::gamelogic::global_data::PlayerType::Computer
                    )
            })
        })
        .take(OBSERVER_BUTTONS)
        .collect()
}

impl ControlBarUi {
    /// `setControlBarSchemeByPlayer`'s observer branch, once the bar has a player to ask: the
    /// bar of an inactive local player is the observer's list, with no beacon or idle worker
    /// button and the general's button disabled.
    pub(crate) fn check_observer(&mut self, sim: &SimContext) {
        if self.observer.checked {
            return;
        }
        self.observer.checked = true;
        let local = sim.world.players.local_player();
        if player_is_active(sim, local) {
            return;
        }
        self.observer.bar = true;
        // `switchToContext(CB_CONTEXT_OBSERVER_LIST)`.
        self.bar.parents = Default::default();
        self.bar.parents.observer_list = true;
        self.bar.context = ControlBarContext::ObserverList;
    }

    /// The observer bar's frame: the list, or the looked-at player's info (every half second,
    /// as `ControlBar::update` does).
    pub(crate) fn update_observer(&mut self, sim: &SimContext) {
        if !self.observer.bar {
            return;
        }
        // The buttons a player's bar has and an observer's does not.
        let w = self.windows.clone();
        self.show(w.idle_worker, false);
        self.show(w.beacon_button, false);
        if let Some(g) = w.general {
            if self
                .mgr
                .window(g)
                .has_status(zh_client_core::window::WIN_STATUS_ENABLED)
            {
                self.mgr.win_enable(g, false);
            }
        }
        if self
            .observer
            .look_at
            .is_some_and(|p| !self.valid_target(sim, p))
        {
            self.leave_info();
        }
        if self.bar.parents.observer_info {
            let frame = sim.world.frame;
            let due = self
                .observer
                .info_frame
                .map_or(true, |f| frame.wrapping_sub(f) >= 15);
            if due {
                self.observer.info_frame = Some(frame);
                self.populate_observer_info(sim);
            }
        } else {
            self.populate_observer_list(sim);
        }
    }

    fn valid_target(&self, sim: &SimContext, p: Int) -> bool {
        sim.world.players.player(p).is_some()
    }

    /// Back to the list (`ButtonCancel`, `changeObservedPlayer(nullptr)`).
    fn leave_info(&mut self) {
        if self.observer.observed.take().is_some() {
            self.observer.viewer_change = Some(None);
        }
        self.observer.look_at = None;
        self.bar.parents.observer_info = false;
        self.bar.parents.observer_list = true;
        self.bar.context = ControlBarContext::ObserverList;
        self.observer.info_frame = None;
    }

    /// A click on a window of the observer bar (`ControlBarObserverSystem`).
    pub(crate) fn observer_click(&mut self, sim: &SimContext, window: WinId) -> bool {
        if !self.observer.bar {
            return false;
        }
        let w = self.observer_windows.clone();
        if Some(window) == w.cancel && self.bar.parents.observer_info {
            self.leave_info();
            return true;
        }
        let Some(i) = w.buttons.iter().position(|b| *b == Some(window)) else {
            return false;
        };
        if self.bar.parents.observer_info {
            return false;
        }
        let Some(&player) = self.observer.list.get(i) else {
            return true;
        };
        self.observe(sim, Some(player));
        true
    }

    /// `rts::changeObservedPlayer`: the player's info shows and the frame is the player's view.
    pub fn observe(&mut self, sim: &SimContext, player: Option<Int>) {
        match player {
            Some(p) => {
                self.observer.look_at = Some(p);
                self.observer.observed = Some(p);
                self.observer.viewer_change = Some(Some(p));
                self.bar.parents.observer_list = false;
                self.bar.parents.observer_info = true;
                self.bar.context = ControlBarContext::ObserverInfo;
                self.observer.info_frame = None;
                self.populate_observer_info(sim);
            }
            None => self.leave_info(),
        }
    }

    /// `MSG_META_TOGGLE_PLAYER_OBSERVER`: with a player looked at, the frame goes to the observer's
    /// own view and back to the looked-at player's.
    pub fn toggle_observed(&mut self) {
        let Some(look) = self.observer.look_at else {
            return;
        };
        if self.observer.observed.take().is_some() {
            self.observer.viewer_change = Some(None);
        } else {
            self.observer.observed = Some(look);
            self.observer.viewer_change = Some(Some(look));
        }
    }

    /// The name of a player for the list: its display name, or its name.
    fn player_label(sim: &SimContext, p: Int) -> String {
        let Some(pl) = sim.world.players.player(p) else {
            return String::new();
        };
        let display = String::from_utf16_lossy(&pl.display_name);
        if display.is_empty() {
            pl.name.clone()
        } else {
            display
        }
    }

    /// `ControlBar::populateObserverList`.
    fn populate_observer_list(&mut self, sim: &SimContext) {
        let list = list_players(sim);
        let w = self.observer_windows.clone();
        let shown = self.bar.parents.observer_list;
        let mut names = Vec::new();
        for i in 0..OBSERVER_BUTTONS {
            let Some(&p) = list.get(i) else {
                self.set_button(w.buttons[i], false, false, ButtonLook::default());
                self.show(w.texts[i], false);
                continue;
            };
            let pl = sim.world.players.player(p).expect("a listed player");
            let image = pl
                .template_name_key
                .and_then(|k| self.art.template(sim.rules.name_keys.key_to_name(k)))
                .map(|t| t.enabled_image.clone())
                .filter(|n| !n.is_empty());
            let look = ButtonLook {
                image,
                ..ButtonLook::default()
            };
            self.set_button(w.buttons[i], shown, true, look);
            let name = Self::player_label(sim, p);
            let team = if pl.player_type == zh_logic::gamelogic::global_data::PlayerType::Computer {
                "Team:AI"
            } else {
                "Team:0"
            };
            let t = &self.text.text;
            let team_text = t.fetch(team);
            let text = t
                .get("CONTROLBAR:ObsPlayerLabel")
                .unwrap_or("%ls %ls")
                .replacen("%ls", &name, 1)
                .replacen("%ls", &team_text, 1);
            if let Some(tw) = w.texts[i] {
                self.mgr
                    .gadget_set_text(&mut zh_client_core::gadget::NoHost, tw, &text);
                self.mgr.window_mut(tw).enabled_text.color = 0xff00_0000u32 as i32 | pl.color;
            }
            self.show(w.texts[i], shown);
            names.push(name);
        }
        self.observer.list = list;
        self.observer.names = names;
    }

    /// `ControlBar::populateObserverInfoWindow`.
    fn populate_observer_info(&mut self, sim: &SimContext) {
        let Some(p) = self.observer.look_at else {
            return;
        };
        let Some(pl) = sim.world.players.player(p) else {
            return;
        };
        let w = self.observer_windows.clone();
        let units = count_objects(sim, p, &[KindOfType::Score], &[KindOfType::Structure]);
        let buildings = count_objects(sim, p, &[KindOfType::Score, KindOfType::Structure], &[])
            + count_objects(
                sim,
                p,
                &[KindOfType::ScoreCreate, KindOfType::Structure],
                &[],
            )
            + count_objects(
                sim,
                p,
                &[KindOfType::ScoreDestroy, KindOfType::Structure],
                &[],
            );
        let killed = pl.score_keeper.get_total_units_destroyed();
        let lost = pl.score_keeper.total_units_lost;
        let name = Self::player_label(sim, p);
        let mut set = |id: Option<WinId>, text: String| {
            if let Some(id) = id {
                self.mgr
                    .gadget_set_text(&mut zh_client_core::gadget::NoHost, id, &text);
            }
        };
        set(w.units, units.to_string());
        set(w.buildings, buildings.to_string());
        set(w.killed, killed.to_string());
        set(w.lost, lost.to_string());
        set(w.name, name);
        if let Some(n) = w.name {
            self.mgr.window_mut(n).enabled_text.color = 0xff00_0000u32 as i32 | pl.color;
        }
        // The faction's flag watermark.
        let flag = pl
            .template_name_key
            .and_then(|k| self.art.template(sim.rules.name_keys.key_to_name(k)))
            .map(|t| t.flag_image.clone())
            .filter(|n| !n.is_empty());
        if let Some(f) = w.flag {
            self.mgr.window_mut(f).enabled_draw[0].image = flag;
        }
        self.show(w.portrait, true);
    }

    /// The observer bar's mouse: whether the window is one of its list buttons (for a tooltip).
    pub(crate) fn observer_tip_at(&self, mx: i32, my: i32) -> Option<(String, WinId)> {
        if !self.observer.bar || !self.bar.parents.observer_list {
            return None;
        }
        for (i, b) in self.observer_windows.buttons.iter().enumerate() {
            let (Some(b), Some(name)) = (b, self.observer.names.get(i)) else {
                continue;
            };
            let win = self.mgr.window(*b);
            let (x, y) = self.mgr.win_get_screen_position(*b);
            if !win.has_status(zh_client_core::window::WIN_STATUS_HIDDEN)
                && mx >= x
                && my >= y
                && mx < x + win.size.0
                && my < y + win.size.1
            {
                return Some((name.clone(), *b));
            }
        }
        None
    }

    /// The rectangle of list button `i` when it shows.
    pub fn observer_button_rect(&self, i: usize) -> Option<(i32, i32, i32, i32)> {
        let id = (*self.observer_windows.buttons.get(i)?)?;
        let w = self.mgr.window(id);
        if w.has_status(zh_client_core::window::WIN_STATUS_HIDDEN)
            || !self.bar.parents.observer_list
        {
            return None;
        }
        let (x, y) = self.mgr.win_get_screen_position(id);
        Some((x, y, w.size.0, w.size.1))
    }

    /// The art list button `i` shows.
    pub fn observer_button_image(&self, i: usize) -> Option<&str> {
        let id = (*self.observer_windows.buttons.get(i)?)?;
        self.looks.get(&id)?.image.as_deref()
    }

    /// The rectangle of the info window's cancel button when the info shows.
    pub fn observer_cancel_rect(&self) -> Option<(i32, i32, i32, i32)> {
        let id = self.observer_windows.cancel?;
        if !self.bar.parents.observer_info {
            return None;
        }
        let w = self.mgr.window(id);
        let (x, y) = self.mgr.win_get_screen_position(id);
        Some((x, y, w.size.0, w.size.1))
    }

    /// The info window's texts: units, buildings, units killed, units lost, the player's name.
    pub fn observer_info_text(&self) -> Option<[String; 5]> {
        if !self.bar.parents.observer_info {
            return None;
        }
        let w = &self.observer_windows;
        let text = |id: Option<WinId>| {
            id.map(|i| self.mgr.static_text_get_text(i))
                .unwrap_or_default()
        };
        Some([
            text(w.units),
            text(w.buildings),
            text(w.killed),
            text(w.lost),
            text(w.name),
        ])
    }
}
