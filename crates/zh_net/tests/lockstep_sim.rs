//! Slice N2 (docs/CLIENT_ARCHITECTURE_PLAN.md): the lockstep layer, `FrameData`,
//! `FrameDataManager`, `FrameMetrics`, `Connection`, `ConnectionManager` and the `Network`
//! driver, run by a deterministic virtual network of 2 to 6 peers with seeded loss, jitter,
//! duplication and reordering, and over real UDP on 127.0.0.1.
//!
//! The checks, in the plan's terms:
//! - every peer executes the same commands on the same frames, and those are exactly the
//!   commands the players made;
//! - a frame does not run until every peer's commands for it are in;
//! - the run-ahead adapts to the latency, and every peer applies it on the same frame;
//! - a tampered CRC is found, by every peer, on the frame the CRC command runs;
//! - a peer that leaves, quits or goes silent is handled as the reference does.

mod common;

use common::*;
use std::cell::RefCell;
use std::rc::Rc;
use zh_common::io::recorder::ReplayArg;
use zh_net::command_msg::{NetCommandBody, NetCommandMsg, NetGameCommand};
use zh_net::connection::Connection;
use zh_net::crc_check::CrcCheck;
use zh_net::defs::{NetLocalStatus, PlayerLeaveCode};
use zh_net::frame_data::{FrameData, FrameDataManager, FrameDataReturnType};
use zh_net::frame_metrics::FrameMetrics;
use zh_net::transport::TransportMessage;
use zh_net::{CommandIdGenerator, NetConfig, NetTransport, Tick, User};

// ---- the simulated game -------------------------------------------------------------------

/// Runs a simulated game until every running peer has reached `frames`.
fn run_game(cfg: &SimConfig, frames: u32) -> Sim {
    let mut sim = Sim::new(cfg);
    let reached = sim.run_until(1_200_000, |s| s.min_frame() >= frames);
    assert!(
        reached,
        "peers {:?} stuck short of frame {frames}",
        sim.peers.iter().map(|p| p.frame).collect::<Vec<_>>()
    );
    sim
}

/// No CRC command is made on frames `from..to`. A CRC the leaving player cannot make for a frame
/// that the others do make one for would be "not enough CRCs" in the reference too (the leave
/// is a frame later than the leaver's last command), so these tests keep the window clear.
fn pause_crcs(sim: &mut Sim, from: u32, to: u32) {
    for p in sim.peers.iter_mut() {
        p.crc_pause = Some((from, to));
    }
}

/// After the CRC window is over the survivors check each other again, and agree.
fn assert_crcs_match_after(sim: &Sim, peers: &[usize], frame: u32) {
    for &s in peers {
        let late: Vec<_> = sim.peers[s]
            .crc_checks
            .iter()
            .filter(|(f, _)| *f >= frame)
            .collect();
        assert!(
            late.len() > 10,
            "peer {s} checked only {} CRCs after {frame}",
            late.len()
        );
        assert!(late.iter().all(|(_, c)| *c == CrcCheck::Match), "peer {s}");
    }
}

/// The CRC checks that did not match, for a failure message.
fn bad_checks(p: &Peer) -> Vec<(u32, CrcCheck)> {
    p.crc_checks
        .iter()
        .filter(|(_, c)| *c != CrcCheck::Match)
        .cloned()
        .collect()
}

/// Where each peer is, for a failure message.
fn describe(sim: &Sim) -> String {
    sim.peers
        .iter()
        .map(|p| {
            format!(
                "[slot {} frame {} status {:?} running {} router {}]",
                p.slot,
                p.frame,
                p.net.local_status(),
                p.running,
                p.net.con_mgr().packet_router_slot()
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
        + &sim
            .peers
            .iter()
            .map(|p| {
                let cm = p.net.con_mgr();
                let f = p.frame;
                let fds: Vec<String> = (0..8)
                    .filter_map(|s| {
                        cm.frame_data_manager(s).map(|fd| {
                            format!(
                                "{s}:{}/{}{}",
                                fd.command_count(f),
                                fd.frame_command_count(f) as i32,
                                if fd.is_quitting() { "q" } else { "" }
                            )
                        })
                    })
                    .collect();
                let qs: Vec<String> = (0..8)
                    .filter_map(|s| {
                        cm.connection(s).map(|c| {
                            format!(
                                "{s}:{}{}",
                                c.queue().length(),
                                if c.is_quitting() { "q" } else { "" }
                            )
                        })
                    })
                    .collect();
                format!("\n  slot {} fd@{} {:?} queues {:?}", p.slot, f, fds, qs)
            })
            .collect::<String>()
}

/// The commands of every peer for every frame all peers ran are the same, and are the commands
/// that were made for that frame (nothing missing, nothing extra, nothing twice).
fn assert_lockstep(sim: &Sim, peers: &[usize], upto: u32) {
    let truth = sim.truth();
    for f in 0..upto {
        let first = sim.peers[peers[0]]
            .log_of(f)
            .unwrap_or_else(|| panic!("peer {} has no frame {f}", peers[0]));
        for &p in peers {
            let log = sim.peers[p]
                .log_of(f)
                .unwrap_or_else(|| panic!("peer {p} has no frame {f}"));
            assert_eq!(log, first, "peer {p} ran different commands on frame {f}");
        }
        let expect = truth.get(&f).cloned().unwrap_or_default();
        assert_eq!(
            acts_of(first),
            expect,
            "frame {f} ran commands other than those made for it"
        );
    }
}

#[test]
fn two_to_six_peers_run_the_same_commands_on_the_same_frames() {
    for n in 2..=6usize {
        for (seed, faults) in [(1u64, Faults::NONE), (2, Faults::ROUGH), (3, Faults::ROUGH)] {
            let mut cfg = SimConfig::new(n, seed * 100 + n as u64, faults);
            cfg.crc_interval = 3;
            let sim = run_game(&cfg, 240);
            let peers: Vec<usize> = (0..n).collect();
            assert_lockstep(&sim, &peers, 235);
            // The game did something: commands ran, from more than one player.
            let truth = sim.truth();
            let total: usize = truth.values().map(|v| v.len()).sum();
            assert!(total > 20, "{n} peers made only {total} commands");
            // No false alarm: every CRC check of an in-sync game matched.
            for p in &sim.peers {
                assert!(!p.crc.saw_mismatch(), "peer {} saw a CRC mismatch", p.slot);
                assert!(p.crc_checks.iter().all(|(_, c)| *c == CrcCheck::Match));
                assert!(p.crc_checks.len() > 20);
            }
            if faults.loss_permille > 0 {
                let st = sim.net.borrow().stats;
                assert!(st.lost > 0 && st.duplicated > 0, "faults were not applied");
            }
        }
    }
}

#[test]
fn same_seed_same_game() {
    let cfg = SimConfig::new(4, 77, Faults::ROUGH);
    let a = run_game(&cfg, 150);
    let b = run_game(&cfg, 150);
    for (pa, pb) in a.peers.iter().zip(b.peers.iter()) {
        assert_eq!(pa.state, pb.state);
        assert_eq!(pa.executed, pb.executed);
        assert_eq!(pa.run_ahead_log, pb.run_ahead_log);
    }
    assert_eq!(a.now_ms, b.now_ms);
}

#[test]
fn no_peer_runs_a_frame_whose_commands_are_not_all_in() {
    // Peer 2 sits behind a slow link: its commands and frame information are late, and the
    // others must wait for them rather than run ahead.
    let mut cfg = SimConfig::new(3, 9, Faults::NONE);
    cfg.command_permille = 600;
    let mut sim = Sim::new(&cfg);
    let mut max_gap = 0u32;
    for step in 0..60_000 {
        // Peer 2 only gets to run every twentieth tick: about 12 frames a second.
        sim.now_ms += 4;
        sim.net.borrow_mut().now_ms = sim.now_ms;
        let now = sim.now_ms;
        sim.peers[0].step(now);
        sim.peers[1].step(now);
        if step % 20 == 0 {
            sim.peers[2].step(now);
        }
        let fs: Vec<u32> = sim.peers.iter().map(|p| p.frame).collect();
        let (lo, hi) = (*fs.iter().min().unwrap(), *fs.iter().max().unwrap());
        max_gap = max_gap.max(hi - lo);
        if lo >= 200 {
            break;
        }
    }
    assert!(
        sim.min_frame() >= 200,
        "the slow peer held the game up for good"
    );
    // A peer is never further ahead than the run-ahead allows (the run-ahead is at most 64).
    assert!(
        max_gap <= 64,
        "a peer ran {max_gap} frames ahead of another"
    );
    assert_lockstep(&sim, &[0, 1, 2], 195);
    // The fast peers did wait: they spent steps stalled.
    assert!(sim.peers[0].stalled_steps > 100);
}

// ---- the run-ahead ------------------------------------------------------------------------

fn final_run_ahead(delay_ms: i64, seed: u64) -> (i32, Vec<i32>) {
    let faults = Faults {
        loss_permille: 0,
        dup_permille: 0,
        base_delay_ms: delay_ms,
        jitter_ms: 0,
    };
    let mut cfg = SimConfig::new(3, seed, faults);
    cfg.crc_interval = 10;
    let sim = run_game(&cfg, 700);
    let peers = [0usize, 1, 2];
    assert_lockstep(&sim, &peers, 690);
    // Every peer applies a new run-ahead and frame rate on the same frame.
    for f in 0..690usize {
        let r0 = sim.peers[0].run_ahead_log[f];
        for p in &sim.peers {
            assert_eq!(p.run_ahead_log[f], r0, "run-ahead differs on frame {f}");
        }
    }
    let log = &sim.peers[0].run_ahead_log;
    let series: Vec<i32> = log.iter().map(|(_, ra, _)| *ra).collect();
    (*series.last().unwrap(), series)
}

#[test]
fn run_ahead_adapts_to_the_latency_and_all_peers_agree() {
    let (low, low_series) = final_run_ahead(2, 5);
    let (mid, _) = final_run_ahead(80, 5);
    let (high, high_series) = final_run_ahead(250, 5);
    // It starts at 30 and the router moves it.
    assert_eq!(low_series[0], 30);
    assert_eq!(high_series[0], 30);
    assert!(
        low_series.iter().any(|&r| r != 30),
        "the run-ahead never changed"
    );
    // Bounds: MIN_RUNAHEAD (4) and MAX_FRAMES_AHEAD / 2 (64).
    for r in low_series.iter().chain(high_series.iter()) {
        assert!((4..=64).contains(r), "run-ahead {r} out of range");
    }
    eprintln!("final run-ahead: 2 ms {low}, 80 ms {mid}, 250 ms {high}");
    // A fast network needs a small run-ahead; a slow one a larger one.
    assert!(low <= 8, "low-latency run-ahead {low}");
    assert!(
        low < mid && mid < high,
        "run-ahead low {low} mid {mid} high {high}"
    );
    assert!(high >= 16, "high-latency run-ahead {high}");
}

// ---- CRC mismatch -------------------------------------------------------------------------

#[test]
fn tampered_crc_is_found_on_the_frame_it_runs_by_every_peer() {
    for n in [2usize, 3, 5] {
        let mut cfg = SimConfig::new(n, 40 + n as u64, Faults::ROUGH);
        cfg.crc_interval = 1;
        let mut sim = Sim::new(&cfg);
        let victim = n - 1;
        sim.peers[victim].tamper_at = Some(120);
        let done = sim.run_until(1_200_000, |s| s.min_frame() >= 220);
        assert!(done);
        // The first CRC the victim made after the tamper runs on this frame.
        let (_, exec) = *sim.peers[victim]
            .crc_issued
            .iter()
            .find(|(issued, _)| *issued >= 120)
            .expect("a CRC after the tamper");
        for p in &sim.peers {
            assert!(p.crc.saw_mismatch(), "peer {} missed the mismatch", p.slot);
            assert_eq!(p.crc.mismatch_frame(), Some(exec), "peer {}", p.slot);
            // Until then every check matched.
            for (f, c) in &p.crc_checks {
                if *f < exec {
                    assert_eq!(*c, CrcCheck::Match, "peer {} frame {f}", p.slot);
                }
            }
            let at = p.crc_checks.iter().find(|(f, _)| *f == exec).unwrap();
            assert_eq!(at.1, CrcCheck::Mismatch);
        }
        // The game itself stayed in lockstep: only the state differed.
        let peers: Vec<usize> = (0..n).collect();
        assert_lockstep(&sim, &peers, 215);
        assert_ne!(sim.peers[0].state, sim.peers[victim].state);
    }
}

// ---- peers that leave ---------------------------------------------------------------------

#[test]
fn a_client_that_leaves_is_dropped_on_one_frame_and_the_rest_play_on() {
    let mut cfg = SimConfig::new(4, 21, Faults::ROUGH);
    cfg.crc_interval = 2;
    let mut sim = Sim::new(&cfg);
    sim.peers[3].leave_at = Some(150);
    pause_crcs(&mut sim, 130, 200);
    let done = sim.run_until(1_200_000, |s| s.peers[..3].iter().all(|p| p.frame >= 420));
    assert!(done, "{}", describe(&sim));
    let survivors = [0usize, 1, 2];
    assert_lockstep(&sim, &survivors, 415);
    for &s in &survivors {
        assert!(
            !sim.peers[s].net.is_player_connected(3),
            "peer {s} still has 3"
        );
        assert!(
            !sim.peers[s].crc.saw_mismatch(),
            "peer {s} saw a mismatch: {:?}",
            bad_checks(&sim.peers[s])
        );
        assert_eq!(sim.peers[s].net.con_mgr().num_players(), 3);
    }
    assert_crcs_match_after(&sim, &survivors, 215);
    // The leaver left through the normal path, and everything it made ran first.
    let leaver = &sim.peers[3];
    assert!(matches!(
        leaver.net.local_status(),
        NetLocalStatus::Left | NetLocalStatus::PostGame
    ));
    assert!(!leaver.issued.is_empty());
    // It stopped running at about the frame it left, not at the end.
    assert!(
        leaver.frame < 250,
        "the leaver kept running to frame {}",
        leaver.frame
    );
}

#[test]
fn the_packet_router_leaving_hands_over_to_the_next_slot() {
    let mut cfg = SimConfig::new(4, 22, Faults::NONE);
    cfg.crc_interval = 2;
    let mut sim = Sim::new(&cfg);
    sim.peers[0].leave_at = Some(150);
    pause_crcs(&mut sim, 130, 200);
    let done = sim.run_until(1_200_000, |s| s.peers[1..].iter().all(|p| p.frame >= 400));
    assert!(done, "{}", describe(&sim));
    let survivors = [1usize, 2, 3];
    assert_lockstep(&sim, &survivors, 395);
    assert_crcs_match_after(&sim, &survivors, 215);
    for &s in &survivors {
        let cm = sim.peers[s].net.con_mgr();
        assert_eq!(cm.packet_router_slot(), 1, "peer {s}");
        assert!(!cm.is_player_connected(0));
        assert!(!sim.peers[s].crc.saw_mismatch());
    }
}

#[test]
fn a_client_that_quits_is_dropped_when_the_others_hear_of_it() {
    let mut cfg = SimConfig::new(4, 23, Faults::NONE);
    cfg.crc_interval = 3;
    let mut sim = Sim::new(&cfg);
    // It stops making commands well before it quits, as a player at a quiet moment.
    sim.peers[2].stop_commands_at = Some(120);
    sim.peers[2].quit_at = Some(200);
    pause_crcs(&mut sim, 120, 270);
    let done = sim.run_until(1_200_000, |s| {
        [0usize, 1, 3].iter().all(|&i| s.peers[i].frame >= 400)
    });
    assert!(done);
    assert!(!sim.peers[2].running);
    let survivors = [0usize, 1, 3];
    assert_lockstep(&sim, &survivors, 395);
    assert_crcs_match_after(&sim, &survivors, 290);
    for &s in &survivors {
        assert!(!sim.peers[s].net.is_player_connected(2), "peer {s}");
        assert!(!sim.peers[s].crc.saw_mismatch());
    }
}

#[test]
fn the_packet_router_quitting_is_replaced_and_pending_commands_are_resent() {
    let mut cfg = SimConfig::new(3, 24, Faults::NONE);
    cfg.crc_interval = 3;
    let mut sim = Sim::new(&cfg);
    sim.peers[0].stop_commands_at = Some(100);
    sim.peers[0].quit_at = Some(180);
    pause_crcs(&mut sim, 100, 250);
    let done = sim.run_until(1_200_000, |s| {
        [1usize, 2].iter().all(|&i| s.peers[i].frame >= 360)
    });
    assert!(done);
    for &s in &[1usize, 2] {
        assert_eq!(sim.peers[s].net.con_mgr().packet_router_slot(), 1);
        assert!(!sim.peers[s].crc.saw_mismatch());
    }
    assert_lockstep(&sim, &[1, 2], 355);
    assert_crcs_match_after(&sim, &[1, 2], 260);
    // Slot 1 is the router now: it sends direct to slot 2, and the game went on.
    assert!(sim.peers[1].net.con_mgr().is_packet_router());
}

#[test]
fn a_silent_peer_stops_the_game_until_it_is_dropped() {
    let mut cfg = SimConfig::new(3, 25, Faults::NONE);
    cfg.crc_interval = 3;
    // The disconnect flow (tests/disconnect_sim.rs) is out of the way: this test drops by hand.
    cfg.net.player_timeout_ms = 1_000_000_000;
    let mut sim = Sim::new(&cfg);
    assert!(sim.run_until(600_000, |s| s.min_frame() >= 120));
    // Peer 2 goes dark.
    sim.net.borrow_mut().dead[2] = true;
    sim.peers[2].running = false;
    sim.run_until(60_000, |_| false);
    let stuck = [sim.peers[0].frame, sim.peers[1].frame];
    assert_eq!(stuck[0], stuck[1], "survivors stopped on different frames");
    assert!(
        stuck[0] < 120 + 70,
        "survivors ran on without peer 2: {stuck:?}"
    );
    // Another minute, no progress: nobody runs a frame that peer 2's commands are missing from.
    sim.run_until(60_000, |_| false);
    assert_eq!([sim.peers[0].frame, sim.peers[1].frame], stuck);
    assert!(sim.peers[0].stalled_steps > 1000);
    // The disconnect flow (N3) decides on the drop; its effect on each survivor is this.
    let now = sim.now_ms;
    for i in [0usize, 1] {
        let frame = sim.peers[i].frame;
        let cm = sim.peers[i].net.con_mgr_mut();
        cm.set_clock(Tick {
            now_ms: now,
            game_frame: frame,
            display_fps: 30.0,
        });
        cm.disconnect_player_from_manager(2);
    }
    let target = stuck[0] + 100;
    assert!(sim.run_until(600_000, |s| s.peers[0].frame >= target
        && s.peers[1].frame >= target));
    assert_lockstep(&sim, &[0, 1], stuck[0] + 95);
}

// ---- real UDP -----------------------------------------------------------------------------

#[test]
fn two_peers_play_in_lockstep_over_loopback_udp() {
    use zh_net::Transport;
    const LOOPBACK: u32 = 0x7f00_0001;
    let mut ta = Transport::new();
    let mut tb = Transport::new();
    ta.init(LOOPBACK, 0, 0).unwrap();
    tb.init(LOOPBACK, 0, 0).unwrap();
    let ports = [ta.port(), tb.port()];
    let users: Vec<Option<User>> = (0..8)
        .map(|i| {
            if i < 2 {
                Some(User::new(&format!("u{i}"), LOOPBACK, ports[i]))
            } else {
                None
            }
        })
        .collect();
    let cfg = NetConfig::default();
    let mut peers: Vec<Peer> = Vec::new();
    for (slot, t) in [ta, tb].into_iter().enumerate() {
        let mut cm = zh_net::ConnectionManager::new(cfg.clone(), CommandIdGenerator::new(0));
        cm.attach_transport(Box::new(t));
        cm.set_local_address(LOOPBACK, ports[slot]);
        assert!(cm.parse_user_list(&users, slot));
        let mut net = zh_net::Network::new(cfg.clone(), cm);
        net.start_game();
        peers.push(common::new_peer(slot, net, 7 + slot as u64, 3, 400));
    }
    // Real packets, a synthetic clock: each pass is 4 simulated milliseconds, and the loop
    // yields briefly so the loopback delivers.
    let mut now = 1i64;
    let start = std::time::Instant::now();
    while peers.iter().map(|p| p.frame).min().unwrap() < 90 {
        assert!(
            start.elapsed().as_secs() < 60,
            "loopback game did not finish"
        );
        now += 4;
        for p in peers.iter_mut() {
            p.step(now);
        }
        std::thread::sleep(std::time::Duration::from_micros(200));
    }
    for f in 0..85u32 {
        assert_eq!(peers[0].log_of(f), peers[1].log_of(f), "frame {f}");
    }
    let acts: usize = (0..85u32)
        .map(|f| {
            peers[0]
                .log_of(f)
                .unwrap()
                .iter()
                .filter(|c| c.1 == MSG_ACT)
                .count()
        })
        .sum();
    assert!(acts > 5, "the loopback game ran only {acts} commands");
    for p in &peers {
        assert!(!p.crc.saw_mismatch());
        assert!(!p.crc_checks.is_empty());
    }
}

// ---- the parts ----------------------------------------------------------------------------

fn game_cmd(player: u8, frame: u32, id: u16, v: i32) -> NetCommandMsg {
    NetCommandMsg::with_header(
        NetCommandBody::Game(NetGameCommand {
            game_message_type: MSG_ACT,
            args: vec![ReplayArg::integer(v)],
        }),
        player,
        frame,
        id,
    )
}

#[test]
fn frame_data_is_ready_when_the_announced_count_is_in() {
    let mut fd = FrameData::new();
    fd.init();
    // Nothing announced.
    assert_eq!(fd.all_commands_ready(), FrameDataReturnType::NotReady);
    fd.set_frame_command_count(2);
    fd.add_command(&game_cmd(1, 10, 5, 1));
    assert_eq!(fd.all_commands_ready(), FrameDataReturnType::NotReady);
    // The same command again is not a second command.
    fd.add_command(&game_cmd(1, 10, 5, 1));
    assert_eq!(fd.command_count(), 1);
    fd.add_command(&game_cmd(1, 10, 6, 2));
    assert_eq!(fd.all_commands_ready(), FrameDataReturnType::Ready);
    // More than announced: the frame is cleared and a resend is asked for.
    fd.set_frame_command_count(1);
    assert_eq!(fd.all_commands_ready(), FrameDataReturnType::Resend);
    assert_eq!(fd.command_count(), 0);
    assert_eq!(fd.frame_command_count(), u32::MAX);
    assert!(fd.command_list().is_empty());
}

#[test]
fn frame_data_manager_files_by_frame_and_keeps_the_local_count() {
    let cfg = NetConfig::default();
    let mut local = FrameDataManager::new(true, &cfg);
    let mut remote = FrameDataManager::new(false, &cfg);
    local.init();
    remote.init();
    let len = cfg.frame_data_length() as u32;
    // The local player is always complete.
    local.add_net_command_msg(&game_cmd(0, 7, 1, 1));
    assert_eq!(local.all_commands_ready(7), FrameDataReturnType::Ready);
    assert_eq!(local.frame_command_count(7), 1);
    // A remote one waits for its frame information.
    remote.add_net_command_msg(&game_cmd(1, 7, 1, 1));
    assert_eq!(remote.all_commands_ready(7), FrameDataReturnType::NotReady);
    remote.set_frame_command_count(7, 1);
    assert_eq!(remote.all_commands_ready(7), FrameDataReturnType::Ready);
    // The ring: a frame `len` later is the same slot.
    assert_eq!(remote.command_count(7 + len), 1);
    remote.reset_frame(7 + len, true);
    assert_eq!(remote.command_count(7), 0);
    // `zeroFrames`.
    remote.zero_frames(len - 2, 5);
    for f in [len - 2, len - 1, len, len + 1, len + 2] {
        assert_eq!(
            remote.all_commands_ready(f),
            FrameDataReturnType::Ready,
            "{f}"
        );
    }
    // The quit frame.
    assert!(!remote.is_quitting());
    remote.set_quit_frame(99);
    assert!(remote.is_quitting() && remote.quit_frame() == 99);
}

#[test]
fn frame_metrics_follow_the_reference_arithmetic() {
    let cfg = NetConfig::default();
    let mut m = FrameMetrics::new(&cfg);
    m.init();
    assert_eq!(m.average_fps(), 30);
    assert_eq!(m.average_latency(), 0.2f32);
    assert_eq!(m.minimum_cushion(), -1);
    // At t = 1000 the display's frame rate enters the average: 30 - 30/30 + 60/30 = 31.
    m.do_per_frame_metrics(5, 1000, 60.0);
    assert_eq!(m.average_fps(), 31);
    // Not again within the second.
    m.do_per_frame_metrics(6, 1500, 120.0);
    assert_eq!(m.average_fps(), 31);
    // Frame 5's information went out at t = 1000 and is acknowledged at t = 1300.
    m.process_latency_response(5, 1300);
    let mut sum = 0.0f32;
    for i in 0..200 {
        sum += if i == 5 { 0.3f32 } else { 0.2f32 };
    }
    assert_eq!(m.average_latency(), sum / 200.0f32);
    // The cushion window is 10 entries; the minimum restarts when it wraps.
    for c in [9, 7, 8] {
        m.add_cushion(c);
    }
    assert_eq!(m.minimum_cushion(), 7);
    for c in [9, 9, 9, 9, 9, 9] {
        m.add_cushion(c);
    }
    assert_eq!(m.minimum_cushion(), 7);
    // The tenth call since init wraps the index: the minimum restarts at that cushion.
    m.add_cushion(12);
    assert_eq!(m.minimum_cushion(), 12);
}

/// A transport that only keeps what is queued.
struct Capture {
    sent: Rc<RefCell<Vec<TransportMessage>>>, // determinism-ok: test transport that records sends
}

impl NetTransport for Capture {
    fn queue_send(&mut self, addr: u32, port: u16, buf: &[u8]) -> bool {
        self.sent.borrow_mut().push(TransportMessage {
            data: buf.to_vec(),
            addr,
            port,
        });
        true
    }
    fn do_recv(&mut self) -> bool {
        true
    }
    fn do_send(&mut self, _now_ms: u32) -> bool {
        true
    }
    fn take_incoming(&mut self) -> Option<TransportMessage> {
        None
    }
}

#[test]
fn connection_resends_until_acknowledged_and_drops_what_needs_no_ack() {
    let sent = Rc::new(RefCell::new(Vec::new()));
    let mut t = Capture { sent: sent.clone() };
    let mut ids = CommandIdGenerator::new(0);
    let mut c = Connection::new();
    c.init();
    c.set_user(User::new("peer", 0x7f00_0001, 9000));
    // A game command (needs an acknowledgement) and a keepalive (does not).
    c.send_net_command_msg(&game_cmd(0, 50, 11, 4), 0x02, &mut ids);
    c.send_net_command_msg(
        &NetCommandMsg::with_header(NetCommandBody::KeepAlive, 0, 0, 0),
        0x02,
        &mut ids,
    );
    assert_eq!(c.queue().length(), 2);
    // Sent at t = 100: both go in one packet; the keepalive leaves the queue.
    c.do_send(&mut t, 100);
    assert_eq!(sent.borrow().len(), 1);
    assert_eq!(c.queue().length(), 1);
    // Not again before the retry time (2 seconds).
    c.do_send(&mut t, 1000);
    c.do_send(&mut t, 2100);
    assert_eq!(sent.borrow().len(), 1);
    // After it, again, and that is a retry.
    c.do_send(&mut t, 2200);
    assert_eq!(sent.borrow().len(), 2);
    assert_eq!(c.num_retries(), 1);
    // The acknowledgement takes it off the queue and puts its round trip in the average.
    let acked = c.process_ack(11, 0, 2250).expect("the command was queued");
    assert_eq!(acked.command.id, 11);
    assert!(c.queue().is_empty());
    assert_eq!(c.average_latency(), 50.0f32 / 200.0f32);
    assert!(c.process_ack(11, 0, 2300).is_none());
}

#[test]
fn connection_frame_grouping_and_quit_flush() {
    let sent = Rc::new(RefCell::new(Vec::new()));
    let mut t = Capture { sent: sent.clone() };
    let mut ids = CommandIdGenerator::new(0);
    let mut c = Connection::new();
    c.init();
    c.set_user(User::new("peer", 0x7f00_0001, 9000));
    c.set_frame_grouping(500);
    c.send_net_command_msg(&game_cmd(0, 50, 1, 1), 0xff, &mut ids);
    c.do_send(&mut t, 1000);
    assert_eq!(sent.borrow().len(), 1);
    c.send_net_command_msg(&game_cmd(0, 51, 2, 1), 0xff, &mut ids);
    // Within the grouping time nothing goes.
    c.do_send(&mut t, 1300);
    assert_eq!(sent.borrow().len(), 1);
    c.do_send(&mut t, 1501);
    assert_eq!(sent.borrow().len(), 2);
    // A quitting connection takes no more, and gives up on a flush after 30 seconds.
    c.set_quitting(2000);
    c.send_net_command_msg(&game_cmd(0, 52, 3, 1), 0xff, &mut ids);
    assert_eq!(c.queue().length(), 2);
    assert_eq!(c.do_send(&mut t, 2000 + 30_001), 0);
    assert!(c.queue().is_empty());
}

#[test]
fn a_command_too_big_for_a_packet_goes_in_wrappers_and_arrives_whole() {
    // Two connection managers wired through the virtual network; a big game command from
    // peer 0 must arrive at peer 1 as one command.
    let net = Rc::new(RefCell::new(VirtualNet::new(3, Faults::ROUGH)));
    let users: Vec<Option<User>> = (0..8)
        .map(|i| {
            if i < 2 {
                Some(User::new("p", LOCALHOST, BASE_PORT + i as u16))
            } else {
                None
            }
        })
        .collect();
    let cfg = NetConfig::default();
    let mut cms: Vec<zh_net::ConnectionManager> = (0..2)
        .map(|slot| {
            let mut cm = zh_net::ConnectionManager::new(cfg.clone(), CommandIdGenerator::new(100));
            cm.attach_transport(Box::new(VirtualTransport::new(net.clone(), slot)));
            cm.set_local_address(LOCALHOST, BASE_PORT + slot as u16);
            assert!(cm.parse_user_list(&users, slot));
            cm
        })
        .collect();
    let big = NetGameCommand {
        game_message_type: MSG_ACT,
        args: (0..200).map(ReplayArg::integer).collect(),
    };
    cms[0].set_clock(Tick {
        now_ms: 1,
        game_frame: 1,
        display_fps: 30.0,
    });
    cms[0].send_local_game_message(big.clone(), 40);
    let mut now = 1i64;
    for _ in 0..5000 {
        now += 4;
        net.borrow_mut().now_ms = now;
        for cm in cms.iter_mut() {
            cm.update(
                true,
                Tick {
                    now_ms: now,
                    game_frame: 1,
                    display_fps: 30.0,
                },
            );
        }
        if cms[0].are_all_queues_empty()
            && cms[1].frame_data_manager(0).unwrap().command_count(40) == 1
        {
            break;
        }
    }
    let list = cms[1].frame_data_manager(0).unwrap().frame_command_list(40);
    assert_eq!(list.length(), 1);
    match &list.get(0).unwrap().command.body {
        NetCommandBody::Game(g) => assert_eq!(*g, big),
        other => panic!("{other:?}"),
    }
    assert!(
        cms[0].are_all_queues_empty(),
        "the wrappers were never acknowledged"
    );
}

#[test]
fn disconnect_player_picks_the_next_router_and_closes_the_plan() {
    let users: Vec<Option<User>> = (0..8)
        .map(|i| {
            if i < 4 {
                Some(User::new("p", LOCALHOST, BASE_PORT + i as u16))
            } else {
                None
            }
        })
        .collect();
    let mut cm = zh_net::ConnectionManager::new(NetConfig::default(), CommandIdGenerator::new(0));
    assert!(cm.parse_user_list(&users, 2));
    assert_eq!(cm.packet_router_slot(), 0);
    assert_eq!(cm.num_players(), 4);
    assert_eq!(cm.disconnect_player(3), PlayerLeaveCode::Client);
    assert_eq!(cm.disconnect_player(0), PlayerLeaveCode::PacketRouter);
    assert_eq!(cm.packet_router_slot(), 1);
    assert_eq!(cm.packet_router_fallback_slot(0), 1);
    assert_eq!(cm.packet_router_fallback_slot(1), 2);
    assert_eq!(cm.packet_router_fallback_slot(2), u32::MAX);
    assert_eq!(cm.disconnect_player(2), PlayerLeaveCode::Local);
    assert_eq!(cm.disconnect_player(9), PlayerLeaveCode::Unknown);
}
