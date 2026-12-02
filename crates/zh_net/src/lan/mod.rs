//! The LAN lobby: `GameInfo`, `LANGameInfo`, `LANMessage` and `LANAPI`.
//!
//! - [`game_info`]: the game table and its slots, and the options string they travel as.
//! - [`message`]: the packed `LANMessage` every lobby datagram carries.
//! - [`api`]: finding, hosting, joining and starting a game, over a [`crate::NetTransport`].
//!
//! Reference: `Core/GameEngine/Source/GameNetwork/{GameInfo,LANGameInfo,LANAPI,LANAPIhandlers,
//! LANAPICallbacks}.cpp`.

pub mod api;
pub mod game_info;
pub mod message;

pub use api::{LanApi, LanEvent, LanGameStart, LanPlayer, PendingAction, LOBBY_PORT, RESEND_DELTA};
pub use game_info::{LanGameInfo, LanRules, MapMeta, SlotExtra, WStr};
pub use message::{ChatType, LanMessage, LanReturn, MessageType, LAN_MESSAGE_SIZE};
