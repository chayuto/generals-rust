//! `zh_net`: the lockstep networking layer (docs/CLIENT_ARCHITECTURE_PLAN.md slice N1).
//!
//! Ports `Core/GameEngine/Source/GameNetwork/` of `vendor/GeneralsX`:
//! - `defs`: `NetworkDefs.h` and `NetworkUtil.cpp` (sizes, `NetCommandType`, the command id rules).
//! - `command_msg`: `NetCommandMsg.{h,cpp}` and `NetCommandRef.{h,cpp}`.
//! - `command_list`: `NetCommandList.cpp` and `NetCommandWrapperList.cpp`.
//! - `packet`: `NetPacket.cpp` and `NetPacketStructs.{h,cpp}`, the binary codec.
//! - `transport`: `Transport.cpp` over `std::net::UdpSocket`.
//!
//! Slice N2, the lockstep layer:
//! - `frame_data`: `FrameData.cpp` and `FrameDataManager.cpp`.
//! - `frame_metrics`: `FrameMetrics.cpp`.
//! - `connection`: `Connection.cpp` and `User.cpp`.
//! - `connection_manager`: `ConnectionManager.cpp` (the `DisconnectManager` flow is N3, below).
//! - `network`: the lockstep driver of `Network.cpp`.
//! - `file_transfer`: the map transfer of `ConnectionManager.cpp` (slice N4).
//! - `session`: the `GameMessage` bridge between `Network` and the game logic (slice N3).
//! - `disconnect_manager`: `DisconnectManager.cpp`, the stall, timeout, vote and drop flow (slice N3).
//! - `crc_check`: the CRC comparison of `GameLogic::processCommandList`.
//! - `config`, `net_transport`: the globals the reference reads, and the transport seam.
//!
//! Golden test: `crates/zh_net/tests/golden_net_packet.rs` against
//! `docs/golden_vectors/NetPacket.json` (oracle `tests/cpp_harness/gen_net_packet.cpp`).

pub mod command_list;
pub mod command_msg;
pub mod config;
pub mod connection;
pub mod connection_manager;
pub mod crc_check;
pub mod defs;
pub mod disconnect_manager;
pub mod file_transfer;
pub mod frame_data;
pub mod frame_metrics;
pub mod lan;
pub mod net_transport;
pub mod network;
pub mod packet;
pub mod session;
pub mod transport;

pub use command_list::{NetCommandList, NetCommandWrapperList};
pub use command_msg::{NetCommandBody, NetCommandMsg, NetCommandRef};
pub use defs::{NetCommandType, WireFormat};
pub use packet::{CommandIdGenerator, NetPacket};
pub use transport::{Transport, TransportMessage};
pub use config::NetConfig;
pub use connection::{Connection, User};
pub use connection_manager::{ConnectionManager, Tick};
pub use disconnect_manager::{DisconnectEvent, DisconnectManager, DisconnectScreen, DisconnectState};
pub use frame_data::{FrameData, FrameDataManager, FrameDataReturnType};
pub use frame_metrics::FrameMetrics;
pub use net_transport::NetTransport;
pub use network::{FrameCommand, NetUpdate, Network};
pub use session::{NetSession, SessionTick};
pub use file_transfer::{FileTransfer, ReceivedFile};
