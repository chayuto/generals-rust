//! The control bar's general-related parts: the purchase science window
//! (`Window\GeneralsExpPoints.wnd`), the special power shortcut bar
//! (`Window\GenPowersShortcutBar<Side>.wnd`), the rank-up flash of the button that opens the
//! window, the idle worker button, the beacon button and the buttons beside the radar that the
//! control bar scheme dresses (`ControlBarScheme::updateControlBarScheme`).
//!
//! Reference (`vendor/GeneralsX/Core/GameEngine/Source/GameClient/GUI/`):
//! `ControlBar/ControlBar.cpp` (`populatePurchaseScience`, `updateContextPurchaseScience`,
//! `showPurchaseScience`, `hidePurchaseScience`, `togglePurchaseScience`, `getStarImage`,
//! `onPlayerRankChanged`, `initSpecialPowershortcutBar`, `populateSpecialPowerShortcut`,
//! `updateSpecialPowerShortcut`, `drawSpecialPowerShortcutMultiplierText`, `setPortraitByObject`
//! for the upgrade cameos), `GUICallbacks/ControlBarCallback.cpp` (`ControlBarSystem`'s
//! `GBM_SELECTED` for the general, idle worker and beacon buttons),
//! `GUICallbacks/GeneralsExpPoints.cpp` and `GameClient/InGameUI.cpp` (`selectNextIdleWorker`,
//! `updateIdleWorker`).
//!
//! Tests: `crates/zh_app/tests/retail_general.rs` (retail data).
//!
//! Differences from the reference, on purpose: the show and hide of the windows are not
//! animated (`TheTransitionHandler`), the shortcut bar is shown when it has a button to show
//! (the reference asks `canShowSpecialPowerShortcut`, which comes to the same), the idle worker
//! list is read from the simulation each frame instead of being kept by `DozerPrimaryIdleState`
//! (in object id order, where the reference's is in the order the workers went idle), and the
//! count of idle workers is not drawn on the button (the reference's `GadgetButtonSetText` for it
//! is commented out).

use std::collections::BTreeMap;

use zh_assets::wnd;
use zh_client_core::control_bar::{
    opt, ButtonId, CommandAvailability, ControlBarHost, SCIENCE_INVALID,
};
use zh_client_core::control_bar_cmd::ClickTarget;
use zh_client_core::window::{
    WinId, WIN_STATE_HILITED, WIN_STATE_SELECTED, WIN_STATUS_ENABLED, WIN_STATUS_HIDDEN,
};
use zh_client_core::window_script::create_layout;
use zh_common::types::{Int, ObjectId};
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageType};
use zh_logic::rules::kind_of::KindOfType;
use zh_logic::sim::{prelude::*, SimContext};
use zh_render::OverlayQuad;

use crate::bar_host::{power_ready, BarHost};
use crate::control_bar_ui::{ButtonLook, ControlBarUi};
use crate::host::UiState;
use crate::text_ui::WIN_STATUS_SHORTCUT_BUTTON;

/// `GeneralsExpPoints.wnd`, where the layout lives in the game's archives.
pub const EXP_WND: &str = "Window\\GeneralsExpPoints.wnd";
/// `MAX_SPECIAL_POWER_SHORTCUTS`.
pub const MAX_SHORTCUTS: usize = 11;
/// `MAX_PURCHASE_SCIENCE_RANK_1`, `_3` and `_8`.
const RANK_WINDOWS: [usize; 3] = [4, 15, 4];

/// The four images a control bar scheme gives a button (`GadgetButtonSetEnabledImage` and the
/// hilite, hilite selected and disabled ones).
#[derive(Debug, Clone, Default)]
pub(crate) struct SchemeButton {
    pub enable: String,
    pub hilite: String,
    pub pushed: String,
    pub disabled: String,
}

/// What one purchase science button shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PurchaseEntry {
    /// The rank (0, 1 or 2 for ranks 1, 3 and 8) and the window index.
    pub rank: usize,
    pub index: usize,
    pub button: Option<ButtonId>,
    pub hidden: bool,
    pub enabled: bool,
    pub owned: bool,
}

/// The state the general's windows keep between frames.
#[derive(Default)]
pub(crate) struct GeneralUi {
    // ---- the purchase science window
    pub exp_parent: Option<WinId>,
    pub rank: [Vec<Option<WinId>>; 3],
    pub points_text: Option<WinId>,
    pub title_text: Option<WinId>,
    pub progress: Option<WinId>,
    pub exit: Option<WinId>,
    pub progress_pct: i32,
    /// The bars drawn as a fill: the window and its percent.
    pub bars: BTreeMap<WinId, i32>,
    /// The text the panel windows were last given.
    pub panel_text: BTreeMap<WinId, String>,
    /// What each purchase or shortcut window of the layouts holds.
    pub win_buttons: BTreeMap<WinId, ButtonId>,
    /// The entries of the last populate, for tests and the window update.
    pub entries: Vec<PurchaseEntry>,
    // ---- the rank-up flash (`m_genStarFlash`, `m_lastFlashedAtPointValue`)
    pub star_flash: bool,
    pub flashed_at: i32,
    pub seen: Option<(Int, Int)>,
    pub blink: bool,
    // ---- the shortcut bar
    pub shortcut_name: Option<String>,
    pub shortcut_parent: Option<WinId>,
    pub shortcut_buttons: [Option<WinId>; MAX_SHORTCUTS],
    pub shortcut_parents: [Option<WinId>; MAX_SHORTCUTS],
    pub shortcut_used: usize,
    pub shortcut_cmds: [Option<ButtonId>; MAX_SHORTCUTS],
    pub shortcut_images: [Option<String>; MAX_SHORTCUTS],
    pub shortcut_text: [String; MAX_SHORTCUTS],
    pub populated_at: Option<u32>,
    pub populated_for: (usize, usize),
    /// The shortcut column's slide (`m_animateWindowManagerForGenShortcuts`).
    pub slide: ShortcutSlide,
    // ---- the buttons beside the radar
    pub idle_workers: Vec<ObjectId>,
    pub scheme_buttons: BTreeMap<WinId, SchemeButton>,
    pub scheme_applied: Option<(String, (i32, i32))>,
    /// The superweapon list was built at least once.
    pub superweapon_seen: u8,
    /// The EVA messages (`SUPERWEAPONREADY_OWN_NUKE` and the rest) the countdowns asked for
    /// since the sound last took them.
    pub eva_events: Vec<String>,
    /// How many of the world's floating money texts the interface has taken.
    pub floating_seen: usize,
}

/// `ProcessAnimateWindowSlideFromRight` of the shortcut column: it comes in from the right edge
/// of the screen (`WIN_ANIMATION_SLIDE_RIGHT`, 500 ms of the reference's registration is its
/// delay-free start), fast at first and slowing over the last 80 pixels, and goes back out the
/// same way when nothing is left to show.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ShortcutSlide {
    pub phase: SlidePhase,
    /// The window's position at rest, and where it is now.
    pub rest: (i32, i32),
    pub cur_x: f32,
    pub vel: f32,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum SlidePhase {
    /// At rest (shown) or hidden: nothing moves.
    #[default]
    Idle,
    In,
    Out,
}

/// `getDisplayWidthScaler`'s reference width.
const SLIDE_BASE_WIDTH: f32 = 800.0;

impl ShortcutSlide {
    /// `initAnimateWindow`: the window starts a display width right of its rest position.
    pub fn begin_in(&mut self, rest: (i32, i32), display_width: i32) {
        self.phase = SlidePhase::In;
        self.rest = rest;
        self.cur_x = (rest.0 + display_width) as f32;
        self.vel = -40.0 * display_width as f32 / SLIDE_BASE_WIDTH;
    }

    /// `reverseAnimateWindow` begun: the velocity turns round.
    pub fn begin_out(&mut self) {
        self.phase = SlidePhase::Out;
        self.vel = -self.vel;
    }

    /// One `updateAnimateWindow` or `reverseAnimateWindow` of `delta` frames. Returns the
    /// window's new x and whether the movement is over.
    pub fn step(&mut self, delta: f32, display_width: i32) -> (i32, bool) {
        let scaler = display_width as f32 / SLIDE_BASE_WIDTH;
        let (max_vel, threshold) = (-40.0 * scaler, 80.0 * scaler);
        let end = self.rest.0 as f32;
        let start = end + display_width as f32;
        match self.phase {
            SlidePhase::Idle => (self.rest.0, true),
            SlidePhase::In => {
                self.cur_x += self.vel * delta;
                if self.cur_x < end {
                    self.cur_x = end;
                    self.phase = SlidePhase::Idle;
                    return (self.rest.0, true);
                }
                if self.cur_x - end <= threshold {
                    self.vel *= 0.67f32.powf(delta);
                }
                if self.vel >= -1.0 {
                    self.vel = -1.0;
                }
                (self.cur_x as i32, false)
            }
            SlidePhase::Out => {
                self.cur_x += self.vel * delta;
                if self.cur_x > start {
                    self.cur_x = start;
                    return (start as i32, true);
                }
                if self.cur_x - end <= threshold {
                    self.vel *= (2.0f32 - 0.67).powf(delta);
                } else {
                    self.vel = -max_vel;
                }
                if self.vel > -max_vel {
                    self.vel = -max_vel;
                }
                (self.cur_x as i32, false)
            }
        }
    }
}

impl GeneralUi {
    fn new() -> Self {
        Self {
            flashed_at: -1,
            ..Self::default()
        }
    }
}

/// `Window\<name>`, read and made into windows for the manager.
pub(crate) fn read_layout(
    ui: &mut ControlBarUi,
    mgr: &mut zh_client_core::window::WindowManager,
    path: &str,
    name: &str,
) -> bool {
    let Some(bytes) = (ui.read)(path) else {
        return false;
    };
    let Ok(file) = wnd::parse(&bytes) else {
        return false;
    };
    create_layout(mgr, name, &file, &ui.lexicon, &mut ui.names).is_ok()
}

impl ControlBarUi {
    /// The logic's event logs were drained: the floating money texts start again from 0.
    pub fn events_drained(&mut self) {
        self.gen.floating_seen = 0;
    }

    /// `ControlBar::init`'s `winCreateLayout("GeneralsExpPoints.wnd")`.
    pub(crate) fn create_exp_layout(&mut self, mgr: &mut zh_client_core::window::WindowManager) {
        read_layout(self, mgr, EXP_WND, "GeneralsExpPoints.wnd");
    }

    /// Finds the windows of the purchase science layout, hides it (`m_scienceLayout->hide(TRUE)`)
    /// and forgets the shortcut bar (it is made again for the player's template).
    pub(crate) fn find_general_windows(&mut self) {
        let old = std::mem::take(&mut self.gen);
        let mut g = GeneralUi::new();
        g.star_flash = old.star_flash;
        g.flashed_at = old.flashed_at;
        g.seen = old.seen;
        g.rank = std::array::from_fn(|r| vec![None; RANK_WINDOWS[r]]);
        let mut stack: Vec<WinId> = self.mgr.top_level().to_vec();
        while let Some(id) = stack.pop() {
            let w = self.mgr.window(id);
            stack.extend(w.children.iter().copied());
            let Some(name) = w.name.strip_prefix("GeneralsExpPoints.wnd:") else {
                continue;
            };
            match name {
                "GenExpParent" => g.exp_parent = Some(id),
                "StaticTextRankPointsAvailable" => g.points_text = Some(id),
                "StaticTextTitle" => g.title_text = Some(id),
                "ProgressBarExperience" => g.progress = Some(id),
                "ButtonExit" => g.exit = Some(id),
                _ => {
                    for (r, prefix) in [
                        "ButtonRank1Number",
                        "ButtonRank3Number",
                        "ButtonRank8Number",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if let Some(i) = name
                            .strip_prefix(prefix)
                            .and_then(|n| n.parse::<usize>().ok())
                            .filter(|&i| i < RANK_WINDOWS[r])
                        {
                            g.rank[r][i] = Some(id);
                        }
                    }
                }
            }
        }
        if let Some(p) = g.exp_parent {
            self.mgr.win_hide(p, true);
            for win in g.rank.iter().flatten().flatten() {
                self.mgr.win_hide(*win, true);
            }
        }
        self.gen = g;
    }

    /// Whether the purchase science window is up.
    pub fn purchase_science_shown(&self) -> bool {
        self.gen
            .exp_parent
            .is_some_and(|p| !self.mgr.window(p).has_status(WIN_STATUS_HIDDEN))
    }

    /// `ControlBar::showPurchaseScience`.
    pub fn show_purchase_science(&mut self) {
        let Some(p) = self.gen.exp_parent else { return };
        self.gen.star_flash = false;
        if self.mgr.window(p).has_status(WIN_STATUS_HIDDEN) {
            self.mgr.win_hide(p, false);
        }
    }

    /// `ControlBar::hidePurchaseScience`.
    pub fn hide_purchase_science(&mut self) {
        if let Some(p) = self.gen.exp_parent {
            if !self.mgr.window(p).has_status(WIN_STATUS_HIDDEN) {
                self.mgr.win_hide(p, true);
            }
        }
    }

    /// `ControlBar::togglePurchaseScience`.
    pub fn toggle_purchase_science(&mut self) {
        if self.purchase_science_shown() {
            self.hide_purchase_science();
        } else {
            self.show_purchase_science();
        }
    }

    /// The window of a purchase science button, by rank (0, 1, 2) and index.
    pub fn purchase_window_rect(&self, rank: usize, index: usize) -> Option<(i32, i32, i32, i32)> {
        let win = (*self.gen.rank.get(rank)?.get(index)?)?;
        let (x, y) = self.mgr.win_get_screen_position(win);
        let (w, h) = self.mgr.window(win).size;
        Some((x, y, w, h))
    }

    /// What the purchase buttons showed at the last update.
    pub fn purchase_entries(&self) -> &[PurchaseEntry] {
        &self.gen.entries
    }

    /// The window of the button that opens the purchase window.
    pub fn general_button_rect(&self) -> Option<(i32, i32, i32, i32)> {
        let win = self.windows.general?;
        let (x, y) = self.mgr.win_get_screen_position(win);
        let (w, h) = self.mgr.window(win).size;
        Some((x, y, w, h))
    }

    /// Whether the general button is flashing (a rank was gained and the window not opened).
    pub fn general_button_flashing(&self) -> bool {
        self.gen.star_flash
    }

    /// The idle worker button's window rectangle.
    pub fn idle_worker_rect(&self) -> Option<(i32, i32, i32, i32)> {
        let win = self.windows.idle_worker?;
        let (x, y) = self.mgr.win_get_screen_position(win);
        let (w, h) = self.mgr.window(win).size;
        Some((x, y, w, h))
    }

    /// The text of the under construction panel (`UnderConstructionDesc`).
    pub fn construction_text(&self) -> Option<&str> {
        self.gen
            .panel_text
            .get(&self.windows.construction_desc?)
            .map(String::as_str)
    }

    /// The cancel construction button: its window rectangle when it is shown.
    pub fn cancel_construction_rect(&self) -> Option<(i32, i32, i32, i32)> {
        let win = self.windows.cancel_construction?;
        let w = self.mgr.window(win);
        if w.has_status(WIN_STATUS_HIDDEN) {
            return None;
        }
        let (x, y) = self.mgr.win_get_screen_position(win);
        Some((x, y, w.size.0, w.size.1))
    }

    /// `InGameUI::getIdleWorkerCount`.
    pub fn idle_worker_count(&self) -> usize {
        self.gen.idle_workers.len()
    }

    /// Whether the idle worker button is enabled.
    pub fn idle_worker_enabled(&self) -> bool {
        self.windows
            .idle_worker
            .is_some_and(|w| self.mgr.window(w).has_status(WIN_STATUS_ENABLED))
    }

    /// The shortcut bar's buttons: the window index, the command button it shows, whether it is
    /// shown and whether it is enabled.
    pub fn shortcut_buttons(&self) -> Vec<(usize, ButtonId, bool, bool)> {
        (0..MAX_SHORTCUTS)
            .filter_map(|i| {
                let win = self.gen.shortcut_buttons[i]?;
                let bid = self.gen.shortcut_cmds[i]?;
                let w = self.mgr.window(win);
                Some((
                    i,
                    bid,
                    !w.has_status(WIN_STATUS_HIDDEN) && self.shortcut_parent_shown(),
                    w.has_status(WIN_STATUS_ENABLED),
                ))
            })
            .collect()
    }

    /// The unit upgrade slots shown: the slot and whether its upgrade is in place (enabled).
    pub fn upgrade_cameos(&self) -> Vec<(usize, bool)> {
        self.windows
            .upgrade
            .iter()
            .enumerate()
            .filter_map(|(i, w)| {
                let w = self.mgr.window((*w)?);
                (!w.has_status(WIN_STATUS_HIDDEN)).then(|| (i, w.has_status(WIN_STATUS_ENABLED)))
            })
            .collect()
    }

    fn shortcut_parent_shown(&self) -> bool {
        self.gen
            .shortcut_parent
            .is_some_and(|p| !self.mgr.window(p).has_status(WIN_STATUS_HIDDEN))
    }

    /// The window rectangle of shortcut button `i`.
    pub fn shortcut_button_rect(&self, i: usize) -> Option<(i32, i32, i32, i32)> {
        let win = (*self.gen.shortcut_buttons.get(i)?)?;
        let (x, y) = self.mgr.win_get_screen_position(win);
        let (w, h) = self.mgr.window(win).size;
        Some((x, y, w, h))
    }

    /// The scheme of the player's side (`setControlBarSchemeByPlayer`).
    fn scheme_for_side(&self) -> Option<zh_assets::client_ini::ui::ControlBarScheme> {
        self.schemes
            .values()
            .find(|s| !s.side.is_empty() && s.side.eq_ignore_ascii_case(&self.side))
            .or_else(|| self.schemes.get("default"))
            .cloned()
    }

    /// `ControlBarScheme::updateControlBarScheme` for the buttons beside the radar: their images
    /// and where they sit.
    fn apply_scheme_buttons(&mut self) {
        let key = (self.side.clone(), self.size);
        if self.gen.scheme_applied.as_ref() == Some(&key) {
            return;
        }
        let Some(s) = self.scheme_for_side() else {
            return;
        };
        self.gen.scheme_applied = Some(key);
        let (mx, my) = (
            self.size.0 as f32 / s.screen_creation_res.x.max(1) as f32,
            self.size.1 as f32 / s.screen_creation_res.y.max(1) as f32,
        );
        let w = self.windows.clone();
        let list = [
            (
                w.general,
                (s.general_ul, s.general_lr),
                [
                    &s.general_button_enable,
                    &s.general_button_hightlited,
                    &s.general_button_pushed,
                    &s.general_button_disabled,
                ],
            ),
            (
                w.idle_worker,
                (s.worker_ul, s.worker_lr),
                [
                    &s.idle_worker_button_enable,
                    &s.idle_worker_button_hightlited,
                    &s.idle_worker_button_pushed,
                    &s.idle_worker_button_disabled,
                ],
            ),
            (
                w.beacon_button,
                (s.beacon_ul, s.beacon_lr),
                [
                    &s.beacon_button_enable,
                    &s.beacon_button_hightlited,
                    &s.beacon_button_pushed,
                    &s.beacon_button_disabled,
                ],
            ),
            (
                w.options,
                (s.options_ul, s.options_lr),
                [
                    &s.options_button_enable,
                    &s.options_button_hightlited,
                    &s.options_button_pushed,
                    &s.options_button_disabled,
                ],
            ),
        ];
        for (win, (ul, lr), images) in list {
            let Some(win) = win else { continue };
            let (px, py) = self
                .mgr
                .window(win)
                .parent
                .map_or((0, 0), |p| self.mgr.win_get_screen_position(p));
            self.mgr.win_set_position(
                win,
                (ul.x as f32 * mx) as i32 - px,
                (ul.y as f32 * my) as i32 - py,
            );
            self.mgr.win_set_size(
                win,
                ((lr.x - ul.x) as f32 * mx) as i32,
                ((lr.y - ul.y) as f32 * my) as i32,
            );
            self.gen.scheme_buttons.insert(
                win,
                SchemeButton {
                    enable: images[0].clone(),
                    hilite: images[1].clone(),
                    pushed: images[2].clone(),
                    disabled: images[3].clone(),
                },
            );
        }
    }

    /// Draws the windows of this module that draw themselves: the scheme buttons and the
    /// experience bar of the purchase window. Returns whether `id` was one of them.
    pub(crate) fn draw_general_window(
        &mut self,
        id: WinId,
        (x, y, width, height): (i32, i32, i32, i32),
        out: &mut Vec<OverlayQuad>,
    ) -> bool {
        let rect = [x as f32, y as f32, (x + width) as f32, (y + height) as f32];
        if let Some(sb) = self.gen.scheme_buttons.get(&id).cloned() {
            let w = self.mgr.window(id);
            let name = if !w.has_status(WIN_STATUS_ENABLED) {
                sb.disabled
            } else if w.state & WIN_STATE_SELECTED != 0 {
                sb.pushed
            } else if w.state & WIN_STATE_HILITED != 0 {
                sb.hilite
            } else if Some(id) == self.windows.general && self.gen.star_flash && self.gen.blink {
                // `getStarImage`: the enabled image alternates with the highlighted one.
                sb.hilite
            } else {
                sb.enable
            };
            out.extend(self.image_quad(&name, rect, [1.0; 4]));
            return true;
        }
        if let Some(pct) = self.gen.bars.get(&id).copied() {
            out.push(OverlayQuad::fill(
                rect[0],
                rect[1],
                width as f32,
                height as f32,
                [0.04, 0.05, 0.08, 0.9],
            ));
            let fill = width as f32 * pct.clamp(0, 100) as f32 / 100.0;
            if fill > 0.0 {
                out.push(OverlayQuad::fill(
                    rect[0],
                    rect[1],
                    fill,
                    height as f32,
                    [0.25, 0.65, 1.0, 0.95],
                ));
            }
            out.extend(OverlayQuad::open(
                rect[0],
                rect[1],
                width as f32,
                height as f32,
                1.0,
                [0.0, 0.0, 0.0, 0.8],
            ));
            return true;
        }
        false
    }

    /// A click on one of the windows of this module. `None`: it is not one of them.
    pub(crate) fn general_click(
        &mut self,
        sim: &SimContext,
        ui: &mut UiState,
        window: WinId,
    ) -> Option<Vec<GameMessage>> {
        let w = self.windows.clone();
        if Some(window) == w.general {
            self.toggle_purchase_science();
            return Some(Vec::new());
        }
        if Some(window) == self.gen.exit {
            self.hide_purchase_science();
            return Some(Vec::new());
        }
        if Some(window) == w.idle_worker {
            return Some(self.select_next_idle_worker(sim, ui));
        }
        // The beacon's buttons (`ControlBarSystem`): clear the text, or delete the beacon.
        if Some(window) == w.beacon_clear && self.multiplayer {
            self.clear_beacon_text();
            return Some(Vec::new());
        }
        if Some(window) == w.beacon_delete && self.multiplayer {
            return Some(vec![GameMessage::new(
                GameMessageType::MsgRemoveBeacon,
                sim.world.players.local_player(),
            )]);
        }
        if Some(window) == w.beacon_button {
            // `ControlBarSystem`: a beacon is placed in a multiplayer game by the next click.
            if self.multiplayer {
                let host = BarHost {
                    sim,
                    ui,
                    art: &self.art,
                };
                if let Some(b) = host.find_button("Command_PlaceBeacon") {
                    ui.gui_command = Some(b);
                }
            }
            return Some(Vec::new());
        }
        let bid = *self.gen.win_buttons.get(&window)?;
        let mut host = BarHost {
            sim,
            ui,
            art: &self.art,
        };
        Some(
            self.bar
                .process_command_ui(&mut host, ClickTarget::Button(bid))
                .messages,
        )
    }

    /// `InGameUI::selectNextIdleWorker`.
    fn select_next_idle_worker(&mut self, sim: &SimContext, ui: &mut UiState) -> Vec<GameMessage> {
        let list = &self.gen.idle_workers;
        let Some(&first) = list.first() else {
            return Vec::new();
        };
        let pick = if ui.selected.len() == 1 {
            // The one after the selected worker, wrapping; the first if a non-worker is selected.
            match list.iter().position(|&o| o == ui.selected[0]) {
                Some(i) => list[(i + 1) % list.len()],
                None => first,
            }
        } else {
            first
        };
        ui.selected = vec![pick];
        let mut msg = GameMessage::new(GameMessageType::MsgCreateSelectedGroup, 0);
        msg.append_boolean_argument(1);
        msg.append_object_id_argument(pick);
        self.pending_look_at = sim
            .world
            .objects
            .slot_by_id(pick)
            .and_then(|s| sim.world.objects.get(s))
            .map(|r| {
                let p = r.thing.get_position();
                zh_common::math::Coord3D::new(p.x, p.y, p.z)
            });
        vec![msg]
    }

    /// The workers of the local player that stand idle (`DozerPrimaryIdleState`).
    fn find_idle_workers(sim: &SimContext) -> Vec<ObjectId> {
        let local = sim.world.players.local_player();
        let Some(team) = sim.world.players.player(local).and_then(|p| p.default_team) else {
            return Vec::new();
        };
        let mut out: Vec<ObjectId> = sim
            .controlling_player_objects(team)
            .into_iter()
            .filter_map(|slot| {
                let rec = sim.world.objects.get(slot)?;
                let t = rec.thing.get_template(&sim.rules.thing_factory);
                (t.is_kind_of(KindOfType::Dozer) != 0
                    && rec.is_effectively_dead() == 0
                    && sim.ai_is_idle(slot) != 0)
                    .then_some(rec.id)
            })
            .collect();
        out.sort();
        out
    }

    /// The per frame part of this module: the general's windows follow the player.
    pub(crate) fn update_general(&mut self, sim: &SimContext, ui: &mut UiState, client_frame: u32) {
        let local = sim.world.players.local_player();
        let Some(player) = sim.world.players.player(local) else {
            return;
        };
        let (rank, points) = (player.rank_level, player.science_purchase_points);
        let sciences = player.sciences.len();
        // `onPlayerRankChanged` and `onPlayerSciencePurchasePointsChanged`.
        if self.gen.seen.is_some_and(|s| s != (rank, points)) {
            self.gen.star_flash = true;
        }
        self.gen.seen = Some((rank, points));
        // `getStarImage`.
        if self.gen.flashed_at > points || points <= 0 {
            self.gen.star_flash = false;
        } else {
            self.gen.flashed_at = points;
        }
        self.gen.blink = (client_frame / 15) % 2 == 1;
        self.apply_scheme_buttons();

        // The idle worker button: enabled when there is a worker to pick.
        self.gen.idle_workers = Self::find_idle_workers(sim);
        if let Some(b) = self.windows.idle_worker {
            let want = !self.gen.idle_workers.is_empty();
            if self.mgr.window(b).has_status(WIN_STATUS_ENABLED) != want {
                self.mgr.win_enable(b, want);
            }
        }
        // The beacon button: only in a multiplayer game.
        if let Some(b) = self.windows.beacon_button {
            if self.mgr.window(b).has_status(WIN_STATUS_ENABLED) != self.multiplayer {
                self.mgr.win_enable(b, self.multiplayer);
            }
        }
        self.update_superweapons(sim, client_frame);
        self.update_floating_text(sim);
        self.update_upgrade_cameos(sim, ui);
        self.update_panels(sim);
        if self.purchase_science_shown() {
            self.update_purchase_science(sim, ui);
        }
        self.update_shortcut_bar(sim, ui, client_frame, sciences);
    }

    /// `InGameUI::addFloatingText` for each cash the logic showed since the last frame
    /// (`AutoDepositUpdate`, the supply center dock): `GUI:AddCash` in the owner's colour with
    /// an alpha of 230, and `updateFloatingText` once per logic frame.
    fn update_floating_text(&mut self, sim: &SimContext) {
        let w = &sim.world;
        let list = &w.floating_money_texts;
        if list.len() < self.gen.floating_seen {
            // Another game: what floated is gone.
            self.gen.floating_seen = 0;
            self.in_game_ui.clear_floating_text();
        }
        for (id, pos, amount) in &list[self.gen.floating_seen..] {
            let Some(rec) = w.objects.slot_by_id(*id).and_then(|s| w.objects.get(s)) else {
                continue;
            };
            let Some(owner) = sim.player_of_team(rec.team_id) else {
                continue;
            };
            let text = self
                .text
                .text
                .format_one("GUI:AddCash", "+$%d", &amount.to_string());
            let color = (owner.color as u32 & 0x00FF_FFFF) | (230 << 24);
            self.in_game_ui.add_floating_text(&text, *pos, color, w.frame, true);
        }
        self.gen.floating_seen = list.len();
        self.in_game_ui.update_floating_text(w.frame);
    }

    /// The superweapon countdowns (`InGameUI::addSuperweapon` from the special power module's
    /// creation, `postDraw`'s update): every structure with a shared, public timer power the
    /// owner holds the science for.
    fn update_superweapons(&mut self, sim: &SimContext, client_frame: u32) {
        let w = &sim.world;
        if client_frame % 15 == 0 || self.gen.superweapon_seen == 0 {
            self.gen.superweapon_seen = 1;
            let igu = &mut self.in_game_ui;
            // The list is made again, and a power that was ready keeps having told so.
            let mut told = std::collections::BTreeSet::new();
            for (player, map) in igu.superweapons.iter().enumerate() {
                for (name, list) in map {
                    for info in list.iter().filter(|i| i.eva_ready_played) {
                        told.insert((player, name.clone(), info.id));
                    }
                }
            }
            for map in igu.superweapons.iter_mut() {
                map.clear();
            }
            for raw in 1..w.next_object_id {
                let id = ObjectId(raw);
                let Some(rec) = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s)) else {
                    continue;
                };
                let t = rec.thing.get_template(&sim.rules.thing_factory);
                if t.is_kind_of(KindOfType::Structure) == 0 {
                    continue;
                }
                let Some(owner) = sim.player_of_team(rec.team_id) else {
                    continue;
                };
                for (ms, mask) in &rec.behaviors {
                    if !mask.contains(zh_logic::arena::FacetMask::SPECIAL_POWER) {
                        continue;
                    }
                    let Some(facet) = w.modules.payload(*ms).and_then(|p| p.as_special_power())
                    else {
                        continue;
                    };
                    let ctx = w.modules.meta(*ms).context(*ms);
                    let pid = facet.get_special_power_id(sim, ctx);
                    let Some(tmpl) = sim
                        .rules
                        .special_power_store
                        .find_special_power_template_by_id(pid)
                    else {
                        continue;
                    };
                    if tmpl.has_public_timer() == 0 || tmpl.is_shared_n_sync() == 0 {
                        continue;
                    }
                    let science = tmpl.required_science();
                    let hidden = science != SCIENCE_INVALID && !owner.has_science(science);
                    igu.add_superweapon(
                        owner.index as usize,
                        tmpl.name(),
                        id,
                        hidden,
                        0xFF00_0000 | (owner.color as u32 & 0x00FF_FFFF),
                        true,
                    );
                    if told.contains(&(owner.index as usize, tmpl.name().to_owned(), id)) {
                        if let Some(info) = igu
                            .superweapons
                            .get_mut(owner.index as usize)
                            .and_then(|m| m.get_mut(tmpl.name()))
                            .and_then(|l| l.iter_mut().find(|i| i.id == id))
                        {
                            info.eva_ready_played = true;
                        }
                    }
                }
            }
        }
        let frame = w.frame;
        let status = |id: ObjectId, name: &str| {
            let slot = w.objects.slot_by_id(id);
            let rec = slot.and_then(|s| w.objects.get(s));
            let power = sim
                .rules
                .special_power_store
                .find_special_power_template(name)
                .and_then(|t| power_ready(sim, slot?, t.id()));
            zh_client_core::in_game_ui::SuperweaponStatus {
                exists: rec.is_some(),
                under_construction: rec.is_some_and(|r| {
                    r.status.test(
                        zh_logic::rules::object_status_types::ObjectStatusType::UnderConstruction
                            .as_i32(),
                    ) != 0
                }),
                has_module: power.is_some(),
                is_ready: power.is_some_and(|p| p.ready),
                ready_frame: power.map_or(0, |p| p.ready_frame),
            }
        };
        let events = self.in_game_ui.update_superweapons(frame, &status);
        for zh_client_core::in_game_ui::SuperweaponEvent::ReadyEva { power, id, .. } in events {
            if let Some(message) = superweapon_ready_message(sim, &power, id) {
                self.gen.eva_events.push(message);
            }
        }
    }

    /// Sets a window's text when it changed.
    fn set_panel_text(&mut self, win: Option<WinId>, text: String) {
        let Some(win) = win else { return };
        if self.gen.panel_text.get(&win) != Some(&text) {
            self.mgr
                .gadget_set_text(&mut zh_client_core::gadget::NoHost, win, &text);
            self.gen.panel_text.insert(win, text);
        }
    }

    /// The under construction panel and the OCL timer panel
    /// (`ControlBarUnderConstruction.cpp`, `ControlBarOCLTimer.cpp`): the cancel or sell button
    /// the context chose, the percent text and the timer's text and bar.
    fn update_panels(&mut self, sim: &SimContext) {
        let parents = self.bar.parents;
        let w = self.windows.clone();
        let pairs = [
            (
                w.cancel_construction,
                self.bar.cancel_construction_button,
                parents.under_construction,
            ),
            (w.ocl_sell, self.bar.ocl_button, parents.ocl_timer),
        ];
        for (win, button, shown) in pairs {
            let Some(win) = win else { continue };
            let name = button
                .and_then(|b| sim.rules.command_store.button(b))
                .map(|b| b.name.clone());
            let image = name
                .as_deref()
                .and_then(|n| self.art.image(n))
                .map(str::to_owned);
            self.set_button(
                Some(win),
                shown && button.is_some(),
                true,
                ButtonLook {
                    image,
                    ..ButtonLook::default()
                },
            );
            if let Some(b) = button {
                self.gen.win_buttons.insert(win, b);
            }
        }
        if parents.under_construction {
            // The string is `Building: %.0f%%` in the retail table (a float conversion).
            let pct = self.bar.displayed_construct_percent.to_string();
            let text = self
                .text
                .text
                .fetch("CONTROLBAR:UnderConstructionDesc")
                .replacen("%.0f", &pct, 1)
                .replacen("%d", &pct, 1)
                .replace("%%", "%");
            self.set_panel_text(w.construction_desc, text);
        }
        if parents.ocl_timer {
            if let Some((seconds, percent)) = self.bar.ocl_timer {
                let (m, s) = (seconds / 60, seconds % 60);
                let label = if s < 10 {
                    "CONTROLBAR:OCLTimerDescWithPadding"
                } else {
                    "CONTROLBAR:OCLTimerDesc"
                };
                let fmt = self.text.text.fetch(label);
                let text = fmt
                    .replacen("%d", &m.to_string(), 1)
                    .replacen("%d", &s.to_string(), 1);
                self.set_panel_text(w.ocl_text, text);
                if let Some(bar) = w.ocl_progress {
                    self.gen.bars.insert(bar, (percent * 100.0) as i32);
                }
            }
        }
    }

    /// The unit upgrade slots of the selected object (`setPortraitByObject`).
    fn update_upgrade_cameos(&mut self, sim: &SimContext, ui: &UiState) {
        let obj = ui
            .selected
            .first()
            .and_then(|&id| sim.world.objects.slot_by_id(id))
            .and_then(|s| sim.world.objects.get(s));
        let local = sim.world.players.local_player();
        let windows = self.windows.upgrade;
        for (i, win) in windows.iter().enumerate() {
            let Some(win) = *win else { continue };
            let mut shown = false;
            let mut look = ButtonLook::default();
            if let (Some(rec), true) = (obj, self.bar.portrait.is_some()) {
                let t = rec.thing.get_template(&sim.rules.thing_factory);
                let name = t.get_upgrade_cameo_name(i);
                let ut = (!name.is_empty())
                    .then(|| {
                        sim.rules
                            .upgrade_center
                            .lookup_upgrade(name, &sim.rules.name_keys)
                    })
                    .flatten();
                if let Some(ut) = ut {
                    shown = true;
                    look.image = self.art.upgrade_image(name).map(str::to_owned);
                    let mask = ut.upgrade_mask();
                    let object_has = rec.upgrades_completed.test_for_any(mask) != 0;
                    let player_has = sim
                        .world
                        .players
                        .player(local)
                        .is_some_and(|p| p.upgrades_completed.test_for_any(mask) != 0);
                    look.enabled = object_has || player_has;
                    look.always_color = false;
                }
            }
            let enabled = look.enabled;
            self.set_button(Some(win), shown, enabled, look);
        }
    }

    /// `populatePurchaseScience` and `updateContextPurchaseScience`.
    fn update_purchase_science(&mut self, sim: &SimContext, ui: &mut UiState) {
        let host = BarHost {
            sim,
            ui,
            art: &self.art,
        };
        let local = sim.world.players.local_player();
        let (Some(player), Some(t)) = (sim.world.players.player(local), host.template().cloned())
        else {
            return;
        };
        let store = &sim.rules.science_store;
        let mut entries = Vec::new();
        let mut images: BTreeMap<(usize, usize), Option<String>> = BTreeMap::new();
        for (r, set_name) in [&t.rank1, &t.rank3, &t.rank8].into_iter().enumerate() {
            let set = host.command_set(set_name);
            for i in 0..RANK_WINDOWS[r] {
                let mut e = PurchaseEntry {
                    rank: r,
                    index: i,
                    hidden: true,
                    ..Default::default()
                };
                let button = set
                    .as_ref()
                    .and_then(|s| s.get(i).copied().flatten())
                    .and_then(|b| host.button(b).map(|cb| (b, cb)));
                if let Some((bid, cb)) = button.filter(|(_, cb)| !cb.has(opt::SCRIPT_ONLY)) {
                    e.button = Some(bid);
                    e.hidden = false;
                    images.insert((r, i), self.art.image(&cb.name).map(str::to_owned));
                    if let Some(&st) = cb.sciences.first() {
                        if player.sciences_disabled.contains(&st) {
                            e.enabled = false;
                        } else if player.sciences_hidden.contains(&st) {
                            e.hidden = true;
                        } else {
                            e.enabled = !player.has_science(st)
                                && store.player_has_prereqs_for_science(player, st)
                                && store.get_science_purchase_cost(st)
                                    <= player.science_purchase_points;
                            e.owned = player.has_science(st);
                            if !store.player_has_root_prereqs_for_science(player, st) {
                                e.hidden = true;
                            }
                        }
                    }
                }
                entries.push(e);
            }
        }
        let skill = player.skill_points;
        let span = player.level_up.wrapping_sub(player.level_down);
        let pct = if span > 0 {
            ((skill - player.level_down) as i64 * 100 / span as i64) as i32
        } else {
            0
        };
        let (points, rank_level) = (player.science_purchase_points, player.rank_level);
        let _ = host;
        self.gen.progress_pct = pct;
        if let Some(p) = self.gen.progress {
            self.gen.bars.insert(p, pct);
        }
        for e in &entries {
            let Some(win) = self.gen.rank[e.rank][e.index] else {
                continue;
            };
            let look = ButtonLook {
                image: images.get(&(e.rank, e.index)).cloned().flatten(),
                always_color: e.owned,
                ..ButtonLook::default()
            };
            self.set_button(Some(win), !e.hidden, e.enabled, look);
            if let Some(b) = e.button {
                self.gen.win_buttons.insert(win, b);
            }
        }
        self.gen.entries = entries;
        if let Some(w) = self.gen.points_text {
            self.mgr
                .gadget_set_text(&mut zh_client_core::gadget::NoHost, w, &points.to_string());
        }
        if let Some(w) = self.gen.title_text {
            let text = self.text.text.fetch(&format!("SCIENCE:Rank{rank_level}"));
            self.mgr
                .gadget_set_text(&mut zh_client_core::gadget::NoHost, w, &text);
        }
    }

    /// `initSpecialPowershortcutBar`: makes the layout for the player's template.
    fn init_shortcut_bar(&mut self, name: &str) {
        let g = &mut self.gen;
        g.shortcut_name = Some(name.to_owned());
        g.shortcut_parent = None;
        g.shortcut_buttons = [None; MAX_SHORTCUTS];
        g.shortcut_parents = [None; MAX_SHORTCUTS];
        g.shortcut_cmds = [None; MAX_SHORTCUTS];
        g.populated_at = None;
        let mut mgr = std::mem::replace(
            &mut self.mgr,
            zh_client_core::window::WindowManager::new(self.size.0, self.size.1),
        );
        let ok = read_layout(self, &mut mgr, &format!("Window\\{name}"), name);
        self.mgr = mgr;
        if !ok {
            return;
        }
        let mut stack: Vec<WinId> = self.mgr.top_level().to_vec();
        let prefix = format!("{name}:");
        while let Some(id) = stack.pop() {
            let w = self.mgr.window(id);
            stack.extend(w.children.iter().copied());
            let Some(n) = w.name.strip_prefix(&prefix) else {
                continue;
            };
            if n == "GenPowersShortcutBarParent" {
                self.gen.shortcut_parent = Some(id);
            } else if let Some(i) = n
                .strip_prefix("ButtonCommand")
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|i| (1..=MAX_SHORTCUTS).contains(i))
            {
                self.gen.shortcut_buttons[i - 1] = Some(id);
            } else if let Some(i) = n
                .strip_prefix("ButtonParent")
                .and_then(|n| n.parse::<usize>().ok())
                .filter(|i| (1..=MAX_SHORTCUTS).contains(i))
            {
                self.gen.shortcut_parents[i - 1] = Some(id);
            }
        }
        for i in 0..MAX_SHORTCUTS {
            if let Some(b) = self.gen.shortcut_buttons[i] {
                self.mgr.win_set_status(b, WIN_STATUS_SHORTCUT_BUTTON);
            }
        }
        if let Some(p) = self.gen.shortcut_parent {
            self.mgr.win_hide(p, true);
        }
    }

    /// `populateSpecialPowerShortcut` and `updateSpecialPowerShortcut`.
    fn update_shortcut_bar(
        &mut self,
        sim: &SimContext,
        ui: &mut UiState,
        frame: u32,
        sciences: usize,
    ) {
        let wanted = {
            let host = BarHost {
                sim,
                ui,
                art: &self.art,
            };
            host.template()
                .filter(|t| !t.shortcut_window.is_empty() && t.shortcut_count > 0)
                .map(|t| {
                    (
                        t.shortcut_window.clone(),
                        t.shortcut_set.clone(),
                        t.shortcut_count,
                    )
                })
        };
        let Some((window, set_name, count)) = wanted else {
            return;
        };
        if self.gen.shortcut_name.as_deref() != Some(window.as_str()) {
            self.init_shortcut_bar(&window);
        }
        if self.gen.shortcut_parent.is_none() {
            return;
        }
        let used = (count as usize).min(MAX_SHORTCUTS);
        // Populate when the interface is dirty (the selection, the sciences) and now and then
        // for the objects that gain or lose a power.
        let dirty = self
            .gen
            .populated_at
            .map_or(true, |f| frame.wrapping_sub(f) >= 30)
            || self.gen.populated_for != (ui.selected.len(), sciences);
        let mut host = BarHost {
            sim,
            ui,
            art: &self.art,
        };
        let local = sim.world.players.local_player();
        if dirty {
            let set = host.command_set(&set_name);
            let mut cmds = [None; MAX_SHORTCUTS];
            let mut images: [Option<String>; MAX_SHORTCUTS] = Default::default();
            let mut current = 0;
            for i in 0..used {
                let Some(bid) = set.as_ref().and_then(|s| s.get(i).copied().flatten()) else {
                    continue;
                };
                let Some(b) = host.button(bid) else { continue };
                let mut image = self.art.image(&b.name).map(str::to_owned);
                if b.has(opt::NEED_UPGRADE) {
                    // Radar van scan and the like: only with the upgrade.
                    let has =
                        b.upgrade
                            .and_then(|u| {
                                let ut = sim
                                    .rules
                                    .upgrade_center
                                    .templates()
                                    .iter()
                                    .find(|t| t.upgrade_name_key().0 as u32 == u)?;
                                sim.world.players.player(local).map(|p| {
                                    p.upgrades_completed.test_for_any(ut.upgrade_mask()) != 0
                                })
                            })
                            .unwrap_or(false);
                    if !has {
                        continue;
                    }
                }
                if b.has(opt::NEED_SPECIAL_POWER_SCIENCE) {
                    let Some(power) = b.special_power else {
                        continue;
                    };
                    if host.most_ready_power_object(power as u32).is_none() {
                        continue;
                    }
                    if b.power_required_science != SCIENCE_INVALID {
                        if !host.local_has_science(b.power_required_science) {
                            continue;
                        }
                        // The best science of the button's chain the player has, and the image
                        // of the purchase button for it.
                        let mut best = None;
                        for &s in &b.sciences {
                            if host.local_has_science(s) {
                                best = Some(s);
                            } else {
                                break;
                            }
                        }
                        if let Some(s) = best {
                            let Some(pb) = host.purchase_button_for_science(s) else {
                                continue;
                            };
                            if let Some(pcb) = host.button(pb) {
                                image = self.art.image(&pcb.name).map(str::to_owned).or(image);
                            }
                        }
                    }
                } else if b.command
                    == zh_logic::rules::command_button::GuiCommandType::SelectAllUnitsOfType
                {
                    let Some(thing) = b.thing else { continue };
                    if zh_client_core::control_bar_cmd::CommandUiHost::local_objects_equivalent_to(
                        &host, thing,
                    )
                    .is_empty()
                    {
                        continue;
                    }
                }
                if current >= MAX_SHORTCUTS || self.gen.shortcut_buttons[current].is_none() {
                    continue;
                }
                cmds[current] = Some(bid);
                images[current] = image;
                current += 1;
            }
            self.gen.shortcut_cmds = cmds;
            self.gen.shortcut_images = images;
            self.gen.shortcut_used = current;
            self.gen.populated_at = Some(frame);
            self.gen.populated_for = (host.ui.selected.len(), sciences);
        }
        // `updateSpecialPowerShortcut`: each shown button's availability.
        struct Slot {
            win: WinId,
            parent: Option<WinId>,
            bid: ButtonId,
            hidden: bool,
            enabled: bool,
            always_color: bool,
            clock: Option<Int>,
            image: Option<String>,
            text: String,
        }
        let mut slots = Vec::new();
        for i in 0..MAX_SHORTCUTS {
            let (Some(win), Some(bid)) = (self.gen.shortcut_buttons[i], self.gen.shortcut_cmds[i])
            else {
                continue;
            };
            let Some(b) = host.button(bid) else { continue };
            let mut s = Slot {
                win,
                parent: self.gen.shortcut_parents[i],
                bid,
                hidden: false,
                enabled: true,
                always_color: false,
                clock: None,
                image: self.gen.shortcut_images[i].clone(),
                text: String::new(),
            };
            let availability = if let Some(power) = b.special_power {
                let obj = host
                    .most_ready_power_object(power as u32)
                    .and_then(|o| host.object(o));
                // The count of ready powers of the type, shown when more than one is.
                let team = host.ui.selected.len();
                let _ = team;
                let ready = host_ready_count(sim, local, power as u32);
                if ready > 1 {
                    s.text = ready.to_string();
                }
                let (a, pct) = self
                    .bar
                    .get_command_availability(&host, &b, obj.as_ref(), false);
                s.clock = pct;
                a
            } else {
                CommandAvailability::Available
            };
            match availability {
                CommandAvailability::Hidden => s.hidden = true,
                CommandAvailability::Restricted => s.enabled = false,
                CommandAvailability::NotReady => s.enabled = false,
                CommandAvailability::CantAfford => {
                    s.enabled = false;
                    s.always_color = true;
                }
                _ => {}
            }
            slots.push((i, s));
        }
        let any_shown = slots.iter().any(|(_, s)| !s.hidden);
        for i in 0..MAX_SHORTCUTS {
            if slots.iter().any(|(j, _)| *j == i) {
                continue;
            }
            for w in [self.gen.shortcut_buttons[i], self.gen.shortcut_parents[i]]
                .into_iter()
                .flatten()
            {
                self.show(Some(w), false);
            }
        }
        for (i, s) in slots {
            self.gen.win_buttons.insert(s.win, s.bid);
            self.show(s.parent, !s.hidden);
            let look = ButtonLook {
                image: s.image,
                clock_percent: s.clock,
                always_color: s.always_color,
                ..ButtonLook::default()
            };
            self.set_button(Some(s.win), !s.hidden, s.enabled, look);
            if self.gen.shortcut_text[i] != s.text {
                self.mgr
                    .gadget_set_text(&mut zh_client_core::gadget::NoHost, s.win, &s.text);
                self.gen.shortcut_text[i] = s.text;
            }
        }
        if let Some(p) = self.gen.shortcut_parent {
            // `canShowSpecialPowerShortcut`: a button that selects all units of a type, or an
            // object of the player with a shortcut power (a shown button), and the local player
            // is not an observer (`updateSpecialPowerShortcut` hides the column for one).
            let can_show = any_shown && crate::observer_ui::player_is_active(sim, local);
            self.slide_shortcut(p, can_show);
        }
    }

    /// The tooltips of the shown promotion and shortcut buttons: the labels of the command button
    /// each window holds (`populateBuildTooltipLayout`).
    pub(crate) fn refresh_window_tips(&mut self, sim: &SimContext) {
        use zh_client_core::window::WIN_STATUS_HIDDEN;
        self.win_tips.clear();
        let held: Vec<(WinId, ButtonId)> = self.gen.win_buttons.iter().map(|(w, b)| (*w, *b)).collect();
        for (win, bid) in held {
            // Shown: the window and every window above it.
            let mut at = Some(win);
            let mut shown = true;
            while let Some(id) = at {
                let w = self.mgr.window(id);
                if w.has_status(WIN_STATUS_HIDDEN) {
                    shown = false;
                    break;
                }
                at = w.parent;
            }
            if !shown {
                continue;
            }
            let Some(button) = sim.rules.command_store.button(bid as _) else {
                continue;
            };
            let Some((name, description)) = self.art.labels(&button.name) else {
                continue;
            };
            if name.is_empty() {
                continue;
            }
            self.win_tips.insert(
                win,
                crate::control_bar_ui::Tip {
                    name_label: name.to_owned(),
                    description_label: description.to_owned(),
                    cost: None,
                },
            );
        }
    }

    /// `updateSpecialPowerShortcut`'s show and hide with the slide: a column that can show comes
    /// in from the right, one that cannot goes back out and is hidden when it is gone.
    fn slide_shortcut(&mut self, parent: WinId, can_show: bool) {
        use zh_client_core::window::WIN_STATUS_HIDDEN;
        let width = self.size.0;
        let hidden = self.mgr.window(parent).has_status(WIN_STATUS_HIDDEN);
        let delta = self.frame_ratio.clamp(0.05, 4.0);
        let slide = &mut self.gen.slide;
        if can_show && hidden {
            // `showSpecialPowerShortcut` then `animateSpecialPowerShortcut(TRUE)`.
            let rest = if slide.phase == SlidePhase::Out {
                slide.rest
            } else {
                self.mgr.window(parent).region.0
            };
            slide.begin_in(rest, width);
            self.mgr.win_set_position(parent, rest.0 + width, rest.1);
            self.show(Some(parent), true);
            return;
        }
        if !can_show && !hidden && slide.phase == SlidePhase::Idle {
            // `animateSpecialPowerShortcut(FALSE)` once the column has finished moving in.
            slide.rest = self.mgr.window(parent).region.0;
            slide.cur_x = slide.rest.0 as f32;
            slide.vel = -1.0;
            slide.begin_out();
        }
        if slide.phase == SlidePhase::Idle {
            return;
        }
        let out = slide.phase == SlidePhase::Out;
        let (x, done) = slide.step(delta, width);
        let y = slide.rest.1;
        self.mgr.win_set_position(parent, x, y);
        if done && out {
            // The column is gone: hidden, and its rest position kept for the next time.
            let rest = self.gen.slide.rest;
            self.gen.slide.phase = SlidePhase::Idle;
            self.show(Some(parent), false);
            self.mgr.win_set_position(parent, rest.0, rest.1);
        }
    }
}

/// `Player::countReadyShortcutSpecialPowersOfType`: how many of the player's objects hold the
/// power ready.
fn host_ready_count(sim: &SimContext, player: Int, power: u32) -> usize {
    let Some(team) = sim
        .world
        .players
        .player(player)
        .and_then(|p| p.default_team)
    else {
        return 0;
    };
    sim.controlling_player_objects(team)
        .into_iter()
        .filter(|&slot| {
            sim.world
                .objects
                .get(slot)
                .is_some_and(|r| r.is_effectively_dead() == 0 && r.is_disabled() == 0)
                && power_ready(sim, slot, power).is_some_and(|r| r.ready)
        })
        .count()
}

/// The EVA message of a power that became ready (`InGameUI::postDraw`): the line for the
/// particle cannon, the neutron missile and the scud storm, said for the local player's own,
/// an ally's (neutral counts) or an enemy's.
pub fn superweapon_ready_message(sim: &SimContext, power: &str, id: ObjectId) -> Option<String> {
    use zh_logic::rules::special_power_types::SpecialPowerType as T;
    let kind = match sim
        .rules
        .special_power_store
        .find_special_power_template(power)?
        .special_power_type()
    {
        T::ParticleUplinkCannon | T::SupwParticleUplinkCannon | T::LazrParticleUplinkCannon => {
            "PARTICLECANNON"
        }
        T::NeutronMissile | T::NukeNeutronMissile | T::SupwNeutronMissile => "NUKE",
        T::ScudStorm => "SCUDSTORM",
        _ => return None,
    };
    let w = &sim.world;
    let rec = w.objects.slot_by_id(id).and_then(|s| w.objects.get(s))?;
    let owner = sim.player_of_team(rec.team_id).map(|p| p.index);
    let local = w.players.local_player();
    let who = if owner == Some(local) {
        "OWN"
    } else if w
        .players
        .player(local)
        .map_or(zh_common::types::Relationship::Neutral, |p| {
            p.relationship(Some(rec.team_id), owner)
        })
        != zh_common::types::Relationship::Enemies
    {
        "ALLY"
    } else {
        "ENEMY"
    };
    Some(format!("SUPERWEAPONREADY_{who}_{kind}"))
}

impl ControlBarUi {
    /// The beacon's text entry shows and has the keyboard.
    pub fn beacon_entry_focused(&self) -> bool {
        self.beacon_editing
            && self.windows.beacon_edit.is_some_and(|e| {
                self.mgr.win_get_focus() == Some(e) && !self.mgr.is_hidden(e)
            })
    }

    /// `ButtonClearBeaconText`: the entry is emptied.
    pub fn clear_beacon_text(&mut self) {
        if let Some(entry) = self.windows.beacon_edit {
            self.mgr
                .text_entry_set_text(&mut zh_client_core::gadget::NoHost, entry, "");
        }
    }

    /// The text in the beacon's entry.
    pub fn beacon_text(&self) -> String {
        self.windows
            .beacon_edit
            .map(|e| self.mgr.text_entry_get_text(e))
            .unwrap_or_default()
    }

    /// A key pressed while the beacon's entry has the keyboard: a printable one is typed,
    /// backspace takes a character off, enter finishes the edit (`GEM_EDIT_DONE` of
    /// `ControlBarSystem`: `MSG_SET_BEACON_TEXT` with the text and a terminating null).
    pub fn beacon_key(
        &mut self,
        key: u8,
        shift: bool,
        one_selected: bool,
        player: Int,
    ) -> Vec<GameMessage> {
        use zh_client_core::input::{Keyboard, KEY_BACKSPACE, KEY_ENTER};
        let Some(entry) = self.windows.beacon_edit else {
            return Vec::new();
        };
        let mut text = self.mgr.text_entry_get_text(entry);
        if key == KEY_ENTER {
            if !one_selected {
                return Vec::new();
            }
            let mut m = GameMessage::new(GameMessageType::MsgSetBeaconText, player);
            for c in text.encode_utf16() {
                m.append_wide_char_argument(c);
            }
            m.append_wide_char_argument(0);
            return vec![m];
        }
        if key == KEY_BACKSPACE {
            text.pop();
        } else if let Some(c) = char::from_u32(
            u32::from(Keyboard::new().get_printable_key(key, i32::from(shift))),
        )
        .filter(|c| !c.is_control())
        {
            text.push(c);
        }
        self.mgr
            .text_entry_set_text(&mut zh_client_core::gadget::NoHost, entry, &text);
        Vec::new()
    }
}
