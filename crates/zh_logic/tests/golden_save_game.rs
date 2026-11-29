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
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::save_game::{save_game, SaveInputs, UNWRITTEN_BLOCKS};
use zh_logic::gamelogic::session::GameSession;

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/SaveGame.json");

/// `GameMode::GAME_REPLAY`.
const GAME_REPLAY: i32 = 3;

/// Blocks the port writes that still differ from the reference's: `(game, frame,
/// block)`. The test fails when this list is wrong either way.
const DIFFERENT: &[(&str, u32, &str)] = &[
    ("alpine_assault.rep", 0, "CHUNK_Players"),
    ("alpine_assault.rep", 0, "CHUNK_ScriptEngine"),
    ("alpine_assault.rep", 0, "CHUNK_SidesList"),
    ("alpine_assault.rep", 300, "CHUNK_TeamFactory"),
    ("alpine_assault.rep", 300, "CHUNK_Players"),
    ("alpine_assault.rep", 300, "CHUNK_ScriptEngine"),
    ("alpine_assault.rep", 300, "CHUNK_SidesList"),
    ("defcon6.rep", 0, "CHUNK_Players"),
    ("defcon6.rep", 0, "CHUNK_ScriptEngine"),
    ("defcon6.rep", 0, "CHUNK_SidesList"),
    ("defcon6.rep", 300, "CHUNK_TeamFactory"),
    ("defcon6.rep", 300, "CHUNK_Players"),
    ("defcon6.rep", 300, "CHUNK_ScriptEngine"),
    ("defcon6.rep", 300, "CHUNK_SidesList"),
    ("macos_2p_vanilla_map.rep", 0, "CHUNK_Players"),
    ("macos_2p_vanilla_map.rep", 0, "CHUNK_ScriptEngine"),
    ("macos_2p_vanilla_map.rep", 0, "CHUNK_SidesList"),
    ("macos_2p_vanilla_map.rep", 300, "CHUNK_TeamFactory"),
    ("macos_2p_vanilla_map.rep", 300, "CHUNK_Players"),
    ("macos_2p_vanilla_map.rep", 300, "CHUNK_ScriptEngine"),
    ("macos_2p_vanilla_map.rep", 300, "CHUNK_SidesList"),
];

#[derive(Default)]
struct Reference {
    options: Option<String>,
    /// By frame: `(block, size, digest)` in file order.
    blocks: BTreeMap<u32, Vec<(&'static str, usize, u64)>>,
    drawables: BTreeMap<u32, i32>,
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

/// The port's files of one game at the recorded frames.
fn play(name: &str, game: &Reference) -> Option<BTreeMap<u32, Vec<u8>>> {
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
            saves.insert(frame, save_game(sim, parts, &inputs).expect("save"));
        });
        assert_ne!(session.frame(), before, "time is frozen at {before}");
    }
    Some(saves)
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
            let file = &saves[&frame];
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
