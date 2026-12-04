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
//! Movies outside a game belong to the program ([`Program::movies`]): the intro (the logo, then
//! the sizzle reel, skipped by Escape or a click) before the main menu, a campaign mission's
//! briefing movie and the final victory movie. A movie takes the screen and the input; its sound
//! goes to an output of its own that exists while it plays.
//!
//! Not done: the shell map behind the menus and the loading screen, and returning to a replay
//! (the program starts skirmishes and campaign missions).

use zh_assets::client_ini::image::ImageCollection;
use zh_client_core::input::KEY_ESC;
use zh_logic::rules::kind_of::KindOfType;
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

/// Logic frames the program waits after the victory conditions decide, before it ends the game
/// itself, for a game whose scripts never do: the `MultiplayerScripts.scb` scripts raise the
/// window and the end game timer well within it (thirty seconds at the logic's 30 a second).
pub const GAME_OVER_DELAY_FRAMES: u32 = 900;

/// The game and the menus.
pub struct Program<'a> {
    retail: &'a Retail,
    pub shell: Shell,
    pub game: Option<App<SessionLogic<'static>>>,
    /// The setup the game was started from.
    pub setup: Option<SkirmishSetup>,
    /// `TheGlobalData->m_shellMapName` when `ShellMapOn`: the map that runs behind the menus.
    shell_map_name: Option<String>,
    /// The shell map's game, ticked and drawn behind the menus while no game runs.
    pub shell_game: Option<App<SessionLogic<'static>>>,
    /// The shell map was asked for (the application's start), so it comes back after a game.
    shell_map_wanted: bool,
    /// The frames the replay that plays holds (`None`: the game is not a replay).
    replay_frames: Option<u32>,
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
    /// The game that runs is a campaign mission (`TheCampaignManager` has the campaign).
    pub campaign_game: bool,
    /// Seconds left of the briefing screen, while it is up (or being brought up).
    pub briefing_wait: Option<f32>,
    /// The local player asked to leave a LAN game: the game ends once the network lets it go.
    leaving: bool,
    /// The movies outside a game: the intro, the campaign's briefing and victory movies.
    pub movies: Option<crate::movie_ui::MovieHost>,
    /// The sound output the movies play on while one is up (`--mute` and the headless runs have
    /// none, or a null one).
    movie_output: Option<zh_audio::AudioOutput>,
    /// The speech volume the movies follow (`AudioSettings`).
    speech_volume: f32,
    /// The audio INI stores, until the first menu sound builds the manager from them.
    menu_audio: Option<crate::sound::AudioData>,
    /// The sound the menus play (`TheAudio->addAudioEvent` outside a game), opened on the first
    /// event when sound is on.
    pub menu_sound: Option<crate::sound::AppSound>,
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
    // The kinds the map scan needs of the map's objects (`ParseObjectDataChunk`): the templates
    // that are tech buildings or supply sources on the preview, by name.
    let mut preview_kinds: std::collections::BTreeMap<String, map_cache::PreviewKind> =
        std::collections::BTreeMap::new();
    for t in loader.rules.thing_factory.templates_in_first_order() {
        let kind = if t.is_kind_of(KindOfType::TechBuilding) != 0 {
            map_cache::PreviewKind::Tech
        } else if t.is_kind_of(KindOfType::SupplySourceOnPreview) != 0 {
            map_cache::PreviewKind::Supply
        } else {
            continue;
        };
        preview_kinds.insert(t.get_name().to_owned(), kind);
    }
    ShellData {
        lan_factory: Some(crate::lan_menus::factory(
            zh_logic::gamelogic::game_logic::ReplayGameRules::new(loader),
        )),
        lan_name: "Player".to_owned(),
        replay_rules: Some(zh_logic::gamelogic::game_logic::ReplayGameRules::new(loader)),
        text,
        options: Options::load(&retail.user_dir),
        user_dir: retail.user_dir.clone(),
        factions,
        colors,
        money,
        default_money,
        map_loader: Some(Box::new(move |text| {
            map_cache::scan(&fs, text, &|name| preview_kinds.get(name).copied())
        })),
        campaign: crate::campaign::CampaignManager::new(&loader.stores.client.campaigns),
        generals: loader
            .stores
            .client
            .challenge_generals
            .position
            .iter()
            .map(|persona| crate::campaign_menus::GeneralInfo {
                persona: persona.clone(),
                template: store.get_template_num_by_name(
                    &persona.str_player_template_name,
                    &loader.rules.name_keys,
                ),
            })
            .collect(),
        ..ShellData::default()
    }
}

impl<'a> Program<'a> {
    /// Opens the shell over the game's files and shows the main menu.
    pub fn new(retail: &'a Retail, width: i32, height: i32) -> Result<Self, String> {
        let loader = retail.loader();
        let data = shell_data(retail, &loader);
        let images: ImageCollection = loader.stores.client.images.clone();
        let movies = crate::movie_ui::MovieHost::new(
            retail.game_dir.clone(),
            loader
                .stores
                .client
                .videos
                .iter()
                .map(|(name, v)| (name.clone(), v.filename.clone()))
                .collect(),
        );
        let speech_volume = loader.stores.client.audio_settings.default_speech_volume;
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
            replay_frames: None,
            shell_map_name: (loader.rules.global_data.shell_map_on != 0)
                .then(|| loader.rules.global_data.shell_map_name.clone()),
            shell_game: None,
            shell_map_wanted: false,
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
            campaign_game: false,
            briefing_wait: None,
            leaving: false,
            movies: Some(movies),
            movie_output: None,
            speech_volume,
            menu_audio: Some(crate::sound::AudioData {
                settings: loader.stores.client.audio_settings.clone(),
                misc: loader.stores.client.misc_audio.clone(),
                events: loader.stores.client.audio_events.clone(),
                track_names: loader.stores.client.track_names.clone(),
                eva: loader.stores.client.eva_events.clone(),
            }),
            menu_sound: None,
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
        // The windows' text: the string table, the language's fonts and the header templates.
        let mut text = crate::text_ui::TextUi::new(
            crate::text_ui::GameText::load(&*retail.file_reader()),
            loader.stores.client.language.clone(),
            (width, height),
        );
        text.header_templates = loader.stores.client.ui.header_templates.clone();
        p.shell.text = Some(text);
        p.shell.show_shell(false);
        if p.shell.screen_count() == 0 {
            return Err(format!("the shell could not open {MAIN_MENU}"));
        }
        Ok(p)
    }

    /// `Shell::showShellMap`: the shell map's game starts and runs behind the menus, with no
    /// player's input and no control bar, its scripts moving the camera. A game that starts
    /// takes its place; the end of that game brings it back.
    pub fn start_shell_map(&mut self) -> Result<(), String> {
        let Some(map) = self.shell_map_name.clone() else {
            return Ok(());
        };
        self.shell_map_wanted = true;
        let (w, h) = self.size;
        let mut app = self.retail.start_mission(
            &map,
            crate::campaign::Difficulty::Normal,
            None,
            w,
            h,
            true,
        )?;
        // Nobody plays it: everything is seen, and none of the interface is up.
        app.set_viewer(None);
        app.control_bar = None;
        app.radar = None;
        self.shell_game = Some(app);
        Ok(())
    }

    /// `Intro`: the logo and the sizzle reel play before the main menu, until they end or are
    /// skipped.
    pub fn start_intro(&mut self) {
        if let Some(m) = self.movies.as_mut() {
            m.play_intro();
        }
    }

    /// A movie takes the screen and the input (the intro, a briefing's movie).
    pub fn movie_up(&self) -> bool {
        self.movies.as_ref().is_some_and(|m| m.is_modal())
    }

    /// One client frame of the movies outside a game: the sound output opens when a movie is
    /// queued and closes when none is left.
    fn update_movies(&mut self, dt: f32) {
        let Some(movies) = self.movies.as_mut() else {
            return;
        };
        if movies.is_busy() && movies.audio.is_none() && self.retail.audio.enabled {
            let output = if self.retail.audio.null_output {
                Ok(zh_audio::AudioOutput::null(44100))
            } else {
                zh_audio::AudioOutput::open()
            };
            match output {
                Ok(output) => {
                    output.set_master(self.retail.audio.master);
                    movies.audio = Some(Box::new(crate::movie_sound::MixerMovieSink::new(
                        std::sync::Arc::clone(&output.mixer),
                        self.speech_volume,
                    )));
                    self.movie_output = Some(output);
                }
                Err(e) => eprintln!("zh-app: no sound for the movies: {e}"),
            }
        }
        movies.set_speech_volume(self.speech_volume);
        movies.update(dt);
        // Nothing here waits for a movie to end (the scripts' movies are the game's).
        movies.take_completed();
        if let Some(out) = self.movie_output.as_mut() {
            out.advance_null(dt);
        }
        if !movies.is_busy() && self.movie_output.is_some() {
            movies.audio = None;
            self.movie_output = None;
        }
    }

    /// `TheAudio->addAudioEvent( &AudioEventRTS( name ) )` from a menu: the event plays on the
    /// menu sound, which opens on the first one (nothing plays with sound off).
    fn play_menu_sound(&mut self, name: &str) {
        if !self.retail.audio.enabled || name.is_empty() {
            return;
        }
        if self.menu_sound.is_none() {
            let Some(data) = self.menu_audio.take() else {
                return;
            };
            let output = if self.retail.audio.null_output {
                Ok(zh_audio::AudioOutput::null(44100))
            } else {
                zh_audio::AudioOutput::open()
            };
            match output {
                Ok(output) => {
                    self.menu_sound = Some(crate::sound::AppSound::new(
                        data,
                        std::sync::Arc::clone(&self.retail.fs),
                        output,
                        &self.retail.audio,
                        1,
                    ));
                }
                Err(e) => eprintln!("zh-app: no sound for the menus: {e}"),
            }
        }
        if let Some(sound) = self.menu_sound.as_mut() {
            sound
                .manager
                .add_audio_event(&zh_audio::AudioEventRTS::new(name));
            // `TheAudio->update()`: the event starts now.
            sound.manager.update(0.0, &|_| None);
        }
    }

    /// One client frame of the menus' sound (a finished event frees its channel).
    fn update_menu_sound(&mut self, dt: f32) {
        if let Some(sound) = self.menu_sound.as_mut() {
            sound.manager.update(dt * 1000.0, &|_| None);
            sound.output.advance_null(dt);
        }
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
        // A movie outside a game takes every event; Escape or a click skips it.
        if let Some(movies) = self.movies.as_mut() {
            if movies.input(&event) {
                return;
            }
        }
        // A click or a key ends the briefing.
        if self.briefing_wait.is_some()
            && matches!(event, InputEvent::LeftUp { .. } | InputEvent::KeyDown(_))
            && self
                .shell
                .top()
                .is_some_and(|s| s.kind == crate::shell_menus::Kind::Briefing)
        {
            self.skip_briefing();
            return;
        }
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
        self.shell.data.quit_can_save = !game.logic.is_replay()
            && !self.campaign_game
            && !game.logic.networked()
            && game.logic.setup.is_some();
        self.shell.data.quit_is_network = game.logic.networked();
        self.shell.data.quit_player_active = game
            .logic
            .sim()
            .is_none_or(|sim| crate::observer_ui::player_is_active(sim, game.local_player));
        self.shell.data.game_label = game
            .logic
            .setup
            .as_ref()
            .map(|s| s.map.clone())
            .unwrap_or_default();
        self.shell.open_overlay(Overlay::Quit);
        self.paused = true;
    }

    /// One client frame.
    pub fn tick(&mut self, dt: f32) -> Result<bool, String> {
        self.update_movies(dt);
        self.update_menu_sound(dt);
        self.shell.update(dt);
        self.take_events();
        self.tick_briefing(dt);
        if self.game.is_some() {
            self.shell_game = None;
        } else if let Some(shell_game) = self.shell_game.as_mut() {
            if let Err(m) = shell_game.tick(dt) {
                eprintln!("zh-app: the shell map stopped: {m}");
                self.shell_game = None;
            }
        }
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
            // A replay ends with its recording.
            if let Some(frames) = self.replay_frames {
                if game.logic.frame() > frames {
                    self.end_game();
                }
                return Ok(!self.quit);
            }
            // A campaign mission ends when its scripts say so (`Victory`, `Defeat`, the end
            // game timer): the skirmish victory conditions do not apply.
            if self.campaign_game {
                if game.logic.session.state.scripts.exit_requested {
                    self.end_game();
                }
                return Ok(!self.quit);
            }
            // A skirmish ends as a mission does: the multiplayer scripts' `VICTORY` and `DEFEAT`
            // (raised by the victory conditions) put the window up and start the end game timer,
            // which exits the game.
            if game.logic.session.state.scripts.exit_requested {
                self.end_game();
                return Ok(!self.quit);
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
                ShellEvent::PlaySound(name) => self.play_menu_sound(&name),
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
                ShellEvent::StartCampaign => self.begin_campaign_mission(false),
                ShellEvent::ContinueCampaign => self.begin_campaign_mission(true),
                ShellEvent::LeaveCampaign => {
                    self.shell.data.campaign.set_campaign("");
                    self.shell.data.score_campaign = None;
                    self.campaign_game = false;
                }
                ShellEvent::SaveGame(name) => {
                    if let Some(game) = self.game.as_mut() {
                        let result = game.save_game_as(&name);
                        game.save_message = Some(crate::saves::message(result));
                    }
                }
                ShellEvent::LoadGame(path) => {
                    if let Err(m) = self.load_saved(&path) {
                        eprintln!("zh-app: {m}");
                    }
                }
                ShellEvent::PlayReplay(path) => {
                    if let Err(m) = self.start_replay(&path) {
                        eprintln!("zh-app: {m}");
                    }
                }
                ShellEvent::ResumeGame => self.paused = false,
                ShellEvent::RestartGame if self.campaign_game => {
                    self.game = None;
                    self.launch_mission();
                }
                ShellEvent::RestartGame => {
                    if let Some(setup) = self.setup.clone() {
                        self.game = None;
                        if let Err(m) = self.start(setup) {
                            eprintln!("zh-app: {m}");
                        }
                    }
                }
                ShellEvent::ExitGame => self.leave_game(),
                ShellEvent::Surrender => {
                    self.paused = false;
                    if let Some(g) = self.game.as_mut() {
                        g.send_surrender();
                    }
                }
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
        app.save_dir = Some(crate::saves::save_dir(&self.shell.data.user_dir));
        self.shell.hide_shell();
        self.game = Some(app);
        self.replay_frames = None;
        self.campaign_game = false;
        self.shell.data.score_campaign = None;
        self.setup = Some(setup);
        self.paused = false;
        self.over_since = None;
        Ok(())
    }

    /// `TheGameState->loadGame`: over a game the game is replaced by the saved one; from the
    /// shell the saved game's skirmish is started first, and the file is read into it.
    pub fn load_saved(&mut self, path: &std::path::Path) -> Result<(), String> {
        if self.game.is_none() {
            let text = std::fs::read_to_string(path.with_extension("setup"))
                .map_err(|e| format!("the saved game has no setup beside it: {e}"))?;
            let setup = SkirmishSetup::from_text(&text)?;
            if self
                .shell
                .top()
                .is_some_and(|s| s.kind == crate::shell_menus::Kind::SaveLoad)
            {
                self.shell.pop_immediate(false);
            }
            self.start(setup)?;
        }
        let game = self.game.as_mut().ok_or("no game to load into")?;
        let result = game.load_game_from(path);
        self.paused = false;
        self.over_since = None;
        result
    }

    /// `RecorderClass::playbackFile`: the replay plays in the app, the shell hidden.
    pub fn start_replay(&mut self, path: &std::path::Path) -> Result<(), String> {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        // The game keeps reading the recording for as long as it plays: the bytes are kept for
        // the rest of the run.
        let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        let (w, h) = self.size;
        let (mut app, frames) = self.retail.start_replay(bytes, w, h, true)?;
        app.edge_scroll = self.edge_scroll;
        app.apply_options(&self.shell.data.options.clone());
        app.save_dir = Some(crate::saves::save_dir(&self.shell.data.user_dir));
        self.shell.hide_shell();
        self.game = Some(app);
        self.setup = None;
        self.campaign_game = false;
        self.shell.data.score_campaign = None;
        self.replay_frames = Some(frames);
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
        if self.campaign_game {
            self.finish_campaign_mission();
        }
        self.game = None;
        self.replay_frames = None;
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
        // The shell map runs again behind the score screen.
        if self.shell_game.is_none() && self.shell_map_name.is_some() && self.shell_map_wanted {
            if let Err(m) = self.start_shell_map() {
                eprintln!("zh-app: {m}");
            }
        }
    }

    /// `StartCampaign` and `ContinueCampaign`: the briefing of the current mission comes up, and
    /// the mission loads when the player has seen it. After a mission the score screen is on the
    /// stack and goes first.
    fn begin_campaign_mission(&mut self, from_score: bool) {
        if self.shell.data.campaign.current_mission().is_none() {
            return;
        }
        self.game = None;
        if from_score {
            self.shell.pop_immediate(false);
        }
        if self.shell.data.campaign.is_challenge() {
            // The challenge has its own load screen (not ported): straight to the match.
            self.launch_mission();
            return;
        }
        self.shell.data.briefing = Some(crate::campaign_menus::briefing_of(&self.shell.data));
        self.shell.push("Menus/SinglePlayerLoadScreen.wnd", from_score);
        self.briefing_wait = Some(crate::campaign_menus::BRIEFING_SECONDS);
        // The mission's `IntroMovie` (the load screen's video in the reference) plays first.
        let label = self
            .shell
            .data
            .campaign
            .current_mission()
            .map(|m| m.movie_label.clone());
        if let (Some(movies), Some(label)) = (self.movies.as_mut(), label) {
            movies.play_campaign_movie(&label);
        }
    }

    /// Starts one mission of a campaign as the menus do after the difficulty is chosen: the
    /// campaign and mission become current and `StartCampaign` runs (the briefing comes up, or
    /// the match starts at once for a challenge, played as the general whose campaign it is).
    /// Returns false when the campaign or the mission is not in the INI files.
    pub fn start_campaign_mission(
        &mut self,
        campaign: &str,
        mission: &str,
        difficulty: crate::campaign::Difficulty,
    ) -> bool {
        let data = &mut self.shell.data;
        data.campaign.set_campaign_and_mission(campaign, mission);
        data.campaign.difficulty = difficulty;
        if let Some(g) = data
            .generals
            .iter()
            .find(|g| g.persona.str_campaign.eq_ignore_ascii_case(campaign))
        {
            data.campaign.challenge_template = g.template;
        }
        if data.campaign.current_mission().is_none() {
            return false;
        }
        self.begin_campaign_mission(false);
        true
    }

    /// Counts the briefing down once it is the top screen, and starts the mission after it.
    fn tick_briefing(&mut self, dt: f32) {
        let Some(left) = self.briefing_wait else {
            return;
        };
        // The briefing's time starts when its movie has ended.
        if self.movies.as_ref().is_some_and(|m| m.is_busy()) {
            return;
        }
        let up = self
            .shell
            .top()
            .is_some_and(|s| s.kind == crate::shell_menus::Kind::Briefing);
        if !up {
            return;
        }
        if left - dt <= 0.0 {
            self.skip_briefing();
        } else {
            self.briefing_wait = Some(left - dt);
        }
    }

    /// A click or a key on the briefing (and the test hook): the mission loads now.
    pub fn skip_briefing(&mut self) {
        if self.briefing_wait.take().is_some() {
            self.shell.data.briefing = None;
            self.launch_mission();
        }
    }

    /// Loads the current mission's map and plays it: the shell is hidden, the briefing popped.
    pub fn launch_mission(&mut self) {
        if let Some(movies) = self.movies.as_mut() {
            movies.cancel();
        }
        let campaign = &self.shell.data.campaign;
        let (map, difficulty) = (campaign.current_map(), campaign.difficulty);
        let (w, h) = self.size;
        let template = self
            .shell
            .data
            .campaign
            .is_challenge()
            .then_some(self.shell.data.campaign.challenge_template);
        let result = self
            .retail
            .start_mission(&map, difficulty, template, w, h, self.draw_game);
        if self
            .shell
            .top()
            .is_some_and(|s| s.kind == crate::shell_menus::Kind::Briefing)
        {
            self.shell.pop_immediate(false);
        }
        match result {
            Ok(mut app) => {
                app.edge_scroll = self.edge_scroll;
                app.apply_options(&self.shell.data.options.clone());
                self.shell.hide_shell();
                self.game = Some(app);
                self.setup = None;
                self.campaign_game = true;
                self.shell.data.score_campaign = None;
                self.paused = false;
                self.over_since = None;
            }
            Err(m) => eprintln!("zh-app: {m}"),
        }
    }

    /// The end of a mission, before the game is dropped: what the scripts said decides the win
    /// (`SetVictorious`); the rank points carry on, a win goes to the next mission and the
    /// position is saved (the reference saves the whole game here, `TheGameState->missionSave`).
    fn finish_campaign_mission(&mut self) {
        let Some(game) = self.game.as_ref() else {
            return;
        };
        let victorious = game
            .logic
            .session
            .state
            .scripts
            .ui
            .iter()
            .rev()
            .find_map(|c| match c {
                zh_logic::scripts::script_engine::ScriptUiCommand::SetVictorious(v) => Some(*v),
                _ => None,
            })
            .unwrap_or(false);
        let skill = game.logic.sim().map_or(0, |sim| {
            sim.world
                .players
                .player(sim.world.players.local_player())
                .map_or(0, |p| p.skill_points)
        });
        // The general of a challenge mission, before the campaign moves on to the next one.
        let general = {
            let data = &self.shell.data;
            data.campaign
                .is_challenge()
                .then(|| data.campaign.current_mission().map(|m| m.general_name.clone()))
                .flatten()
                .and_then(|name| {
                    data.generals
                        .iter()
                        .position(|g| g.persona.str_bio_name.eq_ignore_ascii_case(&name))
                })
        };
        let campaign = &mut self.shell.data.campaign;
        campaign.victorious = victorious;
        campaign.rank_points = skill;
        let mut finished = false;
        if victorious {
            campaign.goto_next_mission();
            finished = campaign.current_map().is_empty();
            if let Err(e) = campaign.save(&self.shell.data.user_dir) {
                eprintln!("zh-app: the campaign position was not saved: {e}");
            }
        }
        self.shell.data.score_campaign = Some(crate::campaign_menus::ScoreCampaign {
            victorious,
            finished,
            general,
        });
        // `ScoreScreen`: the campaign's last victory shows its `FinalVictoryMovie`.
        if finished {
            let name = self
                .shell
                .data
                .campaign
                .current_campaign()
                .map(|c| c.final_movie_name.clone());
            if let (Some(movies), Some(name)) = (self.movies.as_mut(), name) {
                movies.play_campaign_movie(&name);
            }
        }
    }

    /// Test hook: the scripts' `Victory`, or `Defeat`, ends the mission now.
    pub fn force_campaign_end(&mut self, victorious: bool) {
        if let Some(game) = self.game.as_mut() {
            let scripts = &mut game.logic.session.state.scripts;
            scripts
                .ui
                .push(zh_logic::scripts::script_engine::ScriptUiCommand::SetVictorious(victorious));
            scripts.exit_requested = true;
        }
    }

    /// Test hook: runs the scripts' `VICTORY` or `DEFEAT` action through the script engine, as
    /// the mission's own scripts would when their conditions hold (`ScriptActions::doVictory`
    /// and `doDefeat`): the windows close, the input locks, the victory or defeat window is asked
    /// for and the end game timer starts, so the mission exits when the timer runs out
    /// (`ScriptEngine::update`).
    pub fn force_script_victory(&mut self, victorious: bool) {
        use zh_logic::scripts::script_types::action_type as at;
        if let Some(game) = self.game.as_mut() {
            // A message box that holds the game (the tutorial's) is answered first, as a player
            // would: the logic, and so the end game timer, stands still while it is up.
            if let Some(bar) = game.control_bar.as_mut() {
                bar.close_popup();
            }
            let mut action = zh_logic::scripts::ScriptAction {
                action_type: if victorious { at::VICTORY } else { at::DEFEAT },
                parms: Vec::new(),
                has_warnings: 0,
            };
            game.logic.session.state.execute_script_action(&mut action);
        }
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
        let mut quads = self.shell.quads();
        let mut textures: Vec<OverlayTexture<'_>> = self.shell.overlay_textures();
        // A movie over everything: its picture, or black while one is about to start.
        let mut movie_up = false;
        if let Some(movies) = self.movies.as_ref().filter(|m| m.is_modal()) {
            movie_up = true;
            match movies.overlay(width as i32, height as i32, None) {
                Some((mut q, image)) => {
                    quads.append(&mut q);
                    textures.push(OverlayTexture {
                        id: crate::movie_ui::MOVIE_TEXTURE_ID,
                        version: 0,
                        image,
                    });
                }
                None => quads.push(OverlayQuad::fill(
                    0.0,
                    0.0,
                    width as f32,
                    height as f32,
                    [0.0, 0.0, 0.0, 1.0],
                )),
            }
        }
        match self.game.as_mut() {
            Some(game) => {
                let over: Option<render::OverFrame<'_>> =
                    if self.shell.is_active || self.shell.has_overlay() || movie_up {
                        Some((&quads, textures))
                    } else {
                        None
                    };
                render::with_frame_over(game, width, height, over, f)
            }
            None if self.shell_game.is_some() => {
                let game = self.shell_game.as_mut().expect("checked");
                render::with_frame_over(game, width, height, Some((&quads, textures)), f)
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
