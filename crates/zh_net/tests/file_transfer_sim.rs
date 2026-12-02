//! `FileTransfer` in the virtual network: a host sends a map to the joiners, in wrappers, over
//! a network that loses and reorders packets, and everybody sees the progress.

mod common;

use common::*;
use zh_net::file_transfer::{
    has_valid_transfer_file_content, has_valid_transfer_file_extension, portable_to_real,
};

const MAP: &str = "Maps/Test/Test.map";

fn map_bytes(len: usize) -> Vec<u8> {
    let mut r = Rng::new(77);
    (0..len).map(|_| r.below(256) as u8).collect()
}

/// `Sim::run_until` with a check that may take the received files.
fn drive(sim: &mut Sim, max_ms: i64, mut f: impl FnMut(&mut Sim) -> bool) -> bool {
    let end = sim.now_ms + max_ms;
    while sim.now_ms < end {
        sim.step(4);
        if f(sim) {
            return true;
        }
    }
    false
}

fn set_clock(sim: &mut Sim, slot: usize) {
    let now = sim.now_ms;
    let frame = sim.peers[slot].frame;
    sim.peers[slot].net.con_mgr_mut().set_clock(zh_net::Tick {
        now_ms: now,
        game_frame: frame,
        display_fps: 30.0,
    });
}

fn tga(valid: bool) -> Vec<u8> {
    let mut d = vec![0u8; 18 + 100];
    let mut footer = vec![0u8; 8];
    footer.extend_from_slice(b"TRUEVISION-XFILE");
    footer.push(if valid { b'.' } else { b'!' });
    footer.push(0);
    d.extend(footer);
    d
}

#[test]
fn the_file_checks_are_those_of_the_reference() {
    assert!(has_valid_transfer_file_extension("a/b.MAP"));
    assert!(has_valid_transfer_file_extension("x.tga"));
    assert!(!has_valid_transfer_file_extension("x.exe"));
    assert!(!has_valid_transfer_file_extension("noext"));
    assert!(!has_valid_transfer_file_extension("trailing."));
    assert!(has_valid_transfer_file_content("a.map", &[0; 10]));
    assert!(!has_valid_transfer_file_content(
        "a.map",
        &vec![0; 5 * 1024 * 1024 + 1]
    ));
    assert!(!has_valid_transfer_file_content("a.ini", b"ab\0cd"));
    assert!(has_valid_transfer_file_content("a.ini", b"abcd"));
    assert!(has_valid_transfer_file_content("a.tga", &tga(true)));
    assert!(!has_valid_transfer_file_content("a.tga", &tga(false)));
    assert!(!has_valid_transfer_file_content("a.tga", &[0; 20]));
    assert!(!has_valid_transfer_file_content(
        "a.wak",
        &vec![0; 128 * 1024 + 1]
    ));
    assert_eq!(
        portable_to_real("Maps\\A\\A.map").as_deref(),
        Some("Maps/A/A.map")
    );
    assert_eq!(portable_to_real("../x.map"), None);
    assert_eq!(portable_to_real("/etc/x.map"), None);
    assert_eq!(portable_to_real("C:/x.map"), None);
    assert_eq!(portable_to_real("a//b.map"), None);
}

fn run_transfer(seed: u64, faults: Faults, peers: usize, len: usize) {
    let mut cfg = SimConfig::new(peers, seed, faults);
    cfg.crc_interval = 0;
    cfg.command_permille = 0;
    let mut sim = Sim::new(&cfg);
    assert!(sim.run_until(60_000, |s| s.min_frame() >= 40));
    let data = map_bytes(len);
    // Everybody but the host needs the map.
    let mask: u8 = (1u8 << peers) - 2;
    set_clock(&mut sim, 0);
    let id = sim.peers[0]
        .net
        .con_mgr_mut()
        .send_file_announce(MAP, data.len(), mask);
    assert_ne!(id, 0);
    sim.peers[0]
        .net
        .con_mgr_mut()
        .send_file(MAP, &data, mask, id);

    let mut got: Vec<Option<Vec<u8>>> = vec![None; peers];
    let mut last = vec![0i32; peers];
    let mut saw_partial = false;
    let done = drive(&mut sim, 600_000, |s| {
        for p in 1..peers {
            for f in s.peers[p].net.con_mgr_mut().take_received_files() {
                assert_eq!(f.real_name, MAP);
                assert_eq!(f.file_id, id);
                assert_eq!(f.from_player, 0);
                got[p] = Some(f.data);
            }
            // The progress the host sees of each joiner only goes up.
            let pr = s.peers[0].net.con_mgr().file_transfer_progress(p, MAP);
            assert!(
                pr >= last[p],
                "progress of {p} went from {} to {pr}",
                last[p]
            );
            last[p] = pr;
            if pr > 0 && pr < 100 {
                saw_partial = true;
            }
        }
        (1..peers).all(|p| got[p].is_some() && last[p] == 100)
    });
    assert!(done, "seed {seed}: progress {last:?}");
    for p in 1..peers {
        assert_eq!(
            got[p].as_deref(),
            Some(&data[..]),
            "peer {p} got other bytes"
        );
    }
    assert!(saw_partial, "a {len} byte file arrived in one piece");
    // The joiners know each other's progress too, and the host's own is 100 (not needed).
    sim.run_until(5_000, |_| false);
    for observer in 1..peers {
        for p in 0..peers {
            let pr = sim.peers[observer]
                .net
                .con_mgr()
                .file_transfer_progress(p, MAP);
            assert_eq!(pr, 100, "peer {observer} sees player {p} at {pr}");
        }
    }
}

#[test]
fn a_map_reaches_two_joiners_in_pieces() {
    run_transfer(1, Faults::NONE, 3, 40_000);
}

#[test]
fn a_map_reaches_the_joiners_over_a_lossy_network() {
    for seed in 0..6u64 {
        run_transfer(10 + seed, Faults::ROUGH, 3 + (seed % 3) as usize, 60_000);
    }
}

#[test]
fn files_with_bad_names_or_content_are_refused_and_the_good_one_still_arrives() {
    let mut cfg = SimConfig::new(2, 3, Faults::NONE);
    cfg.crc_interval = 0;
    cfg.command_permille = 0;
    let mut sim = Sim::new(&cfg);
    assert!(sim.run_until(60_000, |s| s.min_frame() >= 40));
    set_clock(&mut sim, 0);
    let bad: Vec<(&str, Vec<u8>)> = vec![
        ("../evil.map", vec![1; 100]),
        ("Maps/x.exe", vec![1; 100]),
        ("Maps/x.ini", b"a\0b".to_vec()),
        ("Maps/x.tga", tga(false)),
        ("Maps/big.wak", vec![1; 128 * 1024 + 1]),
    ];
    for (i, (name, data)) in bad.iter().enumerate() {
        sim.peers[0]
            .net
            .con_mgr_mut()
            .send_file(name, data, 0b10, 100 + i as u16);
    }
    sim.peers[0]
        .net
        .con_mgr_mut()
        .send_file("Maps/ok.tga", &tga(true), 0b10, 200);
    let mut names = Vec::new();
    drive(&mut sim, 20_000, |s| {
        for f in s.peers[1].net.con_mgr_mut().take_received_files() {
            names.push(f.real_name);
        }
        names.len() >= 1
    });
    sim.run_until(3_000, |_| false);
    for f in sim.peers[1].net.con_mgr_mut().take_received_files() {
        names.push(f.real_name);
    }
    assert_eq!(names, vec!["Maps/ok.tga".to_string()]);
}
