//! Starting a game over the installed retail files: from a replay or from a skirmish setup.
//!
//! The installed game is read in place (`ZH_DIR`, default `~/Games/generalszh`; `ZH_USER_DIR`,
//! default `~/Library/Application Support/GeneralsX/GeneralsZH` on macOS), found by
//! `zh_common::install_dirs` as `zh-sim` and the render example find it. Nothing from it is written anywhere.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use zh_client_core::frame_scene::WaterRules;
use zh_client_core::live_effects::{EventQueue, LiveEffects};
use zh_client_core::model_assets::ModelAssets;
use zh_client_core::particle_sys::ParticleSettings;
use zh_common::io::archive_file_system::ArchiveFilter;
use zh_common::io::big_file_system::BigFileSystem;
use zh_common::io::file::OsDiskFileHost;
use zh_common::io::recorder::{GameOptions, ReplayReader};
use zh_common::math::Coord3D;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::session::GameSession;
use zh_logic::gamelogic::start_files::{load_model_bones, start_parms};
use zh_logic::sim::SimContext;

/// What a retail test does when the game is not installed: skip, or fail under `ZH_REQUIRE_RETAIL=1`.
pub use zh_common::retail_gate::require_or_skip;

use crate::app::{App, Models, SessionLogic};
use crate::render::{FileReader, MapScene};
use crate::skirmish::SkirmishSetup;
use crate::view::{TacticalView, ViewSettings};

/// The installed game: its archives, mounted.
#[derive(Clone)]
pub struct Retail {
    pub fs: Arc<BigFileSystem>,
    pub game_dir: String,
    pub user_dir: String,
    /// Whether the game plays sound, and how (`--mute`, `--volume`, `--audio-report`); sound is
    /// off until a caller asks.
    pub audio: crate::sound::AudioConfig,
}

/// `(game directory, user data directory)` when the game is installed there.
pub fn install_dirs() -> Option<(String, String)> {
    let (game, user) = zh_common::install_dirs::installed_dirs()?;
    Some((
        game.to_string_lossy().into_owned(),
        user.to_string_lossy().into_owned(),
    ))
}

/// What the client reads from the INI files before the game takes the loader.
struct ClientData {
    view: ViewSettings,
    particles: ParticleSettings,
    templates:
        std::collections::BTreeMap<String, zh_assets::client_ini::particle::ParticleSystemTemplate>,
    fx_lists: std::collections::BTreeMap<String, zh_assets::client_ini::fx_list::FxList>,
    water: WaterRules,
    images: zh_assets::client_ini::image::ImageCollection,
    schemes: std::collections::BTreeMap<String, zh_assets::client_ini::ui::ControlBarScheme>,
    language: zh_assets::client_ini::game::GlobalLanguage,
    headers: std::collections::BTreeMap<String, zh_assets::client_ini::ui::HeaderTemplate>,
    in_game_ui: zh_assets::client_ini::InGameUi,
    /// `CommandMap.ini`: the key bindings, and the order their blocks first appeared in.
    command_map: std::collections::BTreeMap<String, zh_assets::client_ini::command_map::MetaMapRec>,
    command_map_order: Vec<String>,
    /// What the control bar reads of each player template.
    templates_info: Vec<(String, crate::bar_host::TemplateInfo)>,
    audio: crate::sound::AudioData,
    /// `Video.ini`: each movie's name and its file.
    videos: std::collections::BTreeMap<String, String>,
}

impl ClientData {
    fn from(loader: &GameDataLoader) -> Self {
        let g = &loader.rules.global_data;
        Self {
            view: ViewSettings {
                pitch_degrees: g.camera_pitch,
                yaw_degrees: g.camera_yaw,
                max_camera_height: g.max_camera_height,
                min_camera_height: g.min_camera_height,
            },
            particles: ParticleSettings {
                max_particle_count: g.max_particle_count.max(500),
                max_field_particle_count: g.max_field_particle_count,
                particle_scale: g.particle_scale,
                ..ParticleSettings::default()
            },
            templates: loader.stores.client.particle_systems.clone(),
            fx_lists: loader.stores.client.fx_lists.clone(),
            water: WaterRules {
                sets: loader.stores.client.water_sets.clone(),
                transparency: loader.stores.client.water_transparency.clone(),
            },
            images: loader.stores.client.images.clone(),
            schemes: loader.stores.client.ui.control_bar_schemes.clone(),
            language: loader.stores.client.language.clone(),
            headers: loader.stores.client.ui.header_templates.clone(),
            in_game_ui: loader.stores.client.in_game_ui.clone(),
            command_map: loader.stores.client.command_map.clone(),
            command_map_order: loader.stores.client.command_map_order.clone(),
            templates_info: (0..loader.stores.player_templates.player_template_count())
                .filter_map(|i| loader.stores.player_templates.get_nth_player_template(i))
                .map(|t| {
                    (
                        t.name(&loader.rules.name_keys).to_owned(),
                        crate::bar_host::TemplateInfo {
                            rank1: t.purchase_science_command_set_rank1().to_owned(),
                            rank3: t.purchase_science_command_set_rank3().to_owned(),
                            rank8: t.purchase_science_command_set_rank8().to_owned(),
                            shortcut_set: t.special_power_shortcut_command_set().to_owned(),
                            shortcut_window: t.special_power_shortcut_win_name().to_owned(),
                            shortcut_count: t.special_power_shortcut_button_count(),
                            enabled_image: t.enabled_image().to_owned(),
                            flag_image: t.flag_water_mark().to_owned(),
                        },
                    )
                })
                .collect(),
            audio: crate::sound::AudioData {
                settings: loader.stores.client.audio_settings.clone(),
                misc: loader.stores.client.misc_audio.clone(),
                events: loader.stores.client.audio_events.clone(),
                track_names: loader.stores.client.track_names.clone(),
                eva: loader.stores.client.eva_events.clone(),
            },
            videos: loader
                .stores
                .client
                .videos
                .iter()
                .map(|(name, v)| (name.clone(), v.filename.clone()))
                .collect(),
        }
    }
}

impl Retail {
    /// Mounts the installed game, or says why it is not there.
    pub fn open() -> Result<Self, String> {
        let (game_dir, user_dir) =
            install_dirs().ok_or("the game is not installed (set ZH_DIR and ZH_USER_DIR)")?;
        let fs = Arc::new(mount_game_archives(&OsDiskFileHost, &game_dir));
        Ok(Self {
            fs,
            game_dir,
            user_dir,
            audio: crate::sound::AudioConfig::default(),
        })
    }

    /// The startup INI data, loaded.
    pub fn loader(&self) -> GameDataLoader {
        let mut loader = GameDataLoader::new();
        loader.load_startup(&self.fs);
        loader
    }

    /// The bytes of a replay named on the command line or found in the user's `Replays`.
    pub fn replay_bytes(&self, named: &str) -> Result<Vec<u8>, String> {
        let direct = PathBuf::from(named);
        let path = if direct.is_file() {
            direct
        } else {
            Path::new(&self.user_dir).join("Replays").join(named)
        };
        std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))
    }

    /// A reader of the archives' files, for the models and the textures.
    pub fn file_reader(&self) -> FileReader {
        let fs = Arc::clone(&self.fs);
        Arc::new(move |path: &str| {
            fs.open_file(path, 0, ArchiveFilter::All)
                .map(|f| f.as_bytes().to_vec())
        })
    }

    fn finish<'r>(
        &self,
        session: GameSession<'r>,
        map_bytes: &[u8],
        data: ClientData,
        width: i32,
        height: i32,
        draw: bool,
    ) -> Result<App<SessionLogic<'r>>, String> {
        let target = camera_target(&session.state.sim);
        let view = TacticalView::new(data.view, width, height, target);
        let mut app = App::new(SessionLogic::new(session), view);
        app.save_dir = Some(Path::new(&self.user_dir).join("Save"));
        if draw {
            let read = self.file_reader();
            let reader = Arc::clone(&read);
            app.models = Some(Models {
                assets: ModelAssets::new(move |path: &str| reader(path)),
            });
            app.scene = Some(MapScene::build(
                map_bytes,
                Arc::clone(&read),
                &app.logic.session.state.sim.rules,
                &data.water,
            )?);
            let events = EventQueue::new();
            app.logic.session.state.sim.client = events.sink();
            let mut effects =
                LiveEffects::new(&data.templates, &data.fx_lists, data.particles, events);
            effects.local_player = None;
            app.effects = Some(effects);
            // A skirmish shows what the human sees; a replay shows everything unless asked.
            if app.logic.session.replay().is_none() {
                let me = app.local_player;
                app.set_viewer(Some(me));
            }
        }
        if draw {
            app.movies = Some(crate::movie_ui::MovieHost::new(
                self.game_dir.clone(),
                data.videos.clone(),
            ));
        }
        // The keys: `CommandMap.ini`'s bindings (the space bar looks at the last radar event).
        app.input
            .set_command_map(&data.command_map, &data.command_map_order);
        // The control bar's windows over the frame (the layout is optional: a game without
        // it still draws).
        let mut art = crate::bar_host::ButtonArt::default();
        if let Some(bytes) = self.file_reader()("Data\\INI\\CommandButton.ini") {
            art.extend(crate::bar_host::ButtonArt::parse(&String::from_utf8_lossy(&bytes)));
        }
        if let Some(bytes) = self.file_reader()("Data\\INI\\Upgrade.ini") {
            art.extend(crate::bar_host::ButtonArt::parse_upgrades(&String::from_utf8_lossy(&bytes)));
        }
        for (name, info) in &data.templates_info {
            art.add_template(name, info.clone());
        }
        app.control_bar = crate::control_bar_ui::ControlBarUi::new(
            self.file_reader(),
            data.images.clone(),
            width,
            height,
        )
        .ok()
        .map(|bar| {
            bar.with_art(art, data.schemes.clone())
                .with_language(data.language.clone(), data.headers.clone())
                .with_in_game_ui_ini(&data.in_game_ui)
        });
        // Sound, when it is asked for: the device (or a null output) and the manager.
        if self.audio.enabled {
            let output = if self.audio.null_output {
                Ok(zh_audio::AudioOutput::null(44100))
            } else {
                zh_audio::AudioOutput::open()
            };
            match output {
                Ok(output) => {
                    eprintln!("zh-app: sound on {}", output.device);
                    app.sound = Some(crate::sound::AppSound::new(
                        data.audio,
                        Arc::clone(&self.fs),
                        output,
                        &self.audio,
                        1,
                    ));
                }
                Err(e) => eprintln!("zh-app: no sound: {e}"),
            }
        }
        Ok(app)
    }

    /// A replay's game, ready to play: the app and the frame count the replay records. `draw`
    /// loads what drawing needs (models, terrain textures, effects).
    pub fn start_replay<'b>(
        &self,
        bytes: &'b [u8],
        width: i32,
        height: i32,
        draw: bool,
    ) -> Result<(App<SessionLogic<'b>>, u32), String> {
        let loader = self.loader();
        let data = ClientData::from(&loader);
        let rules = ReplayGameRules::new(&loader);
        let reader =
            ReplayReader::open(bytes, &rules).map_err(|e| format!("not a usable replay: {e:?}"))?;
        let frames = reader.header.frame_count;
        let options = reader.options.clone();
        let mut parms = start_parms(&self.fs, &loader, options, &self.game_dir, &self.user_dir)
            .ok_or("the replay's map is not installed")?;
        parms.model_bones = Some(load_model_bones(&self.fs, &loader, &self.game_dir));
        let map_bytes = parms.map.bytes.clone();
        let session = GameSession::start(loader, parms, Some(reader))
            .map_err(|e| format!("the game did not start: {e:?}"))?;
        let app = self.finish(session, &map_bytes, data, width, height, draw)?;
        Ok((app, frames))
    }

    /// The human's faction when none is asked for: the first template a player can pick (a
    /// playable side that is not the observer), as the lobby's Random resolves to one of them.
    pub fn default_human_template(&self) -> i32 {
        let loader = self.loader();
        let store = &loader.stores.player_templates;
        (0..store.player_template_count())
            .find(|&i| {
                store
                    .get_nth_player_template(i)
                    .is_some_and(|t| t.is_playable_side() != 0 && t.is_observer() == 0)
            })
            .unwrap_or(1)
    }

    /// A skirmish game with no recording: the human's orders go to the logic through the
    /// translators and the command list.
    pub fn start_skirmish(
        &self,
        setup: &SkirmishSetup,
        width: i32,
        height: i32,
        draw: bool,
    ) -> Result<App<SessionLogic<'static>>, String> {
        let loader = self.loader();
        let data = ClientData::from(&loader);
        let options = setup.to_options()?;
        let mut parms = start_parms(&self.fs, &loader, options, &self.game_dir, &self.user_dir)
            .ok_or_else(|| format!("the map {} is not installed", setup.map))?;
        parms.model_bones = Some(load_model_bones(&self.fs, &loader, &self.game_dir));
        let map_bytes = parms.map.bytes.clone();
        let map_path = parms.map.path.clone();
        let session = GameSession::start(loader, parms, None)
            .map_err(|e| format!("the game did not start: {e:?}"))?;
        let mut app = self.finish(session, &map_bytes, data, width, height, draw)?;
        app.logic.setup = Some(setup.clone());
        app.logic.map = Some((map_path, map_bytes));
        app.logic.user_dir = self.user_dir.clone();
        let retail = self.clone();
        app.logic.restart = Some(Box::new(move |setup| retail.start_session(setup)));
        Ok(app)
    }

    /// A new session of a skirmish with no client around it, with its map's path and bytes:
    /// what a load starts the saved game into.
    pub fn start_session(
        &self,
        setup: &SkirmishSetup,
    ) -> Result<(GameSession<'static>, String, Vec<u8>), String> {
        let loader = self.loader();
        let options = setup.to_options()?;
        let mut parms = start_parms(&self.fs, &loader, options, &self.game_dir, &self.user_dir)
            .ok_or_else(|| format!("the map {} is not installed", setup.map))?;
        parms.model_bones = Some(load_model_bones(&self.fs, &loader, &self.game_dir));
        let (path, bytes) = (parms.map.path.clone(), parms.map.bytes.clone());
        let session = GameSession::start(loader, parms, None)
            .map_err(|e| format!("the game did not start: {e:?}"))?;
        Ok((session, path, bytes))
    }
}

impl Retail {
    /// Whether the install has the map (the demo campaign's `CampEADemo` is not in it).
    pub fn has_map(&self, map: &str) -> bool {
        let loader = self.loader();
        let options = GameOptions {
            map: map.as_bytes().to_vec(),
            ..GameOptions::default()
        };
        start_parms(&self.fs, &loader, options, &self.game_dir, &self.user_dir).is_some()
    }

    /// A campaign mission: the map plays as its own scripts set it up (`TheGameInfo` is null in a
    /// single player game, so the sides list names the human, `playerIsHuman`, and the scripts
    /// run), at the campaign's `difficulty`. `map` is the mission's `Map`, a path such as
    /// `Maps\\USA01\\USA01.map`.
    pub fn start_mission(
        &self,
        map: &str,
        difficulty: crate::campaign::Difficulty,
        challenge_template: Option<i32>,
        width: i32,
        height: i32,
        draw: bool,
    ) -> Result<App<SessionLogic<'static>>, String> {
        let loader = self.loader();
        let data = ClientData::from(&loader);
        let mut options = GameOptions {
            map: map.as_bytes().to_vec(),
            ..GameOptions::default()
        };
        // A challenge match has the game info the challenge menu filled: one human slot
        // (`TheChallengeGameInfo`, `startNextCampaignGame`) playing as the chosen general; the
        // opponents come from the map's own sides.
        if let Some(template) = challenge_template {
            options.slots[0] = zh_common::io::recorder::ReplaySlot {
                state: zh_common::io::recorder::slot_state::PLAYER,
                accepted: true,
                has_map: true,
                player_template: template,
                team_number: -1,
                name: "Player".chars().map(|c| c as u32).collect(),
                ..Default::default()
            };
        }
        let mut parms = start_parms(&self.fs, &loader, options, &self.game_dir, &self.user_dir)
            .ok_or_else(|| format!("the map {map} is not installed"))?;
        if challenge_template.is_none() {
            parms.game = None;
        }
        parms.seed = 0;
        parms.difficulty = difficulty as i32;
        parms.single_player = true;
        parms.model_bones = Some(load_model_bones(&self.fs, &loader, &self.game_dir));
        let map_bytes = parms.map.bytes.clone();
        let session = GameSession::start(loader, parms, None)
            .map_err(|e| format!("the game did not start: {e:?}"))?;
        self.finish(session, &map_bytes, data, width, height, draw)
    }
}

impl Retail {
    /// The game of a started LAN game: the slots as the lobby left them, over `network`. The
    /// game runs only when the network says all players' commands for a frame are in.
    pub fn start_network(
        &self,
        start: &zh_net::lan::LanGameStart,
        network: zh_net::Network,
        width: i32,
        height: i32,
        draw: bool,
    ) -> Result<App<SessionLogic<'static>>, String> {
        let loader = self.loader();
        let data = ClientData::from(&loader);
        let mut options = start.game.opts.clone();
        options.local_slot = start.local_slot as i32;
        let mut parms = start_parms(&self.fs, &loader, options, &self.game_dir, &self.user_dir)
            .ok_or("the game's map is not installed")?;
        parms.model_bones = Some(load_model_bones(&self.fs, &loader, &self.game_dir));
        let map_bytes = parms.map.bytes.clone();
        let session = GameSession::start(loader, parms, None)
            .map_err(|e| format!("the game did not start: {e:?}"))?;
        let mut app = self.finish(session, &map_bytes, data, width, height, draw)?;
        let mut gate = crate::net_game::NetGate::new(
            network,
            start.local_slot as i32,
            start.game.opts.crc_interval.max(1) as u32,
        );
        gate.slot_names = start
            .users
            .iter()
            .map(|u| u.as_ref().map_or_else(String::new, |u| u.name.clone()))
            .collect();
        app.logic.net = Some(gate);
        Ok(app)
    }
}

/// Where a new view looks: the middle of the local player's objects, or of the first player that
/// has coloured ones (an observer's view of a replay), or the map's origin.
pub fn camera_target(sim: &SimContext) -> Coord3D {
    let world = &sim.world;
    let local = world.players.local_player();
    let mut chosen: Option<i32> = None;
    let mut sum = [0.0f32; 3];
    let mut n = 0.0f32;
    for raw in 1..world.next_object_id {
        let Some(rec) = world
            .objects
            .slot_by_id(zh_common::types::ObjectId(raw))
            .and_then(|s| world.objects.get(s))
        else {
            continue;
        };
        let Some(owner) = sim.player_of_team(rec.team_id) else {
            continue;
        };
        let wanted = match chosen {
            Some(c) => owner.index == c,
            None if owner.index == local && local != 0 => {
                chosen = Some(local);
                true
            }
            None if owner.color & 0xff_ffff != 0xff_ffff && owner.index != 0 => {
                chosen = Some(owner.index);
                true
            }
            None => false,
        };
        if wanted {
            let p = rec.thing.get_position();
            sum = [sum[0] + p.x, sum[1] + p.y, sum[2] + p.z];
            n += 1.0;
        }
    }
    if n == 0.0 {
        Coord3D::new(0.0, 0.0, 0.0)
    } else {
        Coord3D::new(sum[0] / n, sum[1] / n, sum[2] / n)
    }
}
