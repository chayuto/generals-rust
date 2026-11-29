//! Saving a running game against the stock engine's saved game, block by block
//! (`tests/cpp_harness/gen_save_game.py`, `docs/golden_vectors/SaveGame.json`).
//!
//! The retail test needs the game (`ZH_DIR`, default `$HOME/Games/generalszh`) and
//! the replays of the user data directory (`ZH_USER_DIR`); without them it does
//! nothing. `SAVE_GAME_DUMP=<dir>` writes the port's files there, to be compared
//! with the reference's. A retail CRC or transfer build writes other bytes.

#[path = "game_start_support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::collections::BTreeMap;

use support::{options_parms, percent_decode, replay_parms, retail_dirs};
use zh_common::io::file::OsDiskFileHost;
use zh_common::io::recorder::ReplayReader;
use zh_common::types::DrawableId;
use zh_common::xfer::game_state::{read_blocks, CampaignState, SaveDate, SAVE_LOAD_BLOCKS};
use zh_common::xfer::game_state_map::MapDirs;
use zh_common::xfer::{Snapshot, XferSave};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::save_game::{save_game, SaveInputs, UNWRITTEN_BLOCKS};
use zh_logic::gamelogic::save_logic::save_logic_header;
use zh_logic::gamelogic::session::GameSession;
use zh_logic::sim::SimContext;

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/SaveGame.json");

/// `GameMode::GAME_REPLAY`.
const GAME_REPLAY: i32 = 3;

/// Blocks the port writes that still differ from the reference's: `(game, frame,
/// block)`. The test fails when this list is wrong either way.
const DIFFERENT: &[(&str, u32, &str)] = &[];

#[derive(Default)]
struct Reference {
    options: Option<String>,
    /// By frame: `(block, size, digest)` in file order.
    blocks: BTreeMap<u32, Vec<(&'static str, usize, u64)>>,
    drawables: BTreeMap<u32, i32>,
    /// By frame: size and digest of `CHUNK_GameLogic` before its first object.
    logic_headers: BTreeMap<u32, (usize, u64)>,
}

fn reference() -> BTreeMap<&'static str, Reference> {
    let mut games: BTreeMap<&str, Reference> = BTreeMap::new();
    for line in GOLDEN.lines() {
        let Some(row) = line.trim().trim_end_matches(',').strip_prefix('"') else {
            continue;
        };
        let words: Vec<&'static str> = row.trim_end_matches('"').split(' ').collect();
        if !words[0].ends_with(".rep") {
            continue;
        }
        let game = games.entry(words[0]).or_default();
        if words[1] == "options" {
            game.options = Some(percent_decode(words[2]));
            continue;
        }
        let frame: u32 = words[1].parse().expect("frame");
        match words[2] {
            "end" => {}
            "part" => {
                assert_eq!(words[3], "logic-header");
                let size = words[4].parse().expect("size");
                let digest = u64::from_str_radix(words[5], 16).expect("digest");
                game.logic_headers.insert(frame, (size, digest));
            }
            "drawables" => {
                game.drawables
                    .insert(frame, words[3].parse().expect("counter"));
            }
            _ => game.blocks.entry(frame).or_default().push((
                words[3],
                words[4].parse().expect("size"),
                u64::from_str_radix(words[5], 16).expect("digest"),
            )),
        }
    }
    games
}

fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xCBF2_9CE4_8422_2325, |value, &byte| {
        (value ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
    })
}

/// The reference lists every block in the order of `SAVE_LOAD_BLOCKS`, and the port
/// writes all of them but `UNWRITTEN_BLOCKS`.
#[test]
fn golden_lists_the_headless_blocks_in_order() {
    let games = reference();
    assert_eq!(games.len(), 3);
    for (name, game) in &games {
        assert_eq!(game.blocks.len(), 2, "{name}");
        for blocks in game.blocks.values() {
            let tokens: Vec<_> = blocks.iter().map(|b| b.0).collect();
            assert_eq!(tokens, SAVE_LOAD_BLOCKS[..14], "{name}");
        }
    }
}

/// A player's `Money` and `TunnelTracker` as the port writes them, the latter with
/// its tunnel count.
type PlayerRecords = (Vec<u8>, Option<(Vec<u8>, u32)>);

/// A save, the records of its players and the header of its `CHUNK_GameLogic`.
type Saved = (Vec<u8>, Vec<PlayerRecords>, Vec<u8>);

/// The port's files of one game at the recorded frames.
fn play(name: &str, game: &Reference) -> Option<BTreeMap<u32, Saved>> {
    let (game_dir, user_dir) = retail_dirs()?;
    let replay_file = if game.options.is_some() {
        "macos_2p_vanilla_map.rep"
    } else {
        name
    };
    let path = std::path::Path::new(&user_dir)
        .join("Replays")
        .join(replay_file);
    let mut bytes = std::fs::read(&path).ok()?;
    if let Some(options) = &game.options {
        // `gen_game_start.write_variant`: the same replay with other options.
        let at = bytes
            .windows(7)
            .position(|w| w == b"US=1;M=")
            .expect("options in the replay");
        let end = at + bytes[at..].iter().position(|&b| b == 0).expect("end");
        bytes.splice(at..end, options.bytes());
    }

    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let rules = ReplayGameRules::new(&loader);
    let replay = ReplayReader::open(&bytes, &rules).expect("replay");
    let parms = match &game.options {
        Some(options) => options_parms(&fs, &loader, options, &game_dir, &user_dir),
        None => replay_parms(&fs, &loader, &path, &game_dir, &user_dir),
    }?;
    let map = parms.map.clone();
    let mut session = GameSession::start(loader, parms, Some(replay)).expect("game start");

    let user_save = format!("{user_dir}/Save/");
    let user_maps = format!("{user_dir}/Maps");
    let last = *game.blocks.keys().next_back().expect("frames");
    let mut saves = BTreeMap::new();
    while session.frame() <= last {
        let before = session.frame();
        session.step_with_parts(|sim, parts| {
            let frame = sim.world.frame;
            let Some(&drawables) = game.drawables.get(&frame) else {
                return;
            };
            let inputs = SaveInputs {
                date: SaveDate::default(),
                description: Vec::new(),
                campaign: CampaignState::default(),
                map_path: &map.path,
                map: &map.bytes,
                dirs: MapDirs {
                    save: &user_save,
                    maps: "Maps",
                    user_maps: &user_maps,
                },
                game_mode: GAME_REPLAY,
                drawable_id_counter: DrawableId(drawables),
                // The reference ran on macOS.
                wide_chars_32: true,
            };
            let file = save_game(sim, parts, &inputs).expect("save");
            let mut header = XferSave::new();
            save_logic_header(sim, &mut header).expect("logic header");
            saves.insert(frame, (file, player_records(sim), header.into_bytes()));
        });
        assert_ne!(session.frame(), before, "time is frozen at {before}");
    }
    Some(saves)
}

fn written(snapshot: &mut dyn Snapshot) -> Vec<u8> {
    let mut xfer = XferSave::new();
    snapshot.xfer(&mut xfer).expect("snapshot");
    xfer.into_bytes()
}

fn player_records(sim: &SimContext) -> Vec<PlayerRecords> {
    let world = &sim.world;
    (0..world.players.player_count())
        .map(|i| {
            let player = world.players.player(i).expect("player");
            let tracker = player.has_economy_trackers.then(|| {
                let mut tracker = world.tunnel_trackers.get(&i).cloned().unwrap_or_default();
                let count = tracker.tunnel_ids.len() as u32;
                (written(&mut tracker), count)
            });
            (written(&mut player.money.clone()), tracker)
        })
        .collect()
}

/// Rewrites the two records of a player that a default build saves newer than the
/// reference does. `Money` version 2 is version 1 (the version and the cash) and the
/// income history; `TunnelTracker` version 2 is version 1 without its last field,
/// the tunnel count.
fn retail_players(payload: &mut Vec<u8>, players: &[PlayerRecords]) {
    fn find(payload: &[u8], from: usize, record: &[u8]) -> usize {
        assert_eq!(record[0], 2);
        let found = payload[from..].windows(record.len()).position(|w| w == record);
        from + found.expect("record")
    }
    let mut from = 0;
    for (money, tracker) in players {
        let at = find(payload, from, money);
        payload.splice(at + 5..at + money.len(), []);
        payload[at] = 1;
        from = at + 5;
        if let Some((tracker, count)) = tracker {
            let at = find(payload, from, tracker);
            payload[at] = 1;
            from = at + tracker.len();
            payload.splice(from..from, count.to_le_bytes());
        }
    }
}

#[test]
fn retail_saves_match_the_reference_block_by_block() {
    if cfg!(feature = "retail-crc") {
        return;
    }
    let dump = std::env::var("SAVE_GAME_DUMP").ok();
    let mut report = Vec::new();
    let mut different = Vec::new();
    for (name, game) in reference() {
        let Some(saves) = play(name, &game) else {
            return;
        };
        for (&frame, blocks) in &game.blocks {
            let (file, records, header) = &saves[&frame];
            let mut header = header.clone();
            if !cfg!(feature = "retail-xfer-save") {
                // Version 11 differs from the reference's 10 in the order of the
                // objects, which follow the header.
                assert_eq!(header[0], 11);
                header[0] = 10;
            }
            let (size, digest) = game.logic_headers[&frame];
            if header.len() != size || fnv(&header) != digest {
                different.push((name, frame, "logic-header"));
                report.push(format!(
                    "{name} {frame} logic-header: {} bytes, reference {size}",
                    header.len()
                ));
            }
            if let Some(dir) = &dump {
                let stem = name.trim_end_matches(".rep");
                std::fs::write(format!("{dir}/{stem}.f{frame:04}.sav"), file).expect("dump");
            }
            let written = read_blocks(file).expect("framing");
            let tokens: Vec<_> = written.iter().map(|b| b.0.as_str()).collect();
            let expected: Vec<_> = blocks
                .iter()
                .map(|b| b.0)
                .filter(|t| !UNWRITTEN_BLOCKS.contains(t))
                .collect();
            assert_eq!(tokens, expected, "{name} {frame}");
            for (token, payload) in written {
                let &(token, size, digest) =
                    blocks.iter().find(|b| b.0 == token).expect("known block");
                let mut payload = payload.to_vec();
                if token == "CHUNK_GameState" {
                    // The date bytes, zero in the reference's digest too.
                    let at = 1 + 4 + 1 + usize::from(payload[5]);
                    assert_eq!(payload[at..at + 16], [0; 16]);
                    payload[at..at + 16].fill(0);
                }
                if token == "CHUNK_ScriptEngine" && !cfg!(feature = "retail-xfer-save") {
                    // Version 6 is the reference's version 5 and a last flag, the
                    // letter box's.
                    assert_eq!(payload[0], 6);
                    payload[0] = 5;
                    assert!(payload.pop().is_some_and(|flag| flag <= 1));
                }
                if token == "CHUNK_Players" && !cfg!(feature = "retail-xfer-save") {
                    retail_players(&mut payload, records);
                }
                if payload.len() != size || fnv(&payload) != digest {
                    different.push((name, frame, token));
                    report.push(format!(
                        "{name} {frame} {token}: {} bytes, reference {size}",
                        payload.len()
                    ));
                }
            }
        }
    }
    for line in &report {
        println!("{line}");
    }
    let known: Vec<_> = DIFFERENT.to_vec();
    assert_eq!(
        different,
        known,
        "blocks that differ changed:\n{}",
        report.join("\n")
    );
}
