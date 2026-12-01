//! `Connection.cpp` and `User.cpp`: the queue of commands waiting to go to one peer, with the
//! resend timing, the acknowledgement bookkeeping and the round-trip average.
//!
//! The reference reads `timeGetTime()`; every method that needs the time takes it as `now_ms`.
//! The transport is passed to [`Connection::do_send`] rather than held, and the command id
//! counter (a static in the reference) is the caller's [`CommandIdGenerator`].
//!
//! Packet: slice N2 of docs/CLIENT_ARCHITECTURE_PLAN.md. Tests:
//! `crates/zh_net/tests/lockstep_sim.rs`.

use crate::command_list::NetCommandList;
use crate::command_msg::{NetCommandBody, NetCommandMsg, NetCommandRef};
use crate::defs::{NetCommandType, WireFormat};
use crate::net_transport::NetTransport;
use crate::packet::{construct_big_command_list, CommandIdGenerator, NetPacket};

/// `CONNECTION_LATENCY_HISTORY_LENGTH`.
pub const CONNECTION_LATENCY_HISTORY_LENGTH: usize = 200;

/// `MaxQuitFlushTime`: a quitting connection that has not flushed in this long is emptied.
const MAX_QUIT_FLUSH_TIME: i64 = 30000;

/// `User`: who is at the other end of a connection.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct User {
    pub name: String,
    /// IPv4 address, host order.
    pub ip: u32,
    pub port: u16,
}

impl User {
    pub fn new(name: &str, ip: u32, port: u16) -> User {
        User {
            name: name.to_string(),
            ip,
            port,
        }
    }
}

/// `Connection`.
#[derive(Debug, Clone)]
pub struct Connection {
    user: Option<User>,
    net_command_list: NetCommandList,
    /// How long to wait before a command that needs an acknowledgement is sent again.
    retry_time: i64,
    last_time_sent: i64,
    frame_grouping: i64,
    is_quitting: bool,
    quit_time: i64,
    num_retries: i32,
    retry_metrics_time: i64,
    latencies: [f32; CONNECTION_LATENCY_HISTORY_LENGTH],
    average_latency: f32,
}

impl Default for Connection {
    fn default() -> Self {
        Connection::new()
    }
}

impl Connection {
    /// The constructor: retry after two seconds.
    pub fn new() -> Connection {
        Connection {
            user: None,
            net_command_list: NetCommandList::new(),
            retry_time: 2000,
            last_time_sent: 0,
            frame_grouping: 1,
            is_quitting: false,
            quit_time: 0,
            num_retries: 0,
            retry_metrics_time: 0,
            latencies: [0.0; CONNECTION_LATENCY_HISTORY_LENGTH],
            average_latency: 0.0,
        }
    }

    /// `init`.
    pub fn init(&mut self) {
        self.user = None;
        self.net_command_list.reset();
        self.last_time_sent = 0;
        self.frame_grouping = 1;
        self.num_retries = 0;
        self.retry_metrics_time = 0;
        self.latencies = [0.0; CONNECTION_LATENCY_HISTORY_LENGTH];
        self.average_latency = 0.0;
        self.is_quitting = false;
        self.quit_time = 0;
    }

    pub fn reset(&mut self) {
        self.init();
    }

    /// `setUser`: the peer every packet of this connection goes to.
    pub fn set_user(&mut self, user: User) {
        self.user = Some(user);
    }

    pub fn user(&self) -> Option<&User> {
        self.user.as_ref()
    }

    /// `sendNetCommandMsg`: queues the command for this peer. The relay is the mask of the
    /// players the peer should pass it on to, which matters when the peer is the packet router.
    /// A command too big for one packet goes as a list of wrapper commands.
    pub fn send_net_command_msg(
        &mut self,
        msg: &NetCommandMsg,
        relay: u8,
        ids: &mut CommandIdGenerator,
    ) {
        if self.is_quitting {
            return;
        }
        let mut packet = NetPacket::new();
        let tempref = NetCommandRef::new(msg.clone());
        if !packet.add_command(&tempref) {
            let mut big = tempref;
            big.relay = relay;
            if let Some(list) = construct_big_command_list(&big, WireFormat::default(), ids) {
                for r in list.iter() {
                    self.net_command_list.add_message(&r.command, relay);
                }
            }
            return;
        }
        self.net_command_list.add_message(msg, relay);
    }

    /// `clearCommandsExceptFrom`: drops what is queued unless `player_index` made it.
    pub fn clear_commands_except_from(&mut self, player_index: i32) {
        let mut i = 0;
        while i < self.net_command_list.length() {
            let keep = self
                .net_command_list
                .get(i)
                .is_some_and(|r| i32::from(r.command.player_id) == player_index);
            if keep {
                i += 1;
            } else {
                self.net_command_list.remove_message(i);
            }
        }
    }

    /// `isQueueEmpty`.
    pub fn is_queue_empty(&self) -> bool {
        self.net_command_list.is_empty()
    }

    /// `setQuitting`: from now on nothing new is queued, and what is queued is flushed for up to
    /// thirty seconds.
    pub fn set_quitting(&mut self, now_ms: i64) {
        self.is_quitting = true;
        self.quit_time = now_ms;
    }

    pub fn is_quitting(&self) -> bool {
        self.is_quitting
    }

    /// `setFrameGrouping`: the least time between two sends, in milliseconds.
    pub fn set_frame_grouping(&mut self, frame_grouping: i64) {
        self.frame_grouping = frame_grouping;
    }

    /// The commands waiting to go or to be acknowledged.
    pub fn queue(&self) -> &NetCommandList {
        &self.net_command_list
    }

    /// `m_averageLatency`: the mean round trip of the acknowledged commands, milliseconds.
    pub fn average_latency(&self) -> f32 {
        self.average_latency
    }

    /// `m_numRetries`.
    pub fn num_retries(&self) -> i32 {
        self.num_retries
    }

    /// `doSend`: packs the queued commands that are due into packets and queues those on the
    /// transport. A command that needs an acknowledgement stays queued, stamped, and is due again
    /// after the retry time; any other leaves the queue as it is packed. Returns the number of
    /// packets started.
    pub fn do_send(&mut self, transport: &mut dyn NetTransport, now_ms: i64) -> u32 {
        let mut numpackets = 0u32;
        let curtime = now_ms;
        let mut could_queue = true;
        if self.is_quitting && curtime > self.quit_time + MAX_QUIT_FLUSH_TIME {
            self.net_command_list.reset();
            return 0;
        }
        if (curtime - self.last_time_sent) < self.frame_grouping {
            return 0;
        }
        let Some(user) = self.user.clone() else {
            return 0;
        };
        let mut idx = 0usize;
        while idx < self.net_command_list.length() && could_queue {
            let mut packet = NetPacket::new();
            packet.set_address(user.ip, user.port);
            let mut not_done = true;
            while idx < self.net_command_list.length() && not_done {
                let (time_last_sent, requires_ack) = {
                    let r = self.net_command_list.get(idx).expect("index in range");
                    (r.time_last_sent, r.command.command_type().requires_ack())
                };
                let mut removed = false;
                if (curtime - time_last_sent) > self.retry_time || time_last_sent == -1 {
                    let r = self.net_command_list.get(idx).expect("index in range");
                    not_done = packet.add_command(r);
                    if not_done {
                        if requires_ack {
                            if time_last_sent != -1 {
                                self.num_retries += 1;
                            }
                            self.do_retry_metrics(curtime);
                            if let Some(r) = self.net_command_list.get_mut(idx) {
                                r.time_last_sent = curtime;
                            }
                        } else {
                            self.net_command_list.remove_message(idx);
                            removed = true;
                        }
                    }
                }
                // A command that did not fit is passed over; it goes in a later packet.
                if !removed {
                    idx += 1;
                }
            }
            numpackets += 1;
            if packet.num_commands() > 0 {
                could_queue = transport.queue_send(packet.addr(), packet.port(), packet.data());
                self.last_time_sent = curtime;
            }
        }
        numpackets
    }

    /// `processAck(NetCommandMsg *)`: acts on a stage 1 or a both acknowledgement.
    pub fn process_ack_msg(&mut self, msg: &NetCommandMsg, now_ms: i64) -> Option<NetCommandRef> {
        match &msg.body {
            NetCommandBody::AckStage1(a) | NetCommandBody::AckBoth(a) => {
                self.process_ack(a.command_id, a.original_player_id, now_ms)
            }
            _ => None,
        }
    }

    /// `processAck(commandID, originalPlayerID)`: the peer has the command; it leaves the queue,
    /// and its round trip enters the average. Returns the command.
    pub fn process_ack(
        &mut self,
        command_id: u16,
        original_player_id: u8,
        now_ms: i64,
    ) -> Option<NetCommandRef> {
        let idx = self.net_command_list.iter().position(|r| {
            r.command.id == command_id && r.command.player_id == original_player_id
        })?;
        let time_last_sent = self.net_command_list.get(idx)?.time_last_sent;
        let index = command_id as usize % CONNECTION_LATENCY_HISTORY_LENGTH;
        let n = CONNECTION_LATENCY_HISTORY_LENGTH as f32;
        self.average_latency -= self.latencies[index] / n;
        let lat = (now_ms - time_last_sent) as f32;
        self.average_latency += lat / n;
        self.latencies[index] = lat;
        self.net_command_list.remove_message(idx)
    }

    /// `doRetryMetrics`: the retry count restarts every ten seconds.
    fn do_retry_metrics(&mut self, cur_time: i64) {
        if (cur_time - self.retry_metrics_time) > 10000 {
            self.retry_metrics_time = cur_time;
            self.num_retries = 0;
        }
    }
}

/// Whether a command type is one of the three acknowledgements.
pub fn is_ack_type(t: NetCommandType) -> bool {
    matches!(
        t,
        NetCommandType::AckStage1 | NetCommandType::AckStage2 | NetCommandType::AckBoth
    )
}
