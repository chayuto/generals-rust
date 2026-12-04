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

use zh_common::io::file::OsDiskFileHost;
use zh_common::io::recorder::ReplayReader;
use zh_logic::gamelogic::game_crc::{crc_due, game_crc, CrcChunk, CrcStrings};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::session::GameSession;
use zh_logic::sim::SimContext;

// The start comparison uses all of it; this one only part.
#[allow(dead_code)]
#[path = "game_start_support/mod.rs"]
mod support;

use support::{options_parms, percent_decode, replay_parms, retail_dirs};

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
}

fn compare(
    game: &str,
    options: Option<&str>,
    (game_dir, user_dir): (&str, &str),
    reference: &BTreeMap<u32, Row>,
) -> Option<Found> {
    let fs = mount_game_archives(&OsDiskFileHost, game_dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let replays = PathBuf::from(user_dir).join("Replays");
    let parms = match options {
        Some(options) => options_parms(&fs, &loader, options, game_dir, user_dir),
        None => replay_parms(&fs, &loader, &replays.join(game), game_dir, user_dir),
    }?;
    let commands = options.map_or(game, |_| VARIANT_COMMANDS);
    let own = options.and_then(|_| generated_replay(game));
    let bytes = std::fs::read(own.unwrap_or_else(|| replays.join(commands))).ok()?;
    let last = *reference.keys().next_back().expect("checkpoints");
    // A generated game may play on past the commands' end (see `extend_replay`).
    let bytes = extend_replay(bytes, last + 200);
    let rules = ReplayGameRules::new(&loader);
    let commands = ReplayReader::open(&bytes, &rules).expect("replay");
    let mut session = GameSession::start(loader, parms, Some(commands)).expect("start");

    let dump = std::env::var("ZH_LONG_CRC_DUMP")
        .ok()
        .map(|dir| PathBuf::from(dir).join(game.trim_end_matches(".rep")));
    if let Some(dir) = &dump {
        std::fs::create_dir_all(dir).expect("dump directory");
    }
    let mut first = [None; 9];
    let mut equal = 0;
    let mut seen = 0;
    let mut stopped = None;
    let mut trace = Vec::new();
    let mut frozen = 0;
    while session.frame() <= last && stopped.is_none() {
        let before = session.frame();
        let stepped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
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
        if stepped.is_err() {
            stopped = Some(format!("panic in frame {before}"));
        }
        frozen = if session.frame() == before {
            frozen + 1
        } else {
            0
        };
        if frozen == FROZEN_LIMIT {
            stopped = Some(format!("time stayed frozen at frame {before}"));
        }
    }
    if stopped.is_none() {
        assert_eq!(seen, reference.len(), "{game}: checkpoints");
    } else {
        // What was not reached counts as differing from the next checkpoint on.
        let next = reference.keys().nth(seen).copied();
        for first in &mut first {
            *first = first.or(next);
        }
    }
    Some(Found {
        first,
        equal,
        stopped,
    })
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
        "long crc {}; through {} of {last}, {} of {} checkpoints equal{}",
        line(game, &found.first),
        through.map_or_else(|| "none".to_owned(), |f| f.to_string()),
        found.equal,
        rows.len(),
        found
            .stopped
            .as_ref()
            .map_or_else(String::new, |why| format!("; stopped: {why}")),
    )
}

/// A whole game needs up to 2.5 GB, so this takes the frame comparison's turn.
fn machine_lock() -> std::fs::File {
    let path = std::env::temp_dir().join("zh_game_frames.lock");
    let file = std::fs::File::create(&path).expect("lock file");
    if file.try_lock().is_err() {
        eprintln!("waiting for another frame comparison ({})", path.display());
        file.lock().expect("lock");
    }
    file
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
    for (at, found) in results {
        let game = &chosen[at].0;
        let Some(found) = found else {
            zh_common::retail_skip!("{game} is not installed");
            continue;
        };
        let rows = &reference[game];
        eprintln!("{}", summary(game, rows, &found));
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
}

/// The generated games (`tests/cpp_harness/gen_games.py`), compared and reported but
/// not ratcheted: `ZH_GEN_CRC=1` takes every file of `docs/golden_vectors/generated`,
/// `ZH_GEN_CRC=g1_000,g1_001` those named. `gen_games.py compare` runs this and
/// prints the table; `gen_orders.py compare` runs it on its own folder and replays
/// (`ZH_GEN_DIR`, `ZH_GEN_REPLAYS`).
#[test]
fn generated_games_are_reported() {
    let Ok(wanted) = std::env::var("ZH_GEN_CRC") else {
        eprintln!("skipped: set ZH_GEN_CRC=1 to compare the generated games");
        return;
    };
    let Some((game_dir, user_dir)) = retail_dirs() else {
        zh_common::retail_skip!("the game is not installed");
        return;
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
    let games: Vec<(String, String, BTreeMap<u32, Row>)> = names
        .iter()
        .filter_map(|name| {
            let found = generated_game(name);
            if found.is_none() {
                eprintln!("skipped: {name} is not recorded");
            }
            found.map(|(options, rows)| (format!("{name}.rep"), options, rows))
        })
        .collect();
    assert!(!games.is_empty(), "ZH_GEN_CRC names no recorded game");
    let _turn = machine_lock();
    let dirs = (game_dir.as_str(), user_dir.as_str());
    let jobs = std::env::var("ZH_LONG_CRC_JOBS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2)
        .max(1);
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let work = || loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some((game, options, rows)) = games.get(at) else {
                return;
            };
            match compare(game, Some(options), dirs, rows) {
                Some(found) => eprintln!("{}", summary(game, rows, &found)),
                None => eprintln!("skipped: {game} could not be started"),
            }
        };
        let workers: Vec<_> = (0..jobs).map(|_| scope.spawn(work)).collect();
        for worker in workers {
            worker.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
        }
    });
}
