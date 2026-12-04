//! A running game: the owner of the world, the script engine and the replay's
//! commands, stepping `GameLogic::update` (`gamelogic::frame`) one frame at a time.
//! Packet `PKT-440`, slice L12 of `docs/STAGE1_COMPLETION_PLAN.md`; the games are
//! compared with the reference in `tests/golden_game_frames.rs`.
//!
//! Not everything of a frame is ported. What a game reaches and the port cannot do
//! is tallied ([`GameSession::unported`]); the steps no tally can see are named in
//! [`UNPORTED_FRAME_STEPS`].

use std::collections::BTreeMap;

use zh_common::io::recorder::{ReplayCommand, ReplayError, ReplayReader};
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, ObjectId, UnsignedInt};

use crate::ai::ai_player;
use crate::gamelogic::command_target::{
    dispatch_game_command, select_at_start, CommandGame, CommandPlayers, CommandState,
};
use crate::gamelogic::frame::{run_frame, FrameSeams};
use crate::gamelogic::game_crc::{crc_due, game_crc, CrcStrings, GameCrc, GameCrcError};
use crate::gamelogic::game_engine::{GameDataLoader, StartupStores};
use crate::gamelogic::save_game::SaveParts;
use crate::spatial::sides_list::SidesList;
use crate::gamelogic::game_logic::{
    skipped_modules, start_new_game, GameStart, StartError, StartParms,
};
use crate::player::build_assistant::BuildContext;
use crate::player::team::TeamFactory;
use crate::scripts::{GameScripts, ScriptGame};
use crate::sim::SimContext;

/// The steps of a frame with no port. A game that depends on one goes wrong without
/// any tally, so a driver says so before it plays.
pub const UNPORTED_FRAME_STEPS: [&str; 1] = ["TerrainLogic::update (water tables)"];

/// `GAME_LAN` and `GAME_INTERNET` (`rts::isMultiplayerGame`).
const NETWORK_GAME_MODES: [i32; 2] = [1, 5];

/// When `GameLogic::update` takes a CRC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrcCadence {
    /// Every `REPLAY_CRC_INTERVAL` frames.
    Solo,
    /// `RecorderClass::isMultiplayer`, which in playback is any game with an
    /// occupied slot: every `TheGameInfo->getCRCInterval()` frames. `network`
    /// is a game recorded over a network.
    Multiplayer {
        interval: UnsignedInt,
        network: bool,
    },
}

impl CrcCadence {
    pub fn of_replay(replay: &ReplayReader<'_>) -> Self {
        if !replay
            .options
            .slots
            .iter()
            .any(|s| s.is_human() || s.is_ai())
        {
            return Self::Solo;
        }
        Self::Multiplayer {
            interval: replay.options.crc_interval as UnsignedInt,
            network: NETWORK_GAME_MODES.contains(&replay.params.original_game_mode),
        }
    }

    pub fn is_due(self, frame: UnsignedInt) -> bool {
        match self {
            Self::Solo => crc_due(frame, None),
            Self::Multiplayer {
                interval,
                network: true,
            } => crc_due(frame, Some(interval)),
            // Only a network game skips frame 0 in a retail CRC build.
            Self::Multiplayer { interval, .. } => frame.checked_rem(interval) == Some(0),
        }
    }
}

/// The CRC of one checkpoint.
#[derive(Debug, Clone)]
pub struct Checkpoint {
    pub frame: UnsignedInt,
    /// As a `DEEP_CRC_TO_MEMORY` build computes it, which the local reference is.
    pub deep: GameCrc,
    /// As a build with plain `XferCRC` computes it.
    pub plain: GameCrc,
}

#[derive(Debug)]
pub enum SessionError {
    /// The replay's commands could not be read.
    Replay(ReplayError),
    /// The state at a checkpoint could not be hashed.
    Crc(UnsignedInt, GameCrcError),
}

/// A game being played.
pub struct GameSession<'r> {
    /// The world and what `startNewGame` made around it.
    pub state: GameStart,
    /// The command dispatcher's state.
    pub commands: CommandState,
    /// Calls a frame could not carry out.
    pub frame_unported: BTreeMap<&'static str, u32>,
    /// Behavior modules objects made since the start were made without.
    skipped_modules: BTreeMap<(String, &'static str), u32>,
    /// Object ids below this have been looked at for `skipped_modules`.
    next_unchecked_id: Int,
    replay: Option<ReplayReader<'r>>,
    cadence: CrcCadence,
    /// Commands for the next frame's command list from outside the replay: what `TheCommandList`
    /// holds in a game without a recording (the local player's orders, or the network layer's
    /// relayed ones). Empty in a replay game, and the replay game does not take them.
    pub pending_commands: Vec<ReplayCommand>,
}

/// The unported parts of a frame the session does carry out.
struct Seams<'s, 'r> {
    replay: &'s mut Option<ReplayReader<'r>>,
    pending: &'s mut Vec<ReplayCommand>,
    commands: &'s mut CommandState,
    unported: &'s mut BTreeMap<&'static str, u32>,
    scripts: &'s mut GameScripts,
    teams: &'s mut TeamFactory,
    stores: &'s StartupStores,
    waypoints: &'s [(String, Coord3D)],
    named_objects: &'s mut Vec<(String, ObjectId)>,
    sides: &'s mut SidesList,
    crc_point: &'s mut dyn FnMut(&mut SimContext, SaveParts<'_>),
}

impl FrameSeams for Seams<'_, '_> {
    fn logic_crc(&mut self, sim: &mut SimContext) {
        let parts = SaveParts {
            sides: self.sides,
            teams: self.teams,
            stores: self.stores,
            scripts: self.scripts,
            waypoints: self.waypoints,
            named_objects: self.named_objects,
        };
        (self.crc_point)(sim, parts);
    }

    fn script_engine(&mut self, sim: &mut SimContext) {
        let game = ScriptGame {
            teams: self.teams,
            stores: self.stores,
            waypoints: self.waypoints,
            named_objects: self.named_objects,
        };
        self.scripts.update(sim, game);
    }

    fn player_ai(&mut self, sim: &mut SimContext, player: Int) {
        let pathfind_extent = sim
            .terrain
            .terrain_logic()
            .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
        let mut cx = BuildContext {
            sim,
            named: self.named_objects,
            unported: self.unported,
            pathfind_extent,
            teams: Some(self.teams),
            scripts: Some(self.scripts),
            stores: Some(self.stores),
            waypoints: self.waypoints,
        };
        ai_player::update(&mut cx, player);
    }

    fn team_generic_scripts(&mut self, sim: &mut SimContext, player: Int) {
        let game = ScriptGame {
            teams: self.teams,
            stores: self.stores,
            waypoints: self.waypoints,
            named_objects: self.named_objects,
        };
        self.scripts.update_generic_scripts(sim, game, player);
    }

    fn is_time_frozen(&mut self, _sim: &SimContext) -> Bool {
        Bool::from(self.scripts.is_time_frozen())
    }

    fn build_assistant(&mut self, sim: &mut SimContext) {
        crate::player::build_assistant::update_sell_list(sim);
    }

    fn victory_conditions(&mut self, sim: &mut SimContext) {
        let mut victory = std::mem::take(&mut sim.world.victory_conditions);
        victory.update(sim, self.teams, &self.stores.player_templates);
        sim.world.victory_conditions = victory;
    }

    fn command_list(&mut self, sim: &mut SimContext) {
        let Some(replay) = self.replay.as_mut() else {
            for message in std::mem::take(self.pending) {
                if message.is_delivered() {
                    let game = CommandGame {
                        scripts: &mut self.scripts.engine,
                        players: Some(CommandPlayers {
                            teams: &mut *self.teams,
                            templates: &self.stores.player_templates,
                            max_beacons_per_player: self.stores.multiplayer.as_ref().map_or(3, |m| m.max_beacons_per_player()),
                        }),
                    };
                    dispatch_game_command(sim, game, self.commands, &message);
                }
            }
            return;
        };
        for message in replay.commands_for_frame(sim.world.frame) {
            if message.is_delivered() {
                let game = CommandGame {
                    scripts: &mut self.scripts.engine,
                    players: Some(CommandPlayers {
                        teams: &mut *self.teams,
                        templates: &self.stores.player_templates,
                            max_beacons_per_player: self.stores.multiplayer.as_ref().map_or(3, |m| m.max_beacons_per_player()),
                    }),
                };
                dispatch_game_command(sim, game, self.commands, &message);
            }
        }
    }
}

impl<'r> GameSession<'r> {
    /// Starts the game of `parms`, to play the commands of `replay`.
    pub fn start(
        loader: GameDataLoader,
        parms: StartParms,
        replay: Option<ReplayReader<'r>>,
    ) -> Result<Self, StartError> {
        let mut state = start_new_game(loader, parms)?;
        // A session is the headless engine: `ParticleSystemManagerDummy` loads no
        // particle template (`ParticleSys.h`), so nothing that draws from the logic
        // stream only for a particle system does (`EMPUpdate`, `SpecialAbilityUpdate`).
        state.sim.rules.global_data.headless = zh_common::types::TRUE;
        if replay.is_some() {
            state.watch_as_observer();
        }
        let commands = CommandState::default();
        select_at_start(&mut state.sim.world.player_squads, &state.selections);
        let cadence = replay
            .as_ref()
            .map_or(CrcCadence::Solo, CrcCadence::of_replay);
        Ok(Self {
            next_unchecked_id: state.sim.world.next_object_id,
            state,
            commands,
            frame_unported: BTreeMap::new(),
            skipped_modules: BTreeMap::new(),
            replay,
            cadence,
            pending_commands: Vec::new(),
        })
    }

    /// The logic frames played.
    pub fn frame(&self) -> UnsignedInt {
        self.state.sim.world.frame
    }

    pub fn cadence(&self) -> CrcCadence {
        self.cadence
    }

    /// The replay being played, to see how far its commands have been taken.
    pub fn replay(&self) -> Option<&ReplayReader<'r>> {
        self.replay.as_ref()
    }

    /// Takes the replay's commands of the frames before `frame` without playing
    /// them, for a game loaded as it stood at that frame.
    pub fn skip_replay_to(&mut self, frame: UnsignedInt) {
        if let Some(replay) = self.replay.as_mut() {
            for earlier in 0..frame {
                replay.commands_for_frame(earlier);
            }
        }
    }

    /// `TheGameLogic->getCRC` of the world as it stands.
    pub fn game_crc(&self, strings: CrcStrings) -> Result<GameCrc, GameCrcError> {
        game_crc(&self.state.sim, strings, None)
    }

    /// One `GameLogic::update`, showing `crc_point` the world where the reference
    /// takes a CRC in it (not called while time is frozen).
    pub fn step_observed(&mut self, mut crc_point: impl FnMut(&SimContext)) {
        self.step_with_parts(|sim, _| crc_point(sim));
    }

    /// The sim and what is beside it, as a save takes them.
    pub fn save_parts(&mut self) -> (&mut SimContext, SaveParts<'_>) {
        let GameStart {
            sim,
            sides,
            scripts,
            teams,
            stores,
            waypoints,
            named_objects,
            ..
        } = &mut self.state;
        let parts = SaveParts {
            sides,
            teams,
            stores,
            scripts,
            waypoints,
            named_objects,
        };
        (sim, parts)
    }

    /// `step_observed`, with everything a save at that point reads.
    pub fn step_with_parts(&mut self, mut crc_point: impl FnMut(&mut SimContext, SaveParts<'_>)) {
        let GameStart {
            sim,
            scripts,
            teams,
            stores,
            waypoints,
            named_objects,
            sides,
            ..
        } = &mut self.state;
        let mut seams = Seams {
            replay: &mut self.replay,
            pending: &mut self.pending_commands,
            commands: &mut self.commands,
            unported: &mut self.frame_unported,
            scripts,
            teams,
            stores,
            waypoints,
            named_objects,
            sides,
            crc_point: &mut crc_point,
        };
        run_frame(sim, &mut seams);
        self.check_new_objects();
    }

    /// One frame, and its CRC when the cadence asks for one.
    pub fn step(&mut self) -> Result<Option<Checkpoint>, SessionError> {
        let cadence = self.cadence;
        let mut taken = None;
        self.step_observed(|sim| {
            let frame = sim.world.frame;
            if !cadence.is_due(frame) {
                return;
            }
            let crc = |strings| game_crc(sim, strings, None);
            let checkpoint = crc(CrcStrings::LengthPrefixed).and_then(|deep| {
                Ok(Checkpoint {
                    frame,
                    deep,
                    plain: crc(CrcStrings::Plain)?,
                })
            });
            taken = Some(checkpoint.map_err(|e| SessionError::Crc(frame, e)));
        });
        if let Some(error) = self.replay.as_ref().and_then(|r| r.error()) {
            return Err(SessionError::Replay(error.clone()));
        }
        taken.transpose()
    }

    /// Looks at the objects made since the last call, as far as they still exist.
    fn check_new_objects(&mut self) {
        let sim = &self.state.sim;
        let end = sim.world.next_object_id;
        for id in self.next_unchecked_id..end {
            if let Some(slot) = sim.world.objects.slot_by_id(ObjectId(id)) {
                for key in skipped_modules(sim, slot) {
                    *self.skipped_modules.entry(key).or_insert(0) += 1;
                }
            }
        }
        self.next_unchecked_id = end;
    }

    /// What the game has reached so far that the port could not do, with how often.
    pub fn unported(&self) -> BTreeMap<String, u64> {
        let mut out = BTreeMap::new();
        let mut add = |what: String, count: u64| *out.entry(what).or_insert(0) += count;
        let report = &self.state.report;
        for (call, &n) in &report.unported {
            add(format!("game start: {call}"), n.into());
        }
        for ((module, reason), &n) in report.skipped_modules.iter().chain(&self.skipped_modules) {
            add(format!("object without {module} ({reason})"), n.into());
        }
        for kind in &self.commands.not_carried_out {
            add(format!("command type {kind} not carried out"), 1);
        }
        for (kind, number) in &self.commands.unknown_names {
            add(format!("command type {kind} names unknown {number}"), 1);
        }
        for (call, &n) in self.commands.unported.iter().chain(&self.frame_unported) {
            add(format!("call: {call}"), n.into());
        }
        let engine = &self.state.scripts.engine;
        for (kind, &n) in &engine.unported_conditions {
            add(format!("script condition type {kind}"), n);
        }
        for (kind, &n) in &engine.unported_actions {
            add(format!("script action type {kind}"), n);
        }
        for (call, &n) in &self.state.scripts.unported {
            add(format!("script call: {call}"), n);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_cadence_of_each_kind_of_game() {
        let due = |cadence: CrcCadence| -> Vec<u32> {
            (0..=250).filter(|&f| cadence.is_due(f)).collect()
        };
        assert_eq!(due(CrcCadence::Solo), [0, 100, 200]);
        let skirmish = CrcCadence::Multiplayer {
            interval: 120,
            network: false,
        };
        assert_eq!(due(skirmish), [0, 120, 240]);
        let network = CrcCadence::Multiplayer {
            interval: 120,
            network: true,
        };
        assert_eq!(due(network).contains(&0), !cfg!(feature = "retail-crc"));
        let never = CrcCadence::Multiplayer {
            interval: 0,
            network: false,
        };
        assert_eq!(due(never), [0u32; 0]);
    }
}
