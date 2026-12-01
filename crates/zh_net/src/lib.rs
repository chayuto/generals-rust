//! `zh_net`: the lockstep networking layer (docs/CLIENT_ARCHITECTURE_PLAN.md slice N1).
//!
//! Ports `Core/GameEngine/Source/GameNetwork/` of `vendor/GeneralsX`:
//! - `defs`: `NetworkDefs.h` and `NetworkUtil.cpp` (sizes, `NetCommandType`, the command id rules).
//! - `command_msg`: `NetCommandMsg.{h,cpp}` and `NetCommandRef.{h,cpp}`.
//! - `command_list`: `NetCommandList.cpp` and `NetCommandWrapperList.cpp`.
//! - `packet`: `NetPacket.cpp` and `NetPacketStructs.{h,cpp}`, the binary codec.
//! - `transport`: `Transport.cpp` over `std::net::UdpSocket`.
//!
//! Golden test: `crates/zh_net/tests/golden_net_packet.rs` against
//! `docs/golden_vectors/NetPacket.json` (oracle `tests/cpp_harness/gen_net_packet.cpp`).

pub mod command_list;
pub mod command_msg;
pub mod defs;
pub mod packet;
pub mod transport;

pub use command_list::{NetCommandList, NetCommandWrapperList};
pub use command_msg::{NetCommandBody, NetCommandMsg, NetCommandRef};
pub use defs::{NetCommandType, WireFormat};
pub use packet::{CommandIdGenerator, NetPacket};
pub use transport::{Transport, TransportMessage};
