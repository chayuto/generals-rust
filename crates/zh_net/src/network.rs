//! The lockstep driver of `Network.cpp`: when a command made now is to run, when a frame may run,
//! and the run-ahead and frame rate the router decided.
//!
//! This is `Network::update` and what it calls, without the `GameLogic`, `TheCommandList` and
//! window code: the game's commands for the frame go in, the commands that are to run on the
//! frame come out. The session bridge to `GameSession` is N3's. `TheGameLogic->getFrame()` and
//! the monotonic clock are arguments.
//!
//! Packet: slice N2 of docs/CLIENT_ARCHITECTURE_PLAN.md. Tests:
//! `crates/zh_net/tests/lockstep_sim.rs`.

use crate::command_msg::{NetCommandBody, NetGameCommand};
use crate::config::NetConfig;
use crate::connection_manager::{ConnectionManager, Tick};
use crate::defs::{NetLocalStatus, PlayerLeaveCode};

/// A command that runs on the frame `Network::RelayCommandsToCommandList` handed over.
#[derive(Debug, Clone, PartialEq)]
pub enum FrameCommand {
    /// A game command and the slot of the player that issued it.
    Game { player_id: u8, game: NetGameCommand },
    /// `NETCOMMANDTYPE_DESTROYPLAYER`: the player at this slot self-destructs.
    DestroyPlayer { slot: u32 },
}

/// What one `Network::update` produced.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NetUpdate {
    /// `isFrameDataReady`: the frame may run, with `commands`.
    pub frame_data_ready: bool,
    /// `isStalling`.
    pub is_stalling: bool,
    pub commands: Vec<FrameCommand>,
}

/// `Network`.
pub struct Network {
    cfg: NetConfig,
    con_mgr: ConnectionManager,
    run_ahead: i32,
    frame_rate: i32,
    last_frame: u32,
    last_execution_frame: i32,
    last_frame_completed: i32,
    frame_data_ready: bool,
    is_stalling: bool,
    did_self_slug: bool,
    local_status: NetLocalStatus,
    /// `m_perfCountFreq`: the clock is nanoseconds.
    perf_count_freq: i64,
    next_frame_time: i64,
}

impl Network {
    /// `Network::init` around a connection manager that is set up and has its users.
    pub fn new(cfg: NetConfig, con_mgr: ConnectionManager) -> Network {
        let run_ahead = std::cmp::min(
            std::cmp::max(30, cfg.min_runahead),
            cfg.max_frames_ahead / 2,
        );
        Network {
            cfg,
            con_mgr,
            run_ahead,
            frame_rate: 30,
            last_frame: 0,
            last_execution_frame: run_ahead - 1,
            last_frame_completed: run_ahead - 1,
            frame_data_ready: false,
            is_stalling: false,
            did_self_slug: false,
            local_status: NetLocalStatus::PreGame,
            perf_count_freq: 1_000_000_000,
            next_frame_time: 0,
        }
    }

    /// The part of `Network::parseUserList` that follows the connection manager's: frames 1 to
    /// `run_ahead - 1` have no commands, as the game starts on frame 1 and the first command made
    /// is for `run_ahead` frames later.
    pub fn start_game(&mut self) {
        self.con_mgr.destroy_game_messages();
        self.con_mgr.zero_frames(1, (self.run_ahead - 1) as u32);
    }

    pub fn con_mgr(&self) -> &ConnectionManager {
        &self.con_mgr
    }

    pub fn con_mgr_mut(&mut self) -> &mut ConnectionManager {
        &mut self.con_mgr
    }

    pub fn run_ahead(&self) -> i32 {
        self.run_ahead
    }

    pub fn frame_rate(&self) -> i32 {
        self.frame_rate
    }

    pub fn local_status(&self) -> NetLocalStatus {
        self.local_status
    }

    pub fn is_player_connected(&self, slot: i32) -> bool {
        self.con_mgr.is_player_connected(slot)
    }

    fn tick(&self, now_ns: i64, game_frame: u32, display_fps: f32) -> Tick {
        Tick {
            now_ms: now_ns / 1_000_000,
            game_frame,
            display_fps,
        }
    }

    /// `getExecutionFrame`: the frame a command made now runs on, never before one given out.
    pub fn execution_frame(&mut self, game_frame: u32) -> i32 {
        let logic_frame = game_frame as i32 + self.run_ahead;
        if logic_frame > self.last_execution_frame {
            self.last_execution_frame = logic_frame;
            return logic_frame;
        }
        self.last_execution_frame
    }

    /// `updateLogicFrame`: on a new game frame, sends the frame information of each frame the
    /// run-ahead has reached. The first game frame (1) starts the game.
    fn update_logic_frame(&mut self, game_frame: u32) {
        if self.last_frame != game_frame || self.local_status == NetLocalStatus::PreGame {
            if self.local_status == NetLocalStatus::PreGame {
                if game_frame == 1 {
                    self.local_status = NetLocalStatus::InGame;
                    // Frame 0 was skipped; clear it.
                    let _ = self.con_mgr.frame_command_list(0);
                } else {
                    return;
                }
            }
            if self.local_status == NetLocalStatus::InGame {
                let execution_frame = self.execution_frame(game_frame);
                let mut i = self.last_frame_completed + 1;
                while i < execution_frame {
                    self.con_mgr.process_frame_tick(i as u32);
                    self.last_frame_completed = i;
                    i += 1;
                }
            }
            self.last_frame = game_frame;
        }
    }

    /// `processCommand` for `MSG_CLEAR_GAME_DATA`: the local player is leaving. Announces it for
    /// the frame after the last one that will run and sends the frame information through it.
    pub fn leave_game(&mut self, game_frame: u32, now_ns: i64, display_fps: f32) {
        let clock = self.tick(now_ns, game_frame, display_fps);
        self.con_mgr.set_clock(clock);
        // `GetCommandsFromCommandList` brings the frame ticks up to date before it looks at a
        // message.
        self.update_logic_frame(game_frame);
        if self.local_status != NetLocalStatus::InGame {
            return;
        }
        let execution_frame = self.execution_frame(game_frame);
        self.con_mgr
            .handle_local_player_leaving(execution_frame as u32 + 1);
        self.con_mgr.process_frame_tick(execution_frame as u32);
        self.con_mgr.process_frame_tick(execution_frame as u32 + 1);
        self.last_frame_completed = execution_frame;
        self.local_status = NetLocalStatus::Leaving;
    }

    /// `AllCommandsReady`.
    pub fn all_commands_ready(&mut self, frame: u32) -> bool {
        if self.local_status == NetLocalStatus::PreGame
            || self.local_status == NetLocalStatus::PostGame
        {
            return true;
        }
        self.con_mgr
            .set_execution_state(self.run_ahead, self.last_execution_frame);
        let ready = self.con_mgr.all_commands_ready(frame, false);
        self.last_execution_frame = self.con_mgr.last_execution_frame();
        ready
    }

    /// `getBufferedFramesAvailable`: how many frames from `game_frame` could run now.
    pub fn buffered_frames_available(&mut self, game_frame: u32) -> u32 {
        let mut ready = 0u32;
        while self.all_commands_ready(game_frame + ready) && ready < 100 {
            ready += 1;
        }
        ready
    }

    /// `timeForNewFrame`: the frame pacing. A peer whose cushion of early commands is under the
    /// slack slows itself by a tenth.
    fn time_for_new_frame(&mut self, now_ns: i64) -> bool {
        let mut frame_delay = self.perf_count_freq / self.frame_rate as i64;
        let cushion = self.con_mgr.minimum_cushion() as f32;
        let run_ahead_percentage =
            self.run_ahead as f32 * (self.cfg.run_ahead_slack as f32 / 100.0f32);
        if cushion < run_ahead_percentage {
            let old = frame_delay;
            frame_delay += old / 10;
            self.did_self_slug = true;
        }
        if now_ns >= self.next_frame_time {
            if self.next_frame_time + 2 * frame_delay < now_ns {
                self.next_frame_time = now_ns;
            } else {
                self.next_frame_time += frame_delay;
            }
            return true;
        }
        false
    }

    /// `Network::update`. `new_commands` are the game commands made since the last call
    /// (`TheCommandList`'s network-range messages), `now_ns` is the monotonic clock,
    /// `game_frame` is `TheGameLogic->getFrame()`.
    pub fn update(
        &mut self,
        game_frame: u32,
        now_ns: i64,
        display_fps: f32,
        new_commands: Vec<NetGameCommand>,
    ) -> NetUpdate {
        self.frame_data_ready = false;
        self.is_stalling = false;
        let clock = self.tick(now_ns, game_frame, display_fps);
        self.con_mgr.set_clock(clock);

        // GetCommandsFromCommandList.
        self.update_logic_frame(game_frame);
        for game in new_commands {
            if self.local_status == NetLocalStatus::InGame {
                let frame = self.execution_frame(game_frame);
                self.con_mgr.send_local_game_message(game, frame as u32);
            }
        }
        if self.local_status == NetLocalStatus::InGame {
            let exec = self.execution_frame(game_frame);
            self.con_mgr.update_run_ahead(
                self.run_ahead,
                self.frame_rate,
                self.did_self_slug,
                exec,
            );
            self.did_self_slug = false;
        }
        // liteupdate. The disconnect manager asks for the execution frame.
        self.con_mgr
            .set_execution_state(self.run_ahead, self.last_execution_frame);
        self.con_mgr
            .update(self.local_status != NetLocalStatus::PreGame, clock);
        self.last_execution_frame = self.con_mgr.last_execution_frame();
        if self.local_status == NetLocalStatus::Left {
            self.end_of_game_check();
        }
        let mut out = NetUpdate::default();
        if self.all_commands_ready(game_frame) {
            self.con_mgr.handle_all_commands_ready();
            if self.time_for_new_frame(now_ns) {
                out.commands = self.relay_commands_to_command_list(game_frame);
                self.frame_data_ready = true;
            }
        } else {
            self.is_stalling = now_ns >= self.next_frame_time;
        }
        out.frame_data_ready = self.is_frame_data_ready();
        out.is_stalling = self.is_stalling;
        out
    }

    /// `isFrameDataReady`.
    pub fn is_frame_data_ready(&self) -> bool {
        self.frame_data_ready || self.local_status == NetLocalStatus::Left
    }

    /// `endOfGameCheck`: once everything is sent, the local player is out.
    fn end_of_game_check(&mut self) {
        if self.con_mgr.can_i_leave() {
            self.con_mgr.disconnect_local_player();
            self.local_status = NetLocalStatus::PostGame;
        }
    }

    /// `RelayCommandsToCommandList`: the commands of all players for `frame`; the ones that
    /// change the session (a player leaving, a new run-ahead) are carried out here.
    fn relay_commands_to_command_list(&mut self, frame: u32) -> Vec<FrameCommand> {
        if self.local_status == NetLocalStatus::PreGame {
            return Vec::new();
        }
        let list = self.con_mgr.frame_command_list(frame);
        let mut out = Vec::new();
        for r in list.iter() {
            match &r.command.body {
                NetCommandBody::Game(g) => out.push(FrameCommand::Game {
                    player_id: r.command.player_id,
                    game: g.clone(),
                }),
                NetCommandBody::PlayerLeave { leaving_player_id } => {
                    let code = self.con_mgr.process_player_leave(*leaving_player_id);
                    if code == PlayerLeaveCode::Local {
                        self.local_status = NetLocalStatus::Left;
                    }
                }
                NetCommandBody::RunAhead {
                    run_ahead,
                    frame_rate,
                } => self.process_run_ahead_command(*run_ahead as i32, *frame_rate as i32),
                NetCommandBody::DestroyPlayer { player_index } => {
                    if *player_index < 8 {
                        out.push(FrameCommand::DestroyPlayer {
                            slot: *player_index,
                        });
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// `processRunAheadCommand`: the new run-ahead and frame rate; packets go out as often as
    /// half a run-ahead, between 1 and 500 milliseconds.
    fn process_run_ahead_command(&mut self, run_ahead: i32, frame_rate: i32) {
        self.run_ahead = run_ahead;
        self.frame_rate = frame_rate;
        let mut frame_grouping = (1000i64 * self.run_ahead as i64) / self.frame_rate as i64;
        frame_grouping /= 2;
        frame_grouping = frame_grouping.clamp(1, 500);
        self.con_mgr.set_frame_grouping(frame_grouping);
    }
}
