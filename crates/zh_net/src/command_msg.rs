//! `NetCommandMsg.{h,cpp}`, `NetCommandRef.{h,cpp}` and the per-command layouts of
//! `NetPacketStructs.{h,cpp}`.
//!
//! A command message is its header (execution frame, command id, player id) and a body, one
//! variant per `NetCommandMsg` subclass. The relay lives in the [`NetCommandRef`], as in the
//! reference, because it differs by where a reference is sent.
//!
//! Two layouts exist for each command, as in the reference:
//! - the *small* layout, used inside a packet, where each header field is a marker byte and a
//!   value that a [`Select`] may leave out when the packet already carries it;
//! - the *full* layout (`copyBytesForNetPacket`), used for a command that is wrapped into
//!   fragments, with a fixed field order per command type.

use crate::defs::{NetCommandType, WireFormat, MAX_PATH};
use zh_common::io::recorder::{arg_type, ReplayArg};

/// Why a packet or a wrapped command could not be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetDecodeError {
    /// The data ends inside a field.
    Truncated,
    /// A field or command type the reader does not know.
    Malformed(&'static str),
}

pub(crate) const FIELD_TYPE: u8 = b'T';
pub(crate) const FIELD_RELAY: u8 = b'R';
pub(crate) const FIELD_FRAME: u8 = b'F';
pub(crate) const FIELD_PLAYER_ID: u8 = b'P';
pub(crate) const FIELD_COMMAND_ID: u8 = b'C';
pub(crate) const FIELD_DATA: u8 = b'D';
pub(crate) const FIELD_REPEAT: u8 = b'Z';

/// `SmallNetPacketCommandBaseSelect`: which header fields a command writes in the small layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Select {
    pub command_type: bool,
    pub relay: bool,
    pub frame: bool,
    pub player_id: bool,
    pub command_id: bool,
}

impl Select {
    const fn new(command_type: u8, relay: u8, frame: u8, player_id: u8, command_id: u8) -> Select {
        Select {
            command_type: command_type != 0,
            relay: relay != 0,
            frame: frame != 0,
            player_id: player_id != 0,
            command_id: command_id != 0,
        }
    }

    /// `SmallNetPacketCommandBase::getSize`.
    pub fn base_size(&self) -> usize {
        let mut size = 0;
        if self.command_type {
            size += 2;
        }
        if self.relay {
            size += 2;
        }
        if self.frame {
            size += 5;
        }
        if self.player_id {
            size += 2;
        }
        if self.command_id {
            size += 3;
        }
        size + 1
    }
}

/// An acknowledgement: the command id acknowledged and the player that sent that command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetAck {
    pub command_id: u16,
    pub original_player_id: u8,
}

/// `NetGameCommandMsg`: a `GameMessage` as its type and arguments.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetGameCommand {
    /// `GameMessage::Type`.
    pub game_message_type: i32,
    pub args: Vec<ReplayArg>,
}

/// `NetWrapperCommandMsg`: one fragment of a command that did not fit in a packet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NetWrapperCommand {
    pub wrapped_command_id: u16,
    pub chunk_number: u32,
    pub num_chunks: u32,
    pub total_data_length: u32,
    pub data_offset: u32,
    /// The fragment's bytes (`getData`, `getDataLength` is its length).
    pub data: Vec<u8>,
}

/// The body of a command, one variant per `NetCommandMsg` subclass.
#[derive(Debug, Clone, PartialEq)]
pub enum NetCommandBody {
    Game(NetGameCommand),
    AckBoth(NetAck),
    AckStage1(NetAck),
    AckStage2(NetAck),
    Frame {
        command_count: u16,
    },
    PlayerLeave {
        leaving_player_id: u8,
    },
    RunAheadMetrics {
        average_latency: f32,
        average_fps: i32,
    },
    RunAhead {
        run_ahead: u16,
        frame_rate: u8,
    },
    DestroyPlayer {
        player_index: u32,
    },
    KeepAlive,
    DisconnectKeepAlive,
    DisconnectPlayer {
        slot: u8,
        disconnect_frame: u32,
    },
    PacketRouterQuery,
    PacketRouterAck,
    /// The text as `WideChar` values.
    DisconnectChat {
        text: Vec<u32>,
    },
    Chat {
        text: Vec<u32>,
        player_mask: i32,
    },
    DisconnectVote {
        slot: u8,
        vote_frame: u32,
    },
    Progress {
        percentage: u8,
    },
    LoadComplete,
    TimeOutGameStart,
    Wrapper(NetWrapperCommand),
    /// The portable file name (no terminator) and the file's bytes.
    File {
        portable_filename: Vec<u8>,
        data: Vec<u8>,
    },
    FileAnnounce {
        portable_filename: Vec<u8>,
        file_id: u16,
        player_mask: u8,
    },
    FileProgress {
        file_id: u16,
        progress: i32,
    },
    DisconnectFrame {
        disconnect_frame: u32,
    },
    DisconnectScreenOff {
        new_frame: u32,
    },
    FrameResendRequest {
        frame_to_resend: u32,
    },
}

impl NetCommandBody {
    /// The `NetCommandType` of this body (`setNetCommandType` in the subclass constructors).
    pub fn command_type(&self) -> NetCommandType {
        use NetCommandBody::*;
        match self {
            Game(_) => NetCommandType::GameCommand,
            AckBoth(_) => NetCommandType::AckBoth,
            AckStage1(_) => NetCommandType::AckStage1,
            AckStage2(_) => NetCommandType::AckStage2,
            Frame { .. } => NetCommandType::FrameInfo,
            PlayerLeave { .. } => NetCommandType::PlayerLeave,
            RunAheadMetrics { .. } => NetCommandType::RunAheadMetrics,
            RunAhead { .. } => NetCommandType::RunAhead,
            DestroyPlayer { .. } => NetCommandType::DestroyPlayer,
            KeepAlive => NetCommandType::KeepAlive,
            DisconnectKeepAlive => NetCommandType::DisconnectKeepAlive,
            DisconnectPlayer { .. } => NetCommandType::DisconnectPlayer,
            PacketRouterQuery => NetCommandType::PacketRouterQuery,
            PacketRouterAck => NetCommandType::PacketRouterAck,
            DisconnectChat { .. } => NetCommandType::DisconnectChat,
            Chat { .. } => NetCommandType::Chat,
            DisconnectVote { .. } => NetCommandType::DisconnectVote,
            Progress { .. } => NetCommandType::Progress,
            LoadComplete => NetCommandType::LoadComplete,
            TimeOutGameStart => NetCommandType::TimeOutStart,
            Wrapper(_) => NetCommandType::Wrapper,
            File { .. } => NetCommandType::File,
            FileAnnounce { .. } => NetCommandType::FileAnnounce,
            FileProgress { .. } => NetCommandType::FileProgress,
            DisconnectFrame { .. } => NetCommandType::DisconnectFrame,
            DisconnectScreenOff { .. } => NetCommandType::DisconnectScreenOff,
            FrameResendRequest { .. } => NetCommandType::FrameResendRequest,
        }
    }

    /// `getSmallNetPacketSelect`, in the order type, relay, frame, player id, command id.
    pub fn small_select(&self) -> Select {
        use NetCommandBody::*;
        match self {
            Game(_)
            | Frame { .. }
            | PlayerLeave { .. }
            | RunAhead { .. }
            | DestroyPlayer { .. }
            | Chat { .. } => Select::new(1, 1, 1, 1, 1),
            DisconnectFrame { .. } | DisconnectScreenOff { .. } | FrameResendRequest { .. } => {
                Select::new(1, 1, 1, 1, 1)
            }
            AckBoth(_) | AckStage1(_) | AckStage2(_) => Select::new(1, 0, 0, 1, 0),
            RunAheadMetrics { .. }
            | DisconnectPlayer { .. }
            | DisconnectVote { .. }
            | Wrapper(_)
            | File { .. }
            | FileAnnounce { .. }
            | FileProgress { .. }
            | LoadComplete
            | TimeOutGameStart => Select::new(1, 1, 0, 1, 1),
            KeepAlive
            | DisconnectKeepAlive
            | PacketRouterQuery
            | PacketRouterAck
            | DisconnectChat { .. }
            | Progress { .. } => Select::new(1, 1, 0, 1, 0),
        }
    }

    /// The header fields of the full layout, in order (`NetPacket*CommandBase`).
    fn full_fields(&self) -> &'static [u8] {
        use NetCommandBody::*;
        match self {
            AckBoth(_) | AckStage1(_) | AckStage2(_) => b"TPD",
            Frame { .. } => b"TFRPCD",
            PlayerLeave { .. } | RunAhead { .. } | DestroyPlayer { .. } => b"TRFPCD",
            Game(_) | Chat { .. } => b"TFRPCD",
            KeepAlive
            | DisconnectKeepAlive
            | PacketRouterQuery
            | PacketRouterAck
            | DisconnectChat { .. }
            | Progress { .. } => b"TRPD",
            RunAheadMetrics { .. }
            | DisconnectPlayer { .. }
            | DisconnectVote { .. }
            | Wrapper(_)
            | File { .. }
            | FileAnnounce { .. }
            | FileProgress { .. }
            | LoadComplete
            | TimeOutGameStart
            | DisconnectFrame { .. }
            | DisconnectScreenOff { .. }
            | FrameResendRequest { .. } => b"TRPCD",
        }
    }
}

/// `NetCommandMsg`: the header and the body.
#[derive(Debug, Clone, PartialEq)]
pub struct NetCommandMsg {
    pub execution_frame: u32,
    pub id: u16,
    pub player_id: u8,
    pub body: NetCommandBody,
}

impl NetCommandMsg {
    /// A message with a zero header, as the reference constructors leave it.
    pub fn new(body: NetCommandBody) -> NetCommandMsg {
        NetCommandMsg {
            execution_frame: 0,
            id: 0,
            player_id: 0,
            body,
        }
    }

    pub fn with_header(
        body: NetCommandBody,
        player_id: u8,
        execution_frame: u32,
        id: u16,
    ) -> NetCommandMsg {
        NetCommandMsg {
            execution_frame,
            id,
            player_id,
            body,
        }
    }

    pub fn command_type(&self) -> NetCommandType {
        self.body.command_type()
    }

    /// `getSortNumber`: the command id, or for an acknowledgement the id it acknowledges.
    pub fn sort_number(&self) -> i32 {
        match &self.body {
            NetCommandBody::AckBoth(a)
            | NetCommandBody::AckStage1(a)
            | NetCommandBody::AckStage2(a) => a.command_id as i32,
            _ => self.id as i32,
        }
    }

    pub fn small_select(&self) -> Select {
        self.body.small_select()
    }

    /// `getSizeForSmallNetPacket`.
    pub fn size_for_small_net_packet(&self, select: &Select, fmt: WireFormat) -> usize {
        select.base_size() + self.data_size(fmt)
    }

    /// `copyBytesForSmallNetPacket`: appends the command to `out` and returns the bytes written.
    pub fn copy_bytes_for_small_net_packet(
        &self,
        out: &mut Vec<u8>,
        relay: u8,
        select: &Select,
        fmt: WireFormat,
    ) -> usize {
        let start = out.len();
        if select.command_type {
            out.extend_from_slice(&[FIELD_TYPE, self.command_type() as i32 as u8]);
        }
        if select.relay {
            out.extend_from_slice(&[FIELD_RELAY, relay]);
        }
        if select.frame {
            out.push(FIELD_FRAME);
            out.extend_from_slice(&self.execution_frame.to_le_bytes());
        }
        if select.player_id {
            out.extend_from_slice(&[FIELD_PLAYER_ID, self.player_id]);
        }
        if select.command_id {
            out.push(FIELD_COMMAND_ID);
            out.extend_from_slice(&self.id.to_le_bytes());
        }
        out.push(FIELD_DATA);
        self.write_data(out, fmt);
        out.len() - start
    }

    /// `getSizeForNetPacket`: the size of the full layout.
    pub fn size_for_net_packet(&self, fmt: WireFormat) -> usize {
        let mut size = 0;
        for &f in self.body.full_fields() {
            size += match f {
                FIELD_FRAME => 5,
                FIELD_COMMAND_ID => 3,
                FIELD_DATA => 1,
                _ => 2,
            };
        }
        size + self.data_size(fmt)
    }

    /// `copyBytesForNetPacket`: the full layout, appended to `out`.
    pub fn copy_bytes_for_net_packet(
        &self,
        out: &mut Vec<u8>,
        relay: u8,
        fmt: WireFormat,
    ) -> usize {
        let start = out.len();
        for &f in self.body.full_fields() {
            match f {
                FIELD_TYPE => {
                    out.extend_from_slice(&[FIELD_TYPE, self.command_type() as i32 as u8])
                }
                FIELD_RELAY => out.extend_from_slice(&[FIELD_RELAY, relay]),
                FIELD_FRAME => {
                    out.push(FIELD_FRAME);
                    out.extend_from_slice(&self.execution_frame.to_le_bytes());
                }
                FIELD_PLAYER_ID => out.extend_from_slice(&[FIELD_PLAYER_ID, self.player_id]),
                FIELD_COMMAND_ID => {
                    out.push(FIELD_COMMAND_ID);
                    out.extend_from_slice(&self.id.to_le_bytes());
                }
                _ => out.push(FIELD_DATA),
            }
        }
        self.write_data(out, fmt);
        out.len() - start
    }

    fn data_size(&self, fmt: WireFormat) -> usize {
        let mut scratch = Vec::new();
        self.write_data(&mut scratch, fmt);
        scratch.len()
    }

    /// The `NetPacket*CommandData::copyBytes` of the body.
    fn write_data(&self, out: &mut Vec<u8>, fmt: WireFormat) {
        use NetCommandBody::*;
        match &self.body {
            Game(g) => write_game_command(out, g, fmt),
            AckBoth(a) | AckStage1(a) | AckStage2(a) => {
                out.extend_from_slice(&a.command_id.to_le_bytes());
                out.push(a.original_player_id);
            }
            Frame { command_count } => out.extend_from_slice(&command_count.to_le_bytes()),
            PlayerLeave { leaving_player_id } => out.push(*leaving_player_id),
            RunAheadMetrics {
                average_latency,
                average_fps,
            } => {
                out.extend_from_slice(&average_latency.to_bits().to_le_bytes());
                out.extend_from_slice(&(*average_fps as u16).to_le_bytes());
            }
            RunAhead {
                run_ahead,
                frame_rate,
            } => {
                out.extend_from_slice(&run_ahead.to_le_bytes());
                out.push(*frame_rate);
            }
            DestroyPlayer { player_index } => out.extend_from_slice(&player_index.to_le_bytes()),
            KeepAlive | DisconnectKeepAlive | PacketRouterQuery | PacketRouterAck
            | LoadComplete | TimeOutGameStart => {}
            DisconnectPlayer {
                slot,
                disconnect_frame,
            } => {
                out.push(*slot);
                out.extend_from_slice(&disconnect_frame.to_le_bytes());
            }
            DisconnectChat { text } => write_text(out, text, fmt),
            Chat { text, player_mask } => {
                write_text(out, text, fmt);
                out.extend_from_slice(&player_mask.to_le_bytes());
            }
            DisconnectVote { slot, vote_frame } => {
                out.push(*slot);
                out.extend_from_slice(&vote_frame.to_le_bytes());
            }
            Progress { percentage } => out.push(*percentage),
            Wrapper(w) => {
                out.extend_from_slice(&w.wrapped_command_id.to_le_bytes());
                out.extend_from_slice(&w.chunk_number.to_le_bytes());
                out.extend_from_slice(&w.num_chunks.to_le_bytes());
                out.extend_from_slice(&w.total_data_length.to_le_bytes());
                out.extend_from_slice(&(w.data.len() as u32).to_le_bytes());
                out.extend_from_slice(&w.data_offset.to_le_bytes());
                out.extend_from_slice(&w.data);
            }
            File {
                portable_filename,
                data,
            } => {
                out.extend_from_slice(portable_filename);
                out.push(0);
                out.extend_from_slice(&(data.len() as u32).to_le_bytes());
                out.extend_from_slice(data);
            }
            FileAnnounce {
                portable_filename,
                file_id,
                player_mask,
            } => {
                out.extend_from_slice(portable_filename);
                out.push(0);
                out.extend_from_slice(&file_id.to_le_bytes());
                out.push(*player_mask);
            }
            FileProgress { file_id, progress } => {
                out.extend_from_slice(&file_id.to_le_bytes());
                out.extend_from_slice(&progress.to_le_bytes());
            }
            DisconnectFrame { disconnect_frame } => {
                out.extend_from_slice(&disconnect_frame.to_le_bytes())
            }
            DisconnectScreenOff { new_frame } => out.extend_from_slice(&new_frame.to_le_bytes()),
            FrameResendRequest { frame_to_resend } => {
                out.extend_from_slice(&frame_to_resend.to_le_bytes())
            }
        }
    }
}

fn write_wide(out: &mut Vec<u8>, c: u32, fmt: WireFormat) {
    out.extend_from_slice(&c.to_le_bytes()[..fmt.wide_char_size.min(4)]);
}

/// `writeStringWithoutNull` behind its length byte: at most 255 characters.
fn write_text(out: &mut Vec<u8>, text: &[u32], fmt: WireFormat) {
    let len = text.len().min(255);
    out.push(len as u8);
    for &c in &text[..len] {
        write_wide(out, c, fmt);
    }
}

/// `GameMessageParser`: runs of equal argument types.
pub fn argument_runs(args: &[ReplayArg]) -> Vec<(u8, i32)> {
    let mut runs: Vec<(u8, i32)> = Vec::new();
    let mut last = arg_type::UNKNOWN;
    let mut n = 0i32;
    for a in args {
        if a.kind != last {
            if n > 0 {
                runs.push((last, n));
            }
            last = a.kind;
            n = 0;
        }
        n += 1;
    }
    if n > 0 {
        runs.push((last, n));
    }
    runs
}

/// `NetPacketGameCommandData::copyBytes`.
fn write_game_command(out: &mut Vec<u8>, g: &NetGameCommand, fmt: WireFormat) {
    out.extend_from_slice(&g.game_message_type.to_le_bytes());
    // `GameMessage::getArgumentCount` is an `UnsignedByte`.
    let args = &g.args[..g.args.len().min(255)];
    let runs = argument_runs(args);
    out.push(runs.len() as u8);
    for &(kind, count) in &runs {
        out.push(kind);
        out.push(count as u8);
    }
    for a in args {
        if a.kind == arg_type::WIDE_CHAR {
            write_wide(out, a.word(0), fmt);
        } else if a.kind < arg_type::UNKNOWN {
            out.extend_from_slice(a.payload());
        }
    }
}

/// A bounds-checked reader over a packet.
pub(crate) struct Cursor<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> Cursor<'a> {
    pub fn new(data: &'a [u8]) -> Cursor<'a> {
        Cursor { data, pos: 0 }
    }

    pub fn at_end(&self) -> bool {
        self.pos >= self.data.len()
    }

    pub fn bytes(&mut self, n: usize) -> Result<&'a [u8], NetDecodeError> {
        let end = self.pos.checked_add(n).ok_or(NetDecodeError::Truncated)?;
        if end > self.data.len() {
            return Err(NetDecodeError::Truncated);
        }
        let s = &self.data[self.pos..end];
        self.pos = end;
        Ok(s)
    }

    pub fn u8(&mut self) -> Result<u8, NetDecodeError> {
        Ok(self.bytes(1)?[0])
    }

    pub fn u16(&mut self) -> Result<u16, NetDecodeError> {
        let b = self.bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn u32(&mut self) -> Result<u32, NetDecodeError> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn i32(&mut self) -> Result<i32, NetDecodeError> {
        Ok(self.u32()? as i32)
    }

    /// A NUL-terminated name, as `readFileMessage` reads it: `strlcpy` into a `_MAX_PATH`
    /// buffer, then the position moves past the whole string and its terminator.
    pub fn c_string(&mut self) -> Result<Vec<u8>, NetDecodeError> {
        let rest = &self.data[self.pos.min(self.data.len())..];
        let len = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or(NetDecodeError::Truncated)?;
        let name = rest[..len.min(MAX_PATH - 1)].to_vec();
        self.pos += len + 1;
        Ok(name)
    }

    fn text(&mut self, fmt: WireFormat) -> Result<Vec<u32>, NetDecodeError> {
        let len = self.u8()? as usize;
        let size = fmt.wide_char_size.min(4);
        let raw = self.bytes(len * size)?;
        Ok(raw
            .chunks(size)
            .map(|c| {
                let mut w = [0u8; 4];
                w[..size].copy_from_slice(c);
                u32::from_le_bytes(w)
            })
            .collect())
    }
}

/// `readGameMessageArgumentFromPacket`: `None` for a type that carries no data.
fn read_game_argument(
    kind: u8,
    cur: &mut Cursor<'_>,
    fmt: WireFormat,
) -> Result<Option<ReplayArg>, NetDecodeError> {
    let size = match kind {
        arg_type::BOOLEAN => 1,
        arg_type::LOCATION => 12,
        arg_type::PIXEL => 8,
        arg_type::PIXEL_REGION => 16,
        arg_type::INTEGER..=arg_type::TIMESTAMP => 4,
        arg_type::WIDE_CHAR => fmt.wide_char_size.min(4),
        _ => return Ok(None),
    };
    Ok(Some(ReplayArg::new(kind, cur.bytes(size)?)))
}

/// `NetPacket::readGameMessage`.
fn read_game_message(
    cur: &mut Cursor<'_>,
    fmt: WireFormat,
) -> Result<NetCommandBody, NetDecodeError> {
    let game_message_type = cur.i32()?;
    let num_arg_types = cur.u8()?;
    let mut types: Vec<(u8, i32)> = Vec::new();
    let mut total_arg_count = 0i32;
    for _ in 0..num_arg_types {
        let kind = cur.u8()?;
        let count = cur.u8()?;
        types.push((kind, count as i32));
        total_arg_count += count as i32;
    }
    let mut idx = 0usize;
    let (mut last_type, mut args_left) = match types.first() {
        Some(&(k, c)) => (k, c),
        None => (arg_type::UNKNOWN, 0),
    };
    let mut args = Vec::new();
    for _ in 0..total_arg_count {
        if let Some(a) = read_game_argument(last_type, cur, fmt)? {
            args.push(a);
        }
        args_left -= 1;
        if args_left == 0 {
            if idx >= types.len() {
                return Err(NetDecodeError::Malformed("argument types exhausted"));
            }
            idx += 1;
            if let Some(&(k, c)) = types.get(idx) {
                args_left = c;
                last_type = k;
            }
        }
    }
    Ok(NetCommandBody::Game(NetGameCommand {
        game_message_type,
        args,
    }))
}

/// The `NetPacket::read*Message` of `command_type`: the body from the position after the data
/// marker. `Ok(None)` for a command type the reference has no reader for.
pub(crate) fn read_body(
    command_type: NetCommandType,
    cur: &mut Cursor<'_>,
    fmt: WireFormat,
) -> Result<Option<NetCommandBody>, NetDecodeError> {
    use NetCommandType as T;
    let body = match command_type {
        T::GameCommand => read_game_message(cur, fmt)?,
        T::AckBoth | T::AckStage1 | T::AckStage2 => {
            let ack = NetAck {
                command_id: cur.u16()?,
                original_player_id: cur.u8()?,
            };
            match command_type {
                T::AckBoth => NetCommandBody::AckBoth(ack),
                T::AckStage1 => NetCommandBody::AckStage1(ack),
                _ => NetCommandBody::AckStage2(ack),
            }
        }
        T::FrameInfo => NetCommandBody::Frame {
            command_count: cur.u16()?,
        },
        T::PlayerLeave => NetCommandBody::PlayerLeave {
            leaving_player_id: cur.u8()?,
        },
        T::RunAheadMetrics => {
            let average_latency = f32::from_bits(cur.u32()?);
            let average_fps = cur.u16()? as i32;
            NetCommandBody::RunAheadMetrics {
                average_latency,
                average_fps,
            }
        }
        T::RunAhead => NetCommandBody::RunAhead {
            run_ahead: cur.u16()?,
            frame_rate: cur.u8()?,
        },
        T::DestroyPlayer => NetCommandBody::DestroyPlayer {
            player_index: cur.u32()?,
        },
        T::KeepAlive => NetCommandBody::KeepAlive,
        T::DisconnectKeepAlive => NetCommandBody::DisconnectKeepAlive,
        T::DisconnectPlayer => NetCommandBody::DisconnectPlayer {
            slot: cur.u8()?,
            disconnect_frame: cur.u32()?,
        },
        T::PacketRouterQuery => NetCommandBody::PacketRouterQuery,
        T::PacketRouterAck => NetCommandBody::PacketRouterAck,
        T::DisconnectChat => NetCommandBody::DisconnectChat {
            text: cur.text(fmt)?,
        },
        T::Chat => {
            let text = cur.text(fmt)?;
            NetCommandBody::Chat {
                text,
                player_mask: cur.i32()?,
            }
        }
        T::DisconnectVote => NetCommandBody::DisconnectVote {
            slot: cur.u8()?,
            vote_frame: cur.u32()?,
        },
        T::Progress => NetCommandBody::Progress {
            percentage: cur.u8()?,
        },
        T::LoadComplete => NetCommandBody::LoadComplete,
        T::TimeOutStart => NetCommandBody::TimeOutGameStart,
        T::Wrapper => {
            let wrapped_command_id = cur.u16()?;
            let chunk_number = cur.u32()?;
            let num_chunks = cur.u32()?;
            let total_data_length = cur.u32()?;
            let data_length = cur.u32()? as usize;
            let data_offset = cur.u32()?;
            let data = cur.bytes(data_length)?.to_vec();
            NetCommandBody::Wrapper(NetWrapperCommand {
                wrapped_command_id,
                chunk_number,
                num_chunks,
                total_data_length,
                data_offset,
                data,
            })
        }
        T::File => {
            let portable_filename = cur.c_string()?;
            let len = cur.u32()? as usize;
            NetCommandBody::File {
                portable_filename,
                data: cur.bytes(len)?.to_vec(),
            }
        }
        T::FileAnnounce => {
            let portable_filename = cur.c_string()?;
            let file_id = cur.u16()?;
            NetCommandBody::FileAnnounce {
                portable_filename,
                file_id,
                player_mask: cur.u8()?,
            }
        }
        T::FileProgress => NetCommandBody::FileProgress {
            file_id: cur.u16()?,
            progress: cur.i32()?,
        },
        T::DisconnectFrame => NetCommandBody::DisconnectFrame {
            disconnect_frame: cur.u32()?,
        },
        T::DisconnectScreenOff => NetCommandBody::DisconnectScreenOff {
            new_frame: cur.u32()?,
        },
        T::FrameResendRequest => NetCommandBody::FrameResendRequest {
            frame_to_resend: cur.u32()?,
        },
        _ => return Ok(None),
    };
    Ok(Some(body))
}

/// `NetCommandRef`: a command as it is sent or received on one route.
#[derive(Debug, Clone, PartialEq)]
pub struct NetCommandRef {
    pub command: NetCommandMsg,
    /// The relay mask; it differs by where this reference is sent.
    pub relay: u8,
    /// `m_timeLastSent`, -1 until sent.
    pub time_last_sent: i64,
}

impl NetCommandRef {
    pub fn new(command: NetCommandMsg) -> NetCommandRef {
        NetCommandRef {
            command,
            relay: 0,
            time_last_sent: -1,
        }
    }

    pub fn with_relay(command: NetCommandMsg, relay: u8) -> NetCommandRef {
        NetCommandRef {
            command,
            relay,
            time_last_sent: -1,
        }
    }
}
