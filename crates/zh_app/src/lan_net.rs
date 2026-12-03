//! The sockets of a LAN game: the lobby's on port 8086 and the game's on 8088
//! (`LANAPI::init`, `Network::init`), as `zh_net::Transport`s over UDP.
//!
//! Two ways to open them:
//! - [`LanNet::Real`]: the machine's own address, the lobby socket allowed to broadcast. This is
//!   what a player's LAN game uses, and what no test runs.
//! - [`LanNet::Loopback`]: for several instances on one machine. Each instance binds
//!   `127.0.0.1` on ports of its own (`base + 16 * index + offset`) and the lobby and game
//!   addresses it hands the layers above are logical (`10.255.0.index+1` on the reference's
//!   ports). [`LoopbackTransport`] maps between the two on every packet, and a broadcast goes to
//!   the other instances' sockets only: nothing is ever sent to the real network.
//!
//! The logical addresses are not `127.x.x.x` because the lobby ignores the packets of a loopback
//! address (`LANAPI::update`: a game of the same machine is not another player).
//!
//! Reference: `Core/GameEngine/Source/GameNetwork/Transport.cpp`, `LANAPI.cpp`.

use std::io;
use std::net::UdpSocket;

use zh_net::lan::game_info::NETWORK_BASE_PORT_NUMBER;
use zh_net::lan::LOBBY_PORT;
use zh_net::transport::{Transport, TransportMessage};
use zh_net::NetTransport;

/// `127.0.0.1`.
const LOOPBACK: u32 = 0x7F00_0001;
/// The logical network of the loopback instances: `10.255.0.0`.
const LOGICAL_NET: u32 = 0x0AFF_0000;
/// How many instances share a base port.
pub const MAX_INSTANCES: u8 = 8;
/// Ports each instance owns.
const PORTS_PER_INSTANCE: u16 = 16;

/// The logical address of instance `index`.
pub fn logical_ip(index: u8) -> u32 {
    LOGICAL_NET | (index as u32 + 1)
}

/// How a LAN game's sockets are opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanNet {
    /// The machine's address on the real network.
    Real,
    /// Instance `index` of the loopback fabric that starts at port `base`.
    Loopback { index: u8, base: u16 },
}

impl LanNet {
    /// The address the lobby and the game call this machine.
    pub fn local_ip(&self) -> u32 {
        match *self {
            LanNet::Loopback { index, .. } => logical_ip(index),
            LanNet::Real => real_local_ip().unwrap_or(0),
        }
    }

    /// The lobby's socket (`LANAPI::init`: `m_transport->init( m_localIP, lobbyPort )`).
    pub fn open_lobby(&self) -> io::Result<Box<dyn NetTransport>> {
        self.open(LOBBY_PORT)
    }

    /// The game's socket (`Network::init`: `m_transport->init( ip, port )` on the base port).
    pub fn open_game(&self) -> io::Result<Box<dyn NetTransport>> {
        self.open(NETWORK_BASE_PORT_NUMBER)
    }

    fn open(&self, logical_port: u16) -> io::Result<Box<dyn NetTransport>> {
        match *self {
            LanNet::Loopback { index, base } => Ok(Box::new(LoopbackTransport::open(
                index,
                base,
                logical_port,
            )?)),
            LanNet::Real => {
                let mut t = Transport::new();
                t.init(0, logical_port, 0)?;
                if logical_port == LOBBY_PORT {
                    t.allow_broadcasts(true);
                }
                Ok(Box::new(t))
            }
        }
    }
}

/// The address the machine reaches the network with. A UDP socket "connected" to an address sends
/// nothing; it only asks the system which interface would be used.
fn real_local_ip() -> Option<u32> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    match s.local_addr().ok()? {
        std::net::SocketAddr::V4(a) => Some(u32::from(*a.ip())),
        _ => None,
    }
}

/// A [`Transport`] bound to `127.0.0.1` that speaks in logical addresses.
pub struct LoopbackTransport {
    inner: Transport,
    index: u8,
    base: u16,
}

impl LoopbackTransport {
    /// The socket of instance `index` for `logical_port` (the lobby's or the game's).
    pub fn open(index: u8, base: u16, logical_port: u16) -> io::Result<Self> {
        let offset = logical_port.wrapping_sub(LOBBY_PORT);
        if index >= MAX_INSTANCES || offset >= PORTS_PER_INSTANCE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "instance or port out of the loopback fabric",
            ));
        }
        let mut inner = Transport::new();
        inner.init(LOOPBACK, real_port(base, index, offset), 0)?;
        Ok(Self { inner, index, base })
    }
}

fn real_port(base: u16, index: u8, offset: u16) -> u16 {
    base + index as u16 * PORTS_PER_INSTANCE + offset
}

impl NetTransport for LoopbackTransport {
    fn queue_send(&mut self, addr: u32, port: u16, buf: &[u8]) -> bool {
        let offset = port.wrapping_sub(LOBBY_PORT);
        if offset >= PORTS_PER_INSTANCE {
            return false;
        }
        if addr & 0xFF == 0xFF {
            // A broadcast reaches the other instances.
            let mut ok = true;
            for i in 0..MAX_INSTANCES {
                if i != self.index {
                    ok &= self
                        .inner
                        .queue_send(LOOPBACK, real_port(self.base, i, offset), buf);
                }
            }
            return ok;
        }
        if addr & 0xFFFF_FF00 != LOGICAL_NET || addr & 0xFF == 0 {
            // Not an address of the fabric: it goes nowhere.
            return false;
        }
        let to = (addr & 0xFF) as u8 - 1;
        if to >= MAX_INSTANCES {
            return false;
        }
        self.inner
            .queue_send(LOOPBACK, real_port(self.base, to, offset), buf)
    }

    fn do_recv(&mut self) -> bool {
        self.inner.do_recv()
    }

    fn do_send(&mut self, now_ms: u32) -> bool {
        self.inner.do_send(now_ms)
    }

    fn take_incoming(&mut self) -> Option<TransportMessage> {
        loop {
            let mut m = self.inner.take_incoming()?;
            let rel = m.port.checked_sub(self.base)?;
            let from = (rel / PORTS_PER_INSTANCE) as u8;
            if from >= MAX_INSTANCES {
                continue;
            }
            m.addr = logical_ip(from);
            m.port = LOBBY_PORT + rel % PORTS_PER_INSTANCE;
            return Some(m);
        }
    }
}

/// A base port for a test process: ports other test processes are unlikely to use.
pub fn test_base_port() -> u16 {
    let pid = std::process::id() as u16;
    20_000 + (pid % 300) * (MAX_INSTANCES as u16 * PORTS_PER_INSTANCE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pump(a: &mut dyn NetTransport, b: &mut dyn NetTransport) -> Option<TransportMessage> {
        for _ in 0..200 {
            a.do_send(0);
            b.do_recv();
            if let Some(m) = b.take_incoming() {
                return Some(m);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        None
    }

    #[test]
    fn a_packet_arrives_from_the_logical_address_of_its_sender() {
        let base = test_base_port();
        let mut a = LoopbackTransport::open(0, base, LOBBY_PORT).unwrap();
        let mut b = LoopbackTransport::open(1, base, LOBBY_PORT).unwrap();
        assert!(a.queue_send(logical_ip(1), LOBBY_PORT, b"hello"));
        let m = pump(&mut a, &mut b).expect("the packet arrives");
        assert_eq!(m.data, b"hello");
        assert_eq!((m.addr, m.port), (logical_ip(0), LOBBY_PORT));
    }

    #[test]
    fn a_broadcast_reaches_the_other_instances_and_never_the_sender() {
        let base = test_base_port();
        let mut a = LoopbackTransport::open(2, base, LOBBY_PORT).unwrap();
        let mut b = LoopbackTransport::open(3, base, LOBBY_PORT).unwrap();
        assert!(a.queue_send(0xFFFF_FFFF, LOBBY_PORT, b"all"));
        assert!(pump(&mut a, &mut b).is_some());
        a.do_recv();
        assert!(a.take_incoming().is_none());
    }

    #[test]
    fn an_address_outside_the_fabric_is_refused() {
        let base = test_base_port();
        let mut a = LoopbackTransport::open(7, base, NETWORK_BASE_PORT_NUMBER).unwrap();
        assert!(!a.queue_send(0xC0A8_0001, NETWORK_BASE_PORT_NUMBER, b"x"));
        assert!(!a.queue_send(logical_ip(9), NETWORK_BASE_PORT_NUMBER, b"x"));
    }
}
