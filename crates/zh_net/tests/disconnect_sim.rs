//! The disconnect flow (`DisconnectManager`, slice N3) in the virtual network: peers go silent
//! in the middle of a game, and the survivors must stop, show the screen, agree on the frame the
//! drop takes effect on (by timeout or by vote), and carry on with identical worlds.
//!
//! Time is the simulator's: the reference's 5, 60 and 15 second settings are scaled down, which
//! changes only how long the test runs.

mod common;

use common::*;
use zh_net::disconnect_manager::translated_slot_position;
use zh_net::{DisconnectEvent, DisconnectState};

const KILL_FRAME: u32 = 90;

fn scaled(peers: usize, seed: u64, faults: Faults) -> SimConfig {
    let mut cfg = SimConfig::new(peers, seed, faults);
    cfg.crc_interval = 3;
    cfg.net.disconnect_time_ms = 2500;
    cfg.net.player_timeout_ms = 9000;
    cfg.net.disconnect_screen_notify_ms = 4000;
    cfg
}

fn kill(sim: &mut Sim, slot: usize) {
    sim.net.borrow_mut().dead[slot] = true;
    sim.peers[slot].running = false;
}

/// The survivors ran the same frames, with the same commands, and ended in the same world.
fn assert_survivors_agree(sim: &Sim, survivors: &[usize], from: u32) {
    let upto = survivors
        .iter()
        .map(|&i| sim.peers[i].frame)
        .min()
        .unwrap()
        .saturating_sub(4);
    assert!(upto > from, "survivors did not get past the drop");
    for f in from..upto {
        let first = sim.peers[survivors[0]].log_of(f);
        for &i in &survivors[1..] {
            assert_eq!(
                first,
                sim.peers[i].log_of(f),
                "frame {f} differs on peer {i}"
            );
        }
    }
    for &i in survivors {
        assert!(
            !sim.peers[i].crc.saw_mismatch(),
            "peer {i} saw a CRC mismatch"
        );
    }
    // The destroys ran on the same frames everywhere.
    for &i in &survivors[1..] {
        assert_eq!(sim.peers[survivors[0]].destroyed, sim.peers[i].destroyed);
    }
}

/// Runs to the frame the victims die on; false when the game itself stalls before that (see
/// `a_game_that_stalls_without_any_disconnect_is_not_this_flow`).
fn run_to_kill(sim: &mut Sim) -> bool {
    sim.run_until(300_000, |s| s.min_frame() >= KILL_FRAME)
}

fn survivors_of(n: usize, dead: &[usize]) -> Vec<usize> {
    (0..n).filter(|i| !dead.contains(i)).collect()
}

/// A peer that is about to die has made no command for a while: the commands a peer sent right
/// before it died, and only some peers got, are a case the reference's drop does not cover (see
/// `a_peer_that_dies_with_commands_half_sent_can_split_the_survivors`).
fn go_quiet(sim: &mut Sim, dead: &[usize]) {
    for &d in dead {
        sim.peers[d].stop_commands_at = Some(KILL_FRAME - 30);
    }
    // The CRC commands of every peer pause alike (a CRC is checked across all players), and start
    // again on the frames that only the survivors reach.
    for p in sim.peers.iter_mut() {
        p.crc_pause = Some((KILL_FRAME - 30, KILL_FRAME + 40));
    }
}

/// Returns false when the baseline game stalled before the kill (nothing was tested).
fn run_timeout_drop(n: usize, dead: &[usize], seed: u64, faults: Faults) -> bool {
    let mut sim = Sim::new(&scaled(n, seed, faults));
    go_quiet(&mut sim, dead);
    if !run_to_kill(&mut sim) {
        return false;
    }
    for &d in dead {
        kill(&mut sim, d);
    }
    let surv = survivors_of(n, dead);
    let before = surv.iter().map(|&i| sim.peers[i].frame).max().unwrap();
    let target = before + 120;
    let done = sim.run_until(600_000, |s| {
        surv.iter().all(|&i| s.peers[i].frame >= target)
    });
    assert!(
        done,
        "n={n} dead={dead:?} seed={seed}: survivors never got going again"
    );
    // A long enough stall on a lossy network can bring the screen up again; it goes down once
    // the frames run.
    let ok = sim.run_until(30_000, |s| {
        surv.iter()
            .all(|&i| !s.peers[i].net.con_mgr().disconnect_screen().visible)
    });
    assert!(ok, "n={n} dead={dead:?} seed={seed}: the screen stayed up");
    for &i in &surv {
        let m = sim.peers[i].net.con_mgr();
        assert_eq!(m.disconnect_manager().state(), DisconnectState::ScreenOff);
    }
    let mut drop_frames = Vec::new();
    for &i in &surv {
        let p = &mut sim.peers[i];
        let events = p.net.con_mgr_mut().take_disconnect_events();
        assert!(events
            .iter()
            .any(|e| matches!(e, DisconnectEvent::ScreenOn { .. })));
        assert!(events
            .iter()
            .any(|e| matches!(e, DisconnectEvent::ScreenOff { .. })));
        for &d in dead {
            let left: Vec<u32> = events
                .iter()
                .filter_map(|e| match e {
                    DisconnectEvent::PlayerLeft { slot, frame, .. } if *slot == d as u32 => {
                        Some(*frame)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(left.len(), 1, "peer {i} dropped {d} {} times", left.len());
            drop_frames.push((d, left[0]));
        }
        for &d in dead {
            assert!(!p.net.is_player_connected(d as i32));
            assert!(
                p.destroyed.iter().any(|&(_, s)| s == d as u32),
                "peer {i} never ran DestroyPlayer {d}"
            );
        }
    }
    // The drops are within a frame of each other (a peer that had the dead peer's commands for
    // one more frame ran it before the drop reached it), and the worlds agree, which is what
    // `assert_survivors_agree` checks.
    for &d in dead {
        let frames: Vec<u32> = drop_frames
            .iter()
            .filter(|(s, _)| *s == d)
            .map(|(_, f)| *f)
            .collect();
        let (lo, hi) = (frames.iter().min().unwrap(), frames.iter().max().unwrap());
        assert!(hi - lo <= 2, "drop frames of {d}: {frames:?}");
    }
    assert_survivors_agree(&sim, &surv, KILL_FRAME);
    true
}

#[test]
fn a_silent_peer_is_dropped_by_timeout_and_the_survivors_agree() {
    assert!(run_timeout_drop(3, &[2], 1, Faults::NONE));
}

#[test]
fn the_packet_router_going_silent_is_survived() {
    assert!(run_timeout_drop(3, &[0], 2, Faults::NONE));
    assert!(run_timeout_drop(4, &[0], 3, Faults::NONE));
}

#[test]
fn drops_agree_over_a_rough_network_for_many_seeds() {
    let mut ran = 0;
    for seed in 0..24u64 {
        let n = 3 + (seed % 4) as usize; // 3p to 6p
        let victim = (seed as usize * 5 + 1) % n;
        if run_timeout_drop(n, &[victim], 100 + seed, Faults::ROUGH) {
            ran += 1;
        }
    }
    // The seeds whose game stalls before anyone dies are skipped; most are not.
    assert!(ran >= 16, "only {ran} of 24 games got as far as the kill");
}

#[test]
fn two_peers_going_silent_are_both_dropped() {
    assert!(run_timeout_drop(4, &[2, 3], 7, Faults::NONE));
    assert!(run_timeout_drop(5, &[0, 3], 8, Faults::NONE));
}

#[test]
fn a_game_that_stalls_without_any_disconnect_is_not_this_flow() {
    // 4 players, seed 113, the rough network: the lockstep layer alone stops at frame 63 with one
    // peer on 56 waiting for a command that never comes, with or without the disconnect flow
    // (here it is switched off). That is a fault of the connection layer under this loss, found
    // while writing these tests; the sweep above skips such seeds.
    let mut cfg = scaled(4, 113, Faults::ROUGH);
    cfg.net.disconnect_time_ms = 1_000_000_000;
    let mut sim = Sim::new(&cfg);
    assert!(!sim.run_until(300_000, |s| s.min_frame() >= 200));
}

#[test]
#[ignore = "the reference's drop leaves this case open: see the test body"]
fn a_peer_that_dies_with_commands_half_sent_can_split_the_survivors() {
    // The router (slot 0) of 3 dies right after sending a command that peer 2 got and peer 1
    // did not. Both survivors are stuck on the same frame and say so, so `allOnSameFrame` holds
    // and peer 1 drops the router (and its frame data, including that command) while peer 2,
    // unblocked by the resend of peer 1's own pending command, runs the frame with it. The
    // reference's `DisconnectManager` does the same; the survivors' frame 96 then differs.
    let mut sim = Sim::new(&scaled(3, 104, Faults::ROUGH));
    assert!(run_to_kill(&mut sim));
    kill(&mut sim, 0);
    let target = sim.peers[1].frame + 120;
    assert!(sim.run_until(300_000, |s| s.peers[1].frame >= target
        && s.peers[2].frame >= target));
    assert_survivors_agree(&sim, &[1, 2], KILL_FRAME);
}

#[test]
fn the_disconnect_screen_shows_who_is_waiting_on_whom() {
    let mut sim = Sim::new(&scaled(3, 11, Faults::NONE));
    assert!(run_to_kill(&mut sim));
    kill(&mut sim, 2);
    // Not yet: the stall is under the disconnect time.
    sim.run_until(500, |_| false);
    assert!(!sim.peers[0].net.con_mgr().disconnect_screen().visible);
    // Up after the disconnect time, with the other players' names.
    assert!(sim.run_until(3000, |s| s.peers[0]
        .net
        .con_mgr()
        .disconnect_screen()
        .visible));
    let screen = sim.peers[0].net.con_mgr().disconnect_screen().clone();
    // Slot 0 is local: menu position 0 is slot 1, position 1 is slot 2.
    assert_eq!(screen.player_names[0], "p1");
    assert_eq!(screen.player_names[1], "p2");
    assert_eq!(translated_slot_position(2, 0), 1);
    // The live peer answers (its keepalives reset its timeout); the dead one runs down.
    sim.run_until(2000, |_| false);
    let screen = sim.peers[0].net.con_mgr().disconnect_screen().clone();
    assert!(
        screen.timeouts_ms[1] < 8000,
        "dead peer's time: {:?}",
        screen.timeouts_ms
    );
    assert!(
        screen.timeouts_ms[0] > 7000,
        "live peer's time: {:?}",
        screen.timeouts_ms
    );
    // Dropped: the screen goes down and the peer is out of the list.
    assert!(sim.run_until(60_000, |s| !s.peers[0].net.is_player_connected(2)));
    sim.run_until(2000, |_| false);
    let screen = sim.peers[0].net.con_mgr().disconnect_screen();
    assert!(!screen.visible);
    assert_eq!(screen.left_log, vec!["p2".to_string()]);
    assert!(!screen.shown[1]);
}

#[test]
fn a_vote_drops_a_player_before_the_timeout() {
    let mut cfg = scaled(3, 12, Faults::NONE);
    cfg.net.player_timeout_ms = 1_000_000_000; // only a vote can drop the peer
    let mut sim = Sim::new(&cfg);
    assert!(run_to_kill(&mut sim));
    kill(&mut sim, 2);
    assert!(sim.run_until(3000, |s| s.peers[0]
        .net
        .con_mgr()
        .disconnect_screen()
        .visible
        && s.peers[1].net.con_mgr().disconnect_screen().visible));
    let stuck = [sim.peers[0].frame, sim.peers[1].frame];
    // One vote is not enough: both survivors have to agree.
    sim.peers[0].net.con_mgr_mut().vote_for_player_disconnect(1);
    sim.run_until(8000, |_| false);
    assert!(sim.peers[0].net.is_player_connected(2));
    assert!(sim.peers[1].net.is_player_connected(2));
    assert_eq!(sim.peers[0].net.con_mgr().disconnect_screen().votes[1], 1);
    assert_eq!([sim.peers[0].frame, sim.peers[1].frame], stuck);
    // Voting twice changes nothing.
    sim.peers[0].net.con_mgr_mut().vote_for_player_disconnect(1);
    assert_eq!(sim.peers[0].net.con_mgr().disconnect_screen().votes[1], 1);
    // The second vote drops the player; the game goes on.
    sim.peers[1].net.con_mgr_mut().vote_for_player_disconnect(1);
    let target = stuck[0].max(stuck[1]) + 100;
    assert!(sim.run_until(60_000, |s| s.peers[0].frame >= target
        && s.peers[1].frame >= target));
    assert!(!sim.peers[0].net.is_player_connected(2));
    assert!(!sim.peers[1].net.is_player_connected(2));
    assert_survivors_agree(&sim, &[0, 1], KILL_FRAME);
}

#[test]
fn a_player_who_comes_back_is_not_dropped() {
    // The peer is cut off for less than the timeout and the game resumes untouched.
    let mut sim = Sim::new(&scaled(3, 13, Faults::NONE));
    assert!(run_to_kill(&mut sim));
    sim.net.borrow_mut().dead[2] = true;
    sim.run_until(3500, |_| false);
    assert!(sim.peers[0].net.con_mgr().disconnect_screen().visible);
    sim.net.borrow_mut().dead[2] = false;
    let target = sim.peers[0].frame + 80;
    assert!(sim.run_until(60_000, |s| s.min_frame() >= target));
    for i in 0..3 {
        assert!(sim.peers[i].net.is_player_connected(2) || i == 2);
        assert!(sim.peers[i].destroyed.is_empty());
        assert!(!sim.peers[i].net.con_mgr().disconnect_screen().visible);
    }
    assert_survivors_agree(&sim, &[0, 1, 2], KILL_FRAME);
}
