//! `App`: one struct that owns the simulation, the live client, the input chain and the view, and
//! the frame loop that runs them in the reference's order.
//!
//! One client frame is `GameEngine::update` (`vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/
//! Common/GameEngine.cpp`):
//!
//! 1. `FramePacer::update`: the frame's length.
//! 2. `GameClient::update`: the frame tick, the keyboard and the mouse make their raw messages.
//! 3. `TheMessageStream->propagateMessages`: the translators (selection, camera, orders) turn them
//!    into commands.
//! 4. `canUpdateGameLogic`: when the pacer says a logic frame is due, `GameLogic::update` runs the
//!    commands of this frame, and then the client follows the logic (`GameClient::step`: the
//!    drawables take the new object state, the effects play what the logic fired).
//!
//! The logic frame rate is the pacer's: 30 a second whatever the client frame rate. Drawing is
//! separate ([`crate::render`]) and runs once per client frame at most.
//!
//! A network game ([`crate::net_game::NetLogic`]) takes the place of step 4: the local commands go
//! out through `zh_net`, and the logic runs a frame only when the lockstep gate says all
//! players' commands for it are in.
//!
//! Not in the loop yet: the pause and speed controls, the time-frozen and
//! halted-game rules of a script, and interpolating the objects between logic frames by the
//! pacer's frame phase (it is computed and exposed as [`App::logic_frame_phase`]).
//!
//! Sound ([`crate::sound`]) follows each client frame when `App::sound` is set.

use zh_client_core::frame_scene::LayerToggles;
use zh_client_core::live_client::LiveClient;
use zh_client_core::live_effects::LiveEffects;
use zh_client_core::model_assets::{ModelAssets, Plain};
use zh_client_core::model_draw::{AnimInfo, RenderEnv, RenderKind};
use zh_client_core::shroud::ShroudTracker;
use zh_common::io::recorder::ReplayCommand;
use zh_common::types::{Int, UnsignedInt};
use zh_common::types::DrawableId;
use zh_common::xfer::game_state::{CampaignState, SaveDate};
use zh_common::xfer::game_state_map::MapDirs;
use zh_logic::gamelogic::load_game::load_game;
use zh_logic::gamelogic::save_game::SaveInputs;
use zh_logic::gamelogic::session::{Checkpoint, GameSession};

/// `GAME_SKIRMISH`.
const GAME_SKIRMISH: i32 = 0;
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageType};
use zh_logic::sim::SimContext;

use crate::host::{AppHost, UiState};
use crate::control_bar_ui::BarMouse;
use crate::input_chain::{network_commands, InputChain, InputEvent};
use crate::pacer::FramePacer;
use crate::view::TacticalView;

/// What the loop needs of the game logic: a game that steps a frame at a time.
/// What the scripts of a game ask of the client, for [`crate::script_ui::ScriptClient`].
pub struct ScriptView<'a> {
    pub ui: &'a [zh_logic::scripts::script_engine::ScriptUiCommand],
    pub waypoints: &'a [(String, zh_common::math::Coord3D)],
    pub named: &'a [(String, zh_common::types::ObjectId)],
    /// The counters and timers the scripts keep, for the named timers on the screen.
    pub engine: &'a zh_logic::scripts::script_engine::ScriptEngine,
}

pub trait Logic {
    /// The scripts' calls into the client (the camera, the input lock); `None` for a stand-in.
    fn script_ui(&self) -> Option<ScriptView<'_>> {
        None
    }
    /// `TheGameLogic->getFrame()`.
    fn frame(&self) -> UnsignedInt;
    /// One `GameLogic::update`, running `commands` on this frame's command list.
    fn step(&mut self, commands: Vec<ReplayCommand>) -> Result<(), String>;
    /// The simulation, for the client to read; `None` for a stand-in.
    fn sim(&self) -> Option<&SimContext>;
    /// Empties the logic's client-facing event logs (`SimWorld::drain_client_events`). The app
    /// calls it once the client has read a logic frame, so they never grow with the game; a
    /// logic without a simulation has none.
    fn drain_client_events(&mut self) {}
    /// The bytes of the map the game runs, for the client to build its terrain again after a
    /// saved game is loaded; `None` for a logic without a simulation.
    fn map_bytes(&self) -> Option<&[u8]> {
        None
    }
    /// `TheGameLogic->isInReplayGame()`.
    fn is_replay(&self) -> bool;
    /// The game's occupied slots (human or computer players), which set how many draws the load
    /// screen makes after the map's objects (`load_screen_draws`); `None` when unknown.
    fn occupied_slots(&self) -> Option<usize> {
        None
    }
    /// Whether the game runs over the network: the logic then runs when the network says every
    /// player's commands for the frame are in, not when the pacer says a frame is due.
    fn networked(&self) -> bool {
        false
    }
    /// `GameEngine::update`'s decision after the translators ran: `outbox` holds the commands the
    /// local player made, `due` is the pacer's answer, `now_ms` the wall clock and `fps` the
    /// client's frame rate. Returns whether a logic frame ran. A local game runs the frame when
    /// it is due; a network game sends the commands out and runs when `Network` says so, with
    /// every player's commands.
    fn drive(
        &mut self,
        _now_ms: UnsignedInt,
        _fps: f32,
        outbox: &mut Vec<ReplayCommand>,
        due: bool,
    ) -> Result<bool, String> {
        if due {
            let commands = std::mem::take(outbox);
            self.step(commands)?;
        }
        Ok(due)
    }
    /// What the logic has to tell the player since the last call (a CRC mismatch, a player who
    /// left): `InGameUI::message`.
    fn take_notices(&mut self) -> Vec<String> {
        Vec::new()
    }
    /// The saved game of the world as it stands, and the text of the setup that started it
    /// (kept beside the file). A replay has nothing to save.
    fn save_game(&mut self) -> Result<(Vec<u8>, Option<String>), String> {
        Err("this game cannot be saved".to_owned())
    }
    /// Starts the game again (the one of `setup`, or this one) and loads the saved game into
    /// it: `GameState::loadGame`.
    fn load_game(&mut self, _bytes: &[u8], _setup: Option<&str>) -> Result<(), String> {
        Err("this game cannot load a saved game".to_owned())
    }
    /// The movies the scripts asked to play since the last call, `(Video.ini name, on the radar)`.
    fn take_movie_requests(&mut self) -> Vec<(String, bool)> {
        Vec::new()
    }
    /// `TheScriptEngine->notifyOfCompletedVideo`.
    fn notify_video_completed(&mut self, _name: &str) {}
    /// Answers the scripts' questions about the length of audio events (`AudioManager::
    /// getAudioLengthMS`) with `length_ms`. Only a single player game asks the client; any
    /// other has none, as the reference's headless build.
    fn answer_audio_lengths(&mut self, _length_ms: &mut dyn FnMut(&str) -> f32) {}
}

/// What starts a skirmish again for a load: the game, the map's path and the map's bytes.
pub type Restart<'r> = Box<
    dyn Fn(&crate::skirmish::SkirmishSetup) -> Result<(GameSession<'r>, String, Vec<u8>), String>
        + 'r,
>;

/// A real game: a [`GameSession`], recording the CRC checkpoints it takes.
pub struct SessionLogic<'r> {
    pub session: GameSession<'r>,
    pub checkpoints: Vec<Checkpoint>,
    /// The network side of a LAN game; `None` in a local game or a replay.
    pub net: Option<crate::net_game::NetGate>,
    /// The skirmish being played, for a save to keep and a load to start again.
    pub setup: Option<crate::skirmish::SkirmishSetup>,
    /// The map's path and bytes, which a save holds.
    pub map: Option<(String, Vec<u8>)>,
    /// The user data directory (`Save` and `Maps` are under it).
    pub user_dir: String,
    /// Starts a skirmish of a setup afresh (a skirmish game only).
    pub restart: Option<Restart<'r>>,
}

impl<'r> SessionLogic<'r> {
    pub fn new(session: GameSession<'r>) -> Self {
        Self {
            session,
            checkpoints: Vec::new(),
            net: None,
            setup: None,
            map: None,
            user_dir: String::new(),
            restart: None,
        }
    }
}

impl Logic for SessionLogic<'_> {
    fn script_ui(&self) -> Option<ScriptView<'_>> {
        let state = &self.session.state;
        Some(ScriptView {
            ui: &state.scripts.ui,
            waypoints: &state.waypoints,
            named: &state.named_objects,
            engine: &state.scripts.engine,
        })
    }
    fn frame(&self) -> UnsignedInt {
        self.session.frame()
    }
    fn step(&mut self, commands: Vec<ReplayCommand>) -> Result<(), String> {
        // A replay game runs the recording's commands only: what the viewer's input makes is
        // for the viewer's own view (the selection, the camera) and goes no further.
        if self.session.replay().is_none() {
            self.session.pending_commands.extend(commands);
        }
        let frame = self.session.frame();
        let checkpoint = self
            .session
            .step()
            .map_err(|e| format!("frame {frame}: {e:?}"))?;
        self.checkpoints.extend(checkpoint);
        Ok(())
    }
    fn drain_client_events(&mut self) {
        self.session.state.sim.world.drain_client_events();
    }
    fn map_bytes(&self) -> Option<&[u8]> {
        self.map.as_ref().map(|(_, bytes)| bytes.as_slice())
    }
    fn sim(&self) -> Option<&SimContext> {
        Some(&self.session.state.sim)
    }
    fn is_replay(&self) -> bool {
        self.session.replay().is_some()
    }
    fn occupied_slots(&self) -> Option<usize> {
        if let Some(replay) = self.session.replay() {
            let slots = &replay.options.slots;
            return Some(slots.iter().filter(|s| s.is_human() || s.is_ai()).count());
        }
        self.setup.as_ref().map(|s| 1 + s.ais.len())
    }
    fn networked(&self) -> bool {
        self.net.is_some()
    }
    fn drive(
        &mut self,
        now_ms: UnsignedInt,
        fps: f32,
        outbox: &mut Vec<ReplayCommand>,
        due: bool,
    ) -> Result<bool, String> {
        let Some(mut gate) = self.net.take() else {
            if due {
                let commands = std::mem::take(outbox);
                self.step(commands)?;
            }
            return Ok(due);
        };
        let ran = gate.drive(self, now_ms, fps, outbox);
        self.net = Some(gate);
        ran
    }
    fn take_notices(&mut self) -> Vec<String> {
        self.net.as_mut().map_or_else(Vec::new, |n| n.take_notices())
    }
    fn answer_audio_lengths(&mut self, length_ms: &mut dyn FnMut(&str) -> f32) {
        if self.session.replay().is_some() {
            return;
        }
        let state = &mut self.session.state;
        if state.sim.world.single_player_game == 0 {
            return;
        }
        let lengths = &mut state.scripts.audio_lengths;
        lengths.answering = true;
        for event in lengths.requests() {
            lengths.answer(&event, length_ms(&event));
        }
    }
    fn save_game(&mut self) -> Result<(Vec<u8>, Option<String>), String> {
        if self.session.replay().is_some() {
            return Err("a replay cannot be saved".to_owned());
        }
        let (path, map) = self.map.clone().ok_or("this game has no map to save")?;
        let drawable_ids = std::collections::BTreeMap::new();
        let inputs = SaveInputs {
            date: SaveDate::default(),
            description: Vec::new(),
            campaign: CampaignState::default(),
            map_path: &path,
            map: &map,
            dirs: MapDirs {
                save: &format!("{}/Save/", self.user_dir),
                maps: "Maps",
                user_maps: &format!("{}/Maps", self.user_dir),
            },
            game_mode: GAME_SKIRMISH,
            drawable_id_counter: DrawableId(1),
            drawable_ids: &drawable_ids,
            wide_chars_32: true,
        };
        let bytes = self
            .session
            .save(&inputs)
            .map_err(|e| format!("the game did not save: {e:?}"))?;
        Ok((bytes, self.setup.as_ref().map(|s| s.to_text())))
    }
    fn load_game(&mut self, bytes: &[u8], setup: Option<&str>) -> Result<(), String> {
        let restart = self.restart.as_ref().ok_or("this game cannot load a saved game")?;
        let setup = match setup {
            Some(text) => crate::skirmish::SkirmishSetup::from_text(text)?,
            None => self.setup.clone().ok_or("no setup to start the game again")?,
        };
        let (mut fresh, path, map) = restart(&setup)?;
        {
            let (sim, parts) = fresh.save_parts();
            load_game(sim, parts, bytes, &map, true)
                .map_err(|e| format!("the saved game did not load: {e:?}"))?;
        }
        // The client's sink belongs to the app, not to the game.
        std::mem::swap(
            &mut fresh.state.sim.client,
            &mut self.session.state.sim.client,
        );
        self.session = fresh;
        self.checkpoints.clear();
        self.setup = Some(setup);
        self.map = Some((path, map));
        Ok(())
    }
    fn take_movie_requests(&mut self) -> Vec<(String, bool)> {
        use zh_logic::scripts::ScriptUiCommand;
        let mut out = Vec::new();
        self.session.state.scripts.ui.retain(|c| match c {
            ScriptUiCommand::PlayMovie { name, radar } => {
                out.push((name.clone(), *radar));
                false
            }
            _ => true,
        });
        out
    }
    fn notify_video_completed(&mut self, name: &str) {
        self.session
            .state
            .scripts
            .engine
            .notify_of_completed_video(name);
    }
}

/// The models the client's draw modules ask about (`W3DAssetManager`), by file reader.
pub struct Models {
    pub assets: ModelAssets,
}

impl RenderEnv for Models {
    fn render_kind(&mut self, model: &str) -> RenderKind {
        let name = model.to_ascii_lowercase();
        if self.assets.hlod(&name).is_some() {
            RenderKind::Hlod
        } else if matches!(self.assets.plain(&name), Some(Plain::Mesh(_))) {
            RenderKind::Static
        } else {
            RenderKind::None
        }
    }
    fn anim(&mut self, name: &str) -> Option<AnimInfo> {
        let a = self.assets.animation(&name.to_ascii_lowercase())?;
        Some(AnimInfo {
            num_frames: a.num_frames,
            frame_rate: a.frame_rate as f32,
        })
    }
}

/// A world without models: every draw module renders as nothing.
struct NoModels;

impl RenderEnv for NoModels {
    fn render_kind(&mut self, _model: &str) -> RenderKind {
        RenderKind::None
    }
    fn anim(&mut self, _name: &str) -> Option<AnimInfo> {
        None
    }
}

/// What one client frame did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TickReport {
    /// A logic frame ran.
    pub logic_stepped: bool,
    /// The commands the translators sent to the logic.
    pub commands: usize,
}

/// The game, whole.
pub struct App<L: Logic> {
    pub logic: L,
    pub pacer: FramePacer,
    pub view: TacticalView,
    /// The scripts' camera and input lock.
    pub script_client: crate::script_ui::ScriptClient,
    /// Drawables the logic asked to flash (`Drawable::flashAsSelected`), for the next client frame.
    pending_flashes: Vec<(zh_common::types::ObjectId, Option<[f32; 3]>)>,
    /// How many of `SimWorld::beacon_events` have been shown.
    beacon_events_seen: usize,
    /// The sounds the app itself asks for (`TheAudio->addAudioEvent` of the beacons), until the
    /// sound step takes them.
    pending_sounds: Vec<zh_client_core::live_effects::SoundRequest>,
    /// The announcer's messages the app asks for (`TheEva->setShouldPlay`), until the sound step
    /// takes them.
    pending_eva: Vec<String>,
    /// How many of the script client's popups have been shown.
    popups_shown: usize,
    pub ui: UiState,
    pub input: InputChain,
    pub client: LiveClient,
    pub effects: Option<LiveEffects>,
    pub models: Option<Models>,
    /// The map's terrain, for drawing.
    pub scene: Option<crate::render::MapScene>,
    /// The control bar's windows, drawn over the frame.
    pub control_bar: Option<crate::control_bar_ui::ControlBarUi>,
    /// The radar window's content (made when the map and the bar exist).
    pub radar: Option<crate::radar_ui::RadarUi>,
    /// The movies (`Display::playMovie`): the intro, the scripts' movies, the campaign's.
    pub movies: Option<crate::movie_ui::MovieHost>,
    /// The player whose shroud and fog the frame shows (`None` shows everything). A skirmish
    /// shows the human's, a replay viewer chooses with `--player`.
    pub shroud_player: Option<Int>,
    /// `Drawable::m_shroudClearFrame`, per object, for the shroud player.
    pub tracker: ShroudTracker,
    /// Which layers a frame builds.
    pub toggles: LayerToggles,
    /// The wall clock in milliseconds: the sum of the client frames' lengths.
    pub time_ms: UnsignedInt,
    /// Client frames run (`TheGameClient->getFrame()` counts logic frames; this counts draws).
    pub client_frames: UnsignedInt,
    /// Whether the cursor at the screen's edge scrolls the view (a window sets it).
    pub edge_scroll: bool,
    /// The player whose commands the local input makes.
    pub local_player: Int,
    /// `m_keyboardScrollFactor`, from the options (stored; the camera translator keeps its own
    /// speed for now).
    pub keyboard_scroll_factor: f32,
    /// Commands for the logic's next frame.
    outbox: Vec<ReplayCommand>,
    /// Left button events over the control bar, for the next client frame.
    bar_events: Vec<(BarMouse, Int, Int)>,
    /// Orders given by a click on the radar, for the next client frame.
    radar_messages: Vec<zh_logic::gamelogic::message_stream::GameMessage>,
    /// The in-game messages the logic asked for (`InGameUI::message`), oldest first.
    pub notices: Vec<String>,
    /// Every command the translators sent to the logic, for a test to look at.
    pub sent: Vec<(UnsignedInt, ReplayCommand)>,
    /// The game's sound (`--mute` leaves it off).
    pub sound: Option<crate::sound::AppSound>,
    /// How much of `sent` the sound has seen.
    sound_commands_seen: usize,
    /// Clicks the control bar took since the sound last looked.
    sound_clicks: u32,
    /// Where saved games are kept (`<user data>/Save`); `None` for a game that has none.
    pub save_dir: Option<std::path::PathBuf>,
    /// What the last save or load said, for the interface to show.
    pub save_message: Option<String>,
}

impl<L: Logic> App<L> {
    pub fn new(logic: L, view: TacticalView) -> Self {
        let (w, h) = (view.width, view.height);
        let local_player = logic.sim().map_or(0, |s| s.world.players.local_player());
        let mut pacer = FramePacer::new();
        let in_replay = logic.is_replay();
        // The animation clock leads by the load screen's draws after the map's objects.
        let mut client = LiveClient::new();
        client.load_draws = logic
            .occupied_slots()
            .map_or(0, zh_client_core::live_client::load_screen_draws);
        // A replay's `TiVO` fast forward is a key press away; the plain pace is the default.
        pacer.fast_mode = false;
        let _ = in_replay;
        Self {
            logic,
            pacer,
            view,
            script_client: crate::script_ui::ScriptClient::default(),
            beacon_events_seen: 0,
            pending_sounds: Vec::new(),
            pending_eva: Vec::new(),
            pending_flashes: Vec::new(),
            popups_shown: 0,
            ui: UiState::default(),
            input: InputChain::new(w, h),
            client,
            effects: None,
            models: None,
            scene: None,
            control_bar: None,
            radar: None,
            movies: None,
            shroud_player: None,
            tracker: ShroudTracker::default(),
            toggles: LayerToggles::default(),
            time_ms: 0,
            client_frames: 0,
            edge_scroll: false,
            local_player,
            keyboard_scroll_factor: 0.5,
            outbox: Vec::new(),
            bar_events: Vec::new(),
            radar_messages: Vec::new(),
            notices: Vec::new(),
            sent: Vec::new(),
            sound: None,
            sound_commands_seen: 0,
            sound_clicks: 0,
            save_dir: None,
            save_message: None,
        }
    }

    /// Chooses the player whose view the frame shows: its shroud and fog, and the effects it
    /// can see (`None`: everything).
    pub fn set_viewer(&mut self, player: Option<Int>) {
        self.shroud_player = player;
        if let Some(e) = self.effects.as_mut() {
            e.local_player = player;
        }
    }

    /// The observer bar chose a player to see through (or went back): the frame follows that
    /// player's shroud and the selection is dropped (`rts::changePlayerCommon`).
    fn take_observer_view(&mut self) {
        let Some(change) = self
            .control_bar
            .as_mut()
            .and_then(|b| b.observer.viewer_change.take())
        else {
            return;
        };
        let home = Some(self.local_player);
        self.set_viewer(change.or(home));
        self.tracker = ShroudTracker::default();
        self.ui.selected.clear();
    }

    /// Applies the player's options (`OptionsMenu`'s `saveOptions`): the right button scheme and
    /// the scroll speed.
    pub fn apply_options(&mut self, options: &crate::options::Options) {
        self.ui.alternate_mouse = options.alternate_mouse;
        self.keyboard_scroll_factor = options.keyboard_scroll_factor();
    }

    /// `surrenderQuitMenu`: `MSG_SELF_DESTRUCT` of the local player goes out with the next
    /// frame's commands.
    pub fn send_surrender(&mut self) {
        let mut msg = GameMessage::new(GameMessageType::MsgSelfDestruct, self.local_player);
        msg.append_boolean_argument(1);
        let commands = network_commands(&[msg], self.local_player);
        let frame = self.logic.frame();
        self.sent
            .extend(commands.iter().cloned().map(|c| (frame, c)));
        self.outbox.extend(commands);
    }

    /// Queues a device event (a window's, or a script's) for the next client frame.
    pub fn input(&mut self, event: InputEvent) {
        // The text of a beacon is typed into the control bar's entry, not given to the keys.
        if let InputEvent::KeyDown(key) = event {
            if self.control_bar.as_ref().is_some_and(|b| b.beacon_entry_focused()) {
                let shift = self.input.keyboard.is_shift();
                let one = self.ui.selected.len() == 1;
                if let Some(bar) = self.control_bar.as_mut() {
                    let messages = bar.beacon_key(key, shift, one, self.local_player);
                    self.radar_messages.extend(messages);
                }
                return;
            }
        }
        // A full screen movie takes the input; Escape or a click ends it.
        if let Some(m) = self.movies.as_mut() {
            if m.input(&event) {
                return;
            }
        }
        // `TheInGameUI->isInputEnabled()`: a cinematic of the scripts has the player's input off.
        if self.script_client.input_locked {
            return;
        }
        // A click or the wheel over a window of the control bar is the interface's, not the
        // world's (`GameWindowManager::winProcessMouseEvent` before the translators). The left
        // button goes to the bar's windows at the next client frame.
        // The radar window: a left click moves the camera, a right click orders the selection to
        // that spot (`RadarWindowInput`).
        if let (Some(bar), Some(radar), Some(sim)) =
            (&self.control_bar, &self.radar, self.logic.sim())
        {
            let scene = self.scene.as_ref();
            let at = match event {
                InputEvent::LeftDown { x, y }
                | InputEvent::RightDown { x, y }
                | InputEvent::LeftUp { x, y }
                | InputEvent::RightUp { x, y } => Some((x, y)),
                _ => None,
            };
            if let (Some((x, y)), Some(window)) = (at, bar.radar_rect()) {
                let inside = x >= window.0
                    && y >= window.1
                    && x < window.0 + window.2
                    && y < window.1 + window.3;
                if inside && crate::radar_ui::RadarUi::player_has_radar(sim) {
                    match event {
                        InputEvent::LeftDown { .. } => {
                            if let Some(p) = radar.pixel_to_world(sim, scene, window, (x, y)) {
                                self.view.look_at(p);
                            }
                        }
                        InputEvent::RightDown { .. } if !self.ui.selected.is_empty() => {
                            if let Some(p) = radar.pixel_to_world(sim, scene, window, (x, y)) {
                                let mut m = zh_logic::gamelogic::message_stream::GameMessage::new(
                                    zh_logic::gamelogic::message_stream::GameMessageType::MsgDoMoveto,
                                    0,
                                );
                                m.append_location_argument(p);
                                self.radar_messages.push(m);
                            }
                        }
                        _ => {}
                    }
                    return;
                }
            }
        }
        if let Some(bar) = &self.control_bar {
            let at = match event {
                InputEvent::LeftDown { x, y }
                | InputEvent::LeftUp { x, y }
                | InputEvent::RightDown { x, y }
                | InputEvent::RightUp { x, y }
                | InputEvent::MiddleDown { x, y }
                | InputEvent::MiddleUp { x, y }
                | InputEvent::Wheel { x, y, .. } => Some((x, y)),
                _ => None,
            };
            if let Some((x, y)) = at.filter(|&(x, y)| bar.wants_mouse(x, y)) {
                match event {
                    InputEvent::LeftDown { .. } => self.bar_events.push((BarMouse::LeftDown, x, y)),
                    InputEvent::LeftUp { .. } => self.bar_events.push((BarMouse::LeftUp, x, y)),
                    _ => {}
                }
                return;
            }
        }
        // Escape drops a pending target mode or placement. The reference has no such key (Escape
        // opens its quit menu, which `Program` opens when there is nothing to drop); the right click is the
        // reference's way, and this is the app's convenience on top.
        if let InputEvent::KeyDown(zh_client_core::input::KEY_ESC) = event {
            if self.ui.gui_command.is_some() || self.ui.pending_build.is_some() {
                self.ui.gui_command = None;
                self.ui.attack_move = false;
                self.ui.pending_build = None;
                self.ui.place_start = None;
                return;
            }
        }
        // The quick save and quick load keys (the reference has none).
        match event {
            InputEvent::KeyDown(crate::saves::KEY_QUICK_SAVE) => {
                self.save_message = Some(crate::saves::message(self.quick_save()));
                return;
            }
            InputEvent::KeyDown(crate::saves::KEY_QUICK_LOAD) => {
                self.save_message = Some(crate::saves::message(self.quick_load()));
                return;
            }
            _ => {}
        }
        self.input.push(event, self.time_ms);
    }

    /// The movies' part of a client frame: the scripts' requests start, the playing movie
    /// advances, and the ones that ended are reported to the script engine.
    fn update_movies(&mut self, dt: f32) {
        let Some(movies) = self.movies.as_mut() else {
            return;
        };
        // A movie's sound goes to the game's mixer, at the speech volume; with no sound (`--mute`)
        // the movie is silent.
        if let Some(sound) = self.sound.as_ref() {
            let speech = sound.manager.volume_speech;
            if movies.audio.is_none() {
                movies.audio = Some(Box::new(crate::movie_sound::MixerMovieSink::new(
                    std::sync::Arc::clone(&sound.output.mixer),
                    speech,
                )));
            }
            movies.set_speech_volume(speech);
        }
        for (name, radar) in self.logic.take_movie_requests() {
            if radar {
                movies.play_radar(&name);
            } else {
                movies.play_fullscreen(&name);
            }
        }
        movies.update(dt);
        for name in movies.take_completed() {
            self.logic.notify_video_completed(&name);
        }
    }

    /// `getLogicFramePhase`: how far this client frame is from the last logic frame to the next.
    pub fn logic_frame_phase(&self) -> f32 {
        self.pacer.logic_frame_phase()
    }

    /// Resizes the view and the cursor's bounds.
    pub fn resize(&mut self, width: Int, height: Int) {
        self.view.resize(width, height);
        self.input.resize(width, height);
    }

    /// One client frame of `dt` seconds (`GameEngine::update`).
    pub fn tick(&mut self, dt: f32) -> Result<TickReport, String> {
        if let Some(sound) = self.sound.as_mut() {
            self.logic
                .answer_audio_lengths(&mut |event| sound.manager.audio_length_ms(event));
        }
        self.update_movies(dt);
        self.pacer.update(dt);
        self.time_ms = self
            .time_ms
            .wrapping_add((dt * 1000.0).round() as UnsignedInt);
        // GameClient::update: raw messages from the devices.
        self.input.poll(self.time_ms, self.client_frames);
        // The control bar's windows take the clicks over them (`GameClient::update`'s window
        // translator), and the commands they make go to the logic with the rest.
        let bar_messages = {
            let events = std::mem::take(&mut self.bar_events);
            self.sound_clicks += events
                .iter()
                .filter(|e| matches!(e.0, BarMouse::LeftDown))
                .count() as u32;
            let mut messages = Vec::new();
            if let (Some(bar), Some(sim)) = (self.control_bar.as_mut(), self.logic.sim()) {
                for (kind, x, y) in events {
                    messages.extend(bar.mouse_event(sim, &mut self.ui, kind, x, y));
                }
                // The idle worker button looks at the worker it selects.
                if let Some(at) = bar.pending_look_at.take() {
                    self.view.look_at(at);
                }
            }
            messages
        };
        let mut bar_messages = bar_messages;
        bar_messages.append(&mut self.radar_messages);
        // A message of the bar that is not a command (`MSG_META_TOGGLE_ATTACKMOVE` of the attack
        // move button) is appended to `TheMessageStream`: the translators take it from there.
        let (commands_of_bar, metas): (Vec<_>, Vec<_>) = bar_messages.into_iter().partition(|m| {
            zh_net::session::is_message_type_within_network_range(m.message_type() as i32)
        });
        let bar_messages = commands_of_bar;
        for m in metas {
            self.input.stream.list.append_message(m);
        }
        // TheMessageStream->propagateMessages.
        let in_replay = self.logic.is_replay();
        self.ui.observer_look = self
            .control_bar
            .as_ref()
            .is_some_and(|b| b.observer.look_at.is_some());
        let commands = {
            let mut host = AppHost {
                sim: self.logic.sim(),
                ui: &mut self.ui,
                view: &mut self.view,
                time_ms: self.time_ms,
                edge_scroll: self.edge_scroll,
                base_over_update_fps_ratio: self.pacer.base_over_update_fps_ratio(),
                in_replay,
            };
            self.input.propagate(&mut host, self.local_player)
        };
        // `HotKeyManager::executeHotKey`: the buttons of the bar the keys pressed (the click's
        // sound with them); what they make goes to the stream and the logic like a click's.
        let presses = std::mem::take(&mut self.ui.hot_key_presses);
        let mut hot_key_commands = Vec::new();
        if let (Some(bar), Some(sim)) = (self.control_bar.as_mut(), self.logic.sim()) {
            for slot in presses {
                self.sound_clicks += 1;
                for m in bar.press_slot(sim, &mut self.ui, slot) {
                    if zh_net::session::is_message_type_within_network_range(m.message_type() as i32) {
                        hot_key_commands.push(m);
                    } else {
                        self.input.stream.list.append_message(m);
                    }
                }
            }
        }
        // The space bar: `TheTacticalView->userLookAt(TheRadar->getLastEventLoc())`.
        if std::mem::take(&mut self.ui.view_last_radar_event) {
            if let Some(sim) = self.logic.sim() {
                let client = self.radar.as_ref().map(|r| &r.radar);
                if let Some(at) = crate::radar_ui::RadarUi::last_event_of(sim, client) {
                    self.view.look_at(at);
                }
            }
        }
        if std::mem::take(&mut self.ui.observer_toggle) {
            if let Some(bar) = self.control_bar.as_mut() {
                bar.toggle_observed();
            }
        }
        let mut report = TickReport {
            commands: commands.len(),
            ..TickReport::default()
        };
        let frame = self.logic.frame();
        let mut commands = commands;
        commands.extend(network_commands(&bar_messages, self.local_player));
        commands.extend(network_commands(&hot_key_commands, self.local_player));
        report.commands = commands.len();
        self.sent
            .extend(commands.iter().cloned().map(|c| (frame, c)));
        self.outbox.extend(commands);
        // GameEngine::update: the logic, when the pacer says it is due, then the client's step.
        // A network game's frame is the network's to allow (`canUpdateNetworkGameLogic`); the
        // pacer is asked only in a local game.
        // A popup message of the scripts that pauses holds the logic (`setGamePaused`).
        let held = self.control_bar.as_ref().is_some_and(|b| b.popup_pauses());
        let due = !self.logic.networked() && !held && self.pacer.can_update_logic(true);
        let fps = if dt > 0.0 { 1.0 / dt } else { 30.0 };
        let stepped = {
            let _t = zh_client_core::prof::scope("logic");
            self.logic
                .drive(self.time_ms, fps, &mut self.outbox, due)?
        };
        if stepped {
            let _t = zh_client_core::prof::scope("client_update");
            self.client_step();
            report.logic_stepped = true;
        }
        let notices = self.logic.take_notices();
        self.notices.extend(notices);
        self.run_script_client(dt);
        // The radar is made once the map and the simulation are there, and follows the logic.
        if let (None, Some(sim), Some(_)) = (&self.radar, self.logic.sim(), &self.control_bar) {
            self.radar = Some(crate::radar_ui::RadarUi::new(sim, self.scene.as_ref()));
        }
        if let (Some(radar), Some(sim), true) =
            (self.radar.as_mut(), self.logic.sim(), report.logic_stepped)
        {
            let _t = zh_client_core::prof::scope("radar_observe");
            radar.observe(sim, sim.world.frame);
            // The message lines and announcer lines that go with the radar's events
            // (`TheInGameUI->message`, `TheEva->setShouldPlay`).
            let frame = sim.world.frame;
            if let Some(bar) = self.control_bar.as_mut() {
                for (reaction, _) in &radar.reactions {
                    if let Some(label) = reaction.message() {
                        bar.in_game_message(label, None, frame);
                    }
                }
            }
            // The upgrades `ProductionUpdate` completed: the message, the sounds that follow the
            // object, and the announcer's line when the upgrade has no research sound.
            let valid = |name: &str| self.sound.as_ref().is_some_and(|s| s.manager.is_valid_event(name));
            for u in crate::radar_ui::RadarUi::upgrade_feedback(sim, &valid) {
                if let Some(bar) = self.control_bar.as_mut() {
                    bar.upgrade_complete_message(&u.display_name_label, frame);
                }
                self.pending_sounds.extend(u.sounds.into_iter().map(|name| {
                    zh_client_core::live_effects::SoundRequest {
                        name,
                        position: None,
                        object: Some(u.object),
                        player_index: None,
                        loop_frames: 0,
                    }
                }));
                if let (Some(eva), true) = (u.eva, self.sound.is_some()) {
                    self.pending_eva.push(eva.to_owned());
                }
            }
            if self.sound.is_some() {
                self.pending_eva.extend(
                    crate::radar_ui::RadarUi::eva_lines(sim)
                        .into_iter()
                        .map(str::to_owned),
                );
            }
        }
        // `ControlBar::update`: the bar follows the selection and the logic's new state.
        let multiplayer = self.logic.networked();
        if let (Some(bar), Some(sim)) = (self.control_bar.as_mut(), self.logic.sim()) {
            bar.multiplayer = multiplayer;
            let _t = zh_client_core::prof::scope("bar_update");
            bar.frame_ratio = self.pacer.base_over_update_fps_ratio();
            bar.update(sim, &mut self.ui, self.client_frames);
        }
        // The client has read this logic frame: its event logs start empty for the next one.
        if report.logic_stepped {
            self.logic.drain_client_events();
            if let Some(e) = self.effects.as_mut() {
                e.events_drained();
            }
            if let Some(bar) = self.control_bar.as_mut() {
                bar.events_drained();
            }
        }
        self.take_observer_view();
        {
            let _t = zh_client_core::prof::scope("sound");
            self.sound_step(dt, report.logic_stepped);
        }
        self.flash_new_selection();
        // `Drawable::updateDrawable`: every flash goes on by the logic frames this client frame is.
        self.client.update_tints(self.pacer.logic_over_fps_ratio());
        self.run_client_updates();
        self.client_frames += 1;
        Ok(report)
    }

    /// `Drawable::updateDrawable`'s client update modules, once per client frame: the trees sway
    /// in the breeze, a beacon makes its smoke and pulses on the radar, and the bone particle
    /// systems of animated drawables follow their bones.
    fn run_client_updates(&mut self) {
        use zh_client_core::client_update::ClientFrameInput;
        use zh_client_core::radar::RadarEventType;
        let frame = self.logic.frame();
        let breeze = self.logic.script_ui().map(|s| s.engine.breeze);
        let Some(sim) = self.logic.sim() else {
            return;
        };
        // `Drawable::isVisible`: in the view, with room for a tree's crown.
        let cull = zh_render::view_projection(&self.view.camera(), 10.0);
        let visible = |_: zh_common::types::ObjectId, p: &zh_common::math::Coord3D| {
            !zh_client_core::frame_scene::outside_frustum(&cull, [p.x, p.y, p.z], 60.0)
        };
        let pulses = self.client.update_client_modules(
            sim,
            ClientFrameInput {
                frame,
                time_scale: self.pacer.logic_over_fps_ratio(),
                breeze,
                particles: self.effects.as_mut().map(|e| &mut e.particles),
            },
            &visible,
        );
        if let Some(radar) = self.radar.as_mut() {
            for pulse in pulses {
                radar.radar.create_event(
                    &pulse.position,
                    RadarEventType::BeaconPulse,
                    pulse.seconds_to_live,
                    frame,
                );
            }
        }
        if let (Some(effects), Some(models)) = (self.effects.as_mut(), self.models.as_mut()) {
            effects.update_animated_bone_systems(sim, &self.client, &mut models.assets);
        }
    }

    /// `Drawable::onSelected` (`flashAsSelected`) of each drawable selected since the last frame:
    /// white, or the object's indicator colour (a custom one included) when
    /// `SelectionFlashHouseColor` is on, saturated by `SelectionFlashSaturationFactor`.
    fn flash_new_selection(&mut self) {
        let ids = std::mem::take(&mut self.ui.newly_selected);
        let selected = ids.len();
        let asked = std::mem::take(&mut self.pending_flashes);
        let Some(sim) = self.logic.sim() else {
            return;
        };
        // A flash with a colour plays that colour; without one it is the selection's.
        let ids: Vec<(zh_common::types::ObjectId, Option<[f32; 3]>)> = ids
            .into_iter()
            .map(|id| (id, None))
            .chain(asked)
            .collect();
        let global = &sim.rules.global_data;
        // `Drawable::onSelected`: a selected Overlord or Helix flashes its portable structure too
        // (`clientVisibleContainedFlashAsSelected`); a flash somebody asked for does not.
        let mut ids = ids;
        for i in 0..selected.min(ids.len()) {
            let extra = contained_flash_targets(sim, ids[i].0);
            ids.extend(extra.into_iter().map(|id| (id, None)));
        }
        for (id, given) in ids {
            let Some(rec) = sim
                .world
                .objects
                .slot_by_id(id)
                .and_then(|s| sim.world.objects.get(s))
            else {
                continue;
            };
            let player_color = sim.player_of_team(rec.team_id).map_or(0, |p| p.color);
            let color = zh_client_core::house_color::indicator_color(rec.indicator_color, player_color);
            let peak = zh_client_core::tint_envelope::selection_flash_peak(
                color,
                global.selection_flash_house_color != zh_common::types::FALSE,
                global.selection_flash_saturation_factor,
            );
            self.client.flash_as_selected(id, given.unwrap_or(peak));
        }
    }

    /// The sound's frame: what the effects asked for, the selection and orders, the radar's
    /// reactions, and the microphone.
    fn sound_step(&mut self, dt: f32, logic_stepped: bool) {
        let (Some(sound), Some(sim)) = (self.sound.as_mut(), self.logic.sim()) else {
            return;
        };
        let mut requests = self
            .effects
            .as_mut()
            .map(|e| std::mem::take(&mut e.sounds))
            .unwrap_or_default();
        requests.append(&mut self.pending_sounds);
        if let Some(e) = self.effects.as_mut() {
            self.pending_eva
                .extend(std::mem::take(&mut e.eva).into_iter().map(str::to_owned));
        }
        let reactions: &[_] = self.radar.as_ref().map_or(&[], |r| r.reactions.as_slice());
        let commands = &self.sent[self.sound_commands_seen.min(self.sent.len())..];
        sound.step(crate::sound::SoundInput {
            sim,
            dt,
            logic_stepped,
            frame: self.logic.frame(),
            view: &self.view,
            viewer: self.shroud_player.unwrap_or(self.local_player),
            requests,
            selected: &self.ui.selected,
            commands,
            // The radar's reactions are of the last logic frame only.
            reactions: if logic_stepped { reactions } else { &[] },
            insufficient_funds: self.ui.eva_insufficient_funds,
            clicks: std::mem::take(&mut self.sound_clicks),
            eva_events: self
                .control_bar
                .as_mut()
                .map(|b| std::mem::take(&mut b.gen.eva_events))
                .unwrap_or_default()
                .into_iter()
                .chain(std::mem::take(&mut self.pending_eva))
                .collect(),
        });
        self.sound_commands_seen = self.sent.len();
    }

    /// What `GameLogic::onPlaceBeacon` told the client since the last call: the in game messages
    /// (`GUI:TooManyBeacons`, `GUI:BeaconPlacementFailed`, `GUI:BeaconPlaced` with the player's
    /// name), the sounds (`BeaconPlacementFailed`, `BeaconPlaced`, at the place and for the
    /// player), the radar's information event on a beacon placed (`TheRadar->createEvent` with
    /// its default four seconds) and `EVA_BeaconDetected` for an ally's.
    fn show_beacon_events(&mut self) {
        use zh_client_core::live_effects::SoundRequest;
        use zh_client_core::radar::RadarEventType;
        use zh_logic::sim::BeaconEvent;
        let frame = self.logic.frame();
        let Some(sim) = self.logic.sim() else {
            return;
        };
        let events = &sim.world.beacon_events;
        let from = self.beacon_events_seen.min(events.len());
        self.beacon_events_seen = events.len();
        let sound = |name: &str, player: i32, pos: &zh_common::math::Coord3D| SoundRequest {
            name: name.to_owned(),
            position: Some(*pos),
            object: None,
            player_index: Some(player),
            loop_frames: 0,
        };
        for event in &events[from..] {
            match event {
                BeaconEvent::TooMany { player, pos } | BeaconEvent::PlacementFailed { player, pos } => {
                    let text = if matches!(event, BeaconEvent::TooMany { .. }) {
                        "GUI:TooManyBeacons"
                    } else {
                        "GUI:BeaconPlacementFailed"
                    };
                    if let Some(bar) = self.control_bar.as_mut() {
                        bar.in_game_message(text, None, frame);
                    }
                    self.pending_sounds.push(sound("BeaconPlacementFailed", *player, pos));
                }
                BeaconEvent::Placed { player, pos, eva, .. } => {
                    if let Some(bar) = self.control_bar.as_mut() {
                        let name = sim
                            .world
                            .players
                            .player(*player)
                            .map(|p| String::from_utf16_lossy(&p.display_name))
                            .unwrap_or_default();
                        bar.in_game_message("GUI:BeaconPlaced", Some(&name), frame);
                    }
                    self.pending_sounds.push(sound("BeaconPlaced", *player, pos));
                    // "Beacons are a rare event; play a nifty radar event thingy."
                    if let Some(radar) = self.radar.as_mut() {
                        radar.radar.create_event(pos, RadarEventType::Information, 4.0, frame);
                    }
                    if *eva {
                        self.pending_eva.push("BEACONDETECTED".to_owned());
                    }
                }
            }
        }
    }

    /// The scripts' camera moves and input lock, then the move in progress by `dt` seconds.
    fn run_script_client(&mut self, dt: f32) {
        if let Some(sv) = self.logic.script_ui() {
            let sim = self.logic.sim();
            let waypoint = |name: &str| {
                sv.waypoints
                    .iter()
                    .rev()
                    .find(|(n, _)| n.eq_ignore_ascii_case(name))
                    .map(|(_, p)| *p)
            };
            let object = |name: &str| {
                let id = sv.named.iter().find(|(n, _)| n == name)?.1;
                let sim = sim?;
                let slot = sim.world.objects.slot_by_id(id)?;
                Some(*sim.world.objects.get(slot)?.thing.get_position())
            };
            self.script_client
                .pump(sv.ui, &mut self.view, &waypoint, &object);
        }
        self.script_client.update(dt, &mut self.view);
        // The named timers: the scripts' actions, then each line from its counter.
        let timers = self.script_client.take_timer_commands();
        let frame = self.logic.frame();
        if let Some(bar) = self.control_bar.as_mut() {
            let sv = self.logic.script_ui();
            let counter = |name: &str| {
                sv.as_ref()
                    .and_then(|v| v.engine.counter(name))
                    .map_or(0, |c| c.value)
            };
            bar.run_named_timers(timers, frame, &counter);
        }
        self.show_beacon_events();
        self.run_end_window_commands();
        // `InGameUI::popupMessage` for each message the scripts asked for since.
        if let Some(bar) = self.control_bar.as_mut() {
            while let Some(p) = self.script_client.popups.get(self.popups_shown) {
                bar.show_popup(&p.message, p.x, p.y, p.width, p.pause);
                self.popups_shown += 1;
            }
        }
    }

    /// The victory, defeat and game over windows of the scripts (`ScriptActions::doVictory`,
    /// `doDefeat`, `doLocalDefeat`, `closeWindows`). An observer, or a player who has been shown
    /// the local defeat window, gets the game over window in place of victory and defeat; an
    /// observer gets none for a local defeat.
    fn run_end_window_commands(&mut self) {
        use crate::end_window_ui::{EndCommand as E, EndWindow as W};
        let commands = self.script_client.take_end_commands();
        if commands.is_empty() {
            return;
        }
        let observer = self.logic.sim().is_some_and(|sim| {
            let players = &sim.world.players;
            players
                .player(players.local_player())
                .is_some_and(|p| p.observer)
        });
        let defeat_shown = self
            .logic
            .script_ui()
            .is_some_and(|sv| sv.engine.shown_mp_local_defeat_window);
        let Some(bar) = self.control_bar.as_mut() else {
            return;
        };
        for command in commands {
            match command {
                E::Close => bar.close_end_window(),
                E::ShowVictory | E::ShowDefeat => {
                    bar.close_end_window();
                    bar.show_end_window(if observer || defeat_shown {
                        W::Observer
                    } else if command == E::ShowVictory {
                        W::Victory
                    } else {
                        W::Defeat
                    });
                }
                E::ShowLocalDefeat => {
                    bar.close_end_window();
                    if !observer {
                        bar.show_end_window(W::LocalDefeat);
                    }
                }
            }
        }
    }

    /// `GameClient::step`: the drawables and the effects follow the logic frame that just ran.
    fn client_step(&mut self) {
        let frame = self.logic.frame();
        let Some(sim) = self.logic.sim() else {
            return;
        };
        {
            let _t = zh_client_core::prof::scope("  drawables");
            match self.models.as_mut() {
                Some(models) => self.client.update(sim, models, frame),
                None => self.client.update(sim, &mut NoModels, frame),
            }
        }
        if let (Some(effects), Some(models)) = (self.effects.as_mut(), self.models.as_mut()) {
            let _t = zh_client_core::prof::scope("  effects");
            effects.update(sim, &self.client, &mut models.assets, frame);
            // A flood wave reached the end of its path: `TheRadar->refreshTerrain`.
            for (id, color) in std::mem::take(&mut effects.flashes) {
                self.pending_flashes.push((id, color));
            }
            // `SpecialAbilityUpdate` of a capture: the building flashes "in MY house color, not
            // his" (the user's indicator colour, saturated) and ticks.
            for (user, target) in std::mem::take(&mut effects.capture_flashes) {
                let Some(rec) = sim
                    .world
                    .objects
                    .slot_by_id(user)
                    .and_then(|s| sim.world.objects.get(s))
                else {
                    continue;
                };
                let player_color = sim.player_of_team(rec.team_id).map_or(0, |p| p.color);
                let color = zh_client_core::house_color::indicator_color(rec.indicator_color, player_color);
                let peak = zh_client_core::tint_envelope::saturate_rgb(
                    zh_client_core::tint_envelope::rgb_from_int(color),
                    sim.rules.global_data.selection_flash_saturation_factor,
                );
                self.pending_flashes.push((target, Some(peak)));
                if let Some(sound) = self.sound.as_ref() {
                    let name = sound.manager.misc.defector_timer_tick_sound.clone();
                    if !name.is_empty() {
                        self.pending_sounds.push(zh_client_core::live_effects::SoundRequest {
                            name,
                            position: None,
                            object: Some(target),
                            player_index: None,
                            loop_frames: 0,
                        });
                    }
                }
            }
            if std::mem::take(&mut effects.radar_refresh) {
                if let Some(radar) = self.radar.as_mut() {
                    radar.refresh_terrain(sim, self.scene.as_ref());
                }
            }
        }
        if let Some(player) = self.shroud_player {
            let _t = zh_client_core::prof::scope("  shroud_track");
            self.tracker.observe(sim, player, frame);
        }
        // What was selected and has died is no longer selected.
        let dead = |id: zh_common::types::ObjectId| {
            sim.world
                .objects
                .slot_by_id(id)
                .and_then(|s| sim.world.objects.get(s))
                // A unit that went inside a container has its drawable hidden, and a hidden
                // drawable is deselected (`Drawable::updateHiddenStatus`).
                .map_or(true, |r| r.is_effectively_dead() != 0 || r.contained_by.is_some())
        };
        self.ui.selected.retain(|&id| !dead(id));
    }

    /// Runs client frames of `dt` seconds until `frames` logic frames have run (or `max_ticks`
    /// client frames have passed). Returns the client frames it took.
    pub fn run_logic_frames(
        &mut self,
        frames: UnsignedInt,
        dt: f32,
        max_ticks: u32,
    ) -> Result<u32, String> {
        let target = self.logic.frame() + frames;
        let mut ticks = 0;
        while self.logic.frame() < target && ticks < max_ticks {
            self.tick(dt)?;
            ticks += 1;
        }
        Ok(ticks)
    }
}

/// `OverlordContain::clientVisibleContainedFlashAsSelected` and
/// `HelixContain::clientVisibleContainedFlashAsSelected`: the passengers that are portable
/// structures (the Overlord's bunker, the Helix's gun), which flash when their container is
/// selected. Any other container flashes nothing (`OpenContain`'s is empty).
pub fn contained_flash_targets(sim: &SimContext, id: zh_common::types::ObjectId) -> Vec<zh_common::types::ObjectId> {
    use zh_logic::modules::contain::helix_contain::HelixContain;
    use zh_logic::modules::contain::overlord_contain::OverlordContain;
    use zh_logic::rules::kind_of::KindOfType;
    let world = &sim.world;
    let Some(rec) = world
        .objects
        .slot_by_id(id)
        .and_then(|s| world.objects.get(s))
    else {
        return Vec::new();
    };
    let Some(any) = rec
        .contain_slot
        .and_then(|slot| world.modules.payload(slot))
        .and_then(|m| m.as_any())
    else {
        return Vec::new();
    };
    let candidates: Vec<zh_common::types::ObjectId> =
        if let Some(overlord) = any.downcast_ref::<OverlordContain>() {
            overlord.state.core.contain_list.clone()
        } else if let Some(helix) = any.downcast_ref::<HelixContain>() {
            vec![helix.0.portable_structure_id]
        } else {
            Vec::new()
        };
    candidates
        .into_iter()
        .filter(|&c| {
            world
                .objects
                .slot_by_id(c)
                .and_then(|s| world.objects.get(s))
                .is_some_and(|r| {
                    r.thing
                        .get_template(&sim.rules.thing_factory)
                        .is_kind_of(KindOfType::PortableStructure)
                        != 0
                })
        })
        .collect()
}
