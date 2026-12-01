//! The seam between the connection layer and the transport.
//!
//! `Connection` and `ConnectionManager` call four things on the reference's `Transport`:
//! `queueSend`, `doRecv`, `doSend` and a read of `m_inBuffer`. [`NetTransport`] is those four.
//! The real [`Transport`] is one implementation; the tests drive the connection layer through a
//! simulated network that is another.

use crate::transport::{Transport, TransportMessage};

pub trait NetTransport {
    /// `queueSend`.
    fn queue_send(&mut self, addr: u32, port: u16, buf: &[u8]) -> bool;
    /// `doRecv`.
    fn do_recv(&mut self) -> bool;
    /// `doSend`.
    fn do_send(&mut self, now_ms: u32) -> bool;
    /// The next waiting incoming packet, as the connection manager walks `m_inBuffer`.
    fn take_incoming(&mut self) -> Option<TransportMessage>;
}

impl NetTransport for Transport {
    fn queue_send(&mut self, addr: u32, port: u16, buf: &[u8]) -> bool {
        Transport::queue_send(self, addr, port, buf)
    }
    fn do_recv(&mut self) -> bool {
        Transport::do_recv(self)
    }
    fn do_send(&mut self, now_ms: u32) -> bool {
        Transport::do_send(self, now_ms)
    }
    fn take_incoming(&mut self) -> Option<TransportMessage> {
        Transport::take_incoming(self)
    }
}
