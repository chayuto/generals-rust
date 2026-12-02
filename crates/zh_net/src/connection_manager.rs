//! `ConnectionManager.cpp`: one peer's view of the game's network. It holds a [`Connection`] to
//! each other peer and a [`FrameDataManager`] for each peer, and it
//! - queues local commands and routes them (through the packet router, or directly),
//! - acknowledges what arrives (stage 1 to the router, stage 2 from the router to the sender),
//! - relays commands for others when this peer is the packet router,
//! - sends the per-frame command count, the keepalives and the run-ahead metrics,
//! - decides whether frame N is ready to run (`all_commands_ready`),
//! - computes the dynamic run-ahead and frame rate (`update_run_ahead`),
//! - drops a player (`disconnect_player`, `process_player_leave`, `quit_game`).
//!
//! What the reference reads from globals is explicit here. `TheGameLogic->getFrame()`,
//! `timeGetTime()` and `TheDisplay->getAverageFPS()` are the [`Tick`] the owner sets with
//! [`ConnectionManager::set_clock`] before each call (`update` takes it as arguments); the
//! transport is a [`NetTransport`]; the command id counter is an owned
//! [`CommandIdGenerator`], one per peer. Nothing reads the wall clock.
//!
//! The `DisconnectManager` (slice N3, `disconnect_manager.rs`) is owned here as in the reference:
//! `update` runs it while the game is on, `all_commands_ready` asks it whether the frame may go
//! on, and the commands of its range are handed to it. It calls back into this type, so the
//! manager is taken out of its field for the length of each call (`with_dm`) and put back; it
//! never reaches itself through this type. The file transfer, chat and load-complete commands
//! arrive in [`ConnectionManager::take_session_events`].
//!
//! Packet: slice N2 of docs/CLIENT_ARCHITECTURE_PLAN.md. Tests:
//! `crates/zh_net/tests/lockstep_sim.rs`, `crates/zh_net/tests/golden_net_frames.rs`.

use crate::command_list::{NetCommandList, NetCommandWrapperList};
use crate::command_msg::{NetAck, NetCommandBody, NetCommandMsg, NetCommandRef};
use crate::config::NetConfig;
use crate::file_transfer::{
    has_valid_transfer_file_content, has_valid_transfer_file_extension, portable_to_real,
    FileTransfer, PathMapper, ReceivedFile,
};
use crate::disconnect_manager::{DisconnectEvent, DisconnectManager, DisconnectScreen};
use crate::connection::{is_ack_type, Connection, User};
use crate::defs::{NetCommandType, PlayerLeaveCode, WireFormat};
use crate::frame_data::{FrameDataManager, FrameDataReturnType};
use crate::frame_metrics::FrameMetrics;
use crate::net_transport::NetTransport;
use crate::packet::{CommandIdGenerator, NetPacket};
use zh_common::math::gm_ceilf;

/// `MAX_SLOTS`.
pub const SLOTS: usize = 8;

/// "No slot": what the reference's unsigned slot variables hold as `-1`.
pub const NO_SLOT: u32 = u32::MAX;

/// What the reference reads from `TheGameLogic`, `timeGetTime` and `TheDisplay`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Tick {
    /// `timeGetTime()`, milliseconds.
    pub now_ms: i64,
    /// `TheGameLogic->getFrame()`.
    pub game_frame: u32,
    /// `TheDisplay->getAverageFPS()`.
    pub display_fps: f32,
}

/// `clamp<Int>(min, v, max)`.
fn clamp_i(lo: i32, v: i32, hi: i32) -> i32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// `ConnectionManager`.
pub struct ConnectionManager {
    cfg: NetConfig,
    connections: Vec<Option<Connection>>,
    transport: Option<Box<dyn NetTransport>>,
    local_slot: u32,
    packet_router_slot: u32,
    packet_router_fallback: [u32; SLOTS],
    local_addr: u32,
    local_port: u16,
    local_user: User,
    frame_data: Vec<Option<FrameDataManager>>,
    pending_commands: NetCommandList,
    relayed_commands: NetCommandList,
    frame_metrics: FrameMetrics,
    wrapper_list: NetCommandWrapperList,
    latency_averages: [f32; SLOTS],
    fps_averages: [i32; SLOTS],
    smallest_packet_arrival_cushion: u32,
    ids: CommandIdGenerator,
    clock: Tick,
    /// `lasttimesent`, the static in `updateRunAhead`.
    last_run_ahead_time: i64,
    /// `nextIndex` and `startTime`, the statics in `doKeepAlive`.
    keep_alive_next_index: i32,
    keep_alive_start_time: i64,
    session_events: Vec<NetCommandMsg>,
    fmt: WireFormat,
    dm: Option<DisconnectManager>,
    /// `Network::m_runAhead` and `m_lastExecutionFrame`, as the owner last set them: the
    /// disconnect manager asks `TheNetwork->getExecutionFrame()`.
    exec_run_ahead: i32,
    exec_last_frame: i32,
    files: FileTransfer,
    path_mapper: Option<PathMapper>,
}

impl ConnectionManager {
    /// The constructor and `init`.
    pub fn new(cfg: NetConfig, ids: CommandIdGenerator) -> ConnectionManager {
        let mut m = ConnectionManager {
            frame_metrics: FrameMetrics::new(&cfg),
            cfg,
            connections: (0..SLOTS).map(|_| None).collect(),
            transport: None,
            local_slot: NO_SLOT,
            packet_router_slot: 0,
            packet_router_fallback: [NO_SLOT; SLOTS],
            local_addr: 0,
            local_port: 0,
            local_user: User::default(),
            frame_data: (0..SLOTS).map(|_| None).collect(),
            pending_commands: NetCommandList::new(),
            relayed_commands: NetCommandList::new(),
            wrapper_list: NetCommandWrapperList::new(),
            latency_averages: [0.0; SLOTS],
            fps_averages: [-1; SLOTS],
            smallest_packet_arrival_cushion: NO_SLOT,
            ids,
            clock: Tick::default(),
            last_run_ahead_time: 0,
            keep_alive_next_index: 0,
            keep_alive_start_time: 0,
            session_events: Vec::new(),
            fmt: WireFormat::default(),
            dm: Some(DisconnectManager::new()),
            exec_run_ahead: 0,
            exec_last_frame: 0,
            files: FileTransfer::new(),
            path_mapper: None,
        };
        m.frame_metrics.init();
        m
    }

    /// `attachTransport`.
    pub fn attach_transport(&mut self, transport: Box<dyn NetTransport>) {
        self.transport = Some(transport);
    }

    /// `setLocalAddress`: the address and port this peer is reachable at. `update` does nothing
    /// until it is set.
    pub fn set_local_address(&mut self, ip: u32, port: u16) {
        self.local_addr = ip;
        self.local_port = port;
    }

    /// Sets what `TheGameLogic->getFrame()`, `timeGetTime()` and the display frame rate are.
    pub fn set_clock(&mut self, clock: Tick) {
        self.clock = clock;
    }

    pub fn clock(&self) -> Tick {
        self.clock
    }

    pub fn config(&self) -> &NetConfig {
        &self.cfg
    }

    /// `getPlayerName`: empty for a slot that is not connected.
    pub fn player_name(&self, slot: usize) -> String {
        if slot as u32 == self.local_slot {
            return self.local_user.name.clone();
        }
        match self.connections.get(slot).and_then(|c| c.as_ref()) {
            Some(c) if !c.is_quitting() => c.user().map(|u| u.name.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// Hands over `Network::m_runAhead` and `m_lastExecutionFrame` for [`Self::execution_frame`].
    pub fn set_execution_state(&mut self, run_ahead: i32, last_execution_frame: i32) {
        self.exec_run_ahead = run_ahead;
        self.exec_last_frame = last_execution_frame;
    }

    /// `m_lastExecutionFrame` after the calls made here.
    pub fn last_execution_frame(&self) -> i32 {
        self.exec_last_frame
    }

    /// `Network::getExecutionFrame` for the disconnect manager.
    pub fn execution_frame(&mut self) -> i32 {
        let logic_frame = self.clock.game_frame as i32 + self.exec_run_ahead;
        if logic_frame > self.exec_last_frame {
            self.exec_last_frame = logic_frame;
            return logic_frame;
        }
        self.exec_last_frame
    }

    /// Runs `f` on the disconnect manager with this manager, which it calls back into.
    fn with_dm<R>(
        &mut self,
        f: impl FnOnce(&mut DisconnectManager, &mut ConnectionManager) -> R,
    ) -> Option<R> {
        let mut dm = self.dm.take()?;
        let r = f(&mut dm, self);
        self.dm = Some(dm);
        Some(r)
    }

    pub fn disconnect_manager(&self) -> &DisconnectManager {
        self.dm.as_ref().expect("disconnect manager is in use")
    }

    /// The disconnect screen's state (`TheDisconnectMenu`).
    pub fn disconnect_screen(&self) -> &DisconnectScreen {
        self.disconnect_manager().screen()
    }

    /// What the disconnect manager decided since the last call.
    pub fn take_disconnect_events(&mut self) -> Vec<DisconnectEvent> {
        self.dm
            .as_mut()
            .map(|d| d.take_events())
            .unwrap_or_default()
    }

    /// `DisconnectManager::disconnectPlayer`: drops the player now, as a `DisconnectPlayer`
    /// command does.
    pub fn disconnect_player_from_manager(&mut self, slot: i32) {
        self.with_dm(|dm, con| dm.disconnect_player(slot, con));
    }

    /// `voteForPlayerDisconnect`: `slot` is the player's place in the disconnect menu.
    pub fn vote_for_player_disconnect(&mut self, slot: i32) {
        self.with_dm(|dm, con| dm.vote_for_player_disconnect(slot, con));
    }

    /// `notifyOthersOfCurrentFrame`.
    pub fn notify_others_of_current_frame(&mut self) {
        self.with_dm(|dm, con| dm.notify_others_of_current_frame(con));
    }

    /// `notifyOthersOfNewFrame`.
    pub fn notify_others_of_new_frame(&mut self, frame: u32) {
        self.with_dm(|dm, con| dm.notify_others_of_new_frame(frame, con));
    }

    /// `handleAllCommandsReady`: the frame is ready, so the disconnect screen comes down.
    pub fn handle_all_commands_ready(&mut self) {
        let frame = self.clock.game_frame;
        self.with_dm(|dm, con| dm.all_commands_ready(frame, con));
    }

    /// `parseUserList`: a connection and a frame data manager for every human slot but the local
    /// one, and the local frame data manager for the local slot. `users[i]` is the human in slot
    /// `i`. Returns false (as the reference's "network game won't work") for fewer than two
    /// players or no local slot.
    pub fn parse_user_list(&mut self, users: &[Option<User>], local_slot: usize) -> bool {
        self.local_slot = NO_SLOT;
        let mut num_users = 0usize;
        for i in 0..SLOTS {
            let Some(user) = users.get(i).and_then(|u| u.as_ref()) else {
                continue;
            };
            if local_slot == i {
                self.local_slot = i as u32;
                self.local_user.name = user.name.clone();
            }
            if self.local_slot != i as u32 {
                let mut c = Connection::new();
                c.init();
                c.set_user(user.clone());
                self.connections[i] = Some(c);
                self.frame_data[i] = Some(FrameDataManager::new(false, &self.cfg));
            } else {
                self.frame_data[i] = Some(FrameDataManager::new(true, &self.cfg));
            }
            if let Some(fd) = self.frame_data[i].as_mut() {
                fd.init();
                fd.reset();
            }
            self.packet_router_fallback[num_users] = i as u32;
            num_users += 1;
        }
        num_users >= 2 && self.local_slot != NO_SLOT
    }

    pub fn local_slot(&self) -> u32 {
        self.local_slot
    }

    /// `getLocalPlayerID`.
    pub fn local_player_id(&self) -> u32 {
        self.local_slot
    }

    pub fn packet_router_slot(&self) -> u32 {
        self.packet_router_slot
    }

    /// `getPacketRouterFallbackSlot`.
    pub fn packet_router_fallback_slot(&self, number: i32) -> u32 {
        if (0..SLOTS as i32).contains(&number) {
            self.packet_router_fallback[number as usize]
        } else {
            SLOTS as u32
        }
    }

    /// `getNextPacketRouterSlot`: the packet router that comes after `player_id`.
    pub fn next_packet_router_slot(&self, player_id: u32) -> u32 {
        let mut index = 0usize;
        while index < SLOTS - 1 && self.packet_router_fallback[index] != player_id {
            index += 1;
        }
        index += 1;
        self.packet_router_fallback[index]
    }

    /// `determineRouterFallbackPlan`: the connected slots in order, the first being the router.
    pub fn determine_router_fallback_plan(&mut self) {
        self.packet_router_fallback = [0; SLOTS];
        let mut curnum = 1;
        for i in 0..SLOTS {
            if self.connections[i].is_some() {
                self.packet_router_fallback[i] = curnum;
                if curnum == 1 {
                    self.packet_router_slot = i as u32;
                }
                curnum += 1;
            }
        }
    }

    /// `isPlayerConnected`.
    pub fn is_player_connected(&self, player_id: i32) -> bool {
        if !(0..SLOTS as i32).contains(&player_id) {
            return false;
        }
        player_id as u32 == self.local_slot
            || self.connections[player_id as usize]
                .as_ref()
                .is_some_and(|c| !c.is_quitting())
    }

    /// `getNumPlayers`.
    pub fn num_players(&self) -> i32 {
        (0..SLOTS as i32)
            .filter(|&i| self.is_player_connected(i))
            .count() as i32
    }

    /// `isPacketRouter`.
    pub fn is_packet_router(&self) -> bool {
        self.local_slot == self.packet_router_slot
    }

    pub fn connection(&self, slot: usize) -> Option<&Connection> {
        self.connections.get(slot).and_then(|c| c.as_ref())
    }

    pub fn frame_data_manager(&self, slot: usize) -> Option<&FrameDataManager> {
        self.frame_data.get(slot).and_then(|f| f.as_ref())
    }

    pub fn frame_metrics(&self) -> &FrameMetrics {
        &self.frame_metrics
    }

    /// `GenerateNextCommandID`.
    pub fn next_command_id(&mut self) -> u16 {
        self.ids.next_id()
    }

    /// The commands that are the business of the session layer (chat, load progress, the
    /// disconnect flow, file transfer), as they arrived.
    pub fn take_session_events(&mut self) -> Vec<NetCommandMsg> {
        std::mem::take(&mut self.session_events)
    }

    /// `zeroFrames`.
    pub fn zero_frames(&mut self, starting_frame: u32, num_frames: u32) {
        for fd in self.frame_data.iter_mut().flatten() {
            fd.zero_frames(starting_frame, num_frames);
        }
    }

    /// `destroyGameMessages`.
    pub fn destroy_game_messages(&mut self) {
        for fd in self.frame_data.iter_mut().flatten() {
            fd.destroy_game_messages();
        }
    }

    // ---- sending ------------------------------------------------------------------------

    /// A command made here: header filled in, with a fresh id when the type needs one.
    pub fn make_local_command(
        &mut self,
        body: NetCommandBody,
        execution_frame: u32,
    ) -> NetCommandMsg {
        let mut msg = NetCommandMsg::new(body);
        msg.execution_frame = execution_frame;
        msg.player_id = self.local_slot as u8;
        if msg.command_type().requires_command_id() {
            msg.id = self.ids.next_id();
        }
        msg
    }

    fn send_to_connection(&mut self, slot: usize, msg: &NetCommandMsg, relay: u8) {
        if let Some(c) = self.connections[slot].as_mut() {
            c.send_net_command_msg(msg, relay, &mut self.ids);
        }
    }

    fn router_connected(&self) -> bool {
        (self.packet_router_slot as usize) < SLOTS
            && self.connections[self.packet_router_slot as usize].is_some()
    }

    /// `sendLocalGameMessage`: a game command of this player, for execution on `frame`.
    pub fn send_local_game_message(
        &mut self,
        game: crate::command_msg::NetGameCommand,
        frame: u32,
    ) {
        let msg = self.make_local_command(NetCommandBody::Game(game), frame);
        self.send_local_command(&msg, 0xff);
    }

    /// `sendLocalCommand`: to the players in `relay`, through the packet router unless the type
    /// has to go direct or there is no router to go through.
    pub fn send_local_command(&mut self, msg: &NetCommandMsg, relay: u8) {
        if msg.command_type().requires_direct_send() || !self.router_connected() {
            self.send_local_command_direct(msg, relay);
            return;
        }
        let local = self.local_slot as usize;
        if relay & (1 << local) != 0 {
            if let Some(fd) = self.frame_data[local].as_mut() {
                fd.add_net_command_msg(msg);
            }
        }
        if self.local_slot == self.packet_router_slot {
            for i in 0..SLOTS {
                let usable = self.connections[i]
                    .as_ref()
                    .is_some_and(|c| !c.is_quitting());
                if usable && relay & (1 << i) != 0 {
                    self.send_to_connection(i, msg, 1 << i);
                }
            }
        } else {
            // The router relays it to everyone but this peer.
            let temprelay = relay & !(1u8 << local);
            self.send_to_connection(self.packet_router_slot as usize, msg, temprelay);
            if msg.command_type().requires_ack() {
                self.pending_commands.add_message(msg, temprelay);
            }
        }
    }

    /// `sendLocalCommandDirect`: straight to each player in `relay`.
    pub fn send_local_command_direct(&mut self, msg: &NetCommandMsg, relay: u8) {
        let local = self.local_slot as usize;
        if local < SLOTS && relay & (1 << local) != 0 && msg.command_type().is_synchronized() {
            if let Some(fd) = self.frame_data[local].as_mut() {
                fd.add_net_command_msg(msg);
            }
        }
        for i in 0..SLOTS {
            if relay & (1 << i) != 0 {
                let usable = self.connections[i]
                    .as_ref()
                    .is_some_and(|c| !c.is_quitting());
                if usable {
                    self.send_to_connection(i, msg, 1 << i);
                }
            }
        }
    }

    /// `processFrameTick`: tells the other players how many commands this player has for
    /// `frame`. Called for each frame as the run-ahead reaches it.
    pub fn process_frame_tick(&mut self, frame: u32) {
        let local = self.local_slot as usize;
        let count = match self.frame_data.get(local).and_then(|f| f.as_ref()) {
            Some(fd) if !fd.is_quitting() => fd.command_count(frame),
            _ => return,
        };
        let msg = self.make_local_command(
            NetCommandBody::Frame {
                command_count: count as u16,
            },
            frame,
        );
        self.frame_metrics
            .do_per_frame_metrics(frame, self.clock.now_ms, self.clock.display_fps);
        self.send_local_command(&msg, 0xff & !(1u8 << local));
    }

    /// `handleLocalPlayerLeaving`: announces that this player leaves at `frame`.
    pub fn handle_local_player_leaving(&mut self, frame: u32) {
        let local = self.local_slot as u8;
        let msg = self.make_local_command(
            NetCommandBody::PlayerLeave {
                leaving_player_id: local,
            },
            frame,
        );
        self.send_local_command(&msg, 0xff);
    }

    /// `setFrameGrouping`: the router sends twice as often.
    pub fn set_frame_grouping(&mut self, mut frame_grouping: i64) {
        if self.local_slot == self.packet_router_slot {
            frame_grouping /= 2;
        }
        for c in self.connections.iter_mut().flatten() {
            c.set_frame_grouping(frame_grouping);
        }
    }

    // ---- the run-ahead ------------------------------------------------------------------

    /// `updateRunAhead`: at most every `run_ahead_metrics_time`, the router computes the run-ahead
    /// and frame rate from the slowest player and the two highest latencies, and sends them to
    /// everyone (the slowest player gets a frame rate 10 percent higher, so it can catch up);
    /// any other player sends its own metrics to the router.
    pub fn update_run_ahead(
        &mut self,
        old_run_ahead: i32,
        frame_rate: i32,
        _did_self_slug: bool,
        next_execution_frame: i32,
    ) {
        let cur_time = self.clock.now_ms;
        let due = self.last_run_ahead_time == 0
            || (cur_time - self.last_run_ahead_time) > self.cfg.run_ahead_metrics_time;
        if !due {
            return;
        }
        let local = self.local_slot as usize;
        if self.local_slot == self.packet_router_slot {
            self.latency_averages[local] = self.frame_metrics.average_latency();
            self.fps_averages[local] = self.frame_metrics.average_fps();
            let (mut min_fps, min_fps_player) = self.minimum_fps();
            if min_fps >= (frame_rate * 9) / 10 && min_fps < frame_rate {
                min_fps = frame_rate;
            }
            min_fps = clamp_i(
                self.cfg.min_logic_frames,
                min_fps,
                self.cfg.frames_per_second_limit,
            );
            let slack_scale = 1.0f32 + (self.cfg.run_ahead_slack as f32 / 100.0f32);
            let mut new_run_ahead =
                gm_ceilf(self.max_latency() * slack_scale * min_fps as f32) as i32;
            new_run_ahead = clamp_i(
                self.cfg.min_runahead,
                new_run_ahead,
                self.cfg.max_frames_ahead / 2,
            );
            let game_frame = self.clock.game_frame as i32;
            let exec = if next_execution_frame > game_frame + old_run_ahead {
                next_execution_frame
            } else {
                game_frame + old_run_ahead
            } as u32;
            let msg = self.make_local_command(
                NetCommandBody::RunAhead {
                    run_ahead: new_run_ahead as u16,
                    frame_rate: min_fps as u8,
                },
                exec,
            );
            // Everyone but the slowest player.
            self.send_local_command(&msg, 0xff ^ (1u8 << min_fps_player));
            let mut new_min_fps = (min_fps * 11) / 10;
            if new_min_fps == min_fps {
                new_min_fps = min_fps + 1;
            }
            if new_min_fps > 30 {
                new_min_fps = 30;
            }
            // The same command id: the two are one command to each player.
            let mut msg2 = NetCommandMsg::new(NetCommandBody::RunAhead {
                run_ahead: new_run_ahead as u16,
                frame_rate: new_min_fps as u8,
            });
            msg2.player_id = local as u8;
            msg2.id = msg.id;
            msg2.execution_frame = exec;
            self.send_local_command(&msg2, 1 << min_fps_player);
        } else {
            let msg = self.make_local_command(
                NetCommandBody::RunAheadMetrics {
                    average_latency: self.frame_metrics.average_latency(),
                    average_fps: self.frame_metrics.average_fps(),
                },
                0,
            );
            if self.router_connected() {
                self.send_to_connection(
                    self.packet_router_slot as usize,
                    &msg,
                    1 << self.packet_router_slot,
                );
            }
        }
        self.last_run_ahead_time = cur_time;
    }

    /// `getMaximumLatency`: the mean of the two highest latencies reported.
    fn max_latency(&self) -> f32 {
        let mut lat1 = 0.0f32;
        let mut lat2 = 0.0f32;
        for i in 0..SLOTS {
            if self.is_player_connected(i as i32) && self.latency_averages[i] != 0.0 {
                if self.latency_averages[i] > lat1 {
                    lat2 = lat1;
                    lat1 = self.latency_averages[i];
                } else if self.latency_averages[i] > lat2 {
                    lat2 = self.latency_averages[i];
                }
            }
        }
        (lat1 + lat2) / 2.0f32
    }

    /// `getMinimumFps`: the lowest frame rate reported, and whose it is (-1 for none).
    fn minimum_fps(&self) -> (i32, i32) {
        let mut min_fps = -1;
        let mut min_fps_player = -1;
        for i in 0..SLOTS {
            if (self.connections[i].is_some() || i as u32 == self.local_slot)
                && self.fps_averages[i] != -1
                && (min_fps == -1 || self.fps_averages[i] < min_fps)
            {
                min_fps = self.fps_averages[i];
                min_fps_player = i as i32;
            }
        }
        (min_fps, min_fps_player)
    }

    /// `getMinimumCushion`: the fewest frames, in the window, that a frame's last command
    /// arrived ahead of its execution. All ones until a window has data.
    pub fn minimum_cushion(&self) -> u32 {
        self.frame_metrics.minimum_cushion() as u32
    }

    /// `getPacketArrivalCushion`.
    pub fn packet_arrival_cushion(&self) -> u32 {
        self.smallest_packet_arrival_cushion
    }

    /// `getAverageFPS`.
    pub fn average_fps(&self) -> i32 {
        self.frame_metrics.average_fps()
    }

    /// `getSlotAverageFPS`.
    pub fn slot_average_fps(&self, slot: i32) -> i32 {
        if !(0..SLOTS as i32).contains(&slot) {
            return -1;
        }
        if self.packet_router_slot != self.local_slot && slot as u32 == self.local_slot {
            return -1;
        }
        self.fps_averages[slot as usize]
    }

    /// What `processRunAheadMetrics` stores for a player: its average latency and frame rate
    /// (capped at 100), as the router has them.
    pub fn set_reported_metrics(&mut self, slot: usize, latency: f32, fps: i32) {
        self.latency_averages[slot] = latency;
        self.fps_averages[slot] = fps.min(100);
    }

    /// The local `FrameMetrics`, for seeding a session that has history.
    pub fn frame_metrics_mut(&mut self) -> &mut FrameMetrics {
        &mut self.frame_metrics
    }

    /// `latency_averages[slot]`, as the router has it.
    pub fn slot_average_latency(&self, slot: usize) -> f32 {
        self.latency_averages[slot]
    }

    // ---- the frame gate -----------------------------------------------------------------

    /// `allCommandsReady`: whether every player still in the game has all of the commands of
    /// `frame`. A frame with more commands than announced is cleared (and not ready).
    pub fn all_commands_ready(&mut self, frame: u32, just_testing: bool) -> bool {
        let mut retval = true;
        let mut frame_ret_val = FrameDataReturnType::NotReady;
        let mut i = 0;
        while i < SLOTS && retval {
            if let Some(fd) = self.frame_data[i].as_mut() {
                if !fd.is_quitting() {
                    // The reference asks twice and tests the first answer for zero only; a
                    // frame that answered "resend" has been cleared by then, so the second
                    // answer is "not ready".
                    if fd.all_commands_ready(frame) == FrameDataReturnType::NotReady {
                        retval = false;
                    }
                    frame_ret_val = fd.all_commands_ready(frame);
                    if frame_ret_val == FrameDataReturnType::NotReady {
                        retval = false;
                    } else if frame_ret_val == FrameDataReturnType::Resend {
                        self.request_frame_data_resend(i as i32, frame);
                        retval = false;
                    }
                }
            }
            i += 1;
        }
        if frame_ret_val == FrameDataReturnType::Resend {
            for i in 0..SLOTS {
                if i as u32 != self.local_slot {
                    if let Some(fd) = self.frame_data[i].as_mut() {
                        fd.reset_frame(frame, false);
                    }
                }
            }
        }
        if retval && !just_testing {
            // The disconnect manager can keep this frame from running, to wait for a new
            // packet router or the like.
            let game_frame = self.clock.game_frame;
            retval = self
                .with_dm(|dm, con| {
                    dm.all_commands_ready(game_frame, con);
                    dm.allowed_to_continue()
                })
                .unwrap_or(true);
        }
        retval
    }

    /// `getFrameCommandList`: every player's commands for `frame`, in the command order, and the
    /// frame `FRAMES_TO_KEEP` back is cleared for reuse.
    pub fn frame_command_list(&mut self, frame: u32) -> NetCommandList {
        let mut retlist = NetCommandList::new();
        let keep = self.cfg.frames_to_keep();
        for fd in self.frame_data.iter_mut().flatten() {
            retlist.append_list(fd.frame_command_list(frame));
            if frame > keep {
                fd.reset_frame(frame - keep, true);
            }
        }
        retlist
    }

    // ---- receiving ----------------------------------------------------------------------

    /// `update`: receive, relay what is for others, keep alive, send. Run once per network tick.
    pub fn update(&mut self, is_in_game: bool, clock: Tick) {
        self.clock = clock;
        if self.local_addr == 0 || self.local_port == 0 {
            return;
        }
        if let Some(t) = self.transport.as_mut() {
            t.do_recv();
        }
        if is_in_game {
            self.with_dm(|dm, con| dm.update(con));
        }
        self.do_relay();
        self.do_keep_alive();
        let now = self.clock.now_ms;
        for i in 0..SLOTS {
            if let (Some(c), Some(t)) = (self.connections[i].as_mut(), self.transport.as_mut()) {
                c.do_send(t.as_mut(), now);
                if c.is_quitting() && c.is_queue_empty() {
                    self.connections[i] = None;
                }
            }
            let remove = self.frame_data[i]
                .as_ref()
                .is_some_and(|f| f.is_quitting() && f.quit_frame() == self.clock.game_frame);
            if remove {
                self.frame_data[i] = None;
            }
        }
        if let Some(t) = self.transport.as_mut() {
            t.do_send(now as u32);
        }
    }

    /// `doRelay`: reads what arrived and the commands that were reassembled from wrappers.
    fn do_relay(&mut self) {
        loop {
            let Some(m) = self.transport.as_mut().and_then(|t| t.take_incoming()) else {
                break;
            };
            let packet = NetPacket::from_bytes(&m.data, m.addr, m.port, self.fmt);
            // A packet that ends inside a command is dropped, as is anything the reader cannot
            // make sense of.
            let Ok(list) = packet.get_command_list() else {
                continue;
            };
            let refs: Vec<NetCommandRef> = list.iter().cloned().collect();
            for r in refs {
                self.handle_arrived(r);
            }
        }
        let ready = self.wrapper_list.get_ready_commands(self.fmt);
        let refs: Vec<NetCommandRef> = ready.iter().cloned().collect();
        for r in refs {
            self.handle_arrived(r);
        }
    }

    fn handle_arrived(&mut self, mut r: NetCommandRef) {
        if r.command.command_type().requires_ack() {
            self.ack_command(&r);
        }
        if !self.process_net_command(&mut r) {
            self.send_remote_command(&r);
        }
    }

    /// `ackCommand`: a "both" acknowledgement if nobody else is to get the command from this
    /// peer, stage 1 if it is to be relayed on. It goes to the sender (direct commands) or to
    /// the packet router.
    fn ack_command(&mut self, r: &NetCommandRef) {
        let msg = &r.command;
        let mut send_relay = 0u8;
        for i in 0..SLOTS {
            if self.connections[i]
                .as_ref()
                .is_some_and(|c| !c.is_quitting())
            {
                send_relay |= 1 << i;
            }
        }
        send_relay &= r.relay;
        let ack = NetAck {
            command_id: msg.id,
            original_player_id: msg.player_id,
        };
        let body = if send_relay == 0 {
            NetCommandBody::AckBoth(ack)
        } else {
            NetCommandBody::AckStage1(ack)
        };
        let mut ackmsg = NetCommandMsg::new(body);
        ackmsg.player_id = self.local_slot as u8;
        let sender = msg.player_id as usize;
        if msg.command_type().requires_direct_send() && msg.command_type().requires_ack() {
            if sender < SLOTS {
                self.send_to_connection(sender, &ackmsg, 1 << sender);
            }
        } else if (self.packet_router_slot as usize) < SLOTS {
            let router = self.packet_router_slot as usize;
            if self.connections[router].is_some() {
                self.send_to_connection(router, &ackmsg, 1 << router);
            } else if self.local_slot == self.packet_router_slot && sender < SLOTS {
                self.send_to_connection(sender, &ackmsg, 1 << sender);
            }
        }
    }

    /// `processNetCommand`: acts on a command that arrived. Returns true when it is not to be
    /// passed on to the players in its relay.
    fn process_net_command(&mut self, r: &mut NetCommandRef) -> bool {
        let cmd_type = r.command.command_type();
        if is_ack_type(cmd_type) {
            self.process_ack(&r.command);
            return false;
        }
        let pid = r.command.player_id as usize;
        if pid >= SLOTS {
            return true;
        }
        if self.connections[pid].is_none() && pid as u32 != self.local_slot {
            return true;
        }
        if cmd_type == NetCommandType::Wrapper {
            self.process_wrapper(r);
            return false;
        }
        if cmd_type.is_synchronized() && r.command.execution_frame < self.clock.game_frame {
            return true;
        }
        if cmd_type > NetCommandType::DisconnectStart && cmd_type < NetCommandType::DisconnectEnd {
            self.process_disconnect_command(r);
            return true;
        }
        let local = self.local_slot;
        match &r.command.body {
            NetCommandBody::Frame { command_count } => {
                let (frame, count) = (r.command.execution_frame, *command_count as u32);
                if let Some(fd) = self.frame_data[pid].as_mut() {
                    fd.set_frame_command_count(frame, count);
                }
                r.relay &= 0xff ^ (1u8 << local);
                false
            }
            NetCommandBody::Progress { .. } => {
                self.session_events.push(r.command.clone());
                r.relay &= 0xff ^ (1u8 << local);
                false
            }
            NetCommandBody::RunAheadMetrics {
                average_latency,
                average_fps,
            } => {
                if self.is_player_connected(pid as i32) {
                    self.latency_averages[pid] = *average_latency;
                    self.fps_averages[pid] = (*average_fps).min(100);
                }
                true
            }
            NetCommandBody::KeepAlive => true,
            NetCommandBody::FrameResendRequest { frame_to_resend } => {
                let to = *frame_to_resend;
                if self.connections[pid]
                    .as_ref()
                    .is_some_and(|c| !c.is_quitting())
                {
                    self.send_frame_data_to_player(pid as u32, to);
                }
                true
            }
            NetCommandBody::TimeOutGameStart
            | NetCommandBody::DisconnectChat { .. }
            | NetCommandBody::LoadComplete
            | NetCommandBody::Chat { .. } => {
                self.session_events.push(r.command.clone());
                false
            }
            NetCommandBody::File { .. } => {
                self.process_file(&r.command);
                false
            }
            NetCommandBody::FileAnnounce {
                portable_filename,
                file_id,
                player_mask,
            } => {
                let portable = String::from_utf8_lossy(portable_filename).into_owned();
                if let Some(real) = self.real_name(&portable) {
                    self.files.process_announce(*file_id, real, *player_mask);
                }
                false
            }
            NetCommandBody::FileProgress { file_id, progress } => {
                self.files.process_progress(pid as u32, *file_id, *progress);
                false
            }
            _ => false,
        }
    }

    // ---- file transfer ------------------------------------------------------------------

    /// How portable file names become real ones; the default is [`portable_to_real`].
    pub fn set_path_mapper(&mut self, mapper: PathMapper) {
        self.path_mapper = Some(mapper);
    }

    fn real_name(&self, portable: &str) -> Option<String> {
        match &self.path_mapper {
            Some(m) => m(portable),
            None => portable_to_real(portable),
        }
    }

    pub fn file_transfer(&self) -> &FileTransfer {
        &self.files
    }

    /// The files that arrived whole since the last call, for the owner to write.
    pub fn take_received_files(&mut self) -> Vec<ReceivedFile> {
        self.files.take_received()
    }

    /// `getFileTransferProgress`.
    pub fn file_transfer_progress(&self, player: usize, path: &str) -> i32 {
        self.files.progress(player, path)
    }

    /// `sendFileAnnounce`: tells the other players a file of `size` bytes is coming for the
    /// players in `player_mask`. Returns the file id, 0 for an empty or missing file.
    pub fn send_file_announce(&mut self, path: &str, size: usize, player_mask: u8) -> u16 {
        if size == 0 {
            return 0;
        }
        let Some(real) = self.real_name(path) else {
            return 0;
        };
        let local = self.local_slot as u8;
        let announce_mask = 0xff ^ (1u8 << local);
        let file_id = self.ids.next_id();
        let msg = self.make_local_command(
            NetCommandBody::FileAnnounce {
                portable_filename: path.replace('\\', "/").into_bytes(),
                file_id,
                player_mask,
            },
            0,
        );
        // Set things up for the sender too.
        self.files.process_announce(file_id, real, player_mask);
        self.send_local_command(&msg, announce_mask);
        file_id
    }

    /// `sendFile`: the file itself, to the players in `player_mask`, under the id its announce
    /// gave. A file too big for a packet goes as wrappers.
    pub fn send_file(&mut self, path: &str, data: &[u8], player_mask: u8, file_id: u16) {
        if data.is_empty() {
            return;
        }
        let mut msg = NetCommandMsg::new(NetCommandBody::File {
            portable_filename: path.replace('\\', "/").into_bytes(),
            data: data.to_vec(),
        });
        msg.player_id = self.local_slot as u8;
        msg.id = file_id;
        self.send_local_command(&msg, player_mask);
    }

    /// `processFile`: a file arrived. A bad name, extension or content drops it (the transfer
    /// times out for the sender); a good one is for the owner to write, and the others are told
    /// it is all here.
    fn process_file(&mut self, msg: &NetCommandMsg) {
        let NetCommandBody::File {
            portable_filename,
            data,
        } = &msg.body
        else {
            return;
        };
        let portable = String::from_utf8_lossy(portable_filename).into_owned();
        let Some(real) = self.real_name(&portable) else {
            return;
        };
        if !has_valid_transfer_file_extension(&real)
            || !has_valid_transfer_file_content(&real, data)
        {
            return;
        }
        self.files.push_received(ReceivedFile {
            from_player: msg.player_id,
            file_id: msg.id,
            real_name: real,
            data: data.clone(),
        });
        self.report_file_progress(msg.id, 100);
    }

    /// Records this peer's progress on a file and tells the others.
    fn report_file_progress(&mut self, file_id: u16, progress: i32) {
        let local = self.local_slot as u8;
        self.files
            .process_progress(local as u32, file_id, progress);
        let msg = self.make_local_command(NetCommandBody::FileProgress { file_id, progress }, 0);
        self.send_local_command(&msg, 0xff ^ (1u8 << local));
    }

    /// `processWrapper`: a piece of a command too big for a packet. For a file that was
    /// announced, the share that is in is reported whenever it grows.
    fn process_wrapper(&mut self, r: &NetCommandRef) {
        let NetCommandBody::Wrapper(w) = &r.command.body else {
            return;
        };
        let id = w.wrapped_command_id;
        let local = self.local_slot as usize;
        let known = self.files.is_announced(id);
        let orig = if known {
            self.files.progress_of_id(local, id)
        } else {
            0
        };
        self.wrapper_list.process_wrapper(r);
        if known {
            let new = self.wrapper_list.percent_complete(id);
            if new > orig && new < 100 {
                self.report_file_progress(id, new);
            }
        }
    }

    /// `DisconnectManager::processDisconnectCommand`.
    fn process_disconnect_command(&mut self, r: &NetCommandRef) {
        self.with_dm(|dm, con| dm.process_disconnect_command(&r.command, con));
    }

    /// `processAck`.
    fn process_ack(&mut self, msg: &NetCommandMsg) {
        if matches!(
            msg.command_type(),
            NetCommandType::AckStage1 | NetCommandType::AckBoth
        ) {
            self.process_ack_stage1(msg);
        }
        if matches!(
            msg.command_type(),
            NetCommandType::AckStage2 | NetCommandType::AckBoth
        ) {
            self.process_ack_stage2(msg);
        }
    }

    /// `processAckStage1`: the peer has the command; it leaves that connection's queue.
    fn process_ack_stage1(&mut self, msg: &NetCommandMsg) {
        let pid = msg.player_id as usize;
        let now = self.clock.now_ms;
        let mut acked = None;
        if pid < SLOTS {
            if let Some(c) = self.connections[pid].as_mut() {
                acked = c.process_ack_msg(msg, now);
            }
        }
        if let Some(r) = acked {
            if let NetCommandBody::Frame { .. } = r.command.body {
                self.frame_metrics
                    .process_latency_response(r.command.execution_frame, now);
            }
        }
    }

    /// `processAckStage2`: the router passed the command on to everyone in its relay. The pending
    /// copy goes; for a command this peer relayed, the player that is acknowledging comes out of
    /// the relay, and when none is left the original sender is told ("stage 2").
    fn process_ack_stage2(&mut self, msg: &NetCommandMsg) {
        let (command_id, player_id) = match &msg.body {
            NetCommandBody::AckStage2(a) | NetCommandBody::AckBoth(a) => {
                (a.command_id, a.original_player_id)
            }
            _ => return,
        };
        if let Some(i) = self
            .pending_commands
            .find_message_by_id(command_id, player_id)
        {
            self.pending_commands.remove_message(i);
        }
        if let Some(i) = self
            .relayed_commands
            .find_message_by_id(command_id, player_id)
        {
            let prev_relay = self.relayed_commands.get(i).map_or(0, |r| r.relay);
            let relay = prev_relay & !(1u8 << msg.player_id);
            if relay == 0 {
                let removed = self.relayed_commands.remove_message(i);
                if let Some(orig) = removed {
                    let ack = NetCommandBody::AckStage2(NetAck {
                        command_id: orig.command.id,
                        original_player_id: orig.command.player_id,
                    });
                    // The reference leaves the acknowledgement's player id at its default.
                    let ackmsg = NetCommandMsg::new(ack);
                    let to = orig.command.player_id;
                    self.send_local_command(&ackmsg, 1 << to);
                }
            } else if let Some(r) = self.relayed_commands.get_mut(i) {
                r.relay = relay;
            }
        }
    }

    /// `sendRemoteCommand`: a command that arrived for this peer and for others. If it is for
    /// this peer, a synchronized one is filed under its frame; it is passed on to each other
    /// player in its relay, and kept until they acknowledge it. A synchronized command that
    /// completes a frame feeds the cushion.
    fn send_remote_command(&mut self, r: &NetCommandRef) {
        let relay = r.relay;
        let player_id = r.command.player_id as usize;
        let local = self.local_slot as usize;
        let is_sync = r.command.command_type().is_synchronized();
        if relay & (1 << local) != 0 && player_id < SLOTS && is_sync {
            if let Some(fd) = self.frame_data[player_id].as_mut() {
                fd.add_net_command_msg(&r.command);
            }
        }
        let mut actual_relay = 0u8;
        for i in 0..SLOTS {
            let usable = self.connections[i]
                .as_ref()
                .is_some_and(|c| !c.is_quitting());
            if relay & (1 << i) != 0 && usable {
                self.send_to_connection(i, &r.command, 1 << i);
                actual_relay |= 1 << i;
            }
        }
        if actual_relay != 0 && r.command.command_type().requires_ack() {
            self.relayed_commands.add_message(&r.command, actual_relay);
        }
        if is_sync && self.all_commands_ready(r.command.execution_frame, true) {
            let cushion = r
                .command
                .execution_frame
                .wrapping_sub(self.clock.game_frame);
            if cushion < self.smallest_packet_arrival_cushion
                || self.smallest_packet_arrival_cushion == NO_SLOT
            {
                self.smallest_packet_arrival_cushion = cushion;
            }
            self.frame_metrics.add_cushion(cushion as i32);
        }
    }

    /// `doKeepAlive`: one keepalive to a different slot each second, so a quiet peer is still
    /// heard from.
    fn do_keep_alive(&mut self) {
        let cur_time = self.clock.now_ms;
        if self.keep_alive_start_time == 0 {
            self.keep_alive_start_time = cur_time;
            return;
        }
        let num_seconds = (cur_time - self.keep_alive_start_time) / 1000;
        while (self.keep_alive_next_index as i64) <= num_seconds
            && (self.keep_alive_next_index as usize) < SLOTS
        {
            let idx = self.keep_alive_next_index as usize;
            if self.connections[idx].is_some() {
                let msg = self.make_local_command(NetCommandBody::KeepAlive, 0);
                self.send_local_command_direct(&msg, 1 << idx);
            }
            self.keep_alive_next_index += 1;
        }
        if self.keep_alive_next_index as usize == SLOTS {
            self.keep_alive_next_index = 0;
            self.keep_alive_start_time = cur_time;
        }
    }

    // ---- leaving ------------------------------------------------------------------------

    /// `processPlayerLeave`: runs on the frame the leave command is executed. A remote player's
    /// connection is flushed and closed, and its frame data kept for `FRAMES_TO_KEEP` more frames;
    /// the local player's other connections are flushed of what it did not send.
    pub fn process_player_leave(&mut self, leaving_player_id: u8) -> PlayerLeaveCode {
        let player_id = leaving_player_id as usize;
        let now = self.clock.now_ms;
        if player_id >= SLOTS {
            return PlayerLeaveCode::Unknown;
        }
        if player_id as u32 != self.local_slot {
            if let Some(c) = self.connections[player_id].as_mut() {
                c.set_quitting(now);
            }
            let quit_frame = self.clock.game_frame + self.cfg.frames_to_keep() + 1;
            if let Some(fd) = self.frame_data[player_id].as_mut() {
                if !fd.is_quitting() {
                    fd.set_quit_frame(quit_frame);
                }
            }
        }
        if player_id as u32 == self.local_slot {
            let local = self.local_slot as i32;
            for c in self.connections.iter_mut().flatten() {
                c.clear_commands_except_from(local);
                c.set_quitting(now);
            }
        }
        let code = self.disconnect_player(player_id as i32);
        if code == PlayerLeaveCode::PacketRouter {
            self.resend_pending_commands();
        }
        code
    }

    /// `disconnectPlayer`: the player is gone. Its frame data and connection are deleted unless
    /// they are quitting (those are deleted when they finish). When it was the packet router the
    /// next one in the fallback plan is.
    pub fn disconnect_player(&mut self, slot: i32) -> PlayerLeaveCode {
        let mut retval = PlayerLeaveCode::Client;
        if !(0..SLOTS as i32).contains(&slot) {
            return PlayerLeaveCode::Unknown;
        }
        let s = slot as usize;
        if self.frame_data[s]
            .as_ref()
            .is_some_and(|f| !f.is_quitting())
        {
            self.frame_data[s] = None;
        }
        if self.connections[s]
            .as_ref()
            .is_some_and(|c| !c.is_quitting())
        {
            self.connections[s] = None;
        }
        if slot as u32 == self.packet_router_slot {
            let mut index = 0usize;
            while index < SLOTS - 1 && self.packet_router_fallback[index] != self.packet_router_slot
            {
                index += 1;
            }
            index += 1;
            self.packet_router_slot = self.packet_router_fallback[index];
            retval = PlayerLeaveCode::PacketRouter;
        }
        if self.local_slot == slot as u32 {
            retval = PlayerLeaveCode::Local;
        }
        let mut fallbackindex = 0usize;
        while fallbackindex < SLOTS && self.packet_router_fallback[fallbackindex] != slot as u32 {
            fallbackindex += 1;
        }
        for i in fallbackindex..SLOTS - 1 {
            self.packet_router_fallback[i] = self.packet_router_fallback[i + 1];
        }
        self.packet_router_fallback[SLOTS - 1] = NO_SLOT;
        retval
    }

    /// `disconnectLocalPlayer`: every other player is gone.
    pub fn disconnect_local_player(&mut self) {
        for i in 0..SLOTS as i32 {
            if i as u32 != self.local_slot {
                self.disconnect_player(i);
            }
        }
    }

    /// `quitGame`: tells everyone this player is gone, right now, and flushes.
    pub fn quit_game(&mut self) {
        let local = self.local_slot as u8;
        let frame = self.clock.game_frame;
        let msg = self.make_local_command(
            NetCommandBody::DisconnectPlayer {
                slot: local,
                disconnect_frame: frame,
            },
            0,
        );
        self.send_local_command_direct(&msg, 0xff ^ (1u8 << local));
        self.flush_connections();
        self.disconnect_local_player();
    }

    /// `flushConnections`: sends everything queued now.
    pub fn flush_connections(&mut self) {
        self.set_frame_grouping(0);
        let now = self.clock.now_ms;
        for c in self.connections.iter_mut().flatten() {
            if let Some(t) = self.transport.as_mut() {
                c.do_send(t.as_mut(), now);
            }
        }
        if let Some(t) = self.transport.as_mut() {
            t.do_send(now as u32);
        }
    }

    /// `resendPendingCommands`: the commands the router had not passed on go again.
    pub fn resend_pending_commands(&mut self) {
        let pending: Vec<NetCommandRef> = self.pending_commands.iter().cloned().collect();
        for r in pending {
            self.send_local_command(&r.command, r.relay);
        }
    }

    /// `areAllQueuesEmpty`.
    pub fn are_all_queues_empty(&self) -> bool {
        self.connections
            .iter()
            .flatten()
            .all(|c| c.is_queue_empty())
    }

    /// `canILeave`.
    pub fn can_i_leave(&self) -> bool {
        self.are_all_queues_empty()
    }

    // ---- resending a frame --------------------------------------------------------------

    /// `sendFrameDataToPlayer`: every frame from `starting_frame` up to the current one.
    pub fn send_frame_data_to_player(&mut self, player_id: u32, starting_frame: u32) {
        let mut frame = starting_frame;
        while frame < self.clock.game_frame {
            self.send_single_frame_to_player(player_id, frame);
            frame += 1;
        }
    }

    /// `sendSingleFrameToPlayer`: the commands of every other player for `frame`, each with its
    /// frame command count, straight to `player_id`.
    pub fn send_single_frame_to_player(&mut self, player_id: u32, frame: u32) {
        if self
            .clock
            .game_frame
            .wrapping_sub(self.cfg.frames_to_keep())
            > frame
        {
            return;
        }
        let relay = 1u8 << player_id;
        for i in 0..SLOTS {
            if i as u32 == player_id {
                continue;
            }
            let Some(fd) = self.frame_data[i].as_ref() else {
                continue;
            };
            let cmds: Vec<NetCommandMsg> = fd
                .frame_command_list(frame)
                .iter()
                .map(|r| r.command.clone())
                .collect();
            let count = fd.frame_command_count(frame);
            for c in cmds {
                self.send_local_command_direct(&c, relay);
            }
            let mut msg = self.make_local_command(
                NetCommandBody::Frame {
                    command_count: count as u16,
                },
                frame,
            );
            msg.player_id = i as u8;
            self.send_local_command_direct(&msg, relay);
        }
    }

    /// `requestFrameDataResend`: asks `player_id` (or the first connected player) to send
    /// `frame` again.
    fn request_frame_data_resend(&mut self, player_id: i32, frame: u32) {
        let msg = self.make_local_command(
            NetCommandBody::FrameResendRequest {
                frame_to_resend: frame,
            },
            0,
        );
        let mut pid = player_id;
        if !self.is_player_connected(pid) {
            pid = 0;
            while pid < SLOTS as i32 && !self.is_player_connected(pid) {
                pid += 1;
            }
        }
        if pid < SLOTS as i32 {
            self.send_local_command_direct(&msg, 1 << pid);
        }
    }
}
