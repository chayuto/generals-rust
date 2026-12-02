//! The LAN lobby over an in-memory network: a host announces, peers find it, join, change
//! their slots, chat, leave and come back, and the host starts the game. Nothing here opens a
//! socket and nothing reads a clock; the simulator hands `LanApi::update` the time.
//!
//! Reference: `Core/GameEngine/Source/GameNetwork/LANAPI*.cpp`. The lockstep session the start
//! hands over to is `Network`, tested on its own in `lockstep_sim.rs` and `session_sim.rs`.

mod common;

use common::{Faults, Rng};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use zh_common::io::recorder::{slot_state, ReplayRules, MAX_SLOTS};
use zh_net::defs::NetLocalStatus;
use zh_net::lan::game_info::{wstr, LocalWho, NETWORK_BASE_PORT_NUMBER};
use zh_net::lan::{
    ChatType, LanApi, LanEvent, LanGameInfo, LanMessage, LanReturn, LanRules, MapMeta, MessageType,
    LAN_MESSAGE_SIZE,
};
use zh_net::transport::{decode_datagram, encode_datagram, TransportMessage};
use zh_net::{NetConfig, NetTransport};

const MAP: &[u8] = b"maps\\alpine\\alpine.map";
const MAP_CRC: u32 = 0xABCD_1234;
const MAP_SIZE: u32 = 5000;

/// The game data the lobby asks of the engine.
#[derive(Clone)]
struct Rules {
    has_map: bool,
    map_players: i32,
}

impl ReplayRules for Rules {
    fn num_colors(&self) -> i32 {
        8
    }
    fn player_template_count(&self) -> i32 {
        6
    }
    fn default_starting_cash(&self) -> u32 {
        10000
    }
    fn real_map_path(&self, portable: &[u8]) -> Option<Vec<u8>> {
        (!portable.is_empty()).then(|| portable.to_vec())
    }
    fn portable_map_path(&self, real: &[u8]) -> Vec<u8> {
        real.to_ascii_lowercase()
    }
}

impl LanRules for Rules {
    fn find_map(&self, map: &[u8]) -> Option<MapMeta> {
        (map == MAP).then(|| MapMeta {
            crc: MAP_CRC,
            size: MAP_SIZE,
            num_players: self.map_players,
            is_official: false,
            available: self.has_map,
            display_name: wstr("Alpine"),
        })
    }
}

// ---- a network that routes by address ----

struct Flight {
    at: i64,
    seq: u64,
    dest: u32,
    msg: TransportMessage,
}

struct IpNet {
    now_ms: i64,
    rng: Rng,
    faults: Faults,
    inflight: Vec<Flight>,
    inbox: BTreeMap<u32, Vec<TransportMessage>>,
    dead: Vec<u32>,
    seq: u64,
    /// Where each peer's packets went, by destination port, to prove nothing leaves the lobby port
    /// or the game port.
    ports_seen: BTreeMap<u16, u64>,
}

impl IpNet {
    fn new(seed: u64, faults: Faults) -> Rc<RefCell<IpNet>> { // determinism-ok: test network shared between peers
        Rc::new(RefCell::new(IpNet {
            now_ms: 0,
            rng: Rng::new(seed),
            faults,
            inflight: Vec::new(),
            inbox: BTreeMap::new(),
            dead: Vec::new(),
            seq: 0,
            ports_seen: BTreeMap::new(),
        }))
    }

    fn send(&mut self, from: u32, msg: TransportMessage) {
        *self.ports_seen.entry(msg.port).or_insert(0) += 1;
        if self.dead.contains(&from) {
            return;
        }
        let members: Vec<u32> = self.inbox.keys().copied().collect();
        let broadcast = msg.addr == 0xFFFF_FFFF || msg.addr & 0xFF == 0xFF;
        let dests: Vec<u32> = if broadcast {
            members.into_iter().filter(|&m| m != from).collect()
        } else if self.inbox.contains_key(&msg.addr) {
            vec![msg.addr]
        } else {
            Vec::new()
        };
        for dest in dests {
            if self.dead.contains(&dest) || self.rng.permille(self.faults.loss_permille) {
                continue;
            }
            let copies = if self.rng.permille(self.faults.dup_permille) {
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
                    // The receiver sees who sent it.
                    msg: TransportMessage {
                        data: msg.data.clone(),
                        addr: from,
                        port: msg.port,
                    },
                });
            }
        }
    }

    fn deliver_due(&mut self, ip: u32) {
        let now = self.now_ms;
        let mut due = Vec::new();
        let mut i = 0;
        while i < self.inflight.len() {
            if self.inflight[i].dest == ip && self.inflight[i].at <= now {
                due.push(self.inflight.remove(i));
            } else {
                i += 1;
            }
        }
        due.sort_by_key(|f| (f.at, f.seq));
        let inbox = self.inbox.entry(ip).or_default();
        for f in due {
            inbox.push(f.msg);
        }
    }
}

struct IpTransport {
    net: Rc<RefCell<IpNet>>, // determinism-ok: test network shared between peers
    ip: u32,
    out: Vec<TransportMessage>,
}

impl IpTransport {
    fn new(net: &Rc<RefCell<IpNet>>, ip: u32) -> IpTransport { // determinism-ok: test network shared between peers
        net.borrow_mut().inbox.entry(ip).or_default();
        IpTransport {
            net: net.clone(),
            ip,
            out: Vec::new(),
        }
    }
}

impl NetTransport for IpTransport {
    fn queue_send(&mut self, addr: u32, port: u16, buf: &[u8]) -> bool {
        if buf.is_empty() || self.out.len() >= 256 {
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
        self.net.borrow_mut().deliver_due(self.ip);
        true
    }
    fn do_send(&mut self, _now_ms: u32) -> bool {
        let mut net = self.net.borrow_mut();
        for m in self.out.drain(..) {
            let wire = encode_datagram(&m.data);
            net.send(
                self.ip,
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
            let inbox = net.inbox.get_mut(&self.ip)?;
            if inbox.is_empty() {
                return None;
            }
            let m = inbox.remove(0);
            if let Some(data) = decode_datagram(&m.data) {
                return Some(TransportMessage {
                    data,
                    addr: m.addr,
                    port: m.port,
                });
            }
        }
    }
}

// ---- a lobby of peers ----

fn ip_of(i: usize) -> u32 {
    0x0A00_0001 + i as u32 // 10.0.0.(i + 1)
}

struct Lobby {
    net: Rc<RefCell<IpNet>>, // determinism-ok: test network shared between peers
    peers: Vec<LanApi>,
    events: Vec<Vec<LanEvent>>,
    now: u32,
}

impl Lobby {
    fn new(names: &[&str], faults: Faults, seed: u64) -> Lobby {
        Lobby::with_maps(names, faults, seed, &[])
    }

    /// `without_map` lists the peers that do not have the map file.
    fn with_maps(names: &[&str], faults: Faults, seed: u64, without_map: &[usize]) -> Lobby {
        let net = IpNet::new(seed, faults);
        let mut peers = Vec::new();
        for (i, n) in names.iter().enumerate() {
            let t = IpTransport::new(&net, ip_of(i));
            let mut api = LanApi::new(
                Box::new(t),
                Box::new(Rules {
                    has_map: !without_map.contains(&i),
                    map_players: 4,
                }),
                ip_of(i),
            );
            api.preferred_map = MAP.to_vec();
            api.preferred_faction = 1 + i as i32;
            api.preferred_color = i as i32;
            api.set_now(1);
            api.request_set_name(&wstr(n));
            peers.push(api);
        }
        Lobby {
            net,
            events: vec![Vec::new(); peers.len()],
            peers,
            now: 1,
        }
    }

    /// Runs `ms` of simulated time; every peer updates every 50 ms.
    fn run(&mut self, ms: u32) {
        let end = self.now + ms;
        while self.now < end {
            self.now += 50;
            self.net.borrow_mut().now_ms = i64::from(self.now);
            for i in 0..self.peers.len() {
                if self.net.borrow().dead.contains(&ip_of(i)) {
                    continue;
                }
                self.peers[i].update(self.now);
            }
            self.collect();
        }
    }

    /// Takes each peer's events and does what the menus do with them: the game options menu
    /// asks for the map status when it opens, and popping it runs the lobby menu's `init`.
    fn collect(&mut self) {
        for (i, p) in self.peers.iter_mut().enumerate() {
            let new = p.take_events();
            for e in &new {
                match e {
                    LanEvent::GameJoin {
                        ret: LanReturn::Ok, ..
                    } => p.request_has_map(),
                    LanEvent::HostLeave => p.init(),
                    LanEvent::PlayerLeave(n) if n == p.my_name() => p.init(),
                    _ => {}
                }
            }
            self.events[i].extend(new);
        }
    }

    /// Sets every peer's clock, then runs `f` on peer `i`.
    fn act(&mut self, i: usize, f: impl FnOnce(&mut LanApi)) {
        self.peers[i].set_now(self.now);
        f(&mut self.peers[i]);
        self.collect();
    }

    fn game_name(&self, i: usize) -> Vec<u32> {
        self.peers[i].my_game().expect("in a game").name.clone()
    }

    fn joined(&self, i: usize) -> bool {
        self.events[i].iter().any(|e| {
            matches!(
                e,
                LanEvent::GameJoin {
                    ret: LanReturn::Ok,
                    ..
                }
            )
        })
    }

    fn last_join_result(&self, i: usize) -> Option<LanReturn> {
        self.events[i].iter().rev().find_map(|e| match e {
            LanEvent::GameJoin { ret, .. } => Some(*ret),
            _ => None,
        })
    }

    /// The host (peer 0) makes a game on the alpine map.
    fn host_creates(&mut self) {
        self.act(0, |a| a.request_game_create(&[], false));
        self.act(0, |a| a.host_set_map(MAP, MAP_CRC, MAP_SIZE));
    }

    /// Peer `i` asks for the games and joins the first it hears of.
    fn joins(&mut self, i: usize) {
        self.act(i, |a| a.request_locations());
        self.run(1500);
        let name = self.peers[i]
            .games()
            .first()
            .expect("heard of a game")
            .name
            .clone();
        self.act(i, |a| a.request_game_join(Some(&name), 0));
        self.run(1500);
    }
}

/// What every peer must agree on: the options string, the seed, the map and the slots.
///
/// The host's own slot is the one thing that may differ: `LANGameInfo::resetAccepted` un-accepts
/// every slot, the host's included, while a peer always reads the host as accepted.
fn view_of(g: &LanGameInfo, rules: &dyn LanRules) -> (Vec<u8>, i32, Vec<u8>) {
    let mut g = g.clone();
    g.opts.slots[0].accepted = true;
    (g.to_options_string(rules), g.opts.seed, g.opts.map.clone())
}

fn humans(g: &LanGameInfo) -> Vec<(usize, String)> {
    g.opts
        .slots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.is_human())
        .map(|(i, s)| (i, zh_net::lan::game_info::wstr_to_string(&s.name)))
        .collect()
}

// ---- the tests ----

#[test]
fn the_lobby_finds_players_and_games() {
    let mut l = Lobby::new(&["Alice", "Bob", "Cara"], Faults::NONE, 1);
    l.run(2000);
    for i in 0..3 {
        // Everybody knows everybody, themselves included.
        assert_eq!(l.peers[i].lobby_players().len(), 3, "peer {i}");
    }
    l.host_creates();
    l.act(1, |a| a.request_locations());
    l.run(1500);
    assert_eq!(l.peers[1].games().len(), 1);
    let g = &l.peers[1].games()[0];
    assert_eq!(g.opts.map, MAP);
    assert_eq!(g.opts.map_crc, MAP_CRC);
    assert_eq!(g.opts.map_size, MAP_SIZE);
    assert_eq!(g.host_ip(), ip_of(0));
    // The host left the lobby when it made the game, and its players list shows it.
    assert!(!l.peers[0].in_lobby());
    assert_eq!(l.peers[2].lobby_players().len(), 2);
}

#[test]
fn a_whole_game_from_announce_to_start() {
    let mut l = Lobby::new(&["Alice", "Bob", "Cara"], Faults::NONE, 2);
    l.run(2000);
    l.host_creates();
    l.joins(1);
    l.joins(2);
    assert!(l.joined(1) && l.joined(2));
    assert_eq!(
        humans(l.peers[0].my_game().unwrap()),
        humans(l.peers[2].my_game().unwrap())
    );
    assert_eq!(
        humans(l.peers[0].my_game().unwrap()),
        vec![(0, "Alice".into()), (1, "Bob".into()), (2, "Cara".into())]
    );

    // Slots change: Bob and Cara ask for colours, factions, a start spot and a team; Bob wants
    // the colour Cara has, and the host keeps it with her.
    l.act(1, |a| a.request_slot_value("Color", 5));
    l.act(1, |a| a.request_slot_value("StartPos", 2));
    l.act(1, |a| a.request_slot_value("Team", 1));
    l.act(2, |a| a.request_slot_value("Color", 5));
    l.act(2, |a| a.request_slot_value("PlayerTemplate", 3));
    l.run(2000);
    let host_game = l.peers[0].my_game().unwrap();
    assert_eq!(host_game.opts.slots[1].color, 5);
    assert_eq!(
        host_game.opts.slots[2].color, 2,
        "colour 5 was taken; Cara keeps her own"
    );
    assert_eq!(host_game.opts.slots[1].start_pos, 2);
    assert_eq!(host_game.opts.slots[1].team_number, 1);
    assert_eq!(host_game.opts.slots[2].player_template, 3);
    // A request out of range changes nothing.
    l.act(1, |a| a.request_slot_value("Color", 99));
    l.run(1000);
    assert_eq!(l.peers[0].my_game().unwrap().opts.slots[1].color, 5);

    // Someone chats.
    l.act(1, |a| a.request_player_chat(&wstr("hello there")));
    l.act(2, |a| a.request_player_chat(&wstr("/me waves")));
    l.run(1000);
    for i in [0usize, 2] {
        assert!(
            l.events[i].iter().any(|e| matches!(e,
            LanEvent::Chat { player, message, kind: ChatType::Normal, .. }
                if *player == wstr("Bob") && *message == wstr("hello there"))),
            "peer {i}"
        );
    }
    assert!(l.events[0].iter().any(|e| matches!(e,
        LanEvent::Chat { player, message, kind: ChatType::Emote, .. }
            if *player == wstr("Cara") && *message == wstr("waves"))));

    // Cara leaves; her slot opens for everyone. She comes back and gets the same one.
    l.act(2, |a| a.request_game_leave());
    l.run(7000);
    assert!(l.events[2]
        .iter()
        .any(|e| matches!(e, LanEvent::PlayerLeave(n) if *n == wstr("Cara"))));
    assert!(l.peers[2].in_lobby());
    for i in [0usize, 1] {
        let g = l.peers[i].my_game().unwrap();
        assert_eq!(g.opts.slots[2].state, slot_state::OPEN, "peer {i}");
    }
    l.act(2, |a| a.request_locations());
    l.run(1500);
    let name = l.game_name(0);
    l.act(2, |a| a.request_game_join(Some(&name), 0));
    l.run(2000);
    assert_eq!(l.last_join_result(2), Some(LanReturn::Ok));
    assert_eq!(humans(l.peers[1].my_game().unwrap()).len(), 3);

    // Everybody accepts; the host sets a start timer and starts.
    l.act(1, |a| a.request_accept());
    l.act(2, |a| a.request_accept());
    l.run(1500);
    assert!(l.peers[0].my_game().unwrap().opts.slots[1].accepted);
    assert!(l.peers[0].my_game().unwrap().opts.slots[2].accepted);
    l.act(0, |a| a.request_game_start_timer(3));
    l.run(5000);
    for i in 1..3 {
        assert!(
            l.events[i]
                .iter()
                .any(|e| matches!(e, LanEvent::GameStartTimer(3))),
            "peer {i}"
        );
    }
    // The timer counted down on the host and, at its end, started the game by itself.
    assert!(l.events[0]
        .iter()
        .any(|e| matches!(e, LanEvent::GameStartTimer(1))));
    l.run(2000);

    let starts: Vec<_> = (0..3)
        .map(|i| l.peers[i].take_game_start().expect("started"))
        .collect();
    let rules = Rules {
        has_map: true,
        map_players: 4,
    };
    let v0 = view_of(&starts[0].game, &rules);
    for (i, s) in starts.iter().enumerate() {
        assert_eq!(view_of(&s.game, &rules), v0, "peer {i} has the same game");
        assert_eq!(s.local_slot, i);
        assert_eq!(s.seed, starts[0].seed);
        assert_eq!(s.users, starts[0].users);
        assert!(s.game.in_progress);
    }
    // Slots 3..7 were open or closed; all are closed now.
    assert!(starts[0].game.opts.slots[3..]
        .iter()
        .all(|s| s.state == slot_state::CLOSED));

    // Everything on the wire went to the lobby port.
    assert_eq!(
        l.net
            .borrow()
            .ports_seen
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        vec![8086]
    );

    // The session starts: the same users, the same seed, and lockstep frames run.
    let game_net = IpNet::new(7, Faults::NONE);
    let mut nets: Vec<_> = starts
        .iter()
        .map(|s| {
            let t = IpTransport::new(&game_net, s.local_ip);
            s.into_network(NetConfig::default(), Box::new(t))
                .expect("network")
        })
        .collect();
    let mut frames = [0u32; 3];
    let mut now_ms = 1i64;
    for _ in 0..4000 {
        now_ms += 4;
        game_net.borrow_mut().now_ms = now_ms;
        for (i, n) in nets.iter_mut().enumerate() {
            let up = n.update(frames[i], now_ms * 1_000_000, 30.0, Vec::new());
            if up.frame_data_ready {
                frames[i] += 1;
            }
        }
        if frames.iter().all(|&f| f >= 40) {
            break;
        }
    }
    assert!(frames.iter().all(|&f| f >= 40), "frames {frames:?}");
    for n in &nets {
        assert_eq!(n.local_status(), NetLocalStatus::InGame);
    }
    assert_eq!(
        game_net
            .borrow()
            .ports_seen
            .keys()
            .copied()
            .collect::<Vec<_>>(),
        vec![NETWORK_BASE_PORT_NUMBER]
    );
}

#[test]
fn a_full_game_refuses_a_join() {
    let mut l = Lobby::new(&["Alice", "Bob", "Cara"], Faults::NONE, 3);
    for p in l.peers.iter_mut() {
        p.set_now(1);
    }
    l.run(1000);
    l.host_creates();
    // A two-player map: Alice's slot and one more.
    l.act(0, |a| {
        a.host_set_slot(2, slot_state::CLOSED);
        a.host_set_slot(3, slot_state::CLOSED);
    });
    l.run(500);
    l.joins(1);
    assert_eq!(l.last_join_result(1), Some(LanReturn::Ok));
    l.act(2, |a| a.request_locations());
    l.run(1500);
    let name = l.peers[2].games()[0].name.clone();
    l.act(2, |a| a.request_game_join(Some(&name), 0));
    l.run(1500);
    assert_eq!(l.last_join_result(2), Some(LanReturn::GameFull));
    assert!(l.peers[2].in_lobby());
    assert_eq!(humans(l.peers[0].my_game().unwrap()).len(), 2);
}

#[test]
fn joins_that_cannot_work_say_why() {
    // A second Bob, a name with a comma, a game that is gone, and a host that never answers.
    let mut l = Lobby::new(&["Alice", "Bob", "Bob", "Dan,x"], Faults::NONE, 4);
    l.run(1000);
    l.host_creates();
    l.joins(1);
    assert_eq!(l.last_join_result(1), Some(LanReturn::Ok));
    for (i, want) in [
        (2usize, LanReturn::DuplicateName),
        (3, LanReturn::DuplicateName),
    ] {
        l.act(i, |a| a.request_locations());
        l.run(1500);
        let name = l.peers[i].games()[0].name.clone();
        l.act(i, |a| a.request_game_join(Some(&name), 0));
        l.run(1500);
        assert_eq!(l.last_join_result(i), Some(want), "peer {i}");
    }
    // Joining nothing is "game gone".
    l.act(2, |a| a.request_game_join(None, 0));
    assert_eq!(l.last_join_result(2), Some(LanReturn::GameGone));
    // A second request while one is pending is "busy".
    let name = l.peers[2].games()[0].name.clone();
    l.act(2, |a| a.request_game_join(Some(&name), 0));
    l.act(2, |a| a.request_game_join(Some(&name), 0));
    assert_eq!(l.last_join_result(2), Some(LanReturn::Busy));
    // The host goes quiet; the pending join times out.
    l.net.borrow_mut().dead.push(ip_of(0));
    l.run(8000);
    assert_eq!(l.last_join_result(2), Some(LanReturn::Timeout));
    assert!(l.peers[2].in_lobby());
}

#[test]
fn a_host_that_goes_quiet_is_given_up_on() {
    let mut l = Lobby::new(&["Alice", "Bob"], Faults::NONE, 5);
    l.run(1000);
    l.host_creates();
    l.joins(1);
    assert!(l.joined(1));
    // The host's machine drops off the network.
    l.net.borrow_mut().dead.push(ip_of(0));
    l.run(200_000);
    assert!(l.peers[1].in_lobby(), "Bob is back in the lobby");
    assert!(l.events[1].iter().any(|e| matches!(e, LanEvent::HostLeave)));
    assert!(l.events[1].iter().any(|e| matches!(e,
        LanEvent::Chat { message, kind: ChatType::System, .. } if *message == wstr("The host is not responding."))));
    assert!(l.peers[1].games().is_empty());
}

#[test]
fn a_player_that_goes_quiet_loses_the_slot() {
    let mut l = Lobby::new(&["Alice", "Bob", "Cara"], Faults::NONE, 6);
    l.run(1000);
    l.host_creates();
    l.joins(1);
    l.joins(2);
    l.net.borrow_mut().dead.push(ip_of(2));
    l.run(100_000);
    let g = l.peers[0].my_game().unwrap();
    assert_eq!(g.opts.slots[2].state, slot_state::OPEN);
    assert_eq!(
        l.peers[1].my_game().unwrap().opts.slots[2].state,
        slot_state::OPEN
    );
    assert!(l.events[0].iter().any(|e| matches!(e,
        LanEvent::Chat { message, kind: ChatType::System, .. } if *message == wstr("Cara has dropped."))));
}

#[test]
fn a_direct_connect_finds_the_host_by_address() {
    let mut l = Lobby::new(&["Alice", "Bob"], Faults::NONE, 8);
    l.run(500);
    l.host_creates();
    l.act(1, |a| a.request_game_join_direct_connect(ip_of(0)));
    l.run(3000);
    assert_eq!(l.last_join_result(1), Some(LanReturn::Ok));
    assert_eq!(humans(l.peers[0].my_game().unwrap()).len(), 2);
    // Nobody at that address: the request times out.
    let mut l = Lobby::new(&["Alice", "Bob"], Faults::NONE, 9);
    l.act(1, |a| a.request_game_join_direct_connect(0x0A00_0063));
    l.run(8000);
    assert_eq!(l.last_join_result(1), Some(LanReturn::Timeout));
}

#[test]
fn the_host_leaving_sends_everyone_back() {
    let mut l = Lobby::new(&["Alice", "Bob"], Faults::NONE, 10);
    l.run(500);
    l.host_creates();
    l.joins(1);
    l.act(0, |a| a.request_game_leave());
    l.run(2000);
    assert!(l.peers[0].in_lobby());
    assert!(l.events[1].iter().any(|e| matches!(e, LanEvent::HostLeave)));
    assert!(l.peers[1].in_lobby());
    assert!(l.peers[1].games().is_empty());
}

#[test]
fn a_rough_network_still_ends_with_one_game() {
    for seed in 0..6u64 {
        let mut l = Lobby::new(&["Alice", "Bob", "Cara"], Faults::ROUGH, 100 + seed);
        l.run(3000);
        l.host_creates();
        for i in [1usize, 2] {
            // A join request or its answer can be lost; ask again until we are in. When only
            // the answer was lost the host still has us, and refuses the name until it has
            // given the slot up for silence, 80 seconds on.
            for _ in 0..60 {
                if l.peers[i].my_game().is_some() {
                    break;
                }
                l.act(i, |a| a.request_locations());
                l.run(2500);
                if let Some(name) = l.peers[i].games().first().map(|g| g.name.clone()) {
                    l.act(i, |a| a.request_game_join(Some(&name), 0));
                    l.run(2500);
                }
            }
            assert!(
                l.peers[i].my_game().is_some(),
                "seed {seed} peer {i} joined"
            );
        }
        l.run(25_000);
        let rules = Rules {
            has_map: true,
            map_players: 4,
        };
        let v0 = view_of(l.peers[0].my_game().unwrap(), &rules);
        for i in [1usize, 2] {
            // The host re-sends its options every ten seconds, so the peers catch up.
            assert_eq!(
                view_of(l.peers[i].my_game().unwrap(), &rules),
                v0,
                "seed {seed} peer {i}"
            );
        }
    }
}

#[test]
fn a_peer_without_the_map_says_so_and_cannot_start() {
    let mut l = Lobby::with_maps(&["Alice", "Bob"], Faults::NONE, 11, &[1]);
    l.run(500);
    l.host_creates();
    // Bob does not have the map file.
    l.joins(1);
    assert!(l.joined(1));
    l.run(3000);
    // The host heard Bob's map status.
    let g = l.peers[0].my_game().unwrap();
    assert!(!g.opts.slots[1].has_map);
    assert!(l.events[1].iter().any(|e| matches!(
        e,
        LanEvent::Chat {
            kind: ChatType::System,
            ..
        }
    )));
    // The host starts; Bob cannot enter without the map and goes back to the lobby.
    l.act(0, |a| a.request_game_start());
    l.run(2000);
    assert!(l.peers[0].take_game_start().is_some());
    assert!(l.peers[1].take_game_start().is_none());
    assert!(l.peers[1].in_lobby());
}

// ---- the options string and the messages, without a network ----

fn random_game(rng: &mut Rng, rules: &Rules) -> LanGameInfo {
    let who = LocalWho {
        ip: 0x0A00_0001,
        name: wstr("Host"),
    };
    let mut g = LanGameInfo::new(rules, rng.below(1 << 30) as i32);
    g.enter_game(rules, rng.below(1 << 30) as i32);
    g.set_map(MAP, &who, rules);
    g.opts.map_crc = rng.below(u32::MAX as u64) as u32;
    g.opts.map_size = rng.below(1 << 24) as u32;
    g.opts.superweapon_restriction = rng.below(40) as u16;
    g.opts.starting_cash = rng.below(100_000) as u32;
    g.opts.old_factions_only = rng.below(2) == 1;
    for i in 0..MAX_SLOTS {
        let state = [
            slot_state::OPEN,
            slot_state::CLOSED,
            slot_state::EASY_AI,
            slot_state::MED_AI,
            slot_state::BRUTAL_AI,
            slot_state::PLAYER,
        ][rng.below(6) as usize];
        let name = wstr(&format!("P{}{}", i, "x".repeat(rng.below(10) as usize)));
        let mut s = zh_net::lan::game_info::new_slot(state, name, 0x0A00_0001 + i as u32);
        s.color = rng.below(9) as i32 - 1;
        s.player_template = rng.below(7) as i32 - 2;
        s.start_pos = rng.below(9) as i32 - 1;
        s.team_number = rng.below(5) as i32 - 1;
        if s.is_human() {
            s.accepted = rng.below(2) == 1;
            s.has_map = rng.below(2) == 1;
            s.port = NETWORK_BASE_PORT_NUMBER;
        }
        g.set_slot(i, s);
    }
    // Slot 0 is the host: always a player.
    let host = zh_net::lan::game_info::new_slot(slot_state::PLAYER, wstr("Host"), 0x0A00_0001);
    g.set_slot(0, host);
    g
}

#[test]
fn the_options_string_writer_is_the_parsers_inverse() {
    let rules = Rules {
        has_map: true,
        map_players: 4,
    };
    let who = LocalWho {
        ip: 0x0A00_0009,
        name: wstr("Other"),
    };
    let mut rng = Rng::new(77);
    for n in 0..400 {
        let g = random_game(&mut rng, &rules);
        let text = g.to_options_string(&rules);
        assert!(
            !text.is_empty() && text.len() <= 400,
            "case {n}: {}",
            text.len()
        );
        let mut copy = LanGameInfo::new(&rules, 0);
        assert!(copy.apply_options(&text, &who, &rules), "case {n}");
        assert_eq!(copy.to_options_string(&rules), text, "case {n}");
        assert_eq!(copy.opts.seed, g.opts.seed);
        assert_eq!(copy.opts.starting_cash, g.opts.starting_cash);
        for i in 0..MAX_SLOTS {
            let (a, b) = (&g.opts.slots[i], &copy.opts.slots[i]);
            assert_eq!(a.state, b.state, "case {n} slot {i}");
            if a.is_human() || a.is_ai() {
                assert_eq!(
                    (a.color, a.player_template, a.start_pos, a.team_number),
                    (b.color, b.player_template, b.start_pos, b.team_number),
                    "case {n} slot {i}"
                );
            }
        }
    }
}

#[test]
fn long_player_names_are_cut_to_fit_a_lan_message() {
    let rules = Rules {
        has_map: true,
        map_players: 8,
    };
    let mut rng = Rng::new(5);
    let mut g = random_game(&mut rng, &rules);
    for i in 0..MAX_SLOTS {
        let mut s = zh_net::lan::game_info::new_slot(
            slot_state::PLAYER,
            wstr(&"n".repeat(40 + i)),
            0x0A00_0001 + i as u32,
        );
        s.color = i as i32;
        g.set_slot(i, s);
    }
    let uncut = g.opts.to_ascii(&rules);
    assert!(uncut.len() > 400);
    let cut = g.to_options_string(&rules);
    assert!(!cut.is_empty() && cut.len() <= 400, "{}", cut.len());
    // The cut string still parses, and each name is a prefix of the long one.
    let who = LocalWho::default();
    let mut copy = LanGameInfo::new(&rules, 0);
    assert!(copy.apply_options(&cut, &who, &rules));
    for i in 0..MAX_SLOTS {
        assert!(!copy.opts.slots[i].name.is_empty());
        assert!(g.opts.slots[i].name.starts_with(&copy.opts.slots[i].name));
    }
    // A table whose fixed part alone does not fit is refused with an empty string.
    let mut g2 = g.clone();
    for s in g2.opts.slots.iter_mut() {
        s.name = wstr(&"é".repeat(30));
    }
    g2.opts.map = format!("maps\\{}\\x.map", "d".repeat(500)).into_bytes();
    assert!(g2.to_options_string(&rules).is_empty());
}

#[test]
fn lan_messages_round_trip_and_have_the_reference_size() {
    assert_eq!(LAN_MESSAGE_SIZE, 471);
    let mut rng = Rng::new(3);
    for _ in 0..200 {
        let mut m = LanMessage::new(MessageType::GameAnnounce);
        m.set_player_name(&wstr("Somebody"));
        let opts: Vec<u8> = (0..rng.below(400))
            .map(|_| b'a' + rng.below(26) as u8)
            .collect();
        m.set_game_info(
            &wstr("0A000001deadbeef"),
            rng.below(2) == 1,
            &opts,
            rng.below(2) == 1,
        );
        let bytes = m.to_bytes();
        assert_eq!(bytes.len(), LAN_MESSAGE_SIZE);
        let back = LanMessage::from_bytes(&bytes).unwrap();
        assert_eq!(back, m);
        assert_eq!(back.game_info_options(), opts);
        assert_eq!(back.player_name(), wstr("Somebody"));
    }
    // A packet shorter than the struct reads as if padded with zeros; one without a header is dropped.
    let mut m = LanMessage::new(MessageType::Chat);
    m.set_chat(&wstr("g"), ChatType::Emote, &wstr("hi"));
    let short = &m.to_bytes()[..100];
    let back = LanMessage::from_bytes(short).unwrap();
    assert_eq!(back.chat_text(), wstr("hi"));
    assert!(LanMessage::from_bytes(&[0u8; 20]).is_none());
}
