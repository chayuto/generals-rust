//! A LAN game between two instances over the machine's real network interface: the lobby's
//! broadcast to the subnet, the join, the start and the lockstep game all go through the
//! interface's address (see `zh_app::lan_net::LanNet::SameHost`), as they would between two
//! machines, and nothing runs over `127.0.0.1`.
//!
//! The test needs no game data. It skips, with a message, on a machine that has no network
//! interface that is up (a CI container without a network, say).
//!
//! Reference: `LANAPI.cpp`, `LANAPIhandlers.cpp`, `Transport.cpp`, `StdLANInterface.cpp`.

use zh_app::app::Logic;
use zh_app::lan_net::{interfaces, primary_interface, same_host_ip, test_base_port, LanNet};
use zh_app::net_game::{command, open_network, NetInner, NetLogic};
use zh_common::io::recorder::{slot_state, ReplayArg, ReplayCommand, ReplayRules};
use zh_logic::gamelogic::message_stream::GameMessageType;
use zh_logic::gamelogic::session::CrcCadence;
use zh_net::crc_check::CrcCheck;
use zh_net::lan::game_info::{wstr, LanRules, MapMeta};
use zh_net::lan::{LanApi, LanGameStart};
use zh_net::NetConfig;

const MAP: &[u8] = b"maps\\alpine\\alpine.map";

#[derive(Clone)]
struct Rules;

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
            crc: 0xABCD_1234,
            size: 5000,
            num_players: 2,
            is_official: false,
            available: true,
            display_name: wstr("Alpine"),
        })
    }
}

/// A game that hashes what it is given.
#[derive(Default)]
struct Fake {
    frame: u32,
    state: u64,
}

impl Logic for Fake {
    fn frame(&self) -> u32 {
        self.frame
    }
    fn step(&mut self, commands: Vec<ReplayCommand>) -> Result<(), String> {
        let mut h = self.state ^ (self.frame as u64).wrapping_mul(0x9E37_79B9);
        for c in &commands {
            h = h.rotate_left(7) ^ (c.msg_type as u64) ^ ((c.player_index as u64) << 32);
            for a in &c.args {
                h = h.rotate_left(5) ^ a.as_int() as u32 as u64;
            }
        }
        self.state = h;
        self.frame += 1;
        Ok(())
    }
    fn sim(&self) -> Option<&zh_logic::sim::SimContext> {
        None
    }
    fn is_replay(&self) -> bool {
        false
    }
}

impl NetInner for Fake {
    fn step_crc(
        &mut self,
        commands: Vec<ReplayCommand>,
        cadence: CrcCadence,
    ) -> Result<Option<u32>, String> {
        let due = cadence.is_due(self.frame);
        let crc = self.state as u32;
        self.step(commands)?;
        Ok(due.then_some(crc))
    }
    fn player_of_slot(&self, slot: i32) -> Option<i32> {
        Some(slot)
    }
    fn slot_of_player(&self, player: i32) -> i32 {
        player
    }
}

fn lobby_api(net: LanNet) -> LanApi {
    let socket = net.open_lobby().expect("the lobby socket opens");
    let mut api = LanApi::new(socket, Box::new(Rules), net.local_ip());
    api.set_user_host_names(b"player", b"host");
    api.set_subnet_broadcasts(net.subnet_broadcasts(false));
    api.set_discovery_broadcasts(net.subnet_broadcasts(true));
    api.set_own_addresses(net.own_addresses());
    api
}

/// Runs both lobbies for up to `max` rounds of 20 ms until `done`.
fn until(
    apis: &mut [&mut LanApi; 2],
    now: &mut u32,
    max: usize,
    done: impl Fn(&[&mut LanApi; 2]) -> bool,
) -> bool {
    for _ in 0..max {
        *now += 20;
        for a in apis.iter_mut() {
            a.update(*now);
        }
        if done(apis) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    false
}

fn order(player: i32, n: i32) -> ReplayCommand {
    command(
        GameMessageType::MsgDoMoveto,
        player,
        vec![ReplayArg::integer(n)],
    )
}

fn peer(start: &LanGameStart, net: LanNet) -> NetLogic<Fake> {
    let transport = net.open_game().expect("the game socket opens");
    let network = open_network(
        NetConfig::default(),
        transport,
        start.local_ip,
        &start.users,
        start.local_slot,
    )
    .expect("the player list is accepted");
    NetLogic::new(Fake::default(), network, start.local_slot as i32, 10)
}

#[test]
fn two_instances_find_each_other_on_the_interface_play_in_lockstep_and_one_leaves() {
    let Some(nic) = primary_interface() else {
        eprintln!(
            "SKIPPED lan_real_interface: no network interface is up (an IPv4 interface that \
             broadcasts, is running and is not loopback); nothing here can run without one"
        );
        return;
    };
    eprintln!(
        "lan_real_interface: {} {}.{}.{}.{} broadcast {}.{}.{}.{} ({} usable interfaces)",
        nic.name,
        nic.ip >> 24,
        nic.ip >> 16 & 255,
        nic.ip >> 8 & 255,
        nic.ip & 255,
        nic.broadcast >> 24,
        nic.broadcast >> 16 & 255,
        nic.broadcast >> 8 & 255,
        nic.broadcast & 255,
        interfaces().len()
    );
    let base = test_base_port() + 7000;
    let host_net = LanNet::SameHost { index: 0, base };
    let guest_net = LanNet::SameHost { index: 1, base };
    // The instances are two addresses of the machine's subnet, the first the machine's own.
    assert_eq!(host_net.local_ip(), nic.ip);
    assert_eq!(guest_net.local_ip(), same_host_ip(nic.ip, 1));
    assert_ne!(host_net.local_ip(), guest_net.local_ip());
    assert_eq!(host_net.subnet_broadcasts(true), vec![nic.broadcast]);

    let mut host = lobby_api(host_net);
    let mut guest = lobby_api(guest_net);
    let mut now = 0u32;
    host.init();
    guest.init();
    host.request_set_name(&wstr("Hosty"));
    guest.request_set_name(&wstr("Guesty"));

    // Each hears the other's lobby announcement, a broadcast through the interface.
    {
        let mut apis = [&mut host, &mut guest];
        assert!(
            until(&mut apis, &mut now, 300, |a| a[0].lobby_players().len()
                >= 2
                && a[1].lobby_players().len() >= 2),
            "the lobby players: {} and {}",
            apis[0].lobby_players().len(),
            apis[1].lobby_players().len()
        );
    }

    // The host makes a game; the guest asks where the games are, hears of it and joins.
    host.request_game_create(&[], false);
    host.host_set_map(MAP, 0xABCD_1234, 5000);
    guest.request_locations();
    {
        let mut apis = [&mut host, &mut guest];
        assert!(
            until(&mut apis, &mut now, 300, |a| a[1].games().len() == 1),
            "the guest does not hear of the game"
        );
    }
    let name = guest.games()[0].name.clone();
    assert_eq!(
        guest.games()[0].opts.slots[0].ip,
        nic.ip,
        "the host's slot carries the host's own address"
    );
    guest.request_game_join(Some(&name), 0);
    {
        let mut apis = [&mut host, &mut guest];
        assert!(
            until(&mut apis, &mut now, 300, |a| a[1].my_game().is_some()
                && a[0].my_game().is_some_and(
                    |g| g.opts.slots[1].state == slot_state::PLAYER
                )),
            "the guest did not join"
        );
    }
    guest.request_accept();
    {
        let mut apis = [&mut host, &mut guest];
        assert!(
            until(&mut apis, &mut now, 300, |a| a[0]
                .my_game()
                .is_some_and(|g| g.opts.slots[1].accepted)),
            "the host did not hear the guest accept"
        );
    }
    host.request_game_start();
    let (mut hs, mut gs) = (None, None);
    {
        let mut apis = [&mut host, &mut guest];
        for _ in 0..300 {
            now += 20;
            for a in apis.iter_mut() {
                a.update(now);
            }
            hs = hs.or_else(|| apis[0].take_game_start());
            gs = gs.or_else(|| apis[1].take_game_start());
            if hs.is_some() && gs.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    let (hs, gs) = (hs.expect("the host starts"), gs.expect("the guest starts"));
    assert_eq!(hs.seed, gs.seed);
    assert_eq!(hs.users, gs.users, "both read the same player list");
    assert_eq!((hs.local_slot, gs.local_slot), (0, 1));
    assert_eq!(hs.users[0].as_ref().unwrap().ip, nic.ip);
    assert_eq!(hs.users[1].as_ref().unwrap().ip, same_host_ip(nic.ip, 1));
    drop(host);
    drop(guest);

    // The game: a few hundred frames in lockstep over the game sockets.
    let mut a = peer(&hs, host_net);
    let mut b = peer(&gs, guest_net);
    let (mut oa, mut ob) = (Vec::new(), Vec::new());
    let (mut t, mut n) = (0u32, 0);
    for i in 0..4000 {
        t += 34;
        if i % 20 == 5 {
            oa.push(order(0, n));
            n += 1;
        }
        if i % 30 == 7 {
            ob.push(order(1, 1000 + n));
            n += 1;
        }
        a.drive(t, 30.0, &mut oa, false).unwrap();
        b.drive(t, 30.0, &mut ob, false).unwrap();
        std::thread::sleep(std::time::Duration::from_micros(300));
        if a.frame() >= 400 && b.frame() >= 400 {
            break;
        }
    }
    assert!(
        a.frame() >= 400 && b.frame() >= 400,
        "frames {} and {}",
        a.frame(),
        b.frame()
    );
    let common = a.frame().min(b.frame());
    let upto = |l: &NetLogic<Fake>| -> Vec<(u32, i32, i32)> {
        l.gate
            .executed
            .iter()
            .filter(|(f, _)| *f < common)
            .map(|(f, c)| (*f, c.msg_type, c.player_index))
            .collect()
    };
    assert_eq!(upto(&a), upto(&b), "the same commands on the same frames");
    assert!(upto(&a).iter().any(|c| c.2 == 0) && upto(&a).iter().any(|c| c.2 == 1));
    let crcs = |l: &NetLogic<Fake>| -> Vec<(u32, u32)> {
        l.gate
            .crcs
            .iter()
            .copied()
            .filter(|(f, _)| *f < common)
            .collect()
    };
    assert_eq!(crcs(&a), crcs(&b), "the CRCs agree at every checkpoint");
    assert!(crcs(&a).len() >= 30);
    for l in [&a, &b] {
        assert!(l.gate.crc_checks.len() >= 20);
        assert!(l
            .gate
            .crc_checks
            .iter()
            .all(|r| r.result == CrcCheck::Match));
        assert!(!l.gate.saw_crc_mismatch());
    }

    // The guest leaves; the host is told and runs on.
    b.gate.leave(1);
    let before = a.frame();
    for _ in 0..600 {
        t += 34;
        a.drive(t, 30.0, &mut Vec::new(), false).unwrap();
        let _ = b.drive(t, 30.0, &mut Vec::new(), false);
        std::thread::sleep(std::time::Duration::from_micros(300));
        if a.gate.left_slots.contains(&1) && a.frame() > before + 30 {
            break;
        }
    }
    assert!(a.gate.left_slots.contains(&1), "the host was told");
    assert!(a.frame() > before + 30, "the host runs on");
}

/// The real mode on the reference's own ports: the machine hears the broadcast it sends to its
/// subnet (the interface is `SIMPLEX`, so the system hands the copy back), from its own address,
/// which is why `LANAPI::update` drops the packets of the local address. Opens 8086 and 8088; it
/// skips if another game holds them.
#[test]
fn the_real_mode_binds_the_reference_ports_and_hears_its_own_subnet_broadcast() {
    let Some(nic) = primary_interface() else {
        eprintln!("SKIPPED lan_real_interface: no network interface is up");
        return;
    };
    let net = LanNet::Real;
    assert_eq!(net.local_ip(), nic.ip);
    let (mut lobby, game) = match (net.open_lobby(), net.open_game()) {
        (Ok(l), Ok(g)) => (l, g),
        (l, g) => {
            eprintln!(
                "SKIPPED lan_real_interface: ports 8086 and 8088 are in use ({:?}, {:?})",
                l.err(),
                g.err()
            );
            return;
        }
    };
    drop(game);
    let packet = [7u8; 40];
    assert!(lobby.queue_send(nic.broadcast, 8086, &packet));
    let mut heard = None;
    for _ in 0..200 {
        lobby.do_send(0);
        lobby.do_recv();
        if let Some(m) = lobby.take_incoming() {
            heard = Some(m);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let m = heard.expect("the machine hears the broadcast it sent to its subnet");
    assert_eq!(
        (m.addr, m.port, m.data.as_slice()),
        (nic.ip, 8086, &packet[..])
    );
}
