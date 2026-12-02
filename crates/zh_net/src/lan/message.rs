//! `LANMessage` (`LANAPI.h`): the packed struct every LAN lobby datagram carries.
//!
//! The reference declares the body as a union and reads it through whichever member suits the
//! handler, sometimes through a different one than the sender wrote (a leave request is written
//! as `PlayerInfo` and read as `GameToLeave`). The body here is the union's raw bytes, with an
//! accessor per member at the member's offset, so the same reinterpretation happens.
//!
//! Layout (`#pragma pack(1)`, `Bool` is one byte, enums are four):
//!
//! | offset | size | field |
//! |-------:|-----:|-------|
//! | 0 | 4 | `messageType` |
//! | 4 | 26 | `name[13]` of 16-bit characters |
//! | 30 | 2 | `userName[2]` |
//! | 32 | 2 | `hostName[2]` |
//! | 34 | 437 | the union; `GameInfo` is its largest member |
//!
//! Reference: `Core/GameEngine/Include/GameNetwork/LANAPI.h`.
//! Oracle: `tests/cpp_harness/gen_lan_message.cpp`, `docs/golden_vectors/LanLobby.json`.

use super::game_info::{
    WStr, LAN_GAME_NAME_LENGTH, LAN_MAX_CHAT_LENGTH, LAN_MAX_OPTIONS_LENGTH, LAN_PLAYER_NAME_LENGTH,
};

/// `MAX_LANAPI_PACKET_SIZE`.
pub const MAX_LANAPI_PACKET_SIZE: usize = 476;
/// `g_maxSerialLength`.
pub const MAX_SERIAL_LENGTH: usize = 23;
/// `g_lanLoginNameLength` and `g_lanHostNameLength`.
pub const LAN_LOGIN_NAME_LENGTH: usize = 1;

const HEADER_SIZE: usize = 4 + (LAN_PLAYER_NAME_LENGTH + 1) * 2 + (LAN_LOGIN_NAME_LENGTH + 1) * 2;
/// The union: `GameInfo` is `gameName`, `inProgress`, `options` and `isDirectConnect`.
pub const BODY_SIZE: usize = (LAN_GAME_NAME_LENGTH + 1) * 2 + 1 + (LAN_MAX_OPTIONS_LENGTH + 1) + 1;
/// `sizeof(LANMessage)`: what `sendMessage` queues.
pub const LAN_MESSAGE_SIZE: usize = HEADER_SIZE + BODY_SIZE;
const _: () = assert!(LAN_MESSAGE_SIZE <= MAX_LANAPI_PACKET_SIZE);

/// `LANMessage::Type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum MessageType {
    RequestLocations = 0,
    GameAnnounce,
    LobbyAnnounce,
    RequestJoin,
    JoinAccept,
    JoinDeny,
    RequestGameLeave,
    RequestLobbyLeave,
    SetAccept,
    MapAvailability,
    Chat,
    GameStart,
    GameStartTimer,
    GameOptions,
    Inactive,
    RequestGameInfo,
}

impl MessageType {
    pub fn from_i32(v: i32) -> Option<MessageType> {
        use MessageType::*;
        Some(match v {
            0 => RequestLocations,
            1 => GameAnnounce,
            2 => LobbyAnnounce,
            3 => RequestJoin,
            4 => JoinAccept,
            5 => JoinDeny,
            6 => RequestGameLeave,
            7 => RequestLobbyLeave,
            8 => SetAccept,
            9 => MapAvailability,
            10 => Chat,
            11 => GameStart,
            12 => GameStartTimer,
            13 => GameOptions,
            14 => Inactive,
            15 => RequestGameInfo,
            _ => return None,
        })
    }
}

/// `LANAPIInterface::ChatType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum ChatType {
    Normal = 0,
    Emote,
    System,
}

impl ChatType {
    pub fn from_i32(v: i32) -> ChatType {
        match v {
            1 => ChatType::Emote,
            2 => ChatType::System,
            _ => ChatType::Normal,
        }
    }
}

/// `LANAPIInterface::ReturnType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum LanReturn {
    Ok = 0,
    Timeout,
    GameFull,
    DuplicateName,
    CrcMismatch,
    SerialDupe,
    GameStarted,
    GameExists,
    GameGone,
    Busy,
    Unknown,
}

impl LanReturn {
    pub fn from_i32(v: i32) -> LanReturn {
        use LanReturn::*;
        match v {
            0 => Ok,
            1 => Timeout,
            2 => GameFull,
            3 => DuplicateName,
            4 => CrcMismatch,
            5 => SerialDupe,
            6 => GameStarted,
            7 => GameExists,
            8 => GameGone,
            9 => Busy,
            _ => Unknown,
        }
    }
}

// Offsets of the members inside the union.
const GAME_NAME_BYTES: usize = (LAN_GAME_NAME_LENGTH + 1) * 2;
const GAME_INFO_IN_PROGRESS: usize = GAME_NAME_BYTES;
const GAME_INFO_OPTIONS: usize = GAME_NAME_BYTES + 1;
const GAME_INFO_DIRECT: usize = GAME_INFO_OPTIONS + LAN_MAX_OPTIONS_LENGTH + 1;
const PLAYER_INFO_NAME: usize = 4;
const TO_JOIN_EXE_CRC: usize = 4;
const TO_JOIN_INI_CRC: usize = 8;
const TO_JOIN_SERIAL: usize = 12;
const JOINED_GAME_IP: usize = GAME_NAME_BYTES;
const JOINED_PLAYER_IP: usize = GAME_NAME_BYTES + 4;
const JOINED_SLOT: usize = GAME_NAME_BYTES + 8;
const ACCEPT_FLAG: usize = GAME_NAME_BYTES;
const MAP_CRC: usize = GAME_NAME_BYTES;
const MAP_HAS: usize = GAME_NAME_BYTES + 4;
const CHAT_TYPE: usize = GAME_NAME_BYTES;
const CHAT_TEXT: usize = GAME_NAME_BYTES + 4;

/// One `LANMessage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanMessage {
    pub message_type: i32,
    pub name: [u16; LAN_PLAYER_NAME_LENGTH + 1],
    pub user_name: [u8; LAN_LOGIN_NAME_LENGTH + 1],
    pub host_name: [u8; LAN_LOGIN_NAME_LENGTH + 1],
    pub body: [u8; BODY_SIZE],
}

/// `CopyWcharToWindowsWideChar` into a field of `cap` characters (and a terminator): characters
/// are cut to 16 bits, the string stops at its end, the rest is zero.
fn put_wide(dest: &mut [u8], cap: usize, src: &[u32]) {
    for b in dest.iter_mut().take((cap + 1) * 2) {
        *b = 0;
    }
    for (i, &c) in src.iter().take(cap).enumerate() {
        dest[i * 2..i * 2 + 2].copy_from_slice(&(c as u16).to_le_bytes());
    }
}

/// `GetWindowsWideCharAsWchar`: up to the first zero.
fn get_wide(src: &[u8], cap: usize) -> WStr {
    let mut out = Vec::new();
    for i in 0..=cap {
        let c = u16::from_le_bytes([src[i * 2], src[i * 2 + 1]]);
        if c == 0 {
            break;
        }
        out.push(u32::from(c));
    }
    out
}

/// `strlcpy` into a buffer of `cap + 1` bytes.
fn put_bytes(dest: &mut [u8], cap: usize, src: &[u8]) {
    for b in dest.iter_mut().take(cap + 1) {
        *b = 0;
    }
    let n = src
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(src.len())
        .min(cap);
    dest[..n].copy_from_slice(&src[..n]);
}

fn get_bytes(src: &[u8]) -> Vec<u8> {
    let n = src.iter().position(|&b| b == 0).unwrap_or(src.len());
    src[..n].to_vec()
}

fn rd32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn wr32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

impl LanMessage {
    /// A message of `kind` with every byte zero.
    pub fn new(kind: MessageType) -> LanMessage {
        LanMessage {
            message_type: kind as i32,
            name: [0; LAN_PLAYER_NAME_LENGTH + 1],
            user_name: [0; LAN_LOGIN_NAME_LENGTH + 1],
            host_name: [0; LAN_LOGIN_NAME_LENGTH + 1],
            body: [0; BODY_SIZE],
        }
    }

    pub fn kind(&self) -> Option<MessageType> {
        MessageType::from_i32(self.message_type)
    }

    /// The bytes `sendMessage` queues: `sizeof(LANMessage)`.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(LAN_MESSAGE_SIZE);
        out.extend_from_slice(&self.message_type.to_le_bytes());
        for c in self.name {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.extend_from_slice(&self.user_name);
        out.extend_from_slice(&self.host_name);
        out.extend_from_slice(&self.body);
        out
    }

    /// The reference casts the buffer to the struct and trusts the length; a short packet is
    /// read as if zero-padded. A packet without a whole header is dropped.
    pub fn from_bytes(data: &[u8]) -> Option<LanMessage> {
        if data.len() < HEADER_SIZE {
            return None;
        }
        let mut buf = [0u8; LAN_MESSAGE_SIZE];
        let n = data.len().min(LAN_MESSAGE_SIZE);
        buf[..n].copy_from_slice(&data[..n]);
        let mut m = LanMessage::new(MessageType::RequestLocations);
        m.message_type = i32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        for i in 0..m.name.len() {
            m.name[i] = u16::from_le_bytes([buf[4 + i * 2], buf[5 + i * 2]]);
        }
        m.user_name.copy_from_slice(&buf[30..32]);
        m.host_name.copy_from_slice(&buf[32..34]);
        m.body.copy_from_slice(&buf[HEADER_SIZE..]);
        Some(m)
    }

    // ---- the header ----

    /// `name`, as `GetWindowsWideCharAsWchar` reads it.
    pub fn player_name(&self) -> WStr {
        let mut bytes = Vec::new();
        for c in self.name {
            bytes.extend_from_slice(&c.to_le_bytes());
        }
        get_wide(&bytes, LAN_PLAYER_NAME_LENGTH)
    }

    pub fn set_player_name(&mut self, name: &[u32]) {
        let mut bytes = vec![0u8; (LAN_PLAYER_NAME_LENGTH + 1) * 2];
        put_wide(&mut bytes, LAN_PLAYER_NAME_LENGTH, name);
        for i in 0..self.name.len() {
            self.name[i] = u16::from_le_bytes([bytes[i * 2], bytes[i * 2 + 1]]);
        }
    }

    pub fn set_login_host(&mut self, login: &[u8], host: &[u8]) {
        put_bytes(&mut self.user_name, LAN_LOGIN_NAME_LENGTH, login);
        put_bytes(&mut self.host_name, LAN_LOGIN_NAME_LENGTH, host);
    }

    pub fn login(&self) -> Vec<u8> {
        get_bytes(&self.user_name)
    }

    pub fn host(&self) -> Vec<u8> {
        get_bytes(&self.host_name)
    }

    // ---- the members of the union ----

    /// `StartTimer.seconds`.
    pub fn start_timer_seconds(&self) -> i32 {
        rd32(&self.body, 0) as i32
    }

    pub fn set_start_timer_seconds(&mut self, v: i32) {
        wr32(&mut self.body, 0, v as u32);
    }

    /// The game name at the front of the body: `GameToLeave`, `GameInfo`, `GameJoined`,
    /// `GameNotJoined`, `Accept`, `MapStatus` and `Chat` all start with it.
    pub fn body_game_name(&self) -> WStr {
        get_wide(&self.body, LAN_GAME_NAME_LENGTH)
    }

    pub fn set_body_game_name(&mut self, name: &[u32]) {
        put_wide(
            &mut self.body[..GAME_NAME_BYTES],
            LAN_GAME_NAME_LENGTH,
            name,
        );
    }

    /// `GameInfo` (`GAME_ANNOUNCE`).
    pub fn set_game_info(&mut self, name: &[u32], in_progress: bool, options: &[u8], direct: bool) {
        self.set_body_game_name(name);
        self.body[GAME_INFO_IN_PROGRESS] = u8::from(in_progress);
        put_bytes(
            &mut self.body[GAME_INFO_OPTIONS..GAME_INFO_DIRECT],
            LAN_MAX_OPTIONS_LENGTH,
            options,
        );
        self.body[GAME_INFO_DIRECT] = u8::from(direct);
    }

    pub fn game_info_in_progress(&self) -> bool {
        self.body[GAME_INFO_IN_PROGRESS] != 0
    }

    pub fn game_info_options(&self) -> Vec<u8> {
        get_bytes(&self.body[GAME_INFO_OPTIONS..GAME_INFO_DIRECT])
    }

    pub fn game_info_is_direct_connect(&self) -> bool {
        self.body[GAME_INFO_DIRECT] != 0
    }

    /// `GameOptions.options` (`GAME_OPTIONS`) starts at the front of the body.
    pub fn set_game_options(&mut self, options: &[u8]) {
        put_bytes(
            &mut self.body[..LAN_MAX_OPTIONS_LENGTH + 1],
            LAN_MAX_OPTIONS_LENGTH,
            options,
        );
    }

    pub fn game_options(&self) -> Vec<u8> {
        get_bytes(&self.body[..LAN_MAX_OPTIONS_LENGTH + 1])
    }

    /// `PlayerInfo` (`REQUEST_GAME_INFO`, and the leave request, which fills it too).
    pub fn set_player_info(&mut self, ip: u32, name: &[u32]) {
        wr32(&mut self.body, 0, ip);
        put_wide(
            &mut self.body[PLAYER_INFO_NAME..PLAYER_INFO_NAME + (LAN_PLAYER_NAME_LENGTH + 1) * 2],
            LAN_PLAYER_NAME_LENGTH,
            name,
        );
    }

    /// `GameToJoin` (`REQUEST_JOIN`).
    pub fn set_game_to_join(&mut self, game_ip: u32, exe_crc: u32, ini_crc: u32, serial: &[u8]) {
        wr32(&mut self.body, 0, game_ip);
        wr32(&mut self.body, TO_JOIN_EXE_CRC, exe_crc);
        wr32(&mut self.body, TO_JOIN_INI_CRC, ini_crc);
        put_bytes(
            &mut self.body[TO_JOIN_SERIAL..TO_JOIN_SERIAL + MAX_SERIAL_LENGTH],
            MAX_SERIAL_LENGTH - 1,
            serial,
        );
    }

    pub fn game_to_join_ip(&self) -> u32 {
        rd32(&self.body, 0)
    }

    pub fn game_to_join_serial(&self) -> Vec<u8> {
        get_bytes(&self.body[TO_JOIN_SERIAL..TO_JOIN_SERIAL + MAX_SERIAL_LENGTH])
    }

    /// `GameJoined` (`JOIN_ACCEPT`) and `GameNotJoined` (`JOIN_DENY`) share their first three
    /// fields; the last is the slot or the reason.
    pub fn set_game_joined(
        &mut self,
        name: &[u32],
        game_ip: u32,
        player_ip: u32,
        slot_or_reason: i32,
    ) {
        self.set_body_game_name(name);
        wr32(&mut self.body, JOINED_GAME_IP, game_ip);
        wr32(&mut self.body, JOINED_PLAYER_IP, player_ip);
        wr32(&mut self.body, JOINED_SLOT, slot_or_reason as u32);
    }

    pub fn joined_game_ip(&self) -> u32 {
        rd32(&self.body, JOINED_GAME_IP)
    }

    pub fn joined_player_ip(&self) -> u32 {
        rd32(&self.body, JOINED_PLAYER_IP)
    }

    pub fn joined_slot_or_reason(&self) -> i32 {
        rd32(&self.body, JOINED_SLOT) as i32
    }

    /// `Accept` (`SET_ACCEPT`).
    pub fn set_accept(&mut self, name: &[u32], accepted: bool) {
        self.set_body_game_name(name);
        self.body[ACCEPT_FLAG] = u8::from(accepted);
    }

    pub fn accept_flag(&self) -> bool {
        self.body[ACCEPT_FLAG] != 0
    }

    /// `MapStatus` (`MAP_AVAILABILITY`).
    pub fn set_map_status(&mut self, name: &[u32], map_crc: u32, has_map: bool) {
        self.set_body_game_name(name);
        wr32(&mut self.body, MAP_CRC, map_crc);
        self.body[MAP_HAS] = u8::from(has_map);
    }

    pub fn map_status_crc(&self) -> u32 {
        rd32(&self.body, MAP_CRC)
    }

    pub fn map_status_has_map(&self) -> bool {
        self.body[MAP_HAS] != 0
    }

    /// `Chat` (`CHAT`).
    pub fn set_chat(&mut self, game_name: &[u32], kind: ChatType, text: &[u32]) {
        self.set_body_game_name(game_name);
        wr32(&mut self.body, CHAT_TYPE, kind as i32 as u32);
        put_wide(
            &mut self.body[CHAT_TEXT..CHAT_TEXT + (LAN_MAX_CHAT_LENGTH + 1) * 2],
            LAN_MAX_CHAT_LENGTH,
            text,
        );
    }

    pub fn chat_type(&self) -> ChatType {
        ChatType::from_i32(rd32(&self.body, CHAT_TYPE) as i32)
    }

    pub fn chat_text(&self) -> WStr {
        get_wide(&self.body[CHAT_TEXT..], LAN_MAX_CHAT_LENGTH)
    }
}
