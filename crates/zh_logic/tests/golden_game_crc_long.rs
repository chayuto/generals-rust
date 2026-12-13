//! `GameLogic::getCRC` compared with the running reference engine over every game's
//! whole replay, at each checkpoint the engine computes. It continues
//! `game_crc_support` (3000 frames, object by object) with one digest per section.
//! `tests/cpp_harness/gen_game_crc.py --long` recorded
//! `docs/golden_vectors/GameCrcLong.json` (its header gives a line's layout).
//!
//! The long run is skipped unless `ZH_LONG_CRC` is set: `ZH_LONG_CRC=1` compares
//! every game, `ZH_LONG_CRC=<a.rep>,<b.rep>` those named. Run it optimized:
//!
//! ```text
//! ZH_LONG_CRC=1 cargo test --release -p zh_logic --test golden_game_crc_long -- --nocapture
//! ```
//!
//! `ZH_LONG_CRC_JOBS` sets the threads (default 2). `ZH_LONG_CRC_DUMP=<dir>` writes
//! the port's transfers of every checkpoint, laid out as the harness's `.chunks`.
//!
//! The port does not agree yet, so the comparison is a ratchet.
//! `game_crc_long_agreement.txt` holds, per game and field, the first checkpoint at
//! which the port differs (`-`: none). A field may not differ earlier.
//! `ZH_LONG_CRC_RATCHET=write`, with every game, rewrites the file.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use zh_common::io::big_file_system::BigFileSystem;
use zh_common::io::file::OsDiskFileHost;
use zh_common::io::recorder::ReplayReader;
use zh_common::types::{DrawableId, Int, Real};
use zh_common::xfer::game_state::{read_blocks, CampaignState, SaveDate};
use zh_common::xfer::game_state_map::MapDirs;
use zh_logic::gamelogic::game_crc::{crc_due, game_crc, CrcChunk, CrcStrings};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::load_game::load_game;
use zh_logic::scripts::ScriptFade;
use zh_logic::gamelogic::save_game::SaveInputs;
use zh_logic::gamelogic::session::GameSession;
use zh_logic::sim::hidden_gaps::HiddenGaps;
use zh_logic::sim::SimContext;

// The start comparison uses all of it; this one only part.
#[allow(dead_code)]
#[path = "game_start_support/mod.rs"]
mod support;

use support::{machine_lock, options_parms, percent_decode, replay_parms, retail_dirs};

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/GameCrcLong.json");
/// The first 3000 frames, recorded in an earlier run.
const SHORT: &str = include_str!("../../../docs/golden_vectors/GameCrc.json");
/// The games and their options strings.
const STARTS: &str = include_str!("../../../docs/golden_vectors/GameStart.json");
const AGREEMENT: &str = include_str!("game_crc_long_agreement.txt");
const AGREEMENT_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/game_crc_long_agreement.txt"
);
const GAMES: usize = 24;
/// Variants play the commands of this replay.
const VARIANT_COMMANDS: &str = "macos_2p_vanilla_map.rep";
/// Updates without a counted frame after which a frozen game is given up on.
const FROZEN_LIMIT: u32 = 100_000;

/// What is compared at a checkpoint, in stream order, then the totals.
const FIELDS: [&str; 9] = [
    "objects",
    "seed",
    "partition",
    "players",
    "pathfinder",
    "aidata",
    "aigroups",
    "total",
    "plain_total",
];

/// One checkpoint of one game.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Row {
    /// Running values after each section, `deep` then `plain`.
    deep: [u32; 5],
    plain: [u32; 5],
    /// The objects: their count, their ids and their own transfers.
    count: u32,
    ids: u32,
    objects: u32,
    /// Digests of the transfers of the seed, partition, players, pathfinder, AI
    /// data and AI groups.
    own: [u32; 6],
}

fn hex(word: &str) -> u32 {
    u32::from_str_radix(word, 16).expect("hex")
}

/// The words of every quoted line of a golden file.
fn lines(text: &str) -> impl Iterator<Item = Vec<&str>> {
    text.lines().filter_map(|line| {
        let line = line.trim().trim_end_matches(',').strip_prefix('"')?;
        Some(line.strip_suffix('"')?.split(' ').collect())
    })
}

/// A recorded line: `<game> <frame>` and the fields of [`Row`].
fn row_of(words: &[&str]) -> (u32, Row) {
    assert_eq!(words.len(), 21, "{words:?}");
    let row = Row {
        deep: std::array::from_fn(|i| hex(words[2 + i])),
        plain: std::array::from_fn(|i| hex(words[7 + i])),
        count: words[12].parse().expect("count"),
        ids: hex(words[13]),
        objects: hex(words[14]),
        own: std::array::from_fn(|i| hex(words[15 + i])),
    };
    (words[1].parse().expect("frame"), row)
}

fn reference() -> BTreeMap<String, BTreeMap<u32, Row>> {
    let mut out: BTreeMap<String, BTreeMap<u32, Row>> = BTreeMap::new();
    for words in lines(GOLDEN) {
        let (frame, row) = row_of(&words);
        let game = out.entry(words[0].to_owned()).or_default();
        assert!(game.insert(frame, row).is_none(), "{words:?}");
    }
    out
}

/// The games `tests/cpp_harness/gen_games.py record` wrote, one file each, or those
/// of another generator in `ZH_GEN_DIR` (`gen_orders.py`: `generated_orders`).
fn generated_dir() -> PathBuf {
    match std::env::var("ZH_GEN_DIR") {
        Ok(dir) => PathBuf::from(dir),
        Err(_) => {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/golden_vectors/generated")
        }
    }
}

/// A generated game's own replay, when its generator wrote one into `ZH_GEN_REPLAYS`
/// (`gen_orders.py`: the human's orders); otherwise the game plays the commands of
/// [`VARIANT_COMMANDS`].
fn generated_replay(game: &str) -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var("ZH_GEN_REPLAYS").ok()?).join(game);
    path.is_file().then_some(path)
}

/// `(options string, checkpoints)` of a generated game's file.
fn generated_game(name: &str) -> Option<(String, BTreeMap<u32, Row>)> {
    let text = std::fs::read_to_string(generated_dir().join(format!("{name}.json"))).ok()?;
    let options = text.lines().find_map(|l| {
        l.trim()
            .strip_prefix("\"options\": \"")?
            .strip_suffix("\",")
            .map(str::to_owned)
    })?;
    let rows = lines(&text)
        .filter(|words| words[0].ends_with(".rep"))
        .map(|words| row_of(&words))
        .collect();
    Some((options, rows))
}

/// The low half of FNV-1a.
fn fnv(bytes: impl Iterator<Item = u8>) -> u32 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash as u32
}

/// A transfer as the harness writes it: its bytes in hex, ended by a newline.
fn chunk_text(chunk: &CrcChunk) -> impl Iterator<Item = u8> + '_ {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    chunk
        .2
        .iter()
        .flat_map(|&b| [DIGITS[usize::from(b >> 4)], DIGITS[usize::from(b & 15)]])
        .chain([b'\n'])
}

fn id_digest(ids: impl Iterator<Item = i32>) -> u32 {
    fnv(ids.flat_map(|id| format!("{id}\n").into_bytes()))
}

fn port_row(sim: &SimContext, trace: &mut Vec<CrcChunk>) -> Result<Row, String> {
    trace.clear();
    let deep = game_crc(sim, CrcStrings::LengthPrefixed, Some(trace))
        .map_err(|e| format!("CRC: {e:?}"))?;
    let plain = game_crc(sim, CrcStrings::Plain, None).map_err(|e| format!("CRC: {e:?}"))?;
    let mut own: BTreeMap<u32, Vec<&CrcChunk>> = BTreeMap::new();
    for chunk in trace.iter().filter(|c| c.0 == "objects") {
        own.entry(chunk.1).or_default().push(chunk);
    }
    let objects = fnv(deep
        .objects
        .iter()
        .filter_map(|o| own.get(&(o.0 .0 as u32)))
        .flatten()
        .flat_map(|c| chunk_text(c)));
    let section = |name: &str| fnv(trace.iter().filter(|c| c.0 == name).flat_map(chunk_text));
    // The AI section's parts are its keys 0, 1 and 2.
    let part = |key: u32| {
        fnv(trace
            .iter()
            .filter(|c| c.0 == "ai" && c.1 == key)
            .flat_map(chunk_text))
    };
    Ok(Row {
        deep: [
            deep.after_objects,
            deep.after_seed,
            deep.after_partition,
            deep.after_players,
            deep.after_ai,
        ],
        plain: [
            plain.after_objects,
            plain.after_seed,
            plain.after_partition,
            plain.after_players,
            plain.after_ai,
        ],
        count: deep.objects.len() as u32,
        ids: id_digest(deep.objects.iter().map(|o| o.0 .0)),
        objects,
        own: [
            section("seed"),
            section("partition"),
            section("players"),
            part(0),
            part(1),
            part(2),
        ],
    })
}

/// Which of [`FIELDS`] differ.
fn differences(port: &Row, theirs: &Row) -> [bool; 9] {
    let own = |i: usize| port.own[i] != theirs.own[i];
    [
        (port.count, port.ids, port.objects) != (theirs.count, theirs.ids, theirs.objects),
        own(0),
        own(1),
        own(2),
        own(3),
        own(4),
        own(5),
        port.deep != theirs.deep,
        port.plain != theirs.plain,
    ]
}

/// The replay with its last command, `MSG_CLEAR_GAME_DATA`, and the header's frame
/// count moved to `end` when that is later, as `gen_games.py` does for the engine.
/// The recorded games end before `end`, so nothing else changes.
fn extend_replay(mut bytes: Vec<u8>, end: u32) -> Vec<u8> {
    let frames = u32::from_le_bytes(bytes[14..18].try_into().expect("header"));
    // The recorded games stop at or before the replay's own end, and are not touched.
    if end <= frames + 200 {
        return bytes;
    }
    // frame, type 27, player 2, no argument types.
    let mut tail = Vec::new();
    for word in [frames, 27, 2] {
        tail.extend(word.to_le_bytes());
    }
    tail.push(0);
    assert!(bytes.ends_with(&tail), "the replay does not end as expected");
    let at = bytes.len() - tail.len();
    bytes[at..at + 4].copy_from_slice(&end.to_le_bytes());
    bytes[14..18].copy_from_slice(&end.to_le_bytes());
    bytes
}

/// One game's result.
struct Found {
    /// The first differing checkpoint of each of [`FIELDS`].
    first: [Option<u32>; 9],
    /// The checkpoints at which nothing differs.
    equal: usize,
    /// Why the port stopped before the last checkpoint.
    stopped: Option<String>,
    /// The hidden gaps the game reached (`zh_logic::sim::hidden_gaps`): a refused
    /// re-entrant module call nothing accounts for, or a seam answered by a constant.
    gaps: HiddenGaps,
}

/// A started game and the map it was started on (a save keeps the map).
struct Started<'r> {
    session: GameSession<'r>,
    map_path: String,
    map: Vec<u8>,
}

/// Starts the game, with the replay extended as `extend_replay` does up to `last + 200`,
/// and hands it to `f`; `None` when it cannot be started.
fn with_game<T>(
    fs: &BigFileSystem,
    game: &str,
    options: Option<&str>,
    (game_dir, user_dir): (&str, &str),
    last: u32,
    f: impl FnOnce(&mut Started<'_>) -> T,
) -> Option<T> {
    let mut loader = GameDataLoader::new();
    loader.load_startup(fs);
    let replays = PathBuf::from(user_dir).join("Replays");
    let parms = match options {
        Some(options) => options_parms(fs, &loader, options, game_dir, user_dir),
        None => replay_parms(fs, &loader, &replays.join(game), game_dir, user_dir),
    }?;
    let commands = options.map_or(game, |_| VARIANT_COMMANDS);
    let own = options.and_then(|_| generated_replay(game));
    let bytes = std::fs::read(own.unwrap_or_else(|| replays.join(commands))).ok()?;
    // A generated game may play on past the commands' end (see `extend_replay`).
    let bytes = extend_replay(bytes, last + 200);
    let rules = ReplayGameRules::new(&loader);
    let commands = ReplayReader::open(&bytes, &rules).expect("replay");
    let map = parms.map.clone();
    let mut started = Started {
        session: GameSession::start(loader, parms, Some(commands)).expect("start"),
        map_path: map.path,
        map: map.bytes,
    };
    Some(f(&mut started))
}

/// Plays from the session's frame to the last checkpoint, comparing each with the
/// reference's. `before` sees the game at the start of each frame.
fn play(
    session: &mut GameSession<'_>,
    game: &str,
    last: u32,
    reference: &BTreeMap<u32, Row>,
    mut before: impl FnMut(&mut GameSession<'_>),
) -> Found {
    let dump = std::env::var("ZH_LONG_CRC_DUMP")
        .ok()
        .map(|dir| PathBuf::from(dir).join(game.trim_end_matches(".rep")));
    if let Some(dir) = &dump {
        std::fs::create_dir_all(dir).expect("dump directory");
    }
    let from = session.frame();
    let expected = reference.range(from..=last).count();
    let mut first = [None; 9];
    let mut equal = 0;
    let mut seen = 0;
    let mut stopped = None;
    let mut trace = Vec::new();
    let mut frozen = 0;
    while session.frame() <= last && stopped.is_none() {
        let before_frame = session.frame();
        let stepped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            before(session);
            session.step_observed(|sim| {
                let frame = sim.world.frame;
                // The recorded games are skirmishes: the solo cadence.
                if frame > last || !crc_due(frame, None) {
                    return;
                }
                let port = match port_row(sim, &mut trace) {
                    Ok(row) => row,
                    Err(why) => {
                        stopped = Some(format!("frame {frame}: {why}"));
                        return;
                    }
                };
                if let Some(dir) = &dump {
                    let rows: String = trace
                        .iter()
                        .map(|c| {
                            let text: String = chunk_text(c).map(char::from).collect();
                            format!("{}\t{}\t{text}", c.0, c.1)
                        })
                        .collect();
                    std::fs::write(dir.join(format!("f{frame:04}.chunks")), rows)
                        .expect("write dump");
                }
                let theirs = reference
                    .get(&frame)
                    .unwrap_or_else(|| panic!("{game}: no reference for frame {frame}"));
                let found = differences(&port, theirs);
                seen += 1;
                equal += usize::from(!found.contains(&true));
                for (first, differs) in first.iter_mut().zip(found) {
                    if differs && first.is_none() {
                        *first = Some(frame);
                    }
                }
            });
        }));
        // Nothing here reads the client event logs: empty them each frame, as `zh-sim`
        // does, so that a long game does not carry them all (review finding 5).
        session.state.sim.world.drain_client_events();
        if stepped.is_err() {
            stopped = Some(format!("panic in frame {before_frame}"));
        }
        frozen = if session.frame() == before_frame {
            frozen + 1
        } else {
            0
        };
        if frozen == FROZEN_LIMIT {
            stopped = Some(format!("time stayed frozen at frame {before_frame}"));
        }
    }
    if stopped.is_none() {
        assert_eq!(seen, expected, "{game}: checkpoints");
    } else {
        // What was not reached counts as differing from the next checkpoint on.
        let next = reference.range(from..).nth(seen).map(|(f, _)| *f);
        for first in &mut first {
            *first = first.or(next);
        }
    }
    Found {
        first,
        equal,
        stopped,
        gaps: HiddenGaps::of(&session.state.sim),
    }
}

fn compare(
    game: &str,
    options: Option<&str>,
    dirs: (&str, &str),
    reference: &BTreeMap<u32, Row>,
) -> Option<Found> {
    let fs = mount_game_archives(&OsDiskFileHost, dirs.0);
    let last = *reference.keys().next_back().expect("checkpoints");
    with_game(&fs, game, options, dirs, last, |started| {
        play(&mut started.session, game, last, reference, |_| {})
    })
}

/// The frames at which a game is saved: a quarter, a half and three quarters of the way
/// to its last checkpoint, each down to a multiple of a hundred frames.
fn save_frames(last: u32) -> [u32; 3] {
    [1, 2, 3].map(|k| last * k / 4 / 100 * 100)
}

/// The mode of the game for the save's `GameStateMap` block: a replay.
const GAME_REPLAY: i32 = 3;

/// `GameState::saveGame` of the session as it stands.
fn save_of(
    session: &mut GameSession<'_>,
    (map_path, map): (&str, &[u8]),
    user_dir: &str,
) -> Vec<u8> {
    let drawable_ids = BTreeMap::new();
    let user_save = format!("{user_dir}/Save/");
    let user_maps = format!("{user_dir}/Maps");
    let inputs = SaveInputs {
        date: SaveDate::default(),
        description: Vec::new(),
        campaign: CampaignState::default(),
        map_path,
        map,
        dirs: MapDirs {
            save: &user_save,
            maps: "Maps",
            user_maps: &user_maps,
        },
        game_mode: GAME_REPLAY,
        skirmish: None,
        drawable_id_counter: DrawableId(4321),
        drawable_ids: &drawable_ids,
        wide_chars_32: true,
    };
    session.save(&inputs).expect("save")
}

/// Every object's record, for a probe to compare beyond the save.
fn objects_debug(session: &mut GameSession<'_>) -> String {
    let (sim, _) = session.save_parts();
    let objects = &sim.world.objects;
    objects
        .world_iter()
        .filter_map(|slot| Some(format!("{:?} {:#?}\n", objects.id_of(slot)?, objects.get(slot)?)))
        .collect()
}

/// The first block (and byte of it) at which two saves differ.
fn first_block_difference(a: &[u8], b: &[u8]) -> Option<String> {
    let (Ok(a), Ok(b)) = (read_blocks(a), read_blocks(b)) else {
        return Some("unreadable".to_owned());
    };
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        if x.0 != y.0 {
            return Some(format!("block{i}:{}!={}", x.0, y.0));
        }
        if x.1 != y.1 {
            let at = x
                .1
                .iter()
                .zip(y.1)
                .position(|(p, q)| p != q)
                .unwrap_or_else(|| x.1.len().min(y.1.len()));
            return Some(format!("{}@{at}/{}vs{}", x.0, x.1.len(), y.1.len()));
        }
    }
    (a.len() != b.len()).then(|| format!("blocks:{}vs{}", a.len(), b.len()))
}

/// The script engine's fade as `ScriptEngine::xfer` writes it.
type Fade = (ScriptFade, Real, Real, Real, Int, Int, Int, Int);

fn fade_of(session: &mut GameSession<'_>) -> Fade {
    let (_, parts) = session.save_parts();
    let e = &parts.scripts.engine;
    (
        e.fade,
        e.min_fade,
        e.max_fade,
        e.cur_fade_value,
        e.cur_fade_frame,
        e.fade_frames_increase,
        e.fade_frames_hold,
        e.fade_frames_decrease,
    )
}

/// Puts back what the reference's load changes without that being state of the game, so
/// that a save after a load can be compared with the one it was loaded from: the fade of
/// the screen (`ScriptEngine::xfer` starts a fade in from black when none is active).
/// (The order of each player's upgrades, which `Player::xfer` changes, an exact load
/// keeps as the file had it.)
fn undo_reference_load_changes(session: &mut GameSession<'_>, fade: Fade) {
    let (_, parts) = session.save_parts();
    let e = &mut parts.scripts.engine;
    (
        e.fade,
        e.min_fade,
        e.max_fade,
        e.cur_fade_value,
        e.cur_fade_frame,
        e.fade_frames_increase,
        e.fade_frames_hold,
        e.fade_frames_decrease,
    ) = fade;
}

/// What one game's three saves came to.
struct SaveTrial {
    /// The game played with its saves taken, against the engine's digests.
    base: Found,
    /// Per save frame: how the saved bytes differ after a load and a save again
    /// (`None`: they do not), and the continued game against the engine's digests (`None`:
    /// the load was refused).
    saves: Vec<(u32, Option<String>, Option<Found>)>,
}

/// Plays a game to its end saving it at three frames, then loads each save into a fresh
/// game, saves it again and plays it on.
fn save_and_continue(
    game: &str,
    options: &str,
    dirs: (&str, &str),
    reference: &BTreeMap<u32, Row>,
) -> Option<SaveTrial> {
    let fs = mount_game_archives(&OsDiskFileHost, dirs.0);
    let full = *reference.keys().next_back().expect("checkpoints");
    // `ZH_GEN_SAVE_FRAMES=a,b,c` and `ZH_GEN_SAVE_UNTIL=n` shorten a run being debugged.
    let env_number = |name: &str| -> Option<u32> { std::env::var(name).ok().and_then(|v| v.parse().ok()) };
    let last = env_number("ZH_GEN_SAVE_UNTIL").unwrap_or(full);
    let frames: Vec<u32> = match std::env::var("ZH_GEN_SAVE_FRAMES") {
        Ok(list) => list.split(',').filter_map(|n| n.parse().ok()).collect(),
        Err(_) => save_frames(last).to_vec(),
    };
    let dump = std::env::var("ZH_GEN_SAVES_DUMP").ok();
    // `ZH_GEN_SAVES_PROBE=a,b` saves both games at those frames too and prints where the
    // continued game's save first differs from the unsaved game's.
    let probes: Vec<u32> = std::env::var("ZH_GEN_SAVES_PROBE")
        .map(|list| list.split(',').filter_map(|n| n.parse().ok()).collect())
        .unwrap_or_default();
    let mut probed: BTreeMap<u32, Vec<u8>> = BTreeMap::new();
    let mut files: BTreeMap<u32, (Vec<u8>, Fade)> = BTreeMap::new();
    let base = with_game(&fs, game, Some(options), dirs, full, |started| {
        let (path, map) = (&started.map_path, &started.map);
        play(&mut started.session, game, last, reference, |session| {
            let at = session.frame();
            if frames.contains(&at) {
                let file = save_of(session, (path, map), dirs.1);
                files.insert(at, (file, fade_of(session)));
            }
            if probes.contains(&at) {
                probed.insert(at, save_of(session, (path, map), dirs.1));
                if let Some(dir) = &dump {
                    let stem = format!("{dir}/{}_probe{at}", game.trim_end_matches(".rep"));
                    std::fs::write(format!("{stem}.unsaved.dbg"), objects_debug(session))
                        .expect("dump");
                }
            }
        })
    })?;
    let mut saves = Vec::new();
    if base.first.iter().all(Option::is_none) && base.stopped.is_none() {
        for (&n, (file, fade)) in &files {
            let tried = with_game(&fs, game, Some(options), dirs, full, |started| {
                let map = started.map.clone();
                if let Some(dir) = &dump {
                    let stem = format!("{dir}/{}_{n}", game.trim_end_matches(".rep"));
                    std::fs::write(format!("{stem}.save"), file).expect("dump");
                }
                let loaded = {
                    let (sim, parts) = started.session.save_parts();
                    load_game(sim, parts, file, &map, true)
                };
                if let Err(error) = loaded {
                    return (Some(format!("load refused: {error:?}")), None);
                }
                undo_reference_load_changes(&mut started.session, *fade);
                started.session.skip_replay_to(n);
                let again = save_of(&mut started.session, (&started.map_path, &map), dirs.1);
                let differs = first_block_difference(file, &again);
                if let Some(dir) = &dump {
                    let stem = format!("{dir}/{}_{n}", game.trim_end_matches(".rep"));
                    std::fs::write(format!("{stem}.again"), &again).expect("dump");
                }
                // `ZH_LONG_CRC_DUMP` keeps the continued game's checkpoints apart.
                let name = format!("{game}.load{n}");
                let path = started.map_path.clone();
                let found = play(&mut started.session, &name, last, reference, |session| {
                    let at = session.frame();
                    let Some(unsaved) = probed.get(&at).filter(|_| at > n) else {
                        return;
                    };
                    let file = save_of(session, (&path, &map), dirs.1);
                    let differs = first_block_difference(unsaved, &file);
                    eprintln!("probe {game} load{n} at {at}: {}", differs.as_deref().unwrap_or("same"));
                    if let Some(dir) = &dump {
                        let stem = format!("{dir}/{}_{n}_probe{at}", game.trim_end_matches(".rep"));
                        std::fs::write(format!("{stem}.unsaved"), unsaved).expect("dump");
                        std::fs::write(format!("{stem}.loaded"), &file).expect("dump");
                        let stem = format!("{dir}/{}_probe{at}", game.trim_end_matches(".rep"));
                        std::fs::write(format!("{stem}.load{n}.dbg"), objects_debug(session))
                            .expect("dump");
                    }
                });
                (differs, Some(found))
            });
            let (differs, found) = tried?;
            saves.push((n, differs, found));
        }
    }
    Some(SaveTrial { base, saves })
}

/// One line per game for `gen_games.py saves` to read: `saves <game> base=<ok|what>` and
/// per save frame `<n>:<bytes ok|first differing block>:<ok|first differing frame>`.
fn save_line(game: &str, trial: &SaveTrial) -> String {
    let base = &trial.base;
    let mut line = format!("saves {game} ");
    if let Some(why) = &base.stopped {
        line.push_str(&format!("base=stopped({why})"));
    } else if let Some(frame) = base.first.iter().flatten().min() {
        line.push_str(&format!("base=differs@{frame}"));
    } else {
        line.push_str("base=ok");
    }
    for (n, differs, found) in &trial.saves {
        let continued = match found {
            None => "refused".to_owned(),
            Some(f) if f.stopped.is_some() => format!("stopped({})", f.stopped.as_deref().unwrap_or("")),
            Some(f) => f.first.iter().flatten().min().map_or("ok".to_owned(), |frame| {
                // The fields that differ at the first differing checkpoint.
                let fields: Vec<_> = FIELDS
                    .iter()
                    .zip(&f.first)
                    .filter(|(_, at)| **at == Some(*frame))
                    .map(|(name, _)| *name)
                    .collect();
                format!("differs@{frame}({})", fields.join("+"))
            }),
        };
        line.push_str(&format!(
            " {n}:{}:{continued}",
            differs.as_deref().unwrap_or("ok")
        ));
    }
    line
}

/// `(game, options string)` of every game, in the order of the start comparison.
fn games() -> Vec<(String, Option<String>)> {
    lines(STARTS)
        .filter(|words| words.get(1) == Some(&"stage=end"))
        .map(|words| {
            let options = words
                .iter()
                .find_map(|w| w.strip_prefix("options="))
                .map(percent_decode);
            (words[0].to_owned(), options)
        })
        .collect()
}

fn line(game: &str, first: &[Option<u32>; 9]) -> String {
    let mut line = game.to_owned();
    for (name, first) in FIELDS.iter().zip(first) {
        match first {
            Some(frame) => line.push_str(&format!(" {name}={frame}")),
            None => line.push_str(&format!(" {name}=-")),
        }
    }
    line
}

/// `field=value` words, `-` counting as past every frame.
fn values(line: &str) -> BTreeMap<&str, u32> {
    line.split_whitespace()
        .skip(1)
        .map(|word| {
            let (field, value) = word.split_once('=').expect("field=value");
            (field, value.parse().unwrap_or(u32::MAX))
        })
        .collect()
}

fn held(game: &str) -> BTreeMap<&'static str, u32> {
    let line = AGREEMENT
        .lines()
        .find(|l| l.split_whitespace().next() == Some(game))
        .unwrap_or_else(|| panic!("{game}: not in the long CRC ratchet"));
    values(line)
}

/// Every game has each checkpoint to its end and a ratchet line, and the first 3000
/// frames are those of the object by object recording.
#[test]
fn golden_long_crc_lists_every_game_and_checkpoint() {
    let reference = reference();
    assert_eq!(reference.len(), GAMES);
    for (game, _) in games() {
        let rows = &reference[&game];
        let frames: Vec<u32> = rows.keys().copied().collect();
        assert!(frames.len() > 31, "{game}: {}", frames.len());
        let expected: Vec<u32> = (0..frames.len() as u32).map(|i| i * 100).collect();
        assert_eq!(frames, expected, "{game}");
        assert_eq!(held(&game).len(), FIELDS.len(), "{game}");
    }
    let mut checked = 0;
    for words in lines(SHORT) {
        let frame: u32 = words[1].parse().expect("frame");
        let row = &reference[words[0]][&frame];
        let ids: Vec<i32> = words[12]
            .split(',')
            .filter(|r| *r != "-")
            .flat_map(|run| {
                let (a, b) = run.split_once('-').unwrap_or((run, run));
                let a: i32 = a.parse().expect("id");
                let b: i32 = b.parse().expect("id");
                let step = if b >= a { 1 } else { -1 };
                (0..=(b - a).abs()).map(move |i| a + step * i)
            })
            .collect();
        let at = |i: usize| hex(words[i]);
        assert_eq!(row.deep, std::array::from_fn(|i| at(2 + i)), "{words:?}");
        assert_eq!(row.plain, std::array::from_fn(|i| at(7 + i)), "{words:?}");
        assert_eq!(row.own, std::array::from_fn(|i| at(14 + i)), "{words:?}");
        assert_eq!(row.count as usize, ids.len(), "{words:?}");
        assert_eq!(row.ids, id_digest(ids.into_iter()), "{words:?}");
        checked += 1;
    }
    assert_eq!(checked, GAMES * 31);
}

/// One game's line of the report (`gen_games.py compare` reads it).
fn summary(game: &str, rows: &BTreeMap<u32, Row>, found: &Found) -> String {
    let last = *rows.keys().next_back().expect("checkpoints");
    // The last checkpoint before the first difference of any field.
    let through = found
        .first
        .iter()
        .flatten()
        .min()
        .map_or(Some(last), |f| f.checked_sub(100));
    format!(
        "long crc {}; through {} of {last}, {} of {} checkpoints equal{}{}",
        line(game, &found.first),
        through.map_or_else(|| "none".to_owned(), |f| f.to_string()),
        found.equal,
        rows.len(),
        found
            .gaps
            .row_text()
            .map_or_else(String::new, |text| format!("; gaps: {text}")),
        found
            .stopped
            .as_ref()
            .map_or_else(String::new, |why| format!("; stopped: {why}")),
    )
}

#[test]
fn retail_whole_replays_match_the_ratchet() {
    let Ok(wanted) = std::env::var("ZH_LONG_CRC") else {
        eprintln!("skipped: set ZH_LONG_CRC=1 to compare the whole replays");
        return;
    };
    let Some((game_dir, user_dir)) = retail_dirs() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let chosen: Vec<(String, Option<String>)> = games()
        .into_iter()
        .filter(|(game, _)| wanted == "1" || wanted.split(',').any(|w| w == game))
        .collect();
    assert!(!chosen.is_empty(), "ZH_LONG_CRC names no game: {wanted}");
    let _turn = machine_lock();
    let reference = reference();
    let dirs = (game_dir.as_str(), user_dir.as_str());
    let jobs = std::env::var("ZH_LONG_CRC_JOBS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2)
        .max(1);
    let next = AtomicUsize::new(0);
    let mut results: Vec<(usize, Option<Found>)> = std::thread::scope(|scope| {
        let work = || {
            let mut done = Vec::new();
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some((game, options)) = chosen.get(at) else {
                    return done;
                };
                let found = compare(game, options.as_deref(), dirs, &reference[game]);
                done.push((at, found));
            }
        };
        let workers: Vec<_> = (0..jobs).map(|_| scope.spawn(work)).collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    results.sort_by_key(|r| r.0);

    let mut worse = Vec::new();
    let mut better = Vec::new();
    let mut written = Vec::new();
    let mut gapped = Vec::new();
    for (at, found) in results {
        let game = &chosen[at].0;
        let Some(found) = found else {
            zh_common::retail_skip!("{game} is not installed");
            continue;
        };
        let rows = &reference[game];
        eprintln!("{}", summary(game, rows, &found));
        gapped.extend(found.gaps.offenders().into_iter().map(|o| format!("{game}: {o}")));
        let current = line(game, &found.first);
        for (field, found) in values(&current) {
            let expected = AGREEMENT
                .lines()
                .any(|l| l.split_whitespace().next() == Some(game.as_str()))
                .then(|| held(game)[field]);
            let report = format!("{game} {field}: found {found}, ratchet {expected:?}");
            match expected {
                None => worse.push(report),
                Some(e) if found < e => worse.push(report),
                Some(e) if found > e => better.push(report),
                Some(_) => {}
            }
        }
        written.push(current);
    }
    if std::env::var("ZH_LONG_CRC_RATCHET").is_ok_and(|v| v == "write") {
        assert_eq!(
            written.len(),
            GAMES,
            "a partial run cannot rewrite the file"
        );
        let head =
            "# Per game, the first CRC checkpoint of the whole replay at which each section\n\
                    # differs (`-`: none). See golden_game_crc_long.rs.\n";
        std::fs::write(AGREEMENT_PATH, format!("{head}{}\n", written.join("\n")))
            .expect("write ratchet");
        return;
    }
    if !better.is_empty() {
        eprintln!(
            "CRC agreement improved; record it with ZH_LONG_CRC_RATCHET=write:\n{}",
            better.join("\n")
        );
    }
    assert!(
        worse.is_empty(),
        "CRC agreement got worse:\n{}",
        worse.join("\n")
    );
    // As for the generated games: every game is reported first (the 2026-12-06
    // review, finding 2).
    assert!(
        gapped.is_empty(),
        "recorded games reached hidden gaps:\n{}",
        gapped.join("\n")
    );
}

/// A recorded game: its file name, options string and checkpoints.
type Recorded = (String, String, BTreeMap<u32, Row>);

/// The generated games `var` names (`1`: all), with the installed game's directories.
fn selected(var: &str) -> Option<(String, String, Vec<Recorded>)> {
    let Ok(wanted) = std::env::var(var) else {
        eprintln!("skipped: set {var}=1 to use the generated games");
        return None;
    };
    selected_from(var, &wanted)
}

/// [`selected`] of a list given here: `1` for all, else names joined by commas.
fn selected_from(var: &str, wanted: &str) -> Option<(String, String, Vec<Recorded>)> {
    let Some((game_dir, user_dir)) = retail_dirs() else {
        zh_common::retail_skip!("the game is not installed");
        return None;
    };
    let names: Vec<String> = if wanted == "1" {
        let mut all: Vec<String> = std::fs::read_dir(generated_dir())
            .expect("no generated games recorded")
            .filter_map(|e| {
                let name = e.ok()?.file_name().into_string().ok()?;
                name.strip_suffix(".json").map(str::to_owned)
            })
            .collect();
        all.sort();
        all
    } else {
        wanted.split(',').map(str::to_owned).collect()
    };
    let games: Vec<Recorded> = names
        .iter()
        .filter_map(|name| {
            let found = generated_game(name);
            if found.is_none() {
                eprintln!("skipped: {name} is not recorded");
            }
            found.map(|(options, rows)| (format!("{name}.rep"), options, rows))
        })
        .collect();
    assert!(!games.is_empty(), "{var} names no recorded game");
    Some((game_dir, user_dir, games))
}

/// The threads of the comparisons.
fn jobs() -> usize {
    std::env::var("ZH_LONG_CRC_JOBS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2)
        .max(1)
}

/// Runs `one` on every game, `jobs()` at a time.
fn for_each_game(games: &[Recorded], one: impl Fn(&Recorded) + Sync) {
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let work = || loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(game) = games.get(at) else {
                return;
            };
            one(game);
        };
        let workers: Vec<_> = (0..jobs()).map(|_| scope.spawn(work)).collect();
        for worker in workers {
            worker.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
        }
    });
}

/// The generated games (`tests/cpp_harness/gen_games.py`), compared and reported but
/// not ratcheted: `ZH_GEN_CRC=1` takes every file of `docs/golden_vectors/generated`,
/// `ZH_GEN_CRC=g1_000,g1_001` those named. `gen_games.py compare` runs this and
/// prints the table; `gen_orders.py compare` runs it on its own folder and replays
/// (`ZH_GEN_DIR`, `ZH_GEN_REPLAYS`).
///
/// A game that reaches a hidden gap (`zh_logic::sim::hidden_gaps`: a refused re-entrant
/// module call with no C++ reason, or an AI seam answered by a constant) fails the test
/// after every game has been reported; its line says `; gaps: N <offenders>`.
#[test]
fn generated_games_are_reported() {
    let Some((game_dir, user_dir, games)) = selected("ZH_GEN_CRC") else {
        return;
    };
    let _turn = machine_lock();
    let dirs = (game_dir.as_str(), user_dir.as_str());
    let reached = std::sync::Mutex::new(Vec::new());
    for_each_game(&games, |(game, options, rows)| {
        match compare(game, Some(options), dirs, rows) {
            Some(found) => {
                eprintln!("{}", summary(game, rows, &found));
                for offender in found.gaps.offenders() {
                    reached.lock().expect("gaps").push(format!("{game}: {offender}"));
                }
            }
            None => eprintln!("skipped: {game} could not be started"),
        }
    });
    let mut reached = reached.into_inner().expect("gaps");
    reached.sort();
    assert!(
        reached.is_empty(),
        "generated games reached hidden gaps:\n{}",
        reached.join("\n")
    );
}

/// Saving a generated game at a quarter, a half and three quarters of its length, loading
/// each save into a fresh game and playing on must keep every checkpoint equal to the
/// engine's, and saving again right after the load must give the same blocks.
/// `ZH_GEN_SAVES=1` (or names, as `ZH_GEN_CRC`); `gen_games.py saves` runs this and prints
/// the table.
#[test]
fn generated_games_save_and_continue() {
    let Some((game_dir, user_dir, games)) = selected("ZH_GEN_SAVES") else {
        return;
    };
    let _turn = machine_lock();
    let dirs = (game_dir.as_str(), user_dir.as_str());
    for_each_game(&games, |(game, options, rows)| {
        match save_and_continue(game, options, dirs, rows) {
            Some(trial) => eprintln!("{}", save_line(game, &trial)),
            None => eprintln!("skipped: {game} could not be started"),
        }
    });
}

/// The games the merge gate saves and plays on: short games of every faction and
/// general, each saved at its three checkpoints, all of which play on matching.
/// g1_035, g1_051, g1_086, g1_113, g1_123, g1_034, g1_057, g1_102, g1_118, g1_134,
/// g1_175, g1_156, g1_117, g1_133, g1_163, g1_058, g1_132, g1_138, g2_054 and g2_044 each
/// found a save defect (g1_163 three, g1_132 two);
/// g1_134 also brings the Tank and Superweapon
/// Generals and g1_175 a human player among eight. These seed-1 games also pass and
/// are left out for time
/// (2026-12-05): g1_031, g1_043, g1_059, g1_075, g1_077, g1_079, g1_091, g1_093,
/// g1_096, g1_099, g1_103, g1_105, g1_106, g1_130, g1_144, g1_145, g1_151, g1_160,
/// g1_165;
/// (2026-12-06) g1_008 and g1_104, gate games until then; games of 3 to 8 players:
/// g1_010, g1_011, g1_013, g1_022, g1_032, g1_074, g1_082, g1_158, g1_016, g1_018,
/// g1_036, g1_039, g1_048, g1_085, g1_107, g1_124, g1_141, g1_152; and these long games
/// with air forces, whose jets' last commands named waypoints: g1_014, g1_025, g1_030,
/// g1_097, g1_178;
/// (2026-12-10) the shortest games not tried before: g1_173, g1_182, g1_183, g1_193,
/// g1_194, g1_196, g1_198, g1_044, g1_046, g1_049, g1_078, g1_095, g1_110, g1_111, g1_125,
/// g1_162, g1_168, g1_174, g1_184, g1_019, g1_021, g1_026, g1_050, g1_062, g1_068, g1_072,
/// g1_080, g1_100, g1_101; then g1_109, g1_116, g1_122, g1_129, g1_140, g1_148, g1_164,
/// g1_176, g1_187, g1_188, g1_191, g1_195, g1_015, g1_023, g1_024, g1_027, g1_029, g1_033,
/// g1_037, g1_042, g1_052, g1_054, g1_055, g1_069, g1_083, g1_088, g1_098, g1_128, g1_139,
/// g1_149, g1_154, g1_155, g1_166, g1_167, g1_185, g1_047, and g1_020, which found the same
/// defect as g1_163; then g1_053, g1_061, g1_084, g1_094, g1_108, g1_112, g1_115, g1_127,
/// g1_135, g1_136, g1_142, g1_143, g1_157, g1_159, g1_170, g1_177, g1_179, g1_180, g1_181,
/// g1_190, g1_017, g1_040, g1_071, g1_073, g1_120, g1_169, g1_172, g1_189, g1_003, g1_012,
/// g1_041, g1_063, g1_064, g1_065; then g1_066, g1_067, g1_090, g1_092, g1_131, g1_137,
/// g1_161, g1_171, g1_009, g1_038, g1_045, g1_060, g1_076, g1_114, g1_121, g1_126, g1_146,
/// g1_153, g1_192, g1_000, g1_006, g1_056, g1_089, g1_119, g1_150, g1_199, g1_070, g1_087,
/// g1_186, g1_147, g1_197, g1_081. Every seed-1 game passes all three saves, and every seed-2 game (2026-12-10).
const GATE_SAVE_GAMES: &str =
    "g1_001,g1_002,g1_004,g1_005,g1_007,g1_028,g1_175,g1_035,g1_051,g1_086,g1_134,g1_113,g1_123,\
     g1_034,g1_057,g1_102,g1_118,g1_156,g1_117,g1_133,g1_163,\
     g1_058,g1_132,g1_138,g2_054,g2_044";

/// [`generated_games_save_and_continue`] over [`GATE_SAVE_GAMES`], failing on any
/// save that differs after a load or plays on differently. `ZH_GEN_SAVES_GATE=1`
/// runs it (`ZH_LONG_CRC_JOBS` games at a time).
#[test]
fn generated_games_save_gate() {
    if std::env::var_os("ZH_GEN_SAVES_GATE").is_none() {
        eprintln!("skipped: set ZH_GEN_SAVES_GATE=1 to save and play on the gate's games");
        return;
    }
    let Some((game_dir, user_dir, games)) = selected_from("ZH_GEN_SAVES_GATE", GATE_SAVE_GAMES) else {
        return;
    };
    let _turn = machine_lock();
    let dirs = (game_dir.as_str(), user_dir.as_str());
    let failed = std::sync::Mutex::new(Vec::new());
    for_each_game(&games, |(game, options, rows)| {
        let line = match save_and_continue(game, options, dirs, rows) {
            Some(trial) => {
                let line = save_line(game, &trial);
                let good = trial.base.stopped.is_none()
                    && trial.base.first.iter().all(Option::is_none)
                    && trial.saves.len() == 3
                    && trial.saves.iter().all(|(_, differs, found)| {
                        differs.is_none()
                            && found.as_ref().is_some_and(|f| {
                                f.stopped.is_none() && f.first.iter().all(Option::is_none)
                            })
                    });
                if !good {
                    failed.lock().expect("lock").push(line.clone());
                }
                // A loaded game runs the post-load rebuilds, which a fresh game does
                // not: its gaps count too (the 2026-12-06 review, finding 2).
                let played = std::iter::once(("whole game".to_owned(), &trial.base)).chain(
                    trial.saves.iter().filter_map(|(at, _, found)| {
                        found.as_ref().map(|f| (format!("loaded at {at}"), f))
                    }),
                );
                for (which, found) in played {
                    for offender in found.gaps.offenders() {
                        failed.lock().expect("lock").push(format!("{game} ({which}): {offender}"));
                    }
                }
                line
            }
            None => {
                failed.lock().expect("lock").push(format!("{game} could not be started"));
                format!("skipped: {game} could not be started")
            }
        };
        eprintln!("{line}");
    });
    let failed = failed.into_inner().expect("lock");
    assert!(failed.is_empty(), "saves that do not play on:\n{}", failed.join("\n"));
}
