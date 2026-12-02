//! A deterministic virtual network and a stand-in game loop for the lockstep tests.
//!
//! The network moves the packets of 2 to 6 peers through memory. Each packet is wrapped in the
//! real datagram format (`encode_datagram`), then lost, duplicated, delayed and so reordered by a
//! seeded generator. Nothing reads a clock: the simulator advances `now_ms` itself.
//!
//! The stand-in game keeps one hash as its state. Each frame it runs the commands the network
//! hands over, and every `crc_interval` frames it issues a CRC command of its state, as
//! `GameLogic::update` does with `MSG_LOGIC_CRC`.

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use zh_common::io::recorder::ReplayArg;
use zh_net::command_msg::NetGameCommand;
use zh_net::crc_check::{CrcCheck, CrcValidator};
use zh_net::defs::{NetLocalStatus, MAX_PACKET_SIZE};
use zh_net::transport::{decode_datagram, encode_datagram, TransportMessage};
use zh_net::{
    CommandIdGenerator, ConnectionManager, FrameCommand, NetConfig, NetTransport, Network, User,
};

pub const LOCALHOST: u32 = 0x7f00_0001;
pub const BASE_PORT: u16 = 8088;

/// The `GameMessage::Type` of the stand-in CRC message and of the stand-in game command.
pub const MSG_CRC: i32 = 9000;
pub const MSG_ACT: i32 = 1234;

/// xorshift64*: the simulator's only source of chance.
#[derive(Clone)]
pub struct Rng(pub u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
    pub fn permille(&mut self, p: u32) -> bool {
        (self.below(1000) as u32) < p
    }
}

/// What the network does to a packet.
#[derive(Clone, Copy, Debug)]
pub struct Faults {
    pub loss_permille: u32,
    pub dup_permille: u32,
    /// The least delay, in milliseconds.
    pub base_delay_ms: i64,
    /// A random extra delay between 0 and this; packets overtake each other because of it.
    pub jitter_ms: i64,
}

impl Faults {
    pub const NONE: Faults = Faults {
        loss_permille: 0,
        dup_permille: 0,
        base_delay_ms: 1,
        jitter_ms: 0,
    };
    pub const ROUGH: Faults = Faults {
        loss_permille: 15,
        dup_permille: 30,
        base_delay_ms: 15,
        jitter_ms: 40,
    };
}

struct Flight {
    at: i64,
    seq: u64,
    dest: usize,
    msg: TransportMessage,
}

#[derive(Default, Debug, Clone, Copy)]
pub struct NetStats {
    pub sent: u64,
    pub lost: u64,
    pub duplicated: u64,
    pub delivered: u64,
}

pub struct VirtualNet {
    pub now_ms: i64,
    rng: Rng,
    pub faults: Faults,
    inflight: Vec<Flight>,
    inbox: Vec<Vec<TransportMessage>>,
    /// A peer whose packets, in and out, go nowhere.
    pub dead: [bool; 8],
    pub stats: NetStats,
    seq: u64,
}

impl VirtualNet {
    pub fn new(seed: u64, faults: Faults) -> VirtualNet {
        VirtualNet {
            now_ms: 0,
            rng: Rng::new(seed),
            faults,
            inflight: Vec::new(),
            inbox: (0..8).map(|_| Vec::new()).collect(),
            dead: [false; 8],
            stats: NetStats::default(),
            seq: 0,
        }
    }

    fn send(&mut self, from: usize, msg: TransportMessage) {
        self.stats.sent += 1;
        let dest = (msg.port.wrapping_sub(BASE_PORT)) as usize;
        if dest >= 8 || self.dead[from] || self.dead[dest] {
            self.stats.lost += 1;
            return;
        }
        if self.rng.permille(self.faults.loss_permille) {
            self.stats.lost += 1;
            return;
        }
        let copies = if self.rng.permille(self.faults.dup_permille) {
            self.stats.duplicated += 1;
            2
        } else {
            1
        };
        for _ in 0..copies {
            let jitter = if self.faults.jitter_ms > 0 {
                self.rng.below(self.faults.jitter_ms as u64 + 1) as i64
            } else {
                0
            };
            self.seq += 1;
            self.inflight.push(Flight {
                at: self.now_ms + self.faults.base_delay_ms + jitter,
                seq: self.seq,
                dest,
                msg: msg.clone(),
            });
        }
    }

    /// Moves what is due for `slot` into its inbox, in arrival order.
    fn deliver_due(&mut self, slot: usize) {
        let now = self.now_ms;
        let mut due: Vec<Flight> = Vec::new();
        let mut i = 0;
        while i < self.inflight.len() {
            if self.inflight[i].dest == slot && self.inflight[i].at <= now {
                due.push(self.inflight.remove(i));
            } else {
                i += 1;
            }
        }
        due.sort_by_key(|f| (f.at, f.seq));
        for f in due {
            self.stats.delivered += 1;
            self.inbox[slot].push(f.msg);
        }
    }
}

/// One peer's end of the virtual network, as the connection layer sees a transport.
pub struct VirtualTransport {
    net: Rc<RefCell<VirtualNet>>, // determinism-ok: test network shared between peers, not simulation state
    slot: usize,
    out: Vec<TransportMessage>,
}

impl VirtualTransport {
    pub fn new(net: Rc<RefCell<VirtualNet>>, slot: usize) -> VirtualTransport {
        // determinism-ok: test network shared between peers, not simulation state
        VirtualTransport {
            net,
            slot,
            out: Vec::new(),
        }
    }
}

impl NetTransport for VirtualTransport {
    fn queue_send(&mut self, addr: u32, port: u16, buf: &[u8]) -> bool {
        if buf.is_empty() || buf.len() > MAX_PACKET_SIZE || self.out.len() >= 256 {
            return false;
        }
        self.out.push(TransportMessage {
            data: buf.to_vec(),
            addr,
            port,
        });
        true
    }
    fn do_recv(&mut self) -> bool {
        self.net.borrow_mut().deliver_due(self.slot);
        true
    }
    fn do_send(&mut self, _now_ms: u32) -> bool {
        let mut net = self.net.borrow_mut();
        for m in self.out.drain(..) {
            let wire = encode_datagram(&m.data);
            net.send(
                self.slot,
                TransportMessage {
                    data: wire,
                    addr: m.addr,
                    port: m.port,
                },
            );
        }
        true
    }
    fn take_incoming(&mut self) -> Option<TransportMessage> {
        loop {
            let mut net = self.net.borrow_mut();
            if net.inbox[self.slot].is_empty() {
                return None;
            }
            let m = net.inbox[self.slot].remove(0);
            if let Some(packet) = decode_datagram(&m.data) {
                return Some(TransportMessage {
                    data: packet,
                    addr: m.addr,
                    port: m.port,
                });
            }
        }
    }
}

/// A command a peer handed to the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issued {
    pub peer: u8,
    pub seq: u32,
    pub exec_frame: u32,
}

/// One executed command, reduced to what compares: the player, the type and the arguments.
pub type ExecCmd = (u8, i32, Vec<i32>);

fn hash_mix(state: u64, v: u64) -> u64 {
    let mut x = state ^ v.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 29;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 32;
    x
}

fn arg_int(a: &ReplayArg) -> i32 {
    i32::from_le_bytes([a.bytes[0], a.bytes[1], a.bytes[2], a.bytes[3]])
}

/// A peer: the network layer and the stand-in game on top of it.
pub struct Peer {
    pub slot: usize,
    pub net: Network,
    /// `TheGameLogic->getFrame()`.
    pub frame: u32,
    pub state: u64,
    pub crc_interval: u32,
    pub rng: Rng,
    /// Chance, in permille, that a frame makes a command.
    pub command_permille: u32,
    pub next_seq: u32,
    pending: Vec<NetGameCommand>,
    pub issued: Vec<Issued>,
    /// The CRC commands: the frame they were made on and the frame they run on.
    pub crc_issued: Vec<(u32, u32)>,
    /// What each executed frame ran.
    pub executed: Vec<(u32, Vec<ExecCmd>)>,
    pub crc: CrcValidator,
    pub crc_checks: Vec<(u32, CrcCheck)>,
    pub run_ahead_log: Vec<(u32, i32, i32)>,
    /// The `DestroyPlayer` commands that ran: the frame and the slot.
    pub destroyed: Vec<(u32, u32)>,
    pub tamper_at: Option<u32>,
    pub leave_at: Option<u32>,
    pub quit_at: Option<u32>,
    pub stop_commands_at: Option<u32>,
    /// No CRC command is made on the frames in `from..to`.
    pub crc_pause: Option<(u32, u32)>,
    /// False once the peer quit or left.
    pub running: bool,
    pub stalled_steps: u64,
    pub display_fps: f32,
}

impl Peer {
    fn exec_log_of(&self, frame: u32) -> Option<&Vec<ExecCmd>> {
        self.executed
            .iter()
            .find(|(f, _)| *f == frame)
            .map(|(_, c)| c)
    }

    pub fn executed_frames(&self) -> u32 {
        self.executed.len() as u32
    }

    pub fn log_of(&self, frame: u32) -> Option<&Vec<ExecCmd>> {
        self.exec_log_of(frame)
    }

    /// One pass of the engine loop: `Network::update`, then `GameLogic::update` if a frame is
    /// ready.
    pub fn step(&mut self, now_ms: i64) {
        if !self.running {
            return;
        }
        if let Some(q) = self.quit_at {
            if self.frame >= q {
                self.net.con_mgr_mut().set_clock(zh_net::Tick {
                    now_ms,
                    game_frame: self.frame,
                    display_fps: self.display_fps,
                });
                self.net.con_mgr_mut().quit_game();
                self.running = false;
                return;
            }
        }
        if let Some(l) = self.leave_at {
            if self.frame >= l && self.net.local_status() == NetLocalStatus::InGame {
                self.net
                    .leave_game(self.frame, now_ms * 1_000_000, self.display_fps);
            }
        }
        let new_cmds = std::mem::take(&mut self.pending);
        if self.net.local_status() == NetLocalStatus::InGame && !new_cmds.is_empty() {
            let exec = self.net.execution_frame(self.frame) as u32;
            for c in &new_cmds {
                if c.game_message_type == MSG_CRC {
                    self.crc_issued.push((self.frame, exec));
                }
                if c.game_message_type == MSG_ACT {
                    self.issued.push(Issued {
                        peer: arg_int(&c.args[0]) as u8,
                        seq: arg_int(&c.args[1]) as u32,
                        exec_frame: exec,
                    });
                }
            }
        }
        let up = self
            .net
            .update(self.frame, now_ms * 1_000_000, self.display_fps, new_cmds);
        let status = self.net.local_status();
        if status == NetLocalStatus::Left || status == NetLocalStatus::PostGame {
            if status == NetLocalStatus::PostGame {
                self.running = false;
            }
            return;
        }
        if up.is_stalling {
            self.stalled_steps += 1;
        }
        if up.frame_data_ready {
            self.run_frame(up.commands);
        }
    }

    /// `GameLogic::update` for the frame: run the commands, check the CRCs, move on.
    fn run_frame(&mut self, commands: Vec<FrameCommand>) {
        let mut log: Vec<ExecCmd> = Vec::new();
        let mut crcs: Vec<(i32, u32)> = Vec::new();
        for c in &commands {
            if let FrameCommand::DestroyPlayer { slot } = c {
                // The world changes with it, so a peer that ran it on another frame disagrees.
                self.destroyed.push((self.frame, *slot));
                self.state = hash_mix(
                    self.state,
                    0xDE57_0000 ^ ((*slot as u64) << 32) ^ self.frame as u64,
                );
            }
            if let FrameCommand::Game { player_id, game } = c {
                let args: Vec<i32> = game.args.iter().map(arg_int).collect();
                if game.game_message_type == MSG_CRC {
                    crcs.push((*player_id as i32, args[0] as u32));
                }
                log.push((*player_id, game.game_message_type, args));
            }
        }
        if !crcs.is_empty() {
            let net = &self.net;
            let r = self
                .crc
                .check_frame(self.frame, self.slot as i32, &crcs, &|s| {
                    net.is_player_connected(s)
                });
            self.crc_checks.push((self.frame, r));
        }
        self.state = hash_mix(self.state, self.frame as u64);
        for (p, t, a) in &log {
            let mut h = hash_mix(*p as u64, *t as u64);
            for v in a {
                h = hash_mix(h, *v as u32 as u64);
            }
            // CRC messages do not change the world.
            if *t != MSG_CRC {
                self.state = hash_mix(self.state, h);
            }
        }
        self.executed.push((self.frame, log));
        self.run_ahead_log
            .push((self.frame, self.net.run_ahead(), self.net.frame_rate()));
        self.frame += 1;
        if self.tamper_at == Some(self.frame) {
            self.state ^= 0xdead_beef;
        }
        // The new frame's commands, made now and handed over on the next update.
        if self.frame >= 2 && self.net.local_status() == NetLocalStatus::InGame {
            let may_command = self.stop_commands_at.map_or(true, |s| self.frame < s);
            let may_crc = self
                .crc_pause
                .map_or(true, |(a, b)| self.frame < a || self.frame >= b);
            if may_crc && self.crc_interval > 0 && self.frame % self.crc_interval == 0 {
                self.pending.push(NetGameCommand {
                    game_message_type: MSG_CRC,
                    args: vec![ReplayArg::integer(self.state as u32 as i32)],
                });
            }
            if may_command && self.rng.permille(self.command_permille) {
                let seq = self.next_seq;
                self.next_seq += 1;
                self.pending.push(NetGameCommand {
                    game_message_type: MSG_ACT,
                    args: vec![
                        ReplayArg::integer(self.slot as i32),
                        ReplayArg::integer(seq as i32),
                        ReplayArg::integer(self.rng.below(1000) as i32),
                    ],
                });
            }
        }
    }
}

/// A peer around a network layer that is set up.
pub fn new_peer(
    slot: usize,
    net: Network,
    seed: u64,
    crc_interval: u32,
    command_permille: u32,
) -> Peer {
    Peer {
        slot,
        net,
        frame: 0,
        state: 0x1234_5678, // every peer starts from the same world
        crc_interval,
        rng: Rng::new(seed),
        command_permille,
        next_seq: 0,
        pending: Vec::new(),
        issued: Vec::new(),
        crc_issued: Vec::new(),
        executed: Vec::new(),
        crc: CrcValidator::new(),
        crc_checks: Vec::new(),
        run_ahead_log: Vec::new(),
        destroyed: Vec::new(),
        tamper_at: None,
        leave_at: None,
        quit_at: None,
        stop_commands_at: None,
        crc_pause: None,
        running: true,
        stalled_steps: 0,
        display_fps: 30.0,
    }
}

/// The settings of a simulated game.
#[derive(Clone)]
pub struct SimConfig {
    pub peers: usize,
    pub seed: u64,
    pub faults: Faults,
    pub net: NetConfig,
    pub crc_interval: u32,
    pub command_permille: u32,
}

impl SimConfig {
    pub fn new(peers: usize, seed: u64, faults: Faults) -> SimConfig {
        SimConfig {
            peers,
            seed,
            faults,
            net: NetConfig::default(),
            crc_interval: 4,
            command_permille: 350,
        }
    }
}

/// The virtual network and the peers on it.
pub struct Sim {
    pub net: Rc<RefCell<VirtualNet>>, // determinism-ok: test network shared between peers, not simulation state
    pub peers: Vec<Peer>,
    pub now_ms: i64,
}

impl Sim {
    pub fn new(cfg: &SimConfig) -> Sim {
        let net = Rc::new(RefCell::new(VirtualNet::new(cfg.seed, cfg.faults)));
        let users: Vec<Option<User>> = (0..8)
            .map(|i| {
                if i < cfg.peers {
                    Some(User::new(&format!("p{i}"), LOCALHOST, BASE_PORT + i as u16))
                } else {
                    None
                }
            })
            .collect();
        let mut peers = Vec::new();
        for slot in 0..cfg.peers {
            // Each peer numbers its commands from its own counter.
            let mut cm = ConnectionManager::new(cfg.net.clone(), CommandIdGenerator::new(0));
            cm.attach_transport(Box::new(VirtualTransport::new(net.clone(), slot)));
            cm.set_local_address(LOCALHOST, BASE_PORT + slot as u16);
            assert!(cm.parse_user_list(&users, slot));
            let mut network = Network::new(cfg.net.clone(), cm);
            network.start_game();
            peers.push(new_peer(
                slot,
                network,
                cfg.seed ^ (0xABCD + slot as u64 * 7919),
                cfg.crc_interval,
                cfg.command_permille,
            ));
        }
        Sim {
            net,
            peers,
            now_ms: 1,
        }
    }

    /// One engine tick of `dt_ms` for every peer.
    pub fn step(&mut self, dt_ms: i64) {
        self.now_ms += dt_ms;
        self.net.borrow_mut().now_ms = self.now_ms;
        for p in self.peers.iter_mut() {
            p.step(self.now_ms);
        }
    }

    /// Steps until `done` or `max_ms` of simulated time; returns whether `done` held.
    pub fn run_until(&mut self, max_ms: i64, mut done: impl FnMut(&Sim) -> bool) -> bool {
        let end = self.now_ms + max_ms;
        while self.now_ms < end {
            self.step(4);
            if done(self) {
                return true;
            }
        }
        false
    }

    /// The frames every running peer has reached.
    pub fn min_frame(&self) -> u32 {
        self.peers
            .iter()
            .filter(|p| p.running)
            .map(|p| p.frame)
            .min()
            .unwrap_or(0)
    }

    /// Every command issued, by the frame it runs on.
    pub fn truth(&self) -> BTreeMap<u32, Vec<(u8, u32)>> {
        let mut t: BTreeMap<u32, Vec<(u8, u32)>> = BTreeMap::new();
        for p in &self.peers {
            for i in &p.issued {
                t.entry(i.exec_frame).or_default().push((i.peer, i.seq));
            }
        }
        for v in t.values_mut() {
            v.sort();
        }
        t
    }
}

/// The `(player, seq)` of the stand-in game commands of a frame's log, sorted.
pub fn acts_of(log: &[ExecCmd]) -> Vec<(u8, u32)> {
    let mut v: Vec<(u8, u32)> = log
        .iter()
        .filter(|(_, t, _)| *t == MSG_ACT)
        .map(|(p, _, a)| (*p, a[1] as u32))
        .collect();
    v.sort();
    v
}
