//! The sockets of a LAN game: the lobby's on port 8086 and the game's on 8088
//! (`LANAPI::init`, `Network::init`), as `zh_net::Transport`s over UDP.
//!
//! Three ways to open them:
//! - [`LanNet::Real`]: the machine's own address, the lobby socket allowed to broadcast. This is
//!   what a player's LAN game uses, across two machines.
//! - [`LanNet::SameHost`]: two or more instances on one machine over its real interface. The
//!   sockets are the real ones (`0.0.0.0`, the lobby's allowed to broadcast) and every packet
//!   goes through the interface: a unicast to the machine's address, a broadcast to the subnet's
//!   broadcast address, as a second machine would hear them. Only the ports differ, because one
//!   machine cannot give two sockets the same port, and the identity each instance has in the
//!   packets: instance 0 is the machine's address, instance `n` the address `n` above it on the
//!   subnet (nothing is ever sent to it; the port tells the instances apart). Without that the
//!   lobby would take the other instance's packets for its own (`LANAPI::update` drops the
//!   packets whose sender is the local address).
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
    /// Instance `index` of several on one machine, over its real interface, with ports from
    /// `base` (see the module's documentation).
    SameHost { index: u8, base: u16 },
    /// Instance `index` of the loopback fabric that starts at port `base`.
    Loopback { index: u8, base: u16 },
}

impl LanNet {
    /// The address the lobby and the game call this machine.
    pub fn local_ip(&self) -> u32 {
        match *self {
            LanNet::Loopback { index, .. } => logical_ip(index),
            LanNet::Real => primary_interface()
                .map(|i| i.ip)
                .or_else(real_local_ip)
                .unwrap_or(0),
            LanNet::SameHost { index, .. } => primary_interface()
                .map(|i| same_host_ip(i.ip, index))
                .unwrap_or(0),
        }
    }

    /// `getSubnetBroadcastAddresses`: the broadcast address of the subnet of the local address,
    /// or of every active subnet when `all` (what the discovery messages use). Empty for the
    /// loopback fabric, whose transport broadcasts to its own instances.
    pub fn subnet_broadcasts(&self, all: bool) -> Vec<u32> {
        match *self {
            LanNet::Loopback { .. } => Vec::new(),
            LanNet::Real | LanNet::SameHost { .. } => {
                let local = if all {
                    None
                } else {
                    primary_interface().map(|i| i.ip)
                };
                let mut out: Vec<u32> = Vec::new();
                for i in interfaces() {
                    if (local.is_none() || local == Some(i.ip)) && !out.contains(&i.broadcast) {
                        out.push(i.broadcast);
                    }
                }
                out
            }
        }
    }

    /// The addresses of this machine's interfaces, which the lobby takes for its own
    /// (`LANInterfaceDevice::isLocalHostAddress`). Empty when instances share the machine: they
    /// tell each other apart by their addresses, and the first has the machine's.
    pub fn own_addresses(&self) -> Vec<u32> {
        match *self {
            LanNet::Real => interfaces().iter().map(|i| i.ip).collect(),
            _ => Vec::new(),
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
            LanNet::SameHost { index, base } => Ok(Box::new(SameHostTransport::open(
                index,
                base,
                logical_port,
            )?)),
            LanNet::Real => {
                let mut t = Transport::new();
                // `LANAPI::init` binds every address on a POSIX system, so that the broadcasts
                // of the subnet arrive; `Network::init` binds the local address.
                let ip = if logical_port == LOBBY_PORT {
                    0
                } else {
                    self.local_ip()
                };
                t.init(ip, logical_port, 0)?;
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

/// A network interface the game can use (`IsUsableInterface`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    /// IPv4 address, host order.
    pub ip: u32,
    pub netmask: u32,
    /// The subnet's broadcast address: `(ip & netmask) | !netmask`.
    pub broadcast: u32,
}

/// The names of the virtual interfaces `IsUsableInterface` skips.
fn is_virtual_interface(name: &str) -> bool {
    let docker_bridge = name
        .strip_prefix("br-")
        .is_some_and(|h| h.len() == 12 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    ["docker", "veth", "virbr", "awdl", "llw", "utun"]
        .iter()
        .any(|p| name.starts_with(p))
        || docker_bridge
}

/// The usable IPv4 interfaces: up, running, broadcasting, not point to point and not virtual,
/// wired ones before wireless (`getLocalHostAddresses`).
pub fn interfaces() -> Vec<Interface> {
    let mut all = sys::raw_interfaces();
    all.retain(|(name, flags, ..)| {
        const UP: u32 = 0x1;
        const BROADCAST: u32 = 0x2;
        const LOOPBACK: u32 = 0x8;
        const POINT_TO_POINT: u32 = 0x10;
        const RUNNING: u32 = 0x40;
        flags & (UP | RUNNING | BROADCAST) == (UP | RUNNING | BROADCAST)
            && flags & (LOOPBACK | POINT_TO_POINT) == 0
            && !is_virtual_interface(name)
    });
    let wireless = |n: &str| n.starts_with("wl") || n.starts_with("ra");
    let mut out: Vec<Interface> = Vec::new();
    for want_wireless in [false, true] {
        for (name, _, ip, netmask) in &all {
            if wireless(name) == want_wireless && !out.iter().any(|i| i.ip == *ip) {
                out.push(Interface {
                    name: name.clone(),
                    ip: *ip,
                    netmask: *netmask,
                    broadcast: (*ip & *netmask) | !*netmask,
                });
            }
        }
    }
    out
}

/// The interface the game uses: the first usable one.
pub fn primary_interface() -> Option<Interface> {
    interfaces().into_iter().next()
}

#[cfg(unix)]
mod sys {
    //! `getifaddrs`, which the standard library does not wrap. `struct ifaddrs` and the
    //! `sockaddr_in` fields read here lie the same on macOS and Linux; only the family differs.
    use std::ffi::{c_int, c_uint, c_void, CStr};

    #[repr(C)]
    struct IfAddrs {
        next: *mut IfAddrs,
        name: *const u8,
        flags: c_uint,
        addr: *const u8,
        netmask: *const u8,
        _dst: *const u8,
        _data: *mut c_void,
    }

    extern "C" {
        fn getifaddrs(ifap: *mut *mut IfAddrs) -> c_int;
        fn freeifaddrs(ifp: *mut IfAddrs);
    }

    /// The IPv4 address in a `sockaddr_in`, if that is what `sa` is.
    ///
    /// # Safety
    /// `sa` is null or points to a `sockaddr` of at least 8 bytes.
    unsafe fn v4(sa: *const u8) -> Option<u32> {
        if sa.is_null() {
            return None;
        }
        #[cfg(target_vendor = "apple")]
        let family = *sa.add(1) as u16;
        #[cfg(not(target_vendor = "apple"))]
        let family = u16::from_ne_bytes([*sa, *sa.add(1)]);
        if family != 2 {
            return None;
        }
        Some(u32::from_be_bytes([
            *sa.add(4),
            *sa.add(5),
            *sa.add(6),
            *sa.add(7),
        ]))
    }

    /// `(name, flags, ip, netmask)` of every IPv4 address of the machine.
    pub fn raw_interfaces() -> Vec<(String, u32, u32, u32)> {
        let mut out = Vec::new();
        let mut head: *mut IfAddrs = std::ptr::null_mut();
        // SAFETY: `getifaddrs` fills `head` with a list that `freeifaddrs` releases; the list is
        // only read in between, and every pointer in it is null or valid for what `v4` reads.
        unsafe {
            if getifaddrs(&mut head) != 0 {
                return out;
            }
            let mut p = head;
            while !p.is_null() {
                let i = &*p;
                if let (Some(ip), false) = (v4(i.addr), i.name.is_null()) {
                    let mask = v4(i.netmask).unwrap_or(0xFFFF_FF00);
                    out.push((
                        CStr::from_ptr(i.name.cast()).to_string_lossy().into_owned(),
                        i.flags,
                        ip,
                        mask,
                    ));
                }
                p = i.next;
            }
            freeifaddrs(head);
        }
        out
    }
}

#[cfg(not(unix))]
mod sys {
    pub fn raw_interfaces() -> Vec<(String, u32, u32, u32)> {
        Vec::new()
    }
}

/// The address instance `index` has in the packets of a [`LanNet::SameHost`] game: the
/// machine's own for 0, then the addresses above it on the subnet (below it at the top of the
/// subnet).
pub fn same_host_ip(machine_ip: u32, index: u8) -> u32 {
    let up = machine_ip.wrapping_add(index as u32);
    if up & 0xFF != 0xFF && up & 0xFF != 0 && (up ^ machine_ip) >> 8 == 0 {
        up
    } else {
        machine_ip.wrapping_sub(index as u32)
    }
}

/// A [`Transport`] for [`LanNet::SameHost`]: the real socket and the real packets, with the
/// instance told by its port (`base + 16 * index + offset`).
pub struct SameHostTransport {
    inner: Transport,
    index: u8,
    base: u16,
    machine_ip: u32,
    broadcast: u32,
}

impl SameHostTransport {
    pub fn open(index: u8, base: u16, logical_port: u16) -> io::Result<Self> {
        let offset = logical_port.wrapping_sub(LOBBY_PORT);
        if index >= MAX_INSTANCES || offset >= PORTS_PER_INSTANCE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "instance or port out of the same-host fabric",
            ));
        }
        let Some(nic) = primary_interface() else {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "no network interface is up",
            ));
        };
        let mut inner = Transport::new();
        // As the lobby socket does on a POSIX system: every address, so that the subnet's
        // broadcasts arrive.
        inner.init(0, real_port(base, index, offset), 0)?;
        if logical_port == LOBBY_PORT {
            inner.allow_broadcasts(true);
        }
        Ok(Self {
            inner,
            index,
            base,
            machine_ip: nic.ip,
            broadcast: nic.broadcast,
        })
    }

    fn is_broadcast(&self, addr: u32) -> bool {
        addr == 0xFFFF_FFFF || addr == self.broadcast
    }
}

impl NetTransport for SameHostTransport {
    fn queue_send(&mut self, addr: u32, port: u16, buf: &[u8]) -> bool {
        let offset = port.wrapping_sub(LOBBY_PORT);
        if offset >= PORTS_PER_INSTANCE {
            return false;
        }
        if self.is_broadcast(addr) {
            // The datagram a second machine would hear: to the subnet's broadcast address, at the
            // port each other instance listens on.
            let mut ok = true;
            for i in 0..MAX_INSTANCES {
                if i != self.index {
                    ok &= self
                        .inner
                        .queue_send(self.broadcast, real_port(self.base, i, offset), buf);
                }
            }
            return ok;
        }
        let to = (0..MAX_INSTANCES).find(|&i| same_host_ip(self.machine_ip, i) == addr);
        match to {
            // To the machine's own address, through the interface.
            Some(i) => self
                .inner
                .queue_send(self.machine_ip, real_port(self.base, i, offset), buf),
            None => false,
        }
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
            // Only the machine's own datagrams: another machine's on these ports is not ours.
            if m.addr != self.machine_ip {
                continue;
            }
            let Some(rel) = m.port.checked_sub(self.base) else {
                continue;
            };
            let from = (rel / PORTS_PER_INSTANCE) as u8;
            if from >= MAX_INSTANCES {
                continue;
            }
            m.addr = same_host_ip(self.machine_ip, from);
            m.port = LOBBY_PORT + rel % PORTS_PER_INSTANCE;
            return Some(m);
        }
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

    /// The loopback tests share one base port, and a broadcast from one reaches the
    /// others' instances, so they take turns.
    static PORTS: std::sync::Mutex<()> = std::sync::Mutex::new(()); // determinism-ok: orders tests, holds no game state

    fn ports() -> std::sync::MutexGuard<'static, ()> {
        PORTS.lock().unwrap_or_else(|e| e.into_inner())
    }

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
        let _turn = ports();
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
        let _turn = ports();
        let base = test_base_port();
        let mut a = LoopbackTransport::open(2, base, LOBBY_PORT).unwrap();
        let mut b = LoopbackTransport::open(3, base, LOBBY_PORT).unwrap();
        assert!(a.queue_send(0xFFFF_FFFF, LOBBY_PORT, b"all"));
        assert!(pump(&mut a, &mut b).is_some());
        a.do_recv();
        assert!(a.take_incoming().is_none());
    }

    #[test]
    fn same_host_instances_have_distinct_addresses_on_the_machines_subnet() {
        for machine in [0xC0A8_0170u32, 0xC0A8_01FE, 0xC0A8_0101, 0x0A00_0005] {
            let ips: Vec<u32> = (0..MAX_INSTANCES).map(|i| same_host_ip(machine, i)).collect();
            assert_eq!(ips[0], machine);
            for (i, a) in ips.iter().enumerate() {
                assert_eq!(a >> 8, machine >> 8, "the same /24");
                assert!(a & 0xFF != 0 && a & 0xFF != 0xFF, "a host address");
                assert!(ips[..i].iter().all(|b| b != a), "distinct");
            }
        }
    }

    #[test]
    fn the_interfaces_the_game_uses_are_real_ones_with_a_subnet_broadcast() {
        for i in interfaces() {
            assert_ne!(i.ip >> 24, 127, "{}: not loopback", i.name);
            assert_eq!(i.broadcast, (i.ip & i.netmask) | !i.netmask);
            assert!(!is_virtual_interface(&i.name));
        }
        assert!(is_virtual_interface("utun3") && is_virtual_interface("br-0123456789ab"));
        assert!(!is_virtual_interface("en0") && !is_virtual_interface("br-lan"));
        // The real mode asks the same interfaces.
        if let Some(nic) = primary_interface() {
            assert_eq!(LanNet::Real.local_ip(), nic.ip);
            assert_eq!(LanNet::Real.subnet_broadcasts(false), vec![nic.broadcast]);
            assert!(LanNet::Real.own_addresses().contains(&nic.ip));
        }
    }

    #[test]
    fn an_address_outside_the_fabric_is_refused() {
        let _turn = ports();
        let base = test_base_port();
        let mut a = LoopbackTransport::open(7, base, NETWORK_BASE_PORT_NUMBER).unwrap();
        assert!(!a.queue_send(0xC0A8_0001, NETWORK_BASE_PORT_NUMBER, b"x"));
        assert!(!a.queue_send(logical_ip(9), NETWORK_BASE_PORT_NUMBER, b"x"));
    }
}
