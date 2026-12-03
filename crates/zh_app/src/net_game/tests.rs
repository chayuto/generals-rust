//! The lockstep gate with a stand-in game over real UDP sockets on `127.0.0.1`: no frame runs
//! without every player's commands, and both peers run the same commands on the same frames.

use super::*;
use crate::lan_net::{logical_ip, test_base_port, LoopbackTransport};
use zh_net::lan::game_info::NETWORK_BASE_PORT_NUMBER;
use zh_net::{NetConfig, User};

/// A game that hashes what it is given.
#[derive(Default)]
struct Fake {
    frame: u32,
    state: u64,
    tamper_at: Option<u32>,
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
        if self.tamper_at == Some(self.frame) {
            self.state ^= 0xdead_beef;
        }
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

/// Peer `slot` of test game `pair` (each test has its own sockets).
fn peer(slot: usize, pair: u8, tamper_at: Option<u32>) -> NetLogic<Fake> {
    let base = test_base_port();
    let at = |s: usize| pair * 2 + s as u8;
    let users: Vec<Option<User>> = (0..2)
        .map(|i| {
            Some(User::new(
                &format!("p{i}"),
                logical_ip(at(i)),
                NETWORK_BASE_PORT_NUMBER,
            ))
        })
        .collect();
    let t = LoopbackTransport::open(at(slot), base, NETWORK_BASE_PORT_NUMBER).unwrap();
    let net = open_network(
        NetConfig::default(),
        Box::new(t),
        logical_ip(at(slot)),
        &users,
        slot,
    )
    .expect("the user list is accepted");
    NetLogic::new(
        Fake {
            tamper_at,
            ..Fake::default()
        },
        net,
        slot as i32,
        10,
    )
}

fn order(player: i32, n: i32) -> ReplayCommand {
    command(
        GameMessageType::MsgDoMoveto,
        player,
        vec![ReplayArg::integer(n)],
    )
}

#[test]
fn no_frame_advances_without_every_players_commands() {
    let mut a = peer(0, 0, None);
    // The other peer exists but never runs: its commands for the frames after the run-ahead
    // never come.
    let _silent = peer(1, 0, None);
    let mut now = 0u32;
    for _ in 0..400 {
        now += 34;
        a.drive(now, 30.0, &mut Vec::new(), false).unwrap();
    }
    let stuck = a.frame();
    assert!(
        stuck < a.gate.network().run_ahead() as u32 + 2,
        "ran {stuck} frames alone"
    );
    assert!(
        a.gate.held > 100,
        "the logic was held {} times",
        a.gate.held
    );
    // The same for 400 more updates: still stuck.
    for _ in 0..400 {
        now += 34;
        a.drive(now, 30.0, &mut Vec::new(), false).unwrap();
    }
    assert_eq!(a.frame(), stuck);
}

#[test]
fn two_peers_run_the_same_commands_on_the_same_frames_and_agree_on_the_crc() {
    let mut a = peer(0, 1, None);
    let mut b = peer(1, 1, None);
    let mut now = 0u32;
    let (mut oa, mut ob) = (Vec::new(), Vec::new());
    let mut n = 0;
    for i in 0..1200 {
        now += 34;
        if i % 20 == 5 {
            oa.push(order(0, n));
            n += 1;
        }
        if i % 30 == 7 {
            ob.push(order(1, 1000 + n));
            n += 1;
        }
        a.drive(now, 30.0, &mut oa, false).unwrap();
        b.drive(now, 30.0, &mut ob, false).unwrap();
        if a.frame() >= 300 && b.frame() >= 300 {
            break;
        }
    }
    assert!(
        a.frame() >= 300 && b.frame() >= 300,
        "{} {}",
        a.frame(),
        b.frame()
    );
    // Commands that ran, by frame: the common prefix is identical.
    let common = a.frame().min(b.frame());
    let upto = |l: &NetLogic<Fake>| -> Vec<(u32, i32, i32)> {
        l.gate
            .executed
            .iter()
            .filter(|(f, _)| *f < common)
            .map(|(f, c)| (*f, c.msg_type, c.player_index))
            .collect()
    };
    assert_eq!(upto(&a), upto(&b));
    assert!(upto(&a).iter().any(|c| c.2 == 0) && upto(&a).iter().any(|c| c.2 == 1));
    // The CRCs taken at each checkpoint are the same.
    let crcs = |l: &NetLogic<Fake>| -> Vec<(u32, u32)> {
        l.gate
            .crcs
            .iter()
            .copied()
            .filter(|(f, _)| *f < common)
            .collect()
    };
    assert_eq!(crcs(&a), crcs(&b));
    assert!(crcs(&a).len() >= 20);
    // Every check of all players' CRCs matched.
    assert!(a.gate.crc_checks.len() >= 10);
    assert!(a
        .gate
        .crc_checks
        .iter()
        .all(|r| r.result == CrcCheck::Match));
    assert!(b
        .gate
        .crc_checks
        .iter()
        .all(|r| r.result == CrcCheck::Match));
    assert!(!a.gate.saw_crc_mismatch() && !b.gate.saw_crc_mismatch());
}

#[test]
fn a_world_that_differs_is_reported_as_a_message() {
    let mut a = peer(0, 2, None);
    let mut b = peer(1, 2, Some(50));
    let mut now = 0u32;
    let mut notices = Vec::new();
    for _ in 0..1500 {
        now += 34;
        a.drive(now, 30.0, &mut Vec::new(), false).unwrap();
        b.drive(now, 30.0, &mut Vec::new(), false).unwrap();
        notices.extend(a.gate.take_notices());
        if a.frame() > 200 && !notices.is_empty() {
            break;
        }
    }
    assert!(a.gate.saw_crc_mismatch(), "no mismatch found");
    assert!(notices.iter().any(|n| n.starts_with("GUI:CRCMismatch")));
    assert!(a.gate.mismatch_frame().unwrap() >= 50);
}
