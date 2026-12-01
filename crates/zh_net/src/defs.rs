//! `Core/GameEngine/Include/GameNetwork/NetworkDefs.h` and the type predicates of
//! `NetworkUtil.cpp`.

/// The index of the highest possible player number (`ConnectionNumbers::MAX_PLAYER`).
pub const MAX_PLAYER: i32 = 7;
pub const MAX_SLOTS: i32 = MAX_PLAYER + 1;
/// Max number of commands per frame.
pub const MAX_COMMANDS: i32 = 256;

/// `RETAIL_COMPATIBLE_NETWORKING` (`GameDefines.h`, default 1). The `modern-networking` feature
/// turns it off.
pub const RETAIL_COMPATIBLE_NETWORKING: bool = !cfg!(feature = "modern-networking");

pub const MAX_UDP_PAYLOAD_SIZE: usize = 1100;
pub const RETAIL_GAME_PACKET_SIZE: usize = 476;
pub const MAX_LANAPI_PACKET_SIZE: usize = RETAIL_GAME_PACKET_SIZE;
/// `sizeof(TransportMessageHeader)`: the packet CRC and the magic number.
pub const TRANSPORT_HEADER_SIZE: usize = 6;

pub const MAX_PACKET_SIZE: usize = if RETAIL_COMPATIBLE_NETWORKING {
    RETAIL_GAME_PACKET_SIZE
} else {
    MAX_UDP_PAYLOAD_SIZE - TRANSPORT_HEADER_SIZE
};
pub const MAX_NETWORK_MESSAGE_LEN: usize = if RETAIL_COMPATIBLE_NETWORKING {
    1024
} else {
    MAX_UDP_PAYLOAD_SIZE
};
pub const MAX_MESSAGES: usize = 256;
pub const MAX_TRANSPORT_STATISTICS_SECONDS: usize = 30;

/// Magic number identifying a Generals packet.
pub const GENERALS_MAGIC_NUMBER: u16 = 0xF00D;
/// The base port of the transport socket. A player's slot number is added to it.
pub const NETWORK_BASE_PORT_NUMBER: u16 = 8088;

/// `_MAX_PATH`, the size of the file name buffer of the file commands.
pub const MAX_PATH: usize = 260;

/// How a `WideChar` goes over the wire. The retail game (Windows) sends 16-bit characters. The
/// reference build on macOS and Linux (`vendor/GeneralsX`, `sizeof(WideChar) == 4` there) sends
/// 32-bit ones, which is what its golden vectors carry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WireFormat {
    pub wide_char_size: usize,
}

impl WireFormat {
    /// 16-bit `WideChar`, as on Windows.
    pub const RETAIL: WireFormat = WireFormat { wide_char_size: 2 };
    /// 32-bit `WideChar`, as the reference build on macOS and Linux.
    pub const WIDE32: WireFormat = WireFormat { wide_char_size: 4 };
}

impl Default for WireFormat {
    fn default() -> Self {
        WireFormat::RETAIL
    }
}

/// `NetCommandType`.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NetCommandType {
    Unknown = -1,
    AckBoth = 0,
    AckStage1,
    AckStage2,
    FrameInfo,
    GameCommand,
    PlayerLeave,
    RunAheadMetrics,
    RunAhead,
    DestroyPlayer,
    KeepAlive,
    DisconnectChat,
    Chat,
    ManglerQuery,
    ManglerResponse,
    Progress,
    LoadComplete,
    TimeOutStart,
    /// Holds a command that is too big to fit in one packet.
    Wrapper,
    File,
    FileAnnounce,
    FileProgress,
    FrameResendRequest,
    DisconnectStart,
    DisconnectKeepAlive,
    DisconnectPlayer,
    PacketRouterQuery,
    PacketRouterAck,
    DisconnectVote,
    DisconnectFrame,
    DisconnectScreenOff,
    DisconnectEnd,
}

impl NetCommandType {
    pub fn from_i32(v: i32) -> NetCommandType {
        use NetCommandType::*;
        match v {
            0 => AckBoth,
            1 => AckStage1,
            2 => AckStage2,
            3 => FrameInfo,
            4 => GameCommand,
            5 => PlayerLeave,
            6 => RunAheadMetrics,
            7 => RunAhead,
            8 => DestroyPlayer,
            9 => KeepAlive,
            10 => DisconnectChat,
            11 => Chat,
            12 => ManglerQuery,
            13 => ManglerResponse,
            14 => Progress,
            15 => LoadComplete,
            16 => TimeOutStart,
            17 => Wrapper,
            18 => File,
            19 => FileAnnounce,
            20 => FileProgress,
            21 => FrameResendRequest,
            22 => DisconnectStart,
            23 => DisconnectKeepAlive,
            24 => DisconnectPlayer,
            25 => PacketRouterQuery,
            26 => PacketRouterAck,
            27 => DisconnectVote,
            28 => DisconnectFrame,
            29 => DisconnectScreenOff,
            30 => DisconnectEnd,
            _ => Unknown,
        }
    }

    /// `DoesCommandRequireACommandID`.
    pub fn requires_command_id(self) -> bool {
        use NetCommandType::*;
        matches!(
            self,
            GameCommand
                | FrameInfo
                | PlayerLeave
                | DestroyPlayer
                | RunAheadMetrics
                | RunAhead
                | Chat
                | DisconnectVote
                | LoadComplete
                | TimeOutStart
                | Wrapper
                | File
                | FileAnnounce
                | FileProgress
                | DisconnectPlayer
                | DisconnectFrame
                | DisconnectScreenOff
                | FrameResendRequest
        )
    }

    /// `CommandRequiresAck`.
    pub fn requires_ack(self) -> bool {
        self.requires_command_id()
    }

    /// `IsCommandSynchronized`.
    pub fn is_synchronized(self) -> bool {
        use NetCommandType::*;
        matches!(
            self,
            GameCommand | FrameInfo | PlayerLeave | DestroyPlayer | RunAhead
        )
    }

    /// `CommandRequiresDirectSend`.
    pub fn requires_direct_send(self) -> bool {
        use NetCommandType::*;
        matches!(
            self,
            DisconnectVote
                | DisconnectPlayer
                | LoadComplete
                | TimeOutStart
                | File
                | FileAnnounce
                | FileProgress
                | DisconnectFrame
                | DisconnectScreenOff
                | FrameResendRequest
        )
    }

    /// `GetNetCommandTypeAsString`.
    pub fn as_str(self) -> &'static str {
        use NetCommandType::*;
        match self {
            AckBoth => "NETCOMMANDTYPE_ACKBOTH",
            AckStage1 => "NETCOMMANDTYPE_ACKSTAGE1",
            AckStage2 => "NETCOMMANDTYPE_ACKSTAGE2",
            FrameInfo => "NETCOMMANDTYPE_FRAMEINFO",
            GameCommand => "NETCOMMANDTYPE_GAMECOMMAND",
            PlayerLeave => "NETCOMMANDTYPE_PLAYERLEAVE",
            RunAheadMetrics => "NETCOMMANDTYPE_RUNAHEADMETRICS",
            RunAhead => "NETCOMMANDTYPE_RUNAHEAD",
            DestroyPlayer => "NETCOMMANDTYPE_DESTROYPLAYER",
            KeepAlive => "NETCOMMANDTYPE_KEEPALIVE",
            DisconnectChat => "NETCOMMANDTYPE_DISCONNECTCHAT",
            Chat => "NETCOMMANDTYPE_CHAT",
            ManglerQuery => "NETCOMMANDTYPE_MANGLERQUERY",
            ManglerResponse => "NETCOMMANDTYPE_MANGLERRESPONSE",
            Progress => "NETCOMMANDTYPE_PROGRESS",
            LoadComplete => "NETCOMMANDTYPE_LOADCOMPLETE",
            TimeOutStart => "NETCOMMANDTYPE_TIMEOUTSTART",
            Wrapper => "NETCOMMANDTYPE_WRAPPER",
            File => "NETCOMMANDTYPE_FILE",
            FileAnnounce => "NETCOMMANDTYPE_FILEANNOUNCE",
            FileProgress => "NETCOMMANDTYPE_FILEPROGRESS",
            DisconnectKeepAlive => "NETCOMMANDTYPE_DISCONNECTKEEPALIVE",
            DisconnectPlayer => "NETCOMMANDTYPE_DISCONNECTPLAYER",
            PacketRouterQuery => "NETCOMMANDTYPE_PACKETROUTERQUERY",
            PacketRouterAck => "NETCOMMANDTYPE_PACKETROUTERACK",
            DisconnectVote => "NETCOMMANDTYPE_DISCONNECTVOTE",
            DisconnectFrame => "NETCOMMANDTYPE_DISCONNECTFRAME",
            DisconnectScreenOff => "NETCOMMANDTYPE_DISCONNECTSCREENOFF",
            FrameResendRequest => "NETCOMMANDTYPE_FRAMERESENDREQUEST",
            DisconnectStart | DisconnectEnd | Unknown => "UNKNOWN",
        }
    }
}

/// `NetLocalStatus`.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetLocalStatus {
    PreGame = 0,
    InGame,
    Leaving,
    Left,
    PostGame,
}

/// `PlayerLeaveCode`.
#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerLeaveCode {
    Client = 0,
    Local,
    PacketRouter,
    Unknown,
}

/// Which command id order applies (`isCommandIdNewer`).
pub fn is_command_id_newer(new_val: u16, old_val: u16) -> bool {
    if RETAIL_COMPATIBLE_NETWORKING {
        new_val > old_val
    } else {
        let diff = new_val.wrapping_sub(old_val);
        diff != 0 && diff < 0x8000
    }
}
