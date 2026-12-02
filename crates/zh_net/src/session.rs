//! The bridge between the lockstep [`Network`] and the game logic: `Network::update`'s two
//! queues of `GameMessage`s.
//!
//! - Out (`Network::GetCommandsFromCommandList`): the messages the local player made this frame
//!   (`TheCommandList`) that lie in the network range go to the other players, to run on the
//!   execution frame; `MSG_CLEAR_GAME_DATA` is the local player leaving; everything else stays
//!   on the local command list.
//! - In (`Network::RelayCommandsToCommandList`): the game commands of every player for the frame
//!   that is about to run come back as `GameMessage`s with the player's index
//!   (`NetGameCommandMsg::constructGameMessage`), and a `DestroyPlayer` becomes
//!   `MSG_SELF_DESTRUCT` for the player in that slot (`Network::processDestroyPlayerCommand`).
//!
//! A game command on the wire is the message type and its arguments (`NetGameCommandMsg`); the
//! conversions are [`game_message_to_net`] and [`net_to_game_message`]. The logic is told when to
//! run a frame ([`SessionTick::frame_ready`]) and when the disconnect screen has something to say
//! ([`SessionTick::disconnect_events`]); what the host does with its own `TheCommandList` is its
//! business.
//!
//! Packet: slice N3 of docs/CLIENT_ARCHITECTURE_PLAN.md. Tests: `crates/zh_net/tests/session_sim.rs`.

use crate::command_msg::NetGameCommand;
use crate::disconnect_manager::DisconnectEvent;
use crate::network::{FrameCommand, Network};
use zh_common::io::recorder::{
    arg_type, ReplayArg, MSG_BEGIN_NETWORK_MESSAGES, MSG_CLEAR_GAME_DATA, MSG_END_NETWORK_MESSAGES,
};
use zh_common::math::{Coord3D, ICoord2D, IRegion2D};
use zh_common::types::{DrawableId, ObjectId};
use zh_logic::gamelogic::message_stream::{
    GameMessage, GameMessageArgumentDataType as Kind, GameMessageType,
};

/// `Network::isMessageTypeWithinNetworkRange`.
pub fn is_message_type_within_network_range(t: i32) -> bool {
    t > MSG_BEGIN_NETWORK_MESSAGES && t < MSG_END_NETWORK_MESSAGES
}

fn word(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

/// `NetGameCommandMsg::NetGameCommandMsg(GameMessage *)`: the type and each argument as the
/// union the wire format carries.
pub fn game_message_to_net(msg: &GameMessage) -> NetGameCommand {
    let mut args = Vec::new();
    for i in 0..msg.get_argument_count() as i32 {
        let v = msg.get_argument(i);
        let a = match msg.get_argument_data_type(i) {
            Kind::Integer => ReplayArg::integer(v.integer),
            Kind::Real => ReplayArg::real(v.real),
            Kind::Boolean => ReplayArg::boolean(v.boolean != 0),
            Kind::ObjectId => ReplayArg::new(arg_type::OBJECT_ID, &word(v.object_id.0 as u32)),
            Kind::DrawableId => {
                ReplayArg::new(arg_type::DRAWABLE_ID, &word(v.drawable_id.0 as u32))
            }
            Kind::TeamId => ReplayArg::new(arg_type::TEAM_ID, &word(v.team_id)),
            Kind::Location => ReplayArg::location(v.location.x, v.location.y, v.location.z),
            Kind::Pixel => {
                let mut d = [0u8; 8];
                d[0..4].copy_from_slice(&v.pixel.x.to_le_bytes());
                d[4..8].copy_from_slice(&v.pixel.y.to_le_bytes());
                ReplayArg::new(arg_type::PIXEL, &d)
            }
            Kind::PixelRegion => {
                let mut d = [0u8; 16];
                d[0..4].copy_from_slice(&v.pixel_region.lo.x.to_le_bytes());
                d[4..8].copy_from_slice(&v.pixel_region.lo.y.to_le_bytes());
                d[8..12].copy_from_slice(&v.pixel_region.hi.x.to_le_bytes());
                d[12..16].copy_from_slice(&v.pixel_region.hi.y.to_le_bytes());
                ReplayArg::new(arg_type::PIXEL_REGION, &d)
            }
            Kind::Timestamp => ReplayArg::new(arg_type::TIMESTAMP, &word(v.timestamp)),
            Kind::WideChar => ReplayArg::new(arg_type::WIDE_CHAR, &word(v.wide_char as u32)),
            Kind::Unknown => ReplayArg::new(arg_type::UNKNOWN, &[]),
        };
        args.push(a);
    }
    NetGameCommand {
        game_message_type: msg.message_type().as_i32(),
        args,
    }
}

/// `NetGameCommandMsg::constructGameMessage`: the message of `player_index`. `None` for a type
/// that is not a message of this build.
pub fn net_to_game_message(player_index: i32, cmd: &NetGameCommand) -> Option<GameMessage> {
    let t = GameMessageType::from_i32(cmd.game_message_type)?;
    let mut msg = GameMessage::new(t, player_index);
    for a in &cmd.args {
        match a.kind {
            arg_type::INTEGER => msg.append_integer_argument(a.as_int()),
            arg_type::REAL => msg.append_real_argument(a.as_real()),
            arg_type::BOOLEAN => msg.append_boolean_argument(a.as_bool() as u8),
            arg_type::OBJECT_ID => msg.append_object_id_argument(ObjectId(a.as_int())),
            arg_type::DRAWABLE_ID => msg.append_drawable_id_argument(DrawableId(a.as_int())),
            arg_type::TEAM_ID => msg.append_team_id_argument(a.word(0)),
            arg_type::LOCATION => msg.append_location_argument(Coord3D {
                x: f32::from_bits(a.word(0)),
                y: f32::from_bits(a.word(1)),
                z: f32::from_bits(a.word(2)),
            }),
            arg_type::PIXEL => msg.append_pixel_argument(ICoord2D {
                x: a.word(0) as i32,
                y: a.word(1) as i32,
            }),
            arg_type::PIXEL_REGION => msg.append_pixel_region_argument(IRegion2D {
                lo: ICoord2D {
                    x: a.word(0) as i32,
                    y: a.word(1) as i32,
                },
                hi: ICoord2D {
                    x: a.word(2) as i32,
                    y: a.word(3) as i32,
                },
            }),
            arg_type::TIMESTAMP => msg.append_timestamp_argument(a.word(0)),
            arg_type::WIDE_CHAR => msg.append_wide_char_argument(a.word(0) as u16),
            _ => return None,
        }
    }
    Some(msg)
}

/// What one pass of the network layer gave the game.
#[derive(Debug, Default)]
pub struct SessionTick {
    /// `isFrameDataReady`: run the frame, with `messages` appended to the command list.
    pub frame_ready: bool,
    /// `isStalling`: the frame is late; the disconnect screen counts from here.
    pub stalling: bool,
    /// The commands of all players for the frame: game messages in the order of the frame, and
    /// `MSG_SELF_DESTRUCT` for each player that was dropped.
    pub messages: Vec<GameMessage>,
    /// The local messages that are not for the network (`TheCommandList` keeps these).
    pub local: Vec<GameMessage>,
    /// What the disconnect flow decided (screen on and off, who left).
    pub disconnect_events: Vec<DisconnectEvent>,
}

/// Does `MSG_SELF_DESTRUCT` hand the player's assets over? The reference does, except in the
/// retail-compatible build (`RETAIL_COMPATIBLE_CRC`).
pub const TRANSFER_ASSETS: bool = !cfg!(feature = "retail-crc");

/// `MSG_SELF_DESTRUCT`.
const MSG_SELF_DESTRUCT: i32 = 1093;

/// A [`Network`] as the game uses it.
pub struct NetSession {
    net: Network,
}

impl NetSession {
    pub fn new(net: Network) -> NetSession {
        NetSession { net }
    }

    pub fn network(&self) -> &Network {
        &self.net
    }

    pub fn network_mut(&mut self) -> &mut Network {
        &mut self.net
    }

    /// `Network::update`, as the engine loop calls it: `command_list` is what the local player
    /// made since the last call, `slot_to_player` is `ThePlayerList->getPlayerFromSlotIndex`
    /// (a slot with no player is not destroyed).
    pub fn update(
        &mut self,
        game_frame: u32,
        now_ns: i64,
        display_fps: f32,
        command_list: Vec<GameMessage>,
        slot_to_player: &dyn Fn(u32) -> Option<i32>,
    ) -> SessionTick {
        let mut out = SessionTick::default();
        let mut to_send = Vec::new();
        let mut leaving = false;
        for m in command_list {
            let t = m.message_type().as_i32();
            if is_message_type_within_network_range(t) {
                to_send.push(game_message_to_net(&m));
            } else {
                if t == MSG_CLEAR_GAME_DATA {
                    leaving = true;
                }
                out.local.push(m);
            }
        }
        if leaving {
            self.net.leave_game(game_frame, now_ns, display_fps);
        }
        let up = self.net.update(game_frame, now_ns, display_fps, to_send);
        out.frame_ready = up.frame_data_ready;
        out.stalling = up.is_stalling;
        for c in up.commands {
            match c {
                FrameCommand::Game { player_id, game } => {
                    if let Some(m) = net_to_game_message(player_id as i32, &game) {
                        out.messages.push(m);
                    }
                }
                FrameCommand::DestroyPlayer { slot } => {
                    if let Some(player) = slot_to_player(slot) {
                        if let Some(t) = GameMessageType::from_i32(MSG_SELF_DESTRUCT) {
                            let mut m = GameMessage::new(t, player);
                            m.append_boolean_argument(TRANSFER_ASSETS as u8);
                            out.messages.push(m);
                        }
                    }
                }
            }
        }
        out.disconnect_events = self.net.con_mgr_mut().take_disconnect_events();
        out
    }
}
