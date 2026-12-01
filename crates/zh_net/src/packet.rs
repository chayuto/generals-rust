//! `NetPacket.cpp`: the binary packet codec.
//!
//! A packet is a run of commands in the small layout (see `command_msg`). Each header field is
//! a marker byte and a value, and a field that the previous command of the packet already
//! carried is left out: the command type, the relay, the player id, the frame and the command
//! id (which counts up by one for each command that carries one). A run of frame commands with
//! no commands, or of acknowledgements for consecutive ids, collapses into a single `Z` byte.
//! [`NetPacket::get_command_list`] undoes all of that.

use crate::command_list::{can_be_wrapped, NetCommandList};
use crate::command_msg::{
    read_body, Cursor, NetAck, NetCommandBody, NetCommandMsg, NetCommandRef, NetDecodeError,
    NetWrapperCommand, FIELD_COMMAND_ID, FIELD_DATA, FIELD_FRAME, FIELD_PLAYER_ID, FIELD_RELAY,
    FIELD_REPEAT, FIELD_TYPE,
};
use crate::defs::{NetCommandType, WireFormat, MAX_PACKET_SIZE};

/// `GenerateNextCommandID`: the counter that numbers the commands a peer creates. The reference
/// keeps it in a static; here the caller owns it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommandIdGenerator {
    next: u16,
}

impl CommandIdGenerator {
    pub fn new(first: u16) -> CommandIdGenerator {
        CommandIdGenerator { next: first }
    }

    /// Returns the current id and moves on, wrapping at 65536.
    pub fn next_id(&mut self) -> u16 {
        let id = self.next;
        self.next = self.next.wrapping_add(1);
        id
    }
}

/// `NetPacket::ConstructNetCommandMsgFromRawData`: reads the full layout of one command, such as
/// the bytes of a reassembled wrapped command. Fields not present keep the defaults (game
/// command, relay 0, frame 0, player 0, command id 0).
pub fn construct_net_command_msg_from_raw_data(
    data: &[u8],
    data_length: u16,
    fmt: WireFormat,
) -> Result<Option<NetCommandRef>, NetDecodeError> {
    let data = &data[..data.len().min(data_length as usize)];
    let mut command_type = NetCommandType::GameCommand as i32;
    let mut command_id = 0u16;
    let mut frame = 0u32;
    let mut player_id = 0u8;
    let mut relay = 0u8;
    let mut cur = Cursor::new(data);
    while !cur.at_end() {
        match cur.u8()? {
            FIELD_TYPE => command_type = cur.u8()? as i32,
            FIELD_RELAY => relay = cur.u8()?,
            FIELD_FRAME => frame = cur.u32()?,
            FIELD_PLAYER_ID => player_id = cur.u8()?,
            FIELD_COMMAND_ID => command_id = cur.u16()?,
            FIELD_DATA => {
                let Some(body) = read_body(NetCommandType::from_i32(command_type), &mut cur, fmt)?
                else {
                    return Err(NetDecodeError::Malformed("no reader for this command type"));
                };
                let msg = NetCommandMsg {
                    execution_frame: frame,
                    id: command_id,
                    player_id,
                    body,
                };
                return Ok(Some(NetCommandRef::with_relay(msg, relay)));
            }
            _ => return Err(NetDecodeError::Malformed("unknown field marker")),
        }
    }
    Ok(None)
}

/// `NetPacket::ConstructBigCommandList`: splits a command that does not fit in a packet into
/// wrapper commands, each carrying one fragment of its full layout. `None` for a command that
/// carries no command id, because the fragments could not be matched up.
pub fn construct_big_command_list(
    r: &NetCommandRef,
    fmt: WireFormat,
    ids: &mut CommandIdGenerator,
) -> Option<NetCommandList> {
    let msg = &r.command;
    if !can_be_wrapped(msg.command_type()) {
        return None;
    }
    let mut big = Vec::new();
    msg.copy_bytes_for_net_packet(&mut big, r.relay, fmt);
    let buffer_size = big.len();
    // The wrapper's own size, without fragment data.
    let wrapper_size = NetCommandMsg::new(NetCommandBody::Wrapper(NetWrapperCommand::default()))
        .size_for_net_packet(fmt);
    let max_data_size_per_packet = MAX_PACKET_SIZE - wrapper_size;
    let mut num_chunks = buffer_size / max_data_size_per_packet;
    if buffer_size % max_data_size_per_packet > 0 {
        num_chunks += 1;
    }
    let mut list = NetCommandList::new();
    let mut current_chunk = 0usize;
    let mut offset = 0usize;
    loop {
        let size_this_chunk = max_data_size_per_packet.min(buffer_size - offset);
        let wrapper = NetCommandMsg {
            execution_frame: msg.execution_frame,
            id: ids.next_id(),
            player_id: msg.player_id,
            body: NetCommandBody::Wrapper(NetWrapperCommand {
                wrapped_command_id: msg.id,
                chunk_number: current_chunk as u32,
                num_chunks: num_chunks as u32,
                total_data_length: buffer_size as u32,
                data_offset: offset as u32,
                data: big[offset..offset + size_this_chunk].to_vec(),
            }),
        };
        offset += size_this_chunk;
        list.add_message(&wrapper, r.relay);
        current_chunk += 1;
        if current_chunk >= num_chunks {
            break;
        }
    }
    Some(list)
}

/// `NetPacket`: a packet under construction (`add_command`) or one that arrived
/// (`from_bytes`, then `get_command_list`).
#[derive(Debug, Clone)]
pub struct NetPacket {
    packet: Vec<u8>,
    addr: u32,
    port: u16,
    num_commands: i32,
    last_command: Option<NetCommandRef>,
    last_frame: u32,
    last_command_id: u16,
    last_player_id: u8,
    last_command_type: u8,
    last_relay: u8,
    fmt: WireFormat,
}

impl Default for NetPacket {
    fn default() -> Self {
        NetPacket::new()
    }
}

impl NetPacket {
    pub fn new() -> NetPacket {
        NetPacket::with_format(WireFormat::default())
    }

    pub fn with_format(fmt: WireFormat) -> NetPacket {
        NetPacket {
            packet: Vec::new(),
            addr: 0,
            port: 0,
            num_commands: 0,
            last_command: None,
            last_frame: 0,
            last_command_id: 0,
            last_player_id: 0,
            last_command_type: 0,
            last_relay: 0,
            fmt,
        }
    }

    /// `NetPacket(const TransportMessage&)`: a packet that arrived, to be decoded.
    pub fn from_bytes(data: &[u8], addr: u32, port: u16, fmt: WireFormat) -> NetPacket {
        let mut p = NetPacket::with_format(fmt);
        p.packet = data.to_vec();
        p.num_commands = -1;
        p.addr = addr;
        p.port = port;
        p
    }

    /// `reset`.
    pub fn reset(&mut self) {
        *self = NetPacket::with_format(self.fmt);
    }

    /// `setAddress`.
    pub fn set_address(&mut self, addr: u32, port: u16) {
        self.addr = addr;
        self.port = port;
    }

    pub fn num_commands(&self) -> i32 {
        self.num_commands
    }

    pub fn data(&self) -> &[u8] {
        &self.packet
    }

    pub fn length(&self) -> usize {
        self.packet.len()
    }

    pub fn addr(&self) -> u32 {
        self.addr
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// `addCommand`: false if the packet has no room for the command.
    pub fn add_command(&mut self, msg: &NetCommandRef) -> bool {
        let cmd = &msg.command;
        let mut ack_repeat = false;
        let mut frame_repeat = false;
        match cmd.command_type() {
            NetCommandType::AckStage1 | NetCommandType::AckStage2 | NetCommandType::AckBoth => {
                ack_repeat = self.is_ack_repeat(msg)
            }
            NetCommandType::FrameInfo => frame_repeat = self.is_frame_repeat(msg),
            _ => {}
        }
        if ack_repeat || frame_repeat {
            // `NetPacketRepeatCommand::getSize()`.
            if 1 > MAX_PACKET_SIZE - self.packet.len() {
                return false;
            }
            if frame_repeat {
                self.last_command_id = cmd.id;
                self.last_frame = self.last_frame.wrapping_add(1);
            }
            self.packet.push(FIELD_REPEAT);
        } else {
            let mut select = cmd.small_select();
            let update_last_command_id = select.command_id;
            select.command_type &= self.last_command_type != cmd.command_type() as i32 as u8;
            select.relay &= self.last_relay != msg.relay;
            select.frame &= self.last_frame != cmd.execution_frame;
            select.player_id &= self.last_player_id != cmd.player_id;
            // The reference compares as `int`, so 65535 + 1 never equals an id.
            select.command_id &=
                ((self.last_command_id as u32 + 1) != cmd.id as u32) | select.player_id;
            let msglen = cmd.size_for_small_net_packet(&select, self.fmt);
            if msglen > MAX_PACKET_SIZE - self.packet.len() {
                return false;
            }
            if select.command_type {
                self.last_command_type = cmd.command_type() as i32 as u8;
            }
            if select.relay {
                self.last_relay = msg.relay;
            }
            if select.frame {
                self.last_frame = cmd.execution_frame;
            }
            if select.player_id {
                self.last_player_id = cmd.player_id;
            }
            if update_last_command_id {
                self.last_command_id = cmd.id;
            }
            cmd.copy_bytes_for_small_net_packet(&mut self.packet, msg.relay, &select, self.fmt);
        }
        self.num_commands += 1;
        self.last_command = Some(NetCommandRef::with_relay(cmd.clone(), msg.relay));
        true
    }

    fn is_frame_repeat(&self, msg: &NetCommandRef) -> bool {
        let Some(last) = &self.last_command else {
            return false;
        };
        let (NetCommandBody::Frame { .. }, NetCommandBody::Frame { command_count }) =
            (&last.command.body, &msg.command.body)
        else {
            return false;
        };
        if *command_count != 0 {
            return false;
        }
        if msg.command.execution_frame != last.command.execution_frame.wrapping_add(1) {
            return false;
        }
        if msg.relay != last.relay {
            return false;
        }
        msg.command.id as u32 == last.command.id as u32 + 1
    }

    fn is_ack_repeat(&self, msg: &NetCommandRef) -> bool {
        let Some(last) = &self.last_command else {
            return false;
        };
        if last.command.command_type() != msg.command.command_type() {
            return false;
        }
        let (NetCommandBody::AckBoth(ack)
        | NetCommandBody::AckStage1(ack)
        | NetCommandBody::AckStage2(ack)) = &msg.command.body
        else {
            return false;
        };
        let (NetCommandBody::AckBoth(last_ack)
        | NetCommandBody::AckStage1(last_ack)
        | NetCommandBody::AckStage2(last_ack)) = &last.command.body
        else {
            return false;
        };
        // `lastAck->getCommandID() != (ack->getCommandID() - 1)`, as `int`.
        if last_ack.command_id as i32 != ack.command_id as i32 - 1 {
            return false;
        }
        if last_ack.original_player_id != ack.original_player_id {
            return false;
        }
        msg.relay == last.relay
    }

    /// `getCommandList`: the commands of the packet, ordered and without duplicates. An entry the
    /// reader cannot make sense of is skipped as the reference does; a packet that ends inside
    /// a command is an error.
    pub fn get_command_list(&self) -> Result<NetCommandList, NetDecodeError> {
        let mut retval = NetCommandList::new();
        let mut player_id = 0u8;
        let mut frame = 0u32;
        let mut command_id = 1u16;
        let mut command_type = 0u8;
        let mut relay = 0u8;
        let mut last_command: Option<NetCommandMsg> = None;
        let mut cur = Cursor::new(&self.packet);
        while !cur.at_end() {
            match cur.u8()? {
                FIELD_TYPE => command_type = cur.u8()?,
                FIELD_FRAME => frame = cur.u32()?,
                FIELD_PLAYER_ID => player_id = cur.u8()?,
                FIELD_RELAY => relay = cur.u8()?,
                FIELD_COMMAND_ID => command_id = cur.u16()?,
                FIELD_DATA => {
                    let ctype = NetCommandType::from_i32(command_type as i32);
                    let Some(body) = read_body(ctype, &mut cur, self.fmt)? else {
                        continue;
                    };
                    let msg = NetCommandMsg {
                        execution_frame: frame,
                        id: command_id,
                        player_id,
                        body,
                    };
                    if ctype.requires_command_id() {
                        command_id = command_id.wrapping_add(1);
                    }
                    retval.add_message(&msg, relay);
                    last_command = Some(msg);
                }
                FIELD_REPEAT => {
                    let Some(last) = &last_command else {
                        continue;
                    };
                    let ctype = NetCommandType::from_i32(command_type as i32);
                    let body = match (&last.body, ctype) {
                        (NetCommandBody::AckStage1(a), NetCommandType::AckStage1) => {
                            NetCommandBody::AckStage1(NetAck {
                                command_id: a.command_id.wrapping_add(1),
                                original_player_id: a.original_player_id,
                            })
                        }
                        (NetCommandBody::AckStage2(a), NetCommandType::AckStage2) => {
                            NetCommandBody::AckStage2(NetAck {
                                command_id: a.command_id.wrapping_add(1),
                                original_player_id: a.original_player_id,
                            })
                        }
                        (NetCommandBody::AckBoth(a), NetCommandType::AckBoth) => {
                            NetCommandBody::AckBoth(NetAck {
                                command_id: a.command_id.wrapping_add(1),
                                original_player_id: a.original_player_id,
                            })
                        }
                        (_, NetCommandType::FrameInfo) => {
                            frame = frame.wrapping_add(1);
                            NetCommandBody::Frame { command_count: 0 }
                        }
                        // A repeat of a command that cannot be repeated, or of another kind than
                        // the one before it: the reference ignores it (or reads the wrong
                        // message type, which a well-formed packet never does).
                        _ => continue,
                    };
                    let msg = NetCommandMsg {
                        execution_frame: frame,
                        id: command_id,
                        player_id,
                        body,
                    };
                    if ctype.requires_command_id() {
                        command_id = command_id.wrapping_add(1);
                    }
                    retval.add_message(&msg, relay);
                    last_command = Some(msg);
                }
                _ => {
                    // "Unrecognized packet entry, ignoring."
                    last_command = None;
                }
            }
        }
        Ok(retval)
    }
}
