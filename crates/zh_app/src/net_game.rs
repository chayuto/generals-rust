//! A network game in the frame loop: the lockstep gate over [`zh_net::NetSession`].
//!
//! In a local game the local player's orders go straight into the logic's command list. In a
//! network game they go out (`Network::GetCommandsFromCommandList`), each to run on the frame
//! `Network::getExecutionFrame` gives, and the logic runs a frame only when `Network` says that
//! the commands of all players for it are in (`GameEngine::canUpdateNetworkGameLogic`:
//! `TheNetwork->isFrameDataReady()`). The commands of every player then go into the command
//! list in the order the connection manager gives, the same on every peer.
//!
//! Every `crcInterval` frames the logic puts its CRC in a `MSG_LOGIC_CRC` command
//! (`GameLogic::update`); it travels like any order, and the frame that executes it checks the
//! CRCs of all connected players against each other (`GameLogic::processCommandList`, here
//! `zh_net::crc_check`). A mismatch is told to the player as an in-game message
//! (`GUI:CRCMismatch`).
//!
//! References: `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/Common/GameEngine.cpp`
//! (`update`, `canUpdateNetworkGameLogic`), `Core/GameEngine/Source/GameNetwork/Network.cpp`,
//! `GameLogic.cpp` (`processCommandList`, `update`).
//!
//! Not done: the stall and run-ahead metrics shown on screen, the in-game chat, the observer
//! slots' view, and the CRC mismatch's save of the debug dump.

use zh_common::io::recorder::{ReplayArg, ReplayCommand};
use zh_common::types::UnsignedInt;
use zh_logic::gamelogic::message_stream::{GameMessage, GameMessageType};
use zh_logic::gamelogic::session::CrcCadence;
use zh_net::command_msg::NetGameCommand;
use zh_net::crc_check::{CrcCheck, CrcValidator};
use zh_net::defs::NetLocalStatus;
use zh_net::disconnect_manager::{DisconnectEvent, DisconnectScreen};
use zh_net::session::{game_message_to_net, net_to_game_message};
use zh_net::{NetSession, Network};

use crate::app::{Logic, SessionLogic};

/// The game inside a network game: what the gate needs of it besides stepping.
pub trait NetInner: Logic {
    /// One frame with `commands` in the command list, and the CRC of the world at the point the
    /// logic takes it (`GameLogic::getCRC( CRC_RECALC )`) when `cadence` says this frame has one.
    fn step_crc(
        &mut self,
        commands: Vec<ReplayCommand>,
        cadence: CrcCadence,
    ) -> Result<Option<u32>, String>;
    /// `ThePlayerList->getPlayerFromSlotIndex`.
    fn player_of_slot(&self, slot: i32) -> Option<i32>;
    /// `Player::getSlotIndex`-style: the slot of a player, `-1` for none.
    fn slot_of_player(&self, player: i32) -> i32;
}

impl NetInner for SessionLogic<'_> {
    fn step_crc(
        &mut self,
        commands: Vec<ReplayCommand>,
        cadence: CrcCadence,
    ) -> Result<Option<u32>, String> {
        use zh_logic::gamelogic::game_crc::{game_crc, CrcStrings};
        self.session.pending_commands.extend(commands);
        let frame = self.session.frame();
        let mut taken: Option<Result<u32, String>> = None;
        self.session.step_observed(|sim| {
            if cadence.is_due(sim.world.frame) {
                taken = Some(
                    game_crc(sim, CrcStrings::LengthPrefixed, None)
                        .map(|c| c.total())
                        .map_err(|e| format!("frame {frame}: {e:?}")),
                );
            }
        });
        taken.transpose()
    }

    fn player_of_slot(&self, slot: i32) -> Option<i32> {
        self.session
            .state
            .sim
            .world
            .players
            .player_from_slot_index(slot)
    }

    fn slot_of_player(&self, player: i32) -> i32 {
        self.session.state.sim.world.players.slot_index(player)
    }
}

/// `NetworkInterface::createNetwork`, `setLocalAddress` and `parseUserList`: the lockstep layer
/// over `transport` (bound to the game port) for the human slots of a started game. `None` when
/// the user list is refused.
pub fn open_network(
    cfg: zh_net::NetConfig,
    transport: Box<dyn zh_net::NetTransport>,
    local_ip: u32,
    users: &[Option<zh_net::User>],
    local_slot: usize,
) -> Option<Network> {
    let mut cm = zh_net::ConnectionManager::new(cfg.clone(), zh_net::CommandIdGenerator::new(0));
    cm.attach_transport(transport);
    cm.set_local_address(local_ip, zh_net::lan::game_info::NETWORK_BASE_PORT_NUMBER);
    if !cm.parse_user_list(users, local_slot) {
        return None;
    }
    let mut net = Network::new(cfg, cm);
    net.start_game();
    Some(net)
}

/// The logic's own CRC message (`GameLogic::update`'s `MSG_LOGIC_CRC`).
fn crc_message(player: i32, crc: u32) -> GameMessage {
    let mut m = GameMessage::new(GameMessageType::MsgLogicCrc, player);
    m.append_integer_argument(crc as i32);
    m
}

/// A command of the local player, as the network's game message.
fn to_message(c: &ReplayCommand) -> Option<GameMessage> {
    net_to_game_message(
        c.player_index,
        &NetGameCommand {
            game_message_type: c.msg_type,
            args: c.args.clone(),
        },
    )
}

/// A relayed message, as the command the logic runs.
fn to_command(m: &GameMessage) -> ReplayCommand {
    let net = game_message_to_net(m);
    ReplayCommand {
        msg_type: net.game_message_type,
        player_index: m.player_index(),
        args: net.args,
    }
}

/// What `LogicCrc` says about a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrcReport {
    pub frame: UnsignedInt,
    pub result: CrcCheck,
}

/// The network side of a game: the lockstep layer, the CRC checks and what the player is told.
/// It runs the game it is given ([`NetInner`]) when the network allows a frame.
pub struct NetGate {
    session: NetSession,
    /// This peer's slot in the game.
    pub local_slot: i32,
    cadence: CrcCadence,
    validator: CrcValidator,
    /// Messages the logic made itself (its CRC, a leave), for the next network update.
    pending: Vec<GameMessage>,
    notices: Vec<String>,
    /// The CRC the logic took at each cadence frame: `(frame, crc)`.
    pub crcs: Vec<(UnsignedInt, u32)>,
    /// The result of each check of all players' CRCs.
    pub crc_checks: Vec<CrcReport>,
    /// Every command that ran, with the frame it ran on.
    pub executed: Vec<(UnsignedInt, ReplayCommand)>,
    /// `Network::isStalling`: the frame is late.
    pub stalling: bool,
    /// Network updates that had to hold the logic.
    pub held: u32,
    /// The players that left (`DisconnectEvent::PlayerLeft`), by slot.
    pub left_slots: Vec<u32>,
    /// The disconnect events since the host last took them.
    pub disconnect_events: Vec<DisconnectEvent>,
    leaving: bool,
    /// The players' names by slot, for what the player is told.
    pub slot_names: Vec<String>,
    /// Who was connected at the last update, to see who has gone.
    was_connected: [bool; 8],
}

impl NetGate {
    /// A game over `network`. `crc_interval` is the game's (`GameInfo::getCRCInterval`).
    pub fn new(network: Network, local_slot: i32, crc_interval: u32) -> Self {
        Self {
            session: NetSession::new(network),
            local_slot,
            cadence: CrcCadence::Multiplayer {
                interval: crc_interval.max(1),
                network: true,
            },
            validator: CrcValidator::new(),
            pending: Vec::new(),
            notices: Vec::new(),
            crcs: Vec::new(),
            crc_checks: Vec::new(),
            executed: Vec::new(),
            stalling: false,
            held: 0,
            left_slots: Vec::new(),
            disconnect_events: Vec::new(),
            leaving: false,
            slot_names: Vec::new(),
            was_connected: [false; 8],
        }
    }

    pub fn network(&self) -> &Network {
        self.session.network()
    }

    pub fn network_mut(&mut self) -> &mut Network {
        self.session.network_mut()
    }

    /// `TheDisconnectMenu`'s state: what `DisconnectMenu.wnd` shows.
    pub fn disconnect_screen(&self) -> &DisconnectScreen {
        self.session.network().con_mgr().disconnect_screen()
    }

    /// The local player (`player`) leaves (`MSG_CLEAR_GAME_DATA`): the other players are told,
    /// and the game goes on for them.
    pub fn leave(&mut self, player: i32) {
        if !self.leaving {
            self.leaving = true;
            self.pending
                .push(GameMessage::new(GameMessageType::MsgClearGameData, player));
        }
    }

    /// The local player is out of the game: the leave went out and the network is done.
    pub fn has_left(&self) -> bool {
        matches!(
            self.session.network().local_status(),
            NetLocalStatus::Left | NetLocalStatus::PostGame
        )
    }

    /// Whether a CRC check found the players' worlds different.
    pub fn saw_crc_mismatch(&self) -> bool {
        self.validator.saw_mismatch()
    }

    /// The logic frame at which the mismatch was found.
    pub fn mismatch_frame(&self) -> Option<u32> {
        self.validator.mismatch_frame()
    }

    /// What the logic has to tell the player since the last call.
    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// The frame check of `GameLogic::processCommandList` over the commands of a frame.
    fn check_crcs(&mut self, inner: &dyn NetInner, frame: UnsignedInt, commands: &[ReplayCommand]) {
        let crcs: Vec<(i32, u32)> = commands
            .iter()
            .filter(|c| c.msg_type == GameMessageType::MsgLogicCrc as i32)
            .map(|c| {
                let crc = c.args.first().map_or(0, |a| a.as_int() as u32);
                (inner.slot_of_player(c.player_index), crc)
            })
            .collect();
        if crcs.is_empty() {
            return;
        }
        let net = self.session.network();
        let result = self
            .validator
            .check_frame(frame, self.local_slot, &crcs, &|s| {
                net.is_player_connected(s)
            });
        if result == CrcCheck::NotChecked {
            return;
        }
        self.crc_checks.push(CrcReport { frame, result });
        if matches!(result, CrcCheck::Mismatch | CrcCheck::Missing) {
            self.notices
                .push("GUI:CRCMismatch: the game is out of sync".to_owned());
        }
    }

    /// `Network::update` and, when it says the frame's commands are all in, `GameLogic::update`
    /// with them: returns whether `inner` ran a frame. `outbox` is what the local player ordered
    /// since the last call.
    pub fn drive(
        &mut self,
        inner: &mut dyn NetInner,
        now_ms: UnsignedInt,
        fps: f32,
        outbox: &mut Vec<ReplayCommand>,
    ) -> Result<bool, String> {
        let frame = inner.frame();
        let mut local: Vec<GameMessage> = outbox.drain(..).filter_map(|c| to_message(&c)).collect();
        // A leave goes out after this update's CRC, not with it: the network layer sends the
        // leave first, and the players that stay would wait for a CRC that was never sent.
        let crc_waits = self
            .pending
            .iter()
            .any(|m| m.message_type() == GameMessageType::MsgLogicCrc);
        let mut held = Vec::new();
        for m in self.pending.drain(..) {
            if crc_waits && m.message_type() == GameMessageType::MsgClearGameData {
                held.push(m);
            } else {
                local.push(m);
            }
        }
        self.pending = held;
        let tick = {
            let inner: &dyn NetInner = inner;
            self.session
                .update(frame, now_ms as i64 * 1_000_000, fps, local, &|slot| {
                    inner.player_of_slot(slot as i32)
                })
        };
        self.stalling = tick.stalling;
        for e in tick.disconnect_events {
            if let DisconnectEvent::PlayerLeft { slot, name, .. } = &e {
                if !self.left_slots.contains(slot) {
                    self.left_slots.push(*slot);
                    self.notices.push(format!("{name} has left the game"));
                }
            }
            self.disconnect_events.push(e);
        }
        // Who has gone, told once (a player that left by the book has no disconnect event).
        for slot in 0..8usize {
            let now = self.session.network().is_player_connected(slot as i32);
            if self.was_connected[slot] && !now && slot as i32 != self.local_slot {
                if !self.left_slots.contains(&(slot as u32)) {
                    self.left_slots.push(slot as u32);
                    let name = self
                        .slot_names
                        .get(slot)
                        .cloned()
                        .unwrap_or_else(|| format!("Player {}", slot + 1));
                    self.notices.push(format!("{name} has left the game"));
                }
            }
            self.was_connected[slot] = now;
        }
        if !tick.frame_ready {
            self.held += 1;
            return Ok(false);
        }
        if self.has_left() {
            // The local player is out: there is no frame to run.
            return Ok(false);
        }
        // `NetGameCommandMsg::constructGameMessage`: the message of a slot is the message of the
        // player in that slot. (`MSG_SELF_DESTRUCT` of a dropped player is made with the player.)
        let commands: Vec<ReplayCommand> = tick
            .messages
            .iter()
            .map(|m| {
                let mut c = to_command(m);
                if m.message_type() != GameMessageType::MsgSelfDestruct {
                    c.player_index = inner
                        .player_of_slot(m.player_index())
                        .unwrap_or(m.player_index());
                }
                c
            })
            .collect();
        self.check_crcs(inner, frame, &commands);
        self.executed
            .extend(commands.iter().cloned().map(|c| (frame, c)));
        if let Some(crc) = inner.step_crc(commands, self.cadence)? {
            self.crcs.push((frame, crc));
            let player = inner.player_of_slot(self.local_slot).unwrap_or(0);
            self.pending.push(crc_message(player, crc));
        }
        Ok(true)
    }
}

/// The logic of a network game over any [`NetInner`] game (a test's own game, say).
pub struct NetLogic<L: NetInner> {
    pub inner: L,
    pub gate: NetGate,
}

impl<L: NetInner> NetLogic<L> {
    pub fn new(inner: L, network: Network, local_slot: i32, crc_interval: u32) -> Self {
        Self {
            inner,
            gate: NetGate::new(network, local_slot, crc_interval),
        }
    }
}

impl<L: NetInner> Logic for NetLogic<L> {
    fn frame(&self) -> UnsignedInt {
        self.inner.frame()
    }

    fn step(&mut self, commands: Vec<ReplayCommand>) -> Result<(), String> {
        self.inner.step(commands)
    }

    fn sim(&self) -> Option<&zh_logic::sim::SimContext> {
        self.inner.sim()
    }

    fn drain_client_events(&mut self) {
        self.inner.drain_client_events();
    }

    fn map_bytes(&self) -> Option<&[u8]> {
        self.inner.map_bytes()
    }

    fn is_replay(&self) -> bool {
        false
    }

    fn occupied_slots(&self) -> Option<usize> {
        self.inner.occupied_slots()
    }

    fn networked(&self) -> bool {
        true
    }

    fn drive(
        &mut self,
        now_ms: UnsignedInt,
        fps: f32,
        outbox: &mut Vec<ReplayCommand>,
        _due: bool,
    ) -> Result<bool, String> {
        self.gate.drive(&mut self.inner, now_ms, fps, outbox)
    }

    fn take_notices(&mut self) -> Vec<String> {
        self.gate.take_notices()
    }
}

/// A command of `player`: for a test or a script that issues orders without the translators.
pub fn command(msg_type: GameMessageType, player: i32, args: Vec<ReplayArg>) -> ReplayCommand {
    ReplayCommand {
        msg_type: msg_type as i32,
        player_index: player,
        args,
    }
}

#[cfg(test)]
mod tests;
