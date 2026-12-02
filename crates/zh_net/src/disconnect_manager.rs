//! `DisconnectManager.cpp`: what a peer does when the game is stuck on a frame because another
//! peer stopped answering.
//!
//! The flow, in the reference's order:
//! 1. The game has been on the same logic frame for `NetworkDisconnectTime`: the disconnect screen
//!    comes up and a `DisconnectKeepAlive` goes to every other player twice a second.
//! 2. Every player's timeout is reset each frame and by each keepalive; a player whose last sign
//!    of life is `NetworkPlayerTimeoutTime` old has timed out. The time left per player is what
//!    the screen shows ("who is waiting on whom").
//! 3. Once a player is two thirds timed out, or the screen has been up for
//!    `NetworkDisconnectScreenNotifyTime`, the peer sends a `DisconnectFrame` (the frame it is
//!    stuck on). Peers that are ahead send the frames the others are missing
//!    (`sendFrameDataToPlayer`), so that all end on the same frame.
//! 4. Players can vote a player out (`DisconnectVote`); a player with a vote from every other
//!    player on the current frame counts as dropped, as does a timed-out one.
//! 5. When every remaining player has reported the same frame, the peer that is next in line to be
//!    the packet router sends `DisconnectPlayer` (carrying the highest frame reported), drops the
//!    player and queues a `DestroyPlayer` for the frame after the next one to execute. The others
//!    drop the player on receipt.
//! 6. When a frame's commands are all there again, `DisconnectScreenOff` goes out with the new
//!    frame and the screen goes down.
//!
//! The reference reads `timeGetTime()` and `TheGameLogic->getFrame()`; here they are the
//! [`Tick`](crate::connection_manager::Tick) the owner sets on the connection manager, so time is
//! a parameter. `TheDisconnectMenu` is [`DisconnectScreen`] (state, not widgets), and what the
//! reference does to `TheGameInfo` and `TheRecorder` is a [`DisconnectEvent`] for the session to
//! act on. The GameSpy pinger (`ThePinger`) is not here: the ping counters read zero.
//!
//! Packet: slice N3 of docs/CLIENT_ARCHITECTURE_PLAN.md. Tests:
//! `crates/zh_net/tests/disconnect_sim.rs`, `crates/zh_net/tests/golden_net_session.rs`.

use crate::command_msg::{NetCommandBody, NetCommandMsg};
use crate::connection_manager::{ConnectionManager, SLOTS};
use crate::defs::{NetCommandType, PlayerLeaveCode};

/// `DisconnectStateType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisconnectState {
    ScreenOn,
    ScreenOff,
}

/// `DisconnectVoteStruct`.
#[derive(Debug, Clone, Copy, Default)]
struct Vote {
    vote: bool,
    frame: u32,
}

/// What the session does about something the manager decided: the reference calls
/// `GameSlot::markAsDisconnected`, `Recorder::logPlayerDisconnect` and the disconnect menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisconnectEvent {
    /// `showScreen`, on the logic frame.
    ScreenOn { frame: u32 },
    /// `hideScreen`.
    ScreenOff { frame: u32 },
    /// `gSlot->markAsDisconnected()`: the slot is gone, the local one included.
    SlotDisconnected { slot: u32, frame: u32 },
    /// `TheRecorder->logPlayerDisconnect(name, slot)`; not issued for the local slot.
    PlayerLeft { slot: u32, name: String, frame: u32 },
    /// `sendPlayerDestruct`: a `DestroyPlayer` for `slot` was queued for `execution_frame`.
    DestroyQueued { slot: u32, execution_frame: u32 },
}

/// `TheDisconnectMenu`: what the screen shows, per other player in the menu's order (the local
/// slot is left out, so menu position `i` is slot `i` below the local slot and `i + 1` above).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisconnectScreen {
    pub visible: bool,
    pub player_names: [String; SLOTS - 1],
    /// `setPlayerTimeoutTime`: milliseconds left before the player counts as gone.
    pub timeouts_ms: [i64; SLOTS - 1],
    /// `updateVotes`: how many players voted for this one to go.
    pub votes: [i32; SLOTS - 1],
    /// `showPlayerControls` / `hidePlayerControls`.
    pub shown: [bool; SLOTS - 1],
    /// What `removePlayer` wrote to the text display: the names of those who left.
    pub left_log: Vec<String>,
}

impl DisconnectScreen {
    fn new() -> DisconnectScreen {
        DisconnectScreen {
            visible: false,
            player_names: Default::default(),
            timeouts_ms: [0; SLOTS - 1],
            votes: [0; SLOTS - 1],
            shown: [false; SLOTS - 1],
            left_log: Vec::new(),
        }
    }
}

/// `DisconnectManager`.
pub struct DisconnectManager {
    last_frame: u32,
    last_frame_time: i64,
    state: DisconnectState,
    current_packet_router_index: u32,
    last_keep_alive_send_time: i64,
    player_timeouts: [i64; SLOTS - 1],
    packet_router_timeout: i64,
    player_votes: [[Vote; SLOTS]; SLOTS],
    disconnect_frames: [u32; SLOTS],
    disconnect_frames_received: [bool; SLOTS],
    have_notified_other_players_of_current_frame: bool,
    time_of_disconnect_screen_on: i64,
    screen: DisconnectScreen,
    events: Vec<DisconnectEvent>,
}

impl Default for DisconnectManager {
    fn default() -> DisconnectManager {
        DisconnectManager::new()
    }
}

/// `translatedSlotPosition`: the slot's place in the disconnect menu, -1 for the local slot.
pub fn translated_slot_position(slot: i32, local_slot: i32) -> i32 {
    if slot < local_slot {
        return slot;
    }
    if slot == local_slot {
        return -1;
    }
    slot - 1
}

/// `untranslatedSlotPosition`.
pub fn untranslated_slot_position(slot: i32, local_slot: i32) -> i32 {
    if slot == -1 {
        return local_slot;
    }
    if slot < local_slot {
        return slot;
    }
    slot + 1
}

impl DisconnectManager {
    /// The constructor and `init`.
    pub fn new() -> DisconnectManager {
        DisconnectManager {
            last_frame: 0,
            last_frame_time: -1,
            state: DisconnectState::ScreenOff,
            current_packet_router_index: 0,
            last_keep_alive_send_time: -1,
            player_timeouts: [0; SLOTS - 1],
            packet_router_timeout: 0,
            player_votes: [[Vote::default(); SLOTS]; SLOTS],
            disconnect_frames: [0; SLOTS],
            disconnect_frames_received: [false; SLOTS],
            have_notified_other_players_of_current_frame: false,
            time_of_disconnect_screen_on: 0,
            screen: DisconnectScreen::new(),
            events: Vec::new(),
        }
    }

    pub fn state(&self) -> DisconnectState {
        self.state
    }

    /// The screen's state.
    pub fn screen(&self) -> &DisconnectScreen {
        &self.screen
    }

    /// `getPingFrame`, `getPingsSent`, `getPingsReceived`: the GameSpy pinger is not ported.
    pub fn ping_frame(&self) -> u32 {
        0
    }
    pub fn pings_sent(&self) -> i32 {
        0
    }
    pub fn pings_received(&self) -> i32 {
        0
    }

    /// The decisions made since the last call.
    pub fn take_events(&mut self) -> Vec<DisconnectEvent> {
        std::mem::take(&mut self.events)
    }

    /// The frame a player is stuck on, as it reported it, and whether it did.
    pub fn disconnect_frame_of(&self, slot: usize) -> (u32, bool) {
        (
            self.disconnect_frames[slot],
            self.disconnect_frames_received[slot],
        )
    }

    /// `allowedToContinue`: may the next frame go through?
    pub fn allowed_to_continue(&self) -> bool {
        self.state == DisconnectState::ScreenOff
    }

    /// `playerHasAdvancedAFrame`.
    pub fn player_has_advanced_a_frame(&mut self, slot: usize, frame: u32) {
        if frame >= self.disconnect_frames[slot] {
            self.disconnect_frames[slot] = frame;
            self.disconnect_frames_received[slot] = false;
        }
    }

    // ---- the update ---------------------------------------------------------------------

    /// `update`: once per network tick while the game runs.
    pub fn update(&mut self, con: &mut ConnectionManager) {
        let now = con.clock().now_ms;
        let frame = con.clock().game_frame;
        if self.last_frame_time == -1 {
            self.last_frame_time = now;
        }
        // The logic stalls on the frame it is waiting for, so a logic frame that has not moved
        // since the last time all commands were ready is a stall.
        if frame == self.last_frame {
            if now - self.last_frame_time > con.config().disconnect_time_ms {
                if self.state == DisconnectState::ScreenOff {
                    self.turn_on_screen(con);
                }
                self.send_keep_alive(con);
            }
        } else {
            self.next_frame(frame, con);
        }
        if self.state != DisconnectState::ScreenOff {
            self.update_disconnect_status(con);
        }
    }

    /// `nextFrame`.
    pub fn next_frame(&mut self, frame: u32, con: &mut ConnectionManager) {
        self.last_frame = frame;
        self.last_frame_time = con.clock().now_ms;
        self.reset_player_timeouts(con);
    }

    /// `allCommandsReady`: the frame's commands are all there, so the screen goes down and the
    /// others are told which frame this peer is on.
    pub fn all_commands_ready(&mut self, frame: u32, con: &mut ConnectionManager) {
        if self.state != DisconnectState::ScreenOff {
            self.screen.visible = false;
            self.events.push(DisconnectEvent::ScreenOff { frame });
            self.state = DisconnectState::ScreenOff;
            self.notify_others_of_new_frame(frame, con);
            // Reset the votes: this is a new frame.
            let local = con.local_player_id() as usize;
            for i in 0..SLOTS {
                self.player_votes[i][local].vote = false;
            }
            self.time_of_disconnect_screen_on = 0;
        }
    }

    /// `updateDisconnectStatus`: the time each player has left, and the drop once it has run out
    /// (or the player was voted out).
    fn update_disconnect_status(&mut self, con: &mut ConnectionManager) {
        let local = con.local_player_id() as i32;
        for i in 0..SLOTS as i32 {
            if !con.is_player_connected(i) {
                continue;
            }
            let slot = translated_slot_position(i, local);
            if slot == -1 {
                continue;
            }
            let now = con.clock().now_ms;
            let timeout = con.config().player_timeout_ms;
            let mut new_time = timeout - (now - self.player_timeouts[slot as usize]);

            // If someone is more than two thirds timed out, or voted out, get the frame numbers
            // in step.
            if !self.have_notified_other_players_of_current_frame {
                if new_time < timeout / 3 || self.is_player_voted_out(slot, con) {
                    self.notify_others_of_current_frame(con);
                    self.have_notified_other_players_of_current_frame = true;
                }
                if self.time_of_disconnect_screen_on != 0
                    && now - self.time_of_disconnect_screen_on
                        > con.config().disconnect_screen_notify_ms
                {
                    self.notify_others_of_current_frame(con);
                    self.have_notified_other_players_of_current_frame = true;
                }
            }

            if new_time < 0 || self.is_player_voted_out(slot, con) {
                new_time = 0;
                if self.all_on_same_frame(con) && self.is_local_player_next_packet_router(con) {
                    self.send_disconnect_command(i, con);
                    self.disconnect_player(i, con);
                    self.send_player_destruct(i, con);
                }
            }
            self.screen.timeouts_ms[slot as usize] = new_time;
        }
    }

    // ---- commands that arrived ----------------------------------------------------------

    /// `processDisconnectCommand`.
    pub fn process_disconnect_command(&mut self, msg: &NetCommandMsg, con: &mut ConnectionManager) {
        match &msg.body {
            NetCommandBody::DisconnectKeepAlive => {
                let slot =
                    translated_slot_position(msg.player_id as i32, con.local_player_id() as i32);
                if slot != -1 {
                    self.reset_player_timeout(slot, con);
                }
            }
            NetCommandBody::DisconnectPlayer { slot, .. } => {
                self.disconnect_player(*slot as i32, con);
            }
            NetCommandBody::PacketRouterQuery => {
                if con.packet_router_slot() == con.local_player_id() {
                    let ack = con.make_local_command(NetCommandBody::PacketRouterAck, 0);
                    con.send_local_command_direct(&ack, 1u8 << msg.player_id);
                }
            }
            NetCommandBody::PacketRouterAck => {
                if con.packet_router_slot() == msg.player_id as u32 {
                    self.packet_router_timeout = con.clock().now_ms;
                    let router = con.packet_router_slot();
                    let mut index = 0i32;
                    while router != con.packet_router_fallback_slot(index) && index < SLOTS as i32 {
                        index += 1;
                    }
                    con.resend_pending_commands();
                    self.current_packet_router_index = index as u32;
                    // Screen on, so that the next call to `all_commands_ready` sets everything
                    // up for the next frame.
                    self.state = DisconnectState::ScreenOn;
                }
            }
            NetCommandBody::DisconnectVote { slot, vote_frame } => {
                let trans =
                    translated_slot_position(msg.player_id as i32, con.local_player_id() as i32);
                if !self.is_player_in_game(trans, con) {
                    // Timed out, voted out or gone: the vote does not count.
                    return;
                }
                self.apply_disconnect_vote(*slot as i32, *vote_frame, msg.player_id as i32, con);
            }
            NetCommandBody::DisconnectFrame { disconnect_frame } => {
                self.process_disconnect_frame(msg.player_id, *disconnect_frame, con)
            }
            NetCommandBody::DisconnectScreenOff { new_frame } => {
                let player = msg.player_id as usize;
                if player >= SLOTS {
                    return;
                }
                if *new_frame >= self.disconnect_frames[player] {
                    self.disconnect_frames_received[player] = false;
                    // In case the screen-off message beat the disconnect frame message here.
                    self.disconnect_frames[player] = *new_frame;
                    self.reset_players_votes(player as i32, *new_frame, con);
                }
            }
            _ => {}
        }
    }

    fn process_disconnect_frame(
        &mut self,
        player_id: u8,
        disconnect_frame: u32,
        con: &mut ConnectionManager,
    ) {
        let player = player_id as usize;
        if player >= SLOTS {
            return;
        }
        if self.disconnect_frames[player] >= disconnect_frame {
            // An older frame than the one already known.
            return;
        }
        self.reset_players_votes(player as i32, disconnect_frame.wrapping_sub(1), con);
        self.disconnect_frames[player] = disconnect_frame;
        self.disconnect_frames_received[player] = true;
        let local = con.local_player_id() as usize;
        if player == local {
            // The message from the local player: send commands to anyone already heard from.
            for i in 0..SLOTS {
                if i != player {
                    let trans = translated_slot_position(i as i32, local as i32);
                    if self.is_player_in_game(trans, con)
                        && self.disconnect_frames[i] < self.disconnect_frames[player]
                        && self.disconnect_frames_received[i]
                    {
                        con.send_frame_data_to_player(i as u32, self.disconnect_frames[i]);
                    }
                }
            }
        } else if self.disconnect_frames[player] < self.disconnect_frames[local]
            && self.disconnect_frames_received[player]
        {
            // This peer is ahead of that player: send what it is missing.
            con.send_frame_data_to_player(player as u32, self.disconnect_frames[player]);
        }
    }

    fn apply_disconnect_vote(
        &mut self,
        slot: i32,
        frame: u32,
        from_slot: i32,
        con: &mut ConnectionManager,
    ) {
        if !(0..SLOTS as i32).contains(&slot) || !(0..SLOTS as i32).contains(&from_slot) {
            return;
        }
        self.player_votes[slot as usize][from_slot as usize] = Vote { vote: true, frame };
        let votes = self.count_votes_for_player(slot, con);
        let trans = translated_slot_position(slot, con.local_player_id() as i32);
        if trans != -1 {
            self.screen.votes[trans as usize] = votes;
        }
    }

    // ---- sending ------------------------------------------------------------------------

    /// `sendKeepAlive`: at most twice a second.
    fn send_keep_alive(&mut self, con: &mut ConnectionManager) {
        let now = con.clock().now_ms;
        if now - self.last_keep_alive_send_time > 500 || self.last_keep_alive_send_time == -1 {
            let msg = con.make_local_command(NetCommandBody::DisconnectKeepAlive, 0);
            let local = con.local_player_id();
            con.send_local_command_direct(&msg, 0xff ^ (1u8 << local));
            self.last_keep_alive_send_time = now;
        }
    }

    /// `ConnectionManager::notifyOthersOfCurrentFrame`: the frame this peer is stuck on goes to
    /// the others, and counts here too.
    pub fn notify_others_of_current_frame(&mut self, con: &mut ConnectionManager) {
        let frame = con.clock().game_frame;
        let local = con.local_player_id();
        let msg = con.make_local_command(
            NetCommandBody::DisconnectFrame {
                disconnect_frame: frame,
            },
            0,
        );
        con.send_local_command_direct(&msg, 0xff ^ (1u8 << local));
        self.process_disconnect_command(&msg, con);
    }

    /// `ConnectionManager::notifyOthersOfNewFrame`.
    pub fn notify_others_of_new_frame(&mut self, frame: u32, con: &mut ConnectionManager) {
        let local = con.local_player_id();
        let msg =
            con.make_local_command(NetCommandBody::DisconnectScreenOff { new_frame: frame }, 0);
        con.send_local_command_direct(&msg, 0xff ^ (1u8 << local));
        self.process_disconnect_command(&msg, con);
    }

    /// `sendDisconnectCommand`: the player is dropped as of the highest frame anyone reported.
    fn send_disconnect_command(&mut self, slot: i32, con: &mut ConnectionManager) {
        if !(0..SLOTS as i32).contains(&slot) {
            return;
        }
        let disconnect_frame = self.max_disconnect_frame();
        let msg = con.make_local_command(
            NetCommandBody::DisconnectPlayer {
                slot: slot as u8,
                disconnect_frame,
            },
            0,
        );
        con.send_local_command(&msg, 0xff);
    }

    /// `sendVoteCommand`.
    fn send_vote_command(&mut self, slot: i32, con: &mut ConnectionManager) {
        let local = con.local_player_id();
        let vote_frame = con.clock().game_frame;
        let msg = con.make_local_command(
            NetCommandBody::DisconnectVote {
                slot: slot as u8,
                vote_frame,
            },
            0,
        );
        con.send_local_command_direct(&msg, 0xff & !(1u8 << local));
    }

    /// `voteForPlayerDisconnect`: `slot` is the player's place in the disconnect menu.
    pub fn vote_for_player_disconnect(&mut self, slot: i32, con: &mut ConnectionManager) {
        let trans = untranslated_slot_position(slot, con.local_player_id() as i32);
        let local = con.local_player_id() as usize;
        if !(0..SLOTS as i32).contains(&trans) {
            return;
        }
        if !self.player_votes[trans as usize][local].vote {
            self.player_votes[trans as usize][local].vote = true;
            self.send_vote_command(trans, con);
            // The logic frame, as the disconnect frame may not have gone out yet.
            let frame = con.clock().game_frame;
            self.apply_disconnect_vote(trans, frame, local as i32, con);
        }
    }

    /// `sendPlayerDestruct`: assumes this peer is, or is about to be, the packet router.
    fn send_player_destruct(&mut self, slot: i32, con: &mut ConnectionManager) {
        let exec = (con.execution_frame() + 1) as u32;
        let msg = con.make_local_command(
            NetCommandBody::DestroyPlayer {
                player_index: slot as u32,
            },
            exec,
        );
        con.send_local_command(&msg, 0xff);
        self.events.push(DisconnectEvent::DestroyQueued {
            slot: slot as u32,
            execution_frame: exec,
        });
    }

    // ---- who is in the game -------------------------------------------------------------

    /// `disconnectPlayer`.
    pub fn disconnect_player(&mut self, slot: i32, con: &mut ConnectionManager) {
        if !(0..SLOTS as i32).contains(&slot) {
            return;
        }
        // A second command for a player that is gone changes nothing; the reference runs it all
        // again, which is harmless there but would log the leave twice.
        if slot as u32 != con.local_player_id() && !con.is_player_connected(slot) {
            return;
        }
        let frame = con.clock().game_frame;
        self.events.push(DisconnectEvent::SlotDisconnected {
            slot: slot as u32,
            frame,
        });
        let trans = translated_slot_position(slot, con.local_player_id() as i32);
        // A command to disconnect the local player is ignored.
        if trans != -1 {
            let name = con.player_name(slot as usize);
            self.events.push(DisconnectEvent::PlayerLeft {
                slot: slot as u32,
                name: name.clone(),
                frame,
            });
            // `removePlayer`.
            self.screen.shown[trans as usize] = false;
            self.screen.left_log.push(name);
            let code = con.disconnect_player(slot);
            if code == PlayerLeaveCode::PacketRouter {
                con.resend_pending_commands();
            }
        }
    }

    /// `allOnSameFrame`: every player that is in the game has said which frame it is stuck on,
    /// and it is the same as this peer's.
    fn all_on_same_frame(&self, con: &ConnectionManager) -> bool {
        let local = con.local_player_id() as i32;
        for i in 0..SLOTS as i32 {
            let trans = translated_slot_position(i, local);
            if trans == -1 {
                continue;
            }
            if con.is_player_connected(i) && self.is_player_in_game(trans, con) {
                if !self.disconnect_frames_received[i as usize] {
                    return false;
                }
                if self.disconnect_frames[local as usize] != self.disconnect_frames[i as usize] {
                    return false;
                }
            }
        }
        true
    }

    /// `isLocalPlayerNextPacketRouter`: after the players that are out of the game are taken out
    /// of the line, is the local player first?
    fn is_local_player_next_packet_router(&self, con: &ConnectionManager) -> bool {
        let local = con.local_player_id();
        let mut router = con.packet_router_slot();
        let mut trans = translated_slot_position(router as i32, local as i32);
        while trans != -1 && !self.is_player_in_game(trans, con) {
            router = con.next_packet_router_slot(router);
            if router >= SLOTS as u32 {
                // Nobody is left to be the router, so the game is not going anywhere.
                return false;
            }
            trans = translated_slot_position(router as i32, local as i32);
        }
        router == local
    }

    /// `hasPlayerTimedOut`: `slot` is a menu position.
    fn has_player_timed_out(&self, slot: i32, con: &ConnectionManager) -> bool {
        if slot == -1 {
            return false;
        }
        let new_time = con.config().player_timeout_ms
            - (con.clock().now_ms - self.player_timeouts[slot as usize]);
        new_time <= 0
    }

    /// `isPlayerVotedOut`: `slot` is a menu position.
    fn is_player_voted_out(&self, slot: i32, con: &ConnectionManager) -> bool {
        if slot == -1 {
            // A player cannot vote itself out.
            return false;
        }
        let trans = untranslated_slot_position(slot, con.local_player_id() as i32);
        self.count_votes_for_player(trans, con) >= con.num_players() - 1
    }

    /// `isPlayerInGame`: connected, and neither timed out nor voted out. `slot` is a menu
    /// position.
    fn is_player_in_game(&self, slot: i32, con: &ConnectionManager) -> bool {
        let trans = untranslated_slot_position(slot, con.local_player_id() as i32);
        if !(0..SLOTS as i32).contains(&trans) || !con.is_player_connected(trans) {
            return false;
        }
        !self.is_player_voted_out(slot, con) && !self.has_player_timed_out(slot, con)
    }

    /// `getMaxDisconnectFrame`.
    fn max_disconnect_frame(&self) -> u32 {
        self.disconnect_frames.iter().copied().max().unwrap_or(0)
    }

    /// `countVotesForPlayer`: the votes cast on the current logic frame.
    pub fn count_votes_for_player(&self, slot: i32, con: &ConnectionManager) -> i32 {
        if !(0..SLOTS as i32).contains(&slot) {
            return 0;
        }
        let frame = con.clock().game_frame;
        self.player_votes[slot as usize]
            .iter()
            .filter(|v| v.vote && v.frame == frame)
            .count() as i32
    }

    /// `resetPlayersVotes`: the player's votes on or before `frame` are taken back.
    fn reset_players_votes(&mut self, player_id: i32, frame: u32, con: &ConnectionManager) {
        for i in 0..SLOTS {
            if self.player_votes[i][player_id as usize].frame <= frame {
                self.player_votes[i][player_id as usize].vote = false;
            }
        }
        let votes = self.count_votes_for_player(player_id, con);
        let trans = translated_slot_position(player_id, con.local_player_id() as i32);
        if trans != -1 {
            self.screen.votes[trans as usize] = votes;
        }
    }

    // ---- the screen and the timeouts ----------------------------------------------------

    fn reset_player_timeouts(&mut self, con: &ConnectionManager) {
        for i in 0..SLOTS as i32 {
            let slot = translated_slot_position(i, con.local_player_id() as i32);
            if slot != -1 {
                self.reset_player_timeout(slot, con);
            }
        }
    }

    fn reset_player_timeout(&mut self, slot: i32, con: &ConnectionManager) {
        self.player_timeouts[slot as usize] = con.clock().now_ms;
    }

    /// `turnOnScreen`.
    fn turn_on_screen(&mut self, con: &mut ConnectionManager) {
        self.screen.visible = true;
        self.events.push(DisconnectEvent::ScreenOn {
            frame: con.clock().game_frame,
        });
        self.state = DisconnectState::ScreenOn;
        self.last_keep_alive_send_time = -1;
        self.populate_disconnect_screen(con);
        self.reset_player_timeouts(con);
        self.have_notified_other_players_of_current_frame = false;
        self.time_of_disconnect_screen_on = con.clock().now_ms;
    }

    /// `populateDisconnectScreen`: names and vote counts.
    fn populate_disconnect_screen(&mut self, con: &ConnectionManager) {
        for i in 0..SLOTS {
            let name = con.player_name(i);
            let slot = translated_slot_position(i as i32, con.local_player_id() as i32);
            if slot != -1 {
                let s = slot as usize;
                self.screen.shown[s] = !name.is_empty();
                self.screen.player_names[s] = name;
                self.screen.votes[s] = self.count_votes_for_player(i as i32, con);
            }
        }
    }

    /// `recalculatePacketRouterIndex`.
    #[allow(dead_code)]
    fn recalculate_packet_router_index(&mut self, con: &ConnectionManager) {
        let router = con.packet_router_slot();
        self.current_packet_router_index = 0;
        while router != con.packet_router_fallback_slot(self.current_packet_router_index as i32)
            && self.current_packet_router_index < SLOTS as u32
        {
            self.current_packet_router_index += 1;
        }
    }
}

/// Whether a command is one the manager handles (`NETCOMMANDTYPE_DISCONNECTSTART` to
/// `DISCONNECTEND`, exclusive).
pub fn is_disconnect_command(t: NetCommandType) -> bool {
    t > NetCommandType::DisconnectStart && t < NetCommandType::DisconnectEnd
}
