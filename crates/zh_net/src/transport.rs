//! `Transport.cpp` and `udp.cpp`: the UDP layer under the packet codec.
//!
//! A datagram is the 6-byte header (a CRC and the magic number `0xF00D`) and the packet. The
//! CRC covers the magic number and the packet. The whole datagram is then obfuscated: every
//! whole 4-byte word is XORed with a mask that starts at `0xFADE` and grows by `0x321` for each
//! word, and written big-endian. The bytes after the last whole word stay as they are.
//!
//! [`Transport`] queues outgoing packets and collects incoming ones in two fixed buffers of
//! `MAX_MESSAGES` slots, as the reference does; [`Transport::update`] moves them over a
//! non-blocking [`UdpSocket`].

use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use zh_common::crc::Crc;

use crate::defs::{
    GENERALS_MAGIC_NUMBER, MAX_MESSAGES, MAX_NETWORK_MESSAGE_LEN, MAX_PACKET_SIZE,
    MAX_TRANSPORT_STATISTICS_SECONDS, TRANSPORT_HEADER_SIZE,
};

/// `encryptBuf`: the packet-level XOR, in place. The bytes after the last whole word are left.
pub fn encrypt_buf(buf: &mut [u8]) {
    let mut mask: u32 = 0x0000_FADE;
    for word in buf.chunks_exact_mut(4) {
        let v = u32::from_le_bytes([word[0], word[1], word[2], word[3]]) ^ mask;
        word.copy_from_slice(&v.to_be_bytes());
        mask = mask.wrapping_add(0x0000_0321);
    }
}

/// `decryptBuf`.
pub fn decrypt_buf(buf: &mut [u8]) {
    let mut mask: u32 = 0x0000_FADE;
    for word in buf.chunks_exact_mut(4) {
        let v = u32::from_be_bytes([word[0], word[1], word[2], word[3]]) ^ mask;
        word.copy_from_slice(&v.to_le_bytes());
        mask = mask.wrapping_add(0x0000_0321);
    }
}

/// `TransportMessage`: a packet with the address it goes to or came from.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TransportMessage {
    /// The packet. Its length is the message's `length`.
    pub data: Vec<u8>,
    /// IPv4 address, host order.
    pub addr: u32,
    pub port: u16,
}

/// The CRC of a datagram: over the magic number and the packet.
fn datagram_crc(magic: u16, data: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.compute_crc(&magic.to_le_bytes(), 2);
    crc.compute_crc(data, data.len() as i32);
    crc.get()
}

/// The bytes `queueSend` leaves in `m_outBuffer` and `doSend` writes to the socket: the CRC, the
/// magic number and the packet, obfuscated.
pub fn encode_datagram(packet: &[u8]) -> Vec<u8> {
    let mut wire = Vec::with_capacity(TRANSPORT_HEADER_SIZE + packet.len());
    wire.extend_from_slice(&datagram_crc(GENERALS_MAGIC_NUMBER, packet).to_le_bytes());
    wire.extend_from_slice(&GENERALS_MAGIC_NUMBER.to_le_bytes());
    wire.extend_from_slice(packet);
    encrypt_buf(&mut wire);
    wire
}

/// `decryptBuf` and `isGeneralsPacket`: the packet inside a datagram, or `None` if it is not one
/// of ours (too short, too long, a wrong CRC or a wrong magic number).
pub fn decode_datagram(wire: &[u8]) -> Option<Vec<u8>> {
    if wire.len() <= TRANSPORT_HEADER_SIZE {
        return None;
    }
    let mut buf = wire.to_vec();
    decrypt_buf(&mut buf);
    let length = buf.len() - TRANSPORT_HEADER_SIZE;
    if length > MAX_NETWORK_MESSAGE_LEN {
        return None;
    }
    let crc = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
    let magic = u16::from_le_bytes([buf[4], buf[5]]);
    let packet = &buf[TRANSPORT_HEADER_SIZE..];
    if datagram_crc(magic, packet) != crc || magic != GENERALS_MAGIC_NUMBER {
        return None;
    }
    Some(packet.to_vec())
}

/// `Transport`.
pub struct Transport {
    socket: Option<UdpSocket>,
    /// Outgoing packets, waiting for `do_send`. A slot is free when `None`.
    pub out_buffer: Vec<Option<TransportMessage>>,
    /// Incoming packets, waiting to be taken. A slot is free when `None`.
    pub in_buffer: Vec<Option<TransportMessage>>,
    port: u16,
    incoming_bytes: [u32; MAX_TRANSPORT_STATISTICS_SECONDS],
    unknown_bytes: [u32; MAX_TRANSPORT_STATISTICS_SECONDS],
    outgoing_bytes: [u32; MAX_TRANSPORT_STATISTICS_SECONDS],
    incoming_packets: [u32; MAX_TRANSPORT_STATISTICS_SECONDS],
    unknown_packets: [u32; MAX_TRANSPORT_STATISTICS_SECONDS],
    outgoing_packets: [u32; MAX_TRANSPORT_STATISTICS_SECONDS],
    statistics_slot: usize,
    last_second: u32,
}

impl Default for Transport {
    fn default() -> Self {
        Transport::new()
    }
}

impl Transport {
    pub fn new() -> Transport {
        Transport {
            socket: None,
            out_buffer: vec![None; MAX_MESSAGES],
            in_buffer: vec![None; MAX_MESSAGES],
            port: 0,
            incoming_bytes: [0; MAX_TRANSPORT_STATISTICS_SECONDS],
            unknown_bytes: [0; MAX_TRANSPORT_STATISTICS_SECONDS],
            outgoing_bytes: [0; MAX_TRANSPORT_STATISTICS_SECONDS],
            incoming_packets: [0; MAX_TRANSPORT_STATISTICS_SECONDS],
            unknown_packets: [0; MAX_TRANSPORT_STATISTICS_SECONDS],
            outgoing_packets: [0; MAX_TRANSPORT_STATISTICS_SECONDS],
            statistics_slot: 0,
            last_second: 0,
        }
    }

    /// `init(ip, port)`: binds a non-blocking UDP socket, trying for up to a second. `ip` is the
    /// host-order IPv4 address, 0 for any. Port 0 lets the system choose, which tests use.
    pub fn init(&mut self, ip: u32, port: u16, now_ms: u32) -> std::io::Result<()> {
        let addr = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::from(ip), port));
        let start = Instant::now();
        let socket = loop {
            match UdpSocket::bind(addr) {
                Ok(s) => break s,
                Err(e) if start.elapsed() >= Duration::from_secs(1) => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        };
        socket.set_nonblocking(true)?;
        self.port = socket.local_addr().map(|a| a.port()).unwrap_or(port);
        self.socket = Some(socket);
        self.out_buffer.iter_mut().for_each(|s| *s = None);
        self.in_buffer.iter_mut().for_each(|s| *s = None);
        self.incoming_bytes = [0; MAX_TRANSPORT_STATISTICS_SECONDS];
        self.outgoing_bytes = [0; MAX_TRANSPORT_STATISTICS_SECONDS];
        self.unknown_bytes = [0; MAX_TRANSPORT_STATISTICS_SECONDS];
        self.incoming_packets = [0; MAX_TRANSPORT_STATISTICS_SECONDS];
        self.outgoing_packets = [0; MAX_TRANSPORT_STATISTICS_SECONDS];
        self.unknown_packets = [0; MAX_TRANSPORT_STATISTICS_SECONDS];
        self.statistics_slot = 0;
        self.last_second = now_ms;
        Ok(())
    }

    /// `reset`: closes the socket.
    pub fn reset(&mut self) {
        self.socket = None;
    }

    pub fn is_open(&self) -> bool {
        self.socket.is_some()
    }

    /// The port the socket is bound to.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// `update`: receive, then send. False if either hit an error.
    pub fn update(&mut self, now_ms: u32) -> bool {
        let received = self.do_recv();
        let sent = self.do_send(now_ms);
        received && sent
    }

    /// `doSend`: writes every queued packet. A packet that cannot be written stays queued.
    pub fn do_send(&mut self, now_ms: u32) -> bool {
        let Some(socket) = &self.socket else {
            return false;
        };
        let mut retval = true;
        if self.last_second.wrapping_add(1000) < now_ms {
            self.last_second = now_ms;
            self.statistics_slot = (self.statistics_slot + 1) % MAX_TRANSPORT_STATISTICS_SECONDS;
            let s = self.statistics_slot;
            self.outgoing_packets[s] = 0;
            self.outgoing_bytes[s] = 0;
            self.incoming_packets[s] = 0;
            self.incoming_bytes[s] = 0;
            self.unknown_packets[s] = 0;
            self.unknown_bytes[s] = 0;
        }
        for slot in self.out_buffer.iter_mut() {
            let Some(msg) = slot else {
                continue;
            };
            let wire = encode_datagram(&msg.data);
            // `UDP::Write` reports an unaddressable destination without sending, and the
            // reference counts that as sent.
            let sent = if msg.addr == 0 || msg.port == 0 {
                true
            } else {
                socket
                    .send_to(&wire, SocketAddrV4::new(Ipv4Addr::from(msg.addr), msg.port))
                    .is_ok_and(|n| n > 0)
            };
            if sent {
                self.outgoing_packets[self.statistics_slot] += 1;
                self.outgoing_bytes[self.statistics_slot] += wire.len() as u32;
                *slot = None;
            } else {
                retval = false;
            }
        }
        retval
    }

    /// `doRecv`: reads every datagram waiting. Datagrams that are not ours are counted and
    /// dropped; so are those that find no free slot.
    pub fn do_recv(&mut self) -> bool {
        let Some(socket) = &self.socket else {
            return false;
        };
        let mut retval = true;
        let mut buf = [0u8; MAX_NETWORK_MESSAGE_LEN];
        let mut buffer_index = 0usize;
        loop {
            let (len, from) = match socket.recv_from(&mut buf) {
                Ok(r) => r,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                // A datagram bounced from an earlier send; not an error of this socket.
                Err(e) if e.kind() == ErrorKind::ConnectionReset => continue,
                Err(_) => {
                    retval = false;
                    break;
                }
            };
            if len == 0 {
                break;
            }
            let Some(packet) = decode_datagram(&buf[..len]) else {
                self.unknown_packets[self.statistics_slot] += 1;
                self.unknown_bytes[self.statistics_slot] += len as u32;
                continue;
            };
            self.incoming_packets[self.statistics_slot] += 1;
            self.incoming_bytes[self.statistics_slot] += len as u32;
            let (addr, port) = match from {
                SocketAddr::V4(a) => (u32::from(*a.ip()), a.port()),
                SocketAddr::V6(_) => (0, 0),
            };
            while buffer_index < self.in_buffer.len() && self.in_buffer[buffer_index].is_some() {
                buffer_index += 1;
            }
            if buffer_index < self.in_buffer.len() {
                self.in_buffer[buffer_index] = Some(TransportMessage {
                    data: packet,
                    addr,
                    port,
                });
                buffer_index += 1;
            }
        }
        retval
    }

    /// `queueSend`: queues a packet. False if it is empty or too big, or the queue is full.
    pub fn queue_send(&mut self, addr: u32, port: u16, buf: &[u8]) -> bool {
        if buf.is_empty() || buf.len() > MAX_PACKET_SIZE {
            return false;
        }
        for slot in self.out_buffer.iter_mut() {
            if slot.is_none() {
                *slot = Some(TransportMessage {
                    data: buf.to_vec(),
                    addr,
                    port,
                });
                return true;
            }
        }
        false
    }

    /// Takes the first waiting incoming packet, as the connection manager does by reading
    /// `m_inBuffer` and clearing the length.
    pub fn take_incoming(&mut self) -> Option<TransportMessage> {
        self.in_buffer.iter_mut().find_map(|s| s.take())
    }

    /// `allowBroadcasts`.
    pub fn allow_broadcasts(&mut self, val: bool) -> bool {
        match &self.socket {
            Some(s) => s.set_broadcast(val).is_ok(),
            None => false,
        }
    }

    fn per_second(values: &[u32; MAX_TRANSPORT_STATISTICS_SECONDS], slot: usize) -> f32 {
        let mut val = 0.0f32;
        for (i, v) in values.iter().enumerate() {
            if i != slot {
                val += *v as f32;
            }
        }
        val / (MAX_TRANSPORT_STATISTICS_SECONDS - 1) as f32
    }

    pub fn incoming_bytes_per_second(&self) -> f32 {
        Self::per_second(&self.incoming_bytes, self.statistics_slot)
    }

    pub fn incoming_packets_per_second(&self) -> f32 {
        Self::per_second(&self.incoming_packets, self.statistics_slot)
    }

    pub fn outgoing_bytes_per_second(&self) -> f32 {
        Self::per_second(&self.outgoing_bytes, self.statistics_slot)
    }

    pub fn outgoing_packets_per_second(&self) -> f32 {
        Self::per_second(&self.outgoing_packets, self.statistics_slot)
    }

    pub fn unknown_bytes_per_second(&self) -> f32 {
        Self::per_second(&self.unknown_bytes, self.statistics_slot)
    }

    pub fn unknown_packets_per_second(&self) -> f32 {
        Self::per_second(&self.unknown_packets, self.statistics_slot)
    }
}
