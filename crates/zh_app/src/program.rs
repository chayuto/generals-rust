//! The program: the shell's menus and the game it starts, in the order the real game has them.
//!
//! `zh-app` with no `--replay` or `--skirmish` starts here, at the main menu
//! (`GameEngine::init` ends with `TheShell->showShellMap` and `showShell`). The program owns:
//! - the [`Shell`], whose screens make [`ShellEvent`]s;
//! - the game, once a skirmish starts (`GameLogic` with the shell hidden:
//!   `Shell::hideShell`), and the setup it started from, for the quit menu's restart;
//! - the glue of the two: Escape in a game opens the quit menu (the game is paused while it is
//!   up), exit and the end of a game build the score screen's rows from the logic's score
//!   keepers (read only) and show the shell again with the score screen on top.
//!
//! A game ends for the score screen when the quit menu's exit is chosen, or a while after the
//! logic's victory conditions say the local player won or lost.
//!
//! Not done: the shell map behind the menus, the movies and the loading screen, saved games, and
//! returning to a replay or campaign (the program starts skirmishes only).

use zh_assets::client_ini::image::ImageCollection;
use zh_client_core::input::KEY_ESC;
use zh_logic::sim::SimContext;
use zh_render::{view_projection, Extras, Image, OverlayQuad, OverlayTexture, Scene, TextureKey};

use crate::app::{App, Logic, SessionLogic};
use crate::input_chain::InputEvent;
use crate::menu_text::MenuText;
use crate::options::Options;
use crate::retail::Retail;
use crate::shell::{Shell, ShellMouse, MAIN_MENU};
use crate::shell_menus::{Overlay, ScoreRow, ShellData, ShellEvent};
use crate::skirmish::SkirmishSetup;
use crate::{map_cache, render};

/// Logic frames the program waits after the victory conditions decide, before the score screen
/// (three seconds at the logic's 30 a second).
pub const GAME_OVER_DELAY_FRAMES: u32 = 90;

/// The game and the menus.
pub struct Program<'a> {
    retail: &'a Retail,
    pub shell: Shell,
    pub game: Option<App<SessionLogic<'static>>>,
    /// The setup the game was started from.
    pub setup: Option<SkirmishSetup>,
    pub size: (i32, i32),
    /// The application should end.
    pub quit: bool,
    /// The game waits while the quit menu is up.
    pub paused: bool,
    /// A resolution the options asked for, for the window to take.
    pub requested_size: Option<(i32, i32)>,
    /// The logic frame at which the victory conditions decided.
    over_since: Option<u32>,
    edge_scroll: bool,
    /// Every event the shell made, for a test to look at.
    pub seen: Vec<ShellEvent>,
    /// The menu frame's blank terrain.
    blank: Blank,
    /// Whether a game loads what drawing needs (a test of the network turns it off).
    pub draw_game: bool,
    /// The network settings of a LAN game.
    pub net_config: zh_net::NetConfig,
    /// The game that runs is a LAN game.
    lan_game: bool,
    /// The local player asked to leave a LAN game: the game ends once the network lets it go.
    leaving: bool,
}

/// The scene a menu frame is drawn over: nothing.
struct Blank {
    mesh: zh_client_core::terrain_mesh::TerrainMesh,
    atlas: Image,
    textures: std::collections::BTreeMap<TextureKey, Image>,
}

/// The shell's data from the game's files: the factions, the colours, the starting money and the
/// map list's loader.
pub fn shell_data(
    retail: &Retail,
    loader: &zh_logic::gamelogic::game_engine::GameDataLoader,
) -> ShellData {
    let read = retail.file_reader();
    let text = MenuText::load(&read);
    let mut factions = Vec::new();
    let store = &loader.stores.player_templates;
    for i in 0..store.player_template_count() {
        let Some(t) = store.get_nth_player_template(i) else {
            continue;
        };
        if t.is_playable_side() == 0 || t.is_observer() != 0 {
            continue;
        }
        let label = String::from_utf16_lossy(t.display_name());
        let name = text.fetch(&label).unwrap_or(label);
        factions.push((i, name));
    }
    let mut colors = Vec::new();
    let mut money = Vec::new();
    let mut default_money = 0;
    if let Some(m) = &loader.stores.multiplayer {
        let mut m = m.clone();
        for i in 0..m.get_num_colors() {
            if let Some(c) = m.get_color(i) {
                let name = text
                    .fetch(c.tooltip_name())
                    .unwrap_or_else(|| c.tooltip_name().to_owned());
                colors.push((name, c.color() as u32));
            }
        }
        money = m
            .starting_money_list()
            .iter()
            .map(|x| x.count_money())
            .collect();
        let default = m.default_starting_money().count_money();
        default_money = money.iter().position(|&x| x == default).unwrap_or(0);
    }
    if money.is_empty() {
        money = vec![5_000, 10_000, 20_000, 50_000];
        default_money = 1;
    }
    let fs = retail.fs.clone();
    ShellData {
        lan_factory: Some(crate::lan_menus::factory(
            zh_logic::gamelogic::game_logic::ReplayGameRules::new(loader),
        )),
        lan_name: "Player".to_owned(),
        text,
        options: Options::load(&retail.user_dir),
        user_dir: retail.user_dir.clone(),
        factions,
        colors,
        money,
        default_money,
        map_loader: Some(Box::new(move |text| map_cache::scan(&fs, text))),
        ..ShellData::default()
    }
}

impl<'a> Program<'a> {
    /// Opens the shell over the game's files and shows the main menu.
    pub fn new(retail: &'a Retail, width: i32, height: i32) -> Result<Self, String> {
        let loader = retail.loader();
        let data = shell_data(retail, &loader);
        let images: ImageCollection = loader.stores.client.images.clone();
        let shell = Shell::new(
            retail.file_reader(),
            data,
            images,
            &loader.stores.client.ui.window_transitions,
            (width, height),
        );
        let mut p = Self {
            retail,
            shell,
            game: None,
            setup: None,
            size: (width, height),
            quit: false,
            paused: false,
            requested_size: None,
            over_since: None,
            edge_scroll: false,
            seen: Vec::new(),
            draw_game: true,
            net_config: zh_net::NetConfig::default(),
            lan_game: false,
            leaving: false,
            blank: Blank {
                mesh: Default::default(),
                atlas: Image {
                    width: 1,
                    height: 1,
                    rgba: vec![0, 0, 0, 255],
                },
                textures: Default::default(),
            },
        };
        p.shell.show_shell(false);
        if p.shell.screen_count() == 0 {
            return Err(format!("the shell could not open {MAIN_MENU}"));
        }
        Ok(p)
    }

    /// Whether the shell has the mouse and the keyboard.
    pub fn menus_have_input(&self) -> bool {
        self.game.is_none() || self.shell.has_overlay()
    }

    /// The window's edge scrolling, for a game started later.
    pub fn set_edge_scroll(&mut self, on: bool) {
        self.edge_scroll = on;
        if let Some(g) = self.game.as_mut() {
            g.edge_scroll = on;
        }
    }

    /// A device event: the shell's when it has the input, the game's otherwise. Escape in a game
    /// drops a pending target mode first, as before, and opens the quit menu when there is none.
    pub fn input(&mut self, event: InputEvent) {
        if self.menus_have_input() {
            match event {
                InputEvent::MouseMove { x, y } => {
                    self.shell.mouse(ShellMouse::Move, x, y);
                }
                InputEvent::LeftDown { x, y } => {
                    self.shell.mouse(ShellMouse::LeftDown, x, y);
                }
                InputEvent::LeftUp { x, y } => {
                    self.shell.mouse(ShellMouse::LeftUp, x, y);
                }
                InputEvent::RightDown { x, y } => {
                    self.shell.mouse(ShellMouse::RightDown, x, y);
                }
                InputEvent::RightUp { x, y } => {
                    self.shell.mouse(ShellMouse::RightUp, x, y);
                }
                InputEvent::Wheel { x, y, notches } => {
                    let kind = if notches > 0 {
                        ShellMouse::WheelUp
                    } else {
                        ShellMouse::WheelDown
                    };
                    self.shell.mouse(kind, x, y);
                }
                InputEvent::KeyDown(key) => {
                    self.shell.key(key as i32);
                }
                _ => {}
            }
            self.take_events();
            return;
        }
        if let (InputEvent::KeyDown(KEY_ESC), Some(game)) = (event, self.game.as_ref()) {
            if game.ui.gui_command.is_none() && game.ui.pending_build.is_none() {
                self.open_quit_menu();
                return;
            }
        }
        if let Some(game) = self.game.as_mut() {
            game.input(event);
        }
    }

    /// `ToggleQuitMenu`: the menu opens over the game and the game waits.
    pub fn open_quit_menu(&mut self) {
        let Some(game) = self.game.as_ref() else {
            return;
        };
        self.shell.data.quit_is_replay = game.logic.is_replay();
        self.shell.open_overlay(Overlay::Quit);
        self.paused = true;
    }

    /// One client frame.
    pub fn tick(&mut self, dt: f32) -> Result<bool, String> {
        self.shell.update(dt);
        self.take_events();
        // A network game does not wait for the quit menu: the others would stall.
        let networked = self.game.as_ref().is_some_and(|g| g.logic.networked());
        if let (Some(game), true) = (self.game.as_mut(), networked || !self.paused) {
            game.tick(dt)?;
            if game.logic.net.as_ref().is_some_and(|n| n.has_left()) {
                self.end_game();
                return Ok(!self.quit);
            }
            // `DisconnectMenu`: the screen is up while the manager says so.
            if let Some(net) = game.logic.net.as_ref() {
                let screen = net.disconnect_screen().clone();
                let open = self.shell.overlay_open(Overlay::Disconnect);
                if screen.visible && !open {
                    self.shell.open_overlay(Overlay::Disconnect);
                } else if !screen.visible && open {
                    self.shell.close_overlay(Overlay::Disconnect);
                }
                self.shell.sync_disconnect(&screen);
            }
            if let Some(sim) = game.logic.sim() {
                let over = sim.world.victory_conditions.is_local_allied_victory()
                    || sim.world.victory_conditions.is_local_defeat();
                let frame = sim.world.frame;
                if over && self.over_since.is_none() {
                    self.over_since = Some(frame);
                }
                if self
                    .over_since
                    .is_some_and(|f| frame >= f + GAME_OVER_DELAY_FRAMES)
                {
                    self.end_game();
                }
            }
        }
        Ok(!self.quit)
    }

    /// Runs what the screens asked of the program.
    fn take_events(&mut self) {
        let events: Vec<ShellEvent> = std::mem::take(&mut self.shell.events);
        for e in events {
            self.seen.push(e.clone());
            match e {
                ShellEvent::Quit => self.quit = true,
                ShellEvent::StartSkirmish(setup) => {
                    if let Err(m) = self.start(setup) {
                        eprintln!("zh-app: {m}");
                    }
                }
                ShellEvent::StartLan(start) => {
                    if let Err(m) = self.start_lan(*start.0) {
                        eprintln!("zh-app: {m}");
                        self.shell.data.lan_error = Some(m);
                    }
                }
                ShellEvent::DisconnectQuit => {
                    // `TheNetwork->quitGame()` and out: the stall is why the screen is up, so
                    // the others are told at once and nothing waits for a frame.
                    if let Some(net) = self.game.as_mut().and_then(|g| g.logic.net.as_mut()) {
                        net.network_mut().con_mgr_mut().quit_game();
                    }
                    self.shell.close_overlay(Overlay::Disconnect);
                    self.end_game();
                }
                ShellEvent::DisconnectVote(position) => {
                    if let Some(net) = self.game.as_mut().and_then(|g| g.logic.net.as_mut()) {
                        let slot = zh_net::disconnect_manager::untranslated_slot_position(
                            position as i32,
                            net.local_slot,
                        );
                        net.network_mut().con_mgr_mut().vote_for_player_disconnect(slot);
                    }
                }
                ShellEvent::ResumeGame => self.paused = false,
                ShellEvent::RestartGame => {
                    if let Some(setup) = self.setup.clone() {
                        self.game = None;
                        if let Err(m) = self.start(setup) {
                            eprintln!("zh-app: {m}");
                        }
                    }
                }
                ShellEvent::ExitGame => self.leave_game(),
                ShellEvent::OptionsChanged(o) => {
                    if o.resolution != self.size {
                        self.requested_size = Some(o.resolution);
                    }
                    if let Some(g) = self.game.as_mut() {
                        g.apply_options(&o);
                    }
                }
            }
        }
    }

    /// Starts a skirmish: the shell is hidden (its stack kept) and the game takes the input.
    pub fn start(&mut self, setup: SkirmishSetup) -> Result<(), String> {
        let (w, h) = self.size;
        let mut app = self.retail.start_skirmish(&setup, w, h, true)?;
        app.edge_scroll = self.edge_scroll;
        app.apply_options(&self.shell.data.options.clone());
        self.shell.hide_shell();
        self.game = Some(app);
        self.setup = Some(setup);
        self.paused = false;
        self.over_since = None;
        Ok(())
    }

    /// Starts a LAN game over the sockets the lobby used.
    pub fn start_lan(&mut self, start: zh_net::lan::LanGameStart) -> Result<(), String> {
        let (w, h) = self.size;
        let net = self
            .shell
            .data
            .lan_net
            .unwrap_or(crate::lan_net::LanNet::Real);
        let transport = net
            .open_game()
            .map_err(|e| format!("the game socket did not open: {e}"))?;
        let network = crate::net_game::open_network(
            self.net_config.clone(),
            transport,
            start.local_ip,
            &start.users,
            start.local_slot,
        )
        .ok_or("the player list was refused")?;
        let mut app = self
            .retail
            .start_network(&start, network, w, h, self.draw_game)?;
        app.edge_scroll = self.edge_scroll;
        app.apply_options(&self.shell.data.options.clone());
        self.shell.hide_shell();
        self.game = Some(app);
        self.setup = None;
        self.paused = false;
        self.over_since = None;
        self.lan_game = true;
        self.leaving = false;
        Ok(())
    }

    /// The local player leaves the game: a network game says so to the others first, and ends
    /// when the network lets go.
    pub fn leave_game(&mut self) {
        let Some(game) = self.game.as_mut() else {
            return self.end_game();
        };
        let player = game.local_player;
        match game.logic.net.as_mut() {
            Some(net) => {
                net.leave(player);
                self.leaving = true;
                self.paused = false;
                self.shell.close_overlay(Overlay::Quit);
            }
            None => self.end_game(),
        }
    }

    /// The end of a game: the score keepers are read, the game is dropped, and the shell shows
    /// the score screen over the screens it kept.
    pub fn end_game(&mut self) {
        let rows = self
            .game
            .as_ref()
            .and_then(|g| g.logic.sim())
            .map(score_rows)
            .unwrap_or_default();
        self.game = None;
        self.shell.close_overlay(Overlay::Disconnect);
        self.paused = false;
        self.over_since = None;
        self.shell.data.score = rows;
        if std::mem::take(&mut self.lan_game) {
            // The game options screen the game started from is gone with the game.
            self.shell.pop_immediate(false);
        }
        self.leaving = false;
        self.shell.show_shell(true);
        self.shell.push("Menus/ScoreScreen.wnd", false);
    }

    /// The window's size changed.
    pub fn resize(&mut self, width: i32, height: i32) {
        if (width, height) == self.size {
            return;
        }
        self.size = (width, height);
        self.shell.resize(width, height);
        if let Some(g) = self.game.as_mut() {
            g.resize(width, height);
        }
    }

    /// A frame of the program: the game under the quit menu, or the menus over nothing.
    pub fn frame<R>(
        &mut self,
        width: u32,
        height: u32,
        f: impl FnOnce(&Scene, &Extras) -> R,
    ) -> Result<R, String> {
        let quads = self.shell.quads();
        let textures: Vec<OverlayTexture<'_>> = self.shell.overlay_textures();
        match self.game.as_mut() {
            Some(game) => {
                let over: Option<render::OverFrame<'_>> =
                    if self.shell.is_active || self.shell.has_overlay() {
                        Some((&quads, textures))
                    } else {
                        None
                    };
                render::with_frame_over(game, width, height, over, f)
            }
            None => {
                let scene = Scene {
                    mesh: &self.blank.mesh,
                    atlas: &self.blank.atlas,
                    boxes: &[],
                    objects: &[],
                    textures: &self.blank.textures,
                    view_proj: view_projection_identity(),
                    width,
                    height,
                    clear: [0.0, 0.0, 0.0],
                };
                let extras = Extras {
                    overlay: &quads,
                    overlay_textures: &textures,
                    ..Extras::default()
                };
                Ok(f(&scene, &extras))
            }
        }
    }

    /// The quads of the menus, for a test that does not draw.
    pub fn menu_quads(&mut self) -> Vec<OverlayQuad> {
        self.shell.quads()
    }
}

fn view_projection_identity() -> [[f32; 4]; 4] {
    let _ = view_projection;
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// The score screen's rows: one a player, from its `ScoreKeeper` (read only).
pub fn score_rows(sim: &SimContext) -> Vec<ScoreRow> {
    let players = &sim.world.players;
    let mut rows = Vec::new();
    for i in 0..players.player_count() {
        let Some(p) = players.player(i) else { continue };
        if i == 0 || p.observer || p.name.is_empty() || p.name.starts_with("PlyrCivilian") {
            continue;
        }
        let k = &p.score_keeper;
        let display = String::from_utf16_lossy(&p.display_name);
        rows.push(ScoreRow {
            name: if display.is_empty() {
                p.name.clone()
            } else {
                display
            },
            units_built: k.total_units_built,
            units_lost: k.total_units_lost,
            units_destroyed: k.get_total_units_destroyed(),
            buildings_built: k.total_buildings_built,
            buildings_lost: k.total_buildings_lost,
            buildings_destroyed: k.get_total_buildings_destroyed(),
            resources: k.total_money_earned,
        });
        if rows.len() == 8 {
            break;
        }
    }
    rows
}
