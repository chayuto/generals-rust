//! Saving a running game against the stock engine's saved game, block by block
//! (`tests/cpp_harness/gen_save_game.py`, `docs/golden_vectors/SaveGame.json`).
//!
//! The objects of `CHUNK_GameLogic` are compared one by one against
//! `docs/golden_vectors/SaveGameObjects.json`; `SAVE_GAME_TRACE=1` names each object
//! and module that differs. With `--features retail-xfer-save` the modules are written
//! in the versions the reference writes.
//!
//! The retail test needs the game (`ZH_DIR`, default `$HOME/Games/generalszh`) and
//! the replays of the user data directory (`ZH_USER_DIR`); without them it does
//! nothing. `SAVE_GAME_DUMP=<dir>` writes the port's files there, to be compared
//! with the reference's. A retail CRC or transfer build writes other bytes.

use crate::game_start_support as support;

use std::collections::BTreeMap;

use support::{options_parms, percent_decode, replay_parms, retail_dirs};
use zh_common::io::file::OsDiskFileHost;
use zh_common::io::recorder::ReplayReader;
use zh_common::types::DrawableId;
use zh_common::xfer::game_state::{read_blocks, CampaignState, SaveDate, SAVE_LOAD_BLOCKS};
use zh_common::xfer::game_state_map::MapDirs;
use zh_common::xfer::{Snapshot, Xfer, XferSave};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::save_extra::EXTRA_BLOCK;
use zh_logic::gamelogic::save_game::{save_game, SaveInputs, UNWRITTEN_BLOCKS};
use zh_logic::gamelogic::save_object::{save_object, ObjectSaveEnv, SavedObject};
use zh_logic::gamelogic::session::GameSession;
use zh_logic::sim::SimContext;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SaveGame.json");

/// `GameMode::GAME_REPLAY`.
const GAME_REPLAY: i32 = 3;

/// Blocks the port writes that still differ from the reference's: `(game, frame,
/// block)`. The test fails when this list is wrong either way.
#[cfg(feature = "retail-xfer-save")]
const DIFFERENT: &[(&str, u32, &str)] = &[
    ("alpine_assault.rep", 0, "CHUNK_GameLogic"),
    ("alpine_assault.rep", 300, "CHUNK_GameLogic"),
    ("macos_2p_vanilla_map.rep", 0, "CHUNK_GameLogic"),
    ("macos_2p_vanilla_map.rep", 300, "CHUNK_GameLogic"),
];

#[cfg(not(feature = "retail-xfer-save"))]
const DIFFERENT: &[(&str, u32, &str)] = &[];

/// Module classes whose blocks differ or that cannot be saved, with the number of
/// blocks. The test fails when this list is wrong either way.
#[cfg(feature = "retail-xfer-save")]
const DIFFERENT_MODULES: &[(&str, usize)] = &[
    ("DozerAIUpdate", 1),
    ("StealthUpdate", 18),
    ("WorkerAIUpdate", 2),
];

/// A default build saves newer versions of some modules, which the reference does
/// not write.
#[cfg(not(feature = "retail-xfer-save"))]
const DIFFERENT_MODULES: &[(&str, usize)] = &[
    ("AIUpdateInterface", 29),
    ("DozerAIUpdate", 12),
    ("FlammableUpdate", 287),
    ("ModuleTag_FiringTrackerHelper", 43),
    ("PoisonedBehavior", 5),
    ("StealthUpdate", 18),
    ("WorkerAIUpdate", 5),
];

#[derive(Default)]
struct Reference {
    options: Option<String>,
    /// By frame: `(block, size, digest)` in file order.
    blocks: BTreeMap<u32, Vec<(&'static str, usize, u64)>>,
    drawables: BTreeMap<u32, i32>,
    /// By frame and part of `CHUNK_GameLogic` (what precedes the first object, the
    /// table ids of the objects, what follows the last): size and digest.
    logic_parts: BTreeMap<(u32, &'static str), (usize, u64)>,
}

/// `CHUNK_GameLogic` taken apart as `gen_save_game.py` does.
struct LogicBlock<'a> {
    header: &'a [u8],
    ids: Vec<u8>,
    objects: Vec<&'a [u8]>,
    tail: &'a [u8],
}

fn logic_block(payload: &[u8]) -> LogicBlock<'_> {
    let word = |at: usize| u32::from_le_bytes(payload[at..at + 4].try_into().expect("word"));
    // Version, frame, then the table of contents: a version, a count, entries.
    let mut at = 10;
    for _ in 0..word(6) {
        at += 1 + usize::from(payload[at]) + 2;
    }
    let count = word(at);
    at += 4;
    let header = &payload[..at];
    let mut ids = Vec::new();
    let mut objects = Vec::new();
    for _ in 0..count {
        ids.extend_from_slice(&payload[at..at + 2]);
        let size = word(at + 2) as usize;
        objects.push(&payload[at + 6..at + 6 + size]);
        at += 6 + size;
    }
    LogicBlock {
        header,
        ids,
        objects,
        tail: &payload[at..],
    }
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
                let size = words[4].parse().expect("size");
                let digest = u64::from_str_radix(words[5], 16).expect("digest");
                game.logic_parts.insert((frame, words[3]), (size, digest));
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

const OBJECTS: &str = include_str!("../../../../docs/golden_vectors/SaveGameObjects.json");

/// One object of `CHUNK_GameLogic`: its drawable id, then the size and digest of
/// the object without its module blocks and of each module block.
struct ObjectRow {
    drawable: u32,
    core: (usize, u64),
    modules: Vec<(usize, u64)>,
}

/// The objects of each game and frame, in the order the reference saves them.
type ObjectRows = BTreeMap<(&'static str, u32), Vec<ObjectRow>>;

fn reference_objects() -> ObjectRows {
    let mut objects = ObjectRows::new();
    for line in OBJECTS.lines() {
        let Some(row) = line.trim().trim_end_matches(',').strip_prefix('"') else {
            continue;
        };
        let words: Vec<&'static str> = row.trim_end_matches('"').split(' ').collect();
        if !words[0].ends_with(".rep") {
            continue;
        }
        let value = |word: &str| u64::from_str_radix(word, 16).expect("digest");
        let rows = objects
            .entry((words[0], words[1].parse().expect("frame")))
            .or_default();
        assert_eq!(rows.len(), words[2].parse::<usize>().expect("index"));
        rows.push(ObjectRow {
            drawable: words[3].parse().expect("drawable"),
            core: (words[4].parse().expect("size"), value(words[5])),
            modules: words[6..]
                .iter()
                .map(|w| {
                    let (size, hex) = w.split_once(':').expect("module");
                    (size.parse().expect("size"), value(hex))
                })
                .collect(),
        });
    }
    objects
}

fn digest(data: &[u8]) -> (usize, u64) {
    (data.len(), fnv(data))
}

/// Rewrites what a default build saves newer than the reference in an object:
/// `ExperienceTracker` version 2 is version 1 and the trainable flag.
fn retail_object(object: &mut SavedObject, tracker: &[u8]) {
    if cfg!(feature = "retail-xfer-save") {
        return;
    }
    fn replace(data: &mut Vec<u8>, from: &[u8], to: &[u8]) {
        let at = data.windows(from.len()).position(|w| w == from);
        let at = at.expect("record");
        data.splice(at..at + from.len(), to.iter().copied());
    }
    let mut retail = tracker[..tracker.len() - 1].to_vec();
    retail[0] = 1;
    replace(&mut object.head, tracker, &retail);
}

/// The objects as the port saves them, in the order of the logic's object list.
fn saved_objects(sim: &mut SimContext, env: &ObjectSaveEnv<'_>) -> Vec<SavedObject> {
    let slots: Vec<_> = sim.world.objects.world_iter().collect();
    slots
        .into_iter()
        .map(|slot| {
            let mut copy = sim.world.objects.get(slot).expect("object").clone();
            let tracker = written(&mut copy.experience_tracker);
            let mut object = save_object(sim, env, slot).expect("object");
            retail_object(&mut object, &tracker);
            object
        })
        .collect()
}

/// How the objects compare: how many there are and how many differ outside their
/// modules, and by module class how many modules differ or cannot be saved.
#[derive(Debug, Default)]
struct ObjectReport {
    objects: usize,
    cores: usize,
    modules: usize,
    matching_modules: usize,
    classes: BTreeMap<String, usize>,
}

fn compare_objects(report: &mut ObjectReport, saved: &[SavedObject], rows: &[ObjectRow]) {
    let trace = std::env::var_os("SAVE_GAME_TRACE").is_some();
    assert_eq!(saved.len(), rows.len(), "object count");
    for (index, (object, row)) in saved.iter().zip(rows).enumerate() {
        report.objects += 1;
        let mut core = XferSave::new();
        core.xfer_user(&mut object.head.clone()).expect("head");
        for module in &object.modules {
            core.xfer_ascii_string(&mut module.tag.clone())
                .expect("tag");
        }
        core.xfer_user(&mut object.tail.clone()).expect("tail");
        let core = core.into_bytes();
        if digest(&core) != row.core {
            report.cores += 1;
            if trace {
                let (size, expected) = (core.len(), row.core.0);
                println!("object {index}: core {size} bytes, reference {expected}");
            }
        }
        assert_eq!(object.modules.len(), row.modules.len(), "object {index}");
        for (module, &expected) in object.modules.iter().zip(&row.modules) {
            report.modules += 1;
            match &module.data {
                Ok(data) if digest(data) == expected => report.matching_modules += 1,
                data => {
                    if trace {
                        let size = data.as_ref().map(Vec::len);
                        let (class, expected) = (&module.class, expected.0);
                        println!("object {index} {class}: {size:?}, reference {expected}");
                    }
                    *report.classes.entry(module.class.clone()).or_default() += 1;
                }
            }
        }
    }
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

/// A save, the records of its players and its objects.
type Saved = (Vec<u8>, Vec<PlayerRecords>, Vec<SavedObject>);

/// The port's files of one game at the recorded frames.
fn play(name: &str, game: &Reference, objects: &ObjectRows) -> Option<BTreeMap<u32, Saved>> {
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
            let rows = objects
                .iter()
                .find(|((game, at), _)| *game == name && *at == frame)
                .map(|(_, rows)| rows)
                .expect("objects of the frame");
            let drawable_ids = sim
                .world
                .objects
                .world_iter()
                .zip(rows)
                .filter_map(|(slot, row)| {
                    let id = sim.world.objects.id_of(slot)?;
                    Some((id, DrawableId(row.drawable as i32)))
                })
                .collect();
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
                skirmish: None,
                drawable_id_counter: DrawableId(drawables),
                drawable_ids: &drawable_ids,
                // The reference ran on macOS.
                wide_chars_32: true,
            };
            let env = ObjectSaveEnv {
                teams: &*parts.teams,
                named_objects: &parts.named_objects[..],
                drawable_ids: &drawable_ids,
                difficulty_bonus: u8::from(parts.scripts.engine.objects_receive_difficulty_bonus),
            };
            let saved = saved_objects(sim, &env);
            let file = save_game(sim, parts, &inputs).expect("save");
            saves.insert(frame, (file, player_records(sim), saved));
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
        let found = payload[from..]
            .windows(record.len())
            .position(|w| w == record);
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
    let object_rows = reference_objects();
    let mut objects = ObjectReport::default();
    for (name, game) in reference() {
        let Some(saves) = play(name, &game, &object_rows) else {
            return;
        };
        for (&frame, blocks) in &game.blocks {
            let (file, records, saved) = &saves[&frame];
            if std::env::var_os("SAVE_GAME_TRACE").is_some() {
                println!("-- {name} {frame}");
            }
            compare_objects(&mut objects, saved, &object_rows[&(name, frame)]);
            if let Some(dir) = &dump {
                let stem = name.trim_end_matches(".rep");
                std::fs::write(format!("{dir}/{stem}.f{frame:04}.sav"), file).expect("dump");
            }
            // The port's own last block has no counterpart in the reference's file.
            let mut written = read_blocks(file).expect("framing");
            assert_eq!(written.pop().map(|b| b.0), Some(EXTRA_BLOCK.to_owned()));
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
                if token == "CHUNK_GameLogic" {
                    let block = logic_block(&payload);
                    let mut header = block.header.to_vec();
                    let mut ids = block.ids.clone();
                    let mut logic_objects = block.objects.clone();
                    if !cfg!(feature = "retail-xfer-save") {
                        // Version 11 differs from the reference's 10 in the order of
                        // the objects.
                        assert_eq!(header[0], 11);
                        header[0] = 10;
                        ids = ids.chunks(2).rev().flatten().copied().collect();
                        logic_objects.reverse();
                    }
                    let parts = [
                        ("logic-header", &header[..]),
                        ("logic-ids", &ids[..]),
                        ("logic-tail", block.tail),
                    ];
                    for (part, data) in parts {
                        let (size, digest) = game.logic_parts[&(frame, part)];
                        if data.len() != size || fnv(data) != digest {
                            different.push((name, frame, part));
                            report.push(format!(
                                "{name} {frame} {part}: {} bytes, reference {size}",
                                data.len()
                            ));
                        }
                    }
                    // The block holds the objects that were compared one by one.
                    assert_eq!(logic_objects.len(), saved.len(), "{name} {frame}");
                    if cfg!(feature = "retail-xfer-save") {
                        for (index, (object, data)) in saved.iter().zip(logic_objects).enumerate() {
                            let mut alone = XferSave::new();
                            object.xfer(&mut alone).expect("object");
                            assert_eq!(data, alone.into_bytes(), "{name} {frame} {index}");
                        }
                    } else {
                        // A default build's module versions are its own, so the whole
                        // block cannot be the reference's.
                        continue;
                    }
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
    println!("{objects:#?}");
    assert_eq!(
        objects.cores, 0,
        "objects that differ outside their modules"
    );
    let classes: Vec<_> = objects
        .classes
        .iter()
        .map(|(c, &n)| (c.as_str(), n))
        .collect();
    assert_eq!(
        classes, DIFFERENT_MODULES,
        "module classes that differ changed"
    );
    let known: Vec<_> = DIFFERENT.to_vec();
    assert_eq!(
        different,
        known,
        "blocks that differ changed:\n{}",
        report.join("\n")
    );
}
