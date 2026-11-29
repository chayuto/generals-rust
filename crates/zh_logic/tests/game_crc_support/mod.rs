//! `GameLogic::getCRC` compared with the running reference engine, at the frames
//! where the engine computes one itself. `tests/cpp_harness/gen_game_crc.py`
//! recorded `docs/golden_vectors/GameCrc.json` (its header gives a line's layout;
//! the sections' own digests follow the list). `golden_game_frames.rs` plays the
//! games and hands every frame's CRC point here.
//!
//! The running values of a section include every section before it, so a section is
//! also compared by a digest of what it alone transferred, and an object by a digest
//! of what the object transferred. The reference's `deep` values are what its
//! `getCRC` returns (see `CrcStrings`); the `plain` values must follow.
//!
//! The port does not agree yet, so the comparison is a ratchet.
//! `game_crc_agreement.txt` holds, per game: for each section and for the totals the
//! first checkpoint frame at which the port differs (`-`: none), and `objects_ok`,
//! the number of object checkpoints whose own transfers match. A section may not
//! differ earlier, and `objects_ok` may not fall. `GAME_CRC_RATCHET=write`, with a
//! full run, rewrites the file. `GAME_CRC_DUMP=<dir>` writes the port's transfers,
//! laid out as the harness lays out the reference's.

use std::collections::BTreeMap;
use std::path::PathBuf;

use zh_logic::gamelogic::game_crc::{crc_due, game_crc, CrcChunk, CrcStrings, GameCrc};
use zh_logic::sim::SimContext;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/GameCrc.json");
const AGREEMENT: &str = include_str!("../game_crc_agreement.txt");
const AGREEMENT_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/game_crc_agreement.txt");

/// The last checkpoint recorded.
pub const LAST_CHECKPOINT: u32 = 3000;
const CHECKPOINTS: usize = 31;
const GAMES: usize = 24;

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

/// One checkpoint of the reference.
struct Reference {
    /// Running values after each section, `deep` then `plain`.
    deep: [u32; 5],
    plain: [u32; 5],
    /// `(object id, digest of its transfers)` in object list order.
    objects: Vec<(i32, u16)>,
    /// Digests of the transfers of the seed, partition, players, pathfinder, AI
    /// data and AI groups.
    own: [u32; 6],
}

fn hex(word: &str) -> u32 {
    u32::from_str_radix(word, 16).expect("hex")
}

/// Ids as `first-last` runs of consecutive falling or rising numbers.
fn ids(text: &str) -> Vec<i32> {
    let mut out = Vec::new();
    for run in text.split(',').filter(|r| *r != "-") {
        let (first, last) = run.split_once('-').unwrap_or((run, run));
        let first: i32 = first.parse().expect("id");
        let last: i32 = last.parse().expect("id");
        let step = if last >= first { 1 } else { -1 };
        let mut id = first;
        loop {
            out.push(id);
            if id == last {
                break;
            }
            id += step;
        }
    }
    out
}

fn reference() -> BTreeMap<(String, u32), Reference> {
    let mut out = BTreeMap::new();
    for line in GOLDEN.lines() {
        let Some(line) = line.trim().trim_end_matches(',').strip_prefix('"') else {
            continue;
        };
        let Some(line) = line.strip_suffix('"') else {
            continue;
        };
        let words: Vec<&str> = line.split(' ').collect();
        assert_eq!(words.len(), 20, "{line}");
        let five = |at: usize| std::array::from_fn(|i| hex(words[at + i]));
        let list = words[13];
        let ids = ids(words[12]);
        assert_eq!(list.len(), ids.len() * 4, "{line}");
        let objects = ids
            .into_iter()
            .enumerate()
            .map(|(i, id)| (id, hex(&list[i * 4..i * 4 + 4]) as u16))
            .collect();
        let frame: u32 = words[1].parse().expect("frame");
        let entry = Reference {
            deep: five(2),
            plain: five(7),
            objects,
            own: std::array::from_fn(|i| hex(words[14 + i])),
        };
        assert!(out.insert((words[0].to_owned(), frame), entry).is_none());
    }
    out
}

/// The low half of FNV-1a over the transfers in hex, each ended by a newline.
fn digest<'a>(chunks: impl Iterator<Item = &'a CrcChunk>) -> u32 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for chunk in chunks {
        let text: String = chunk.2.iter().map(|b| format!("{b:02x}")).collect();
        for byte in text.bytes().chain([b'\n']) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash as u32
}

fn sections(crc: &GameCrc) -> [u32; 5] {
    [
        crc.after_objects,
        crc.after_seed,
        crc.after_partition,
        crc.after_players,
        crc.after_ai,
    ]
}

/// One game's comparison, fed at every frame's CRC point.
pub struct CrcRun {
    game: String,
    reference: BTreeMap<(String, u32), Reference>,
    dump: Option<PathBuf>,
    /// The first differing checkpoint of each of [`FIELDS`].
    first: [Option<u32>; 9],
    objects_ok: u32,
    objects_all: u32,
    /// The first object that differs: `(frame, id, what)`.
    first_object: Option<(u32, i32, String)>,
    seen: Vec<u32>,
}

impl CrcRun {
    pub fn new(game: &str) -> Self {
        let dump = std::env::var("GAME_CRC_DUMP")
            .ok()
            .map(|dir| PathBuf::from(dir).join(game.trim_end_matches(".rep")));
        if let Some(dir) = &dump {
            std::fs::create_dir_all(dir).expect("dump directory");
        }
        Self {
            game: game.to_owned(),
            reference: reference(),
            dump,
            first: [None; 9],
            objects_ok: 0,
            objects_all: 0,
            first_object: None,
            seen: Vec::new(),
        }
    }

    pub fn observe(&mut self, sim: &SimContext) {
        let frame = sim.world.frame;
        // The recorded games are skirmishes: the solo cadence.
        if frame > LAST_CHECKPOINT || !crc_due(frame, None) {
            return;
        }
        let game = self.game.clone();
        let mut trace = Vec::new();
        let deep = game_crc(sim, CrcStrings::LengthPrefixed, Some(&mut trace))
            .unwrap_or_else(|e| panic!("{game} frame {frame}: {e:?}"));
        let plain = game_crc(sim, CrcStrings::Plain, None)
            .unwrap_or_else(|e| panic!("{game} frame {frame}: {e:?}"));
        if let Some(dir) = &self.dump {
            let rows: String = trace
                .iter()
                .map(|(section, key, bytes)| {
                    let text: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                    format!("{section}\t{key}\t{text}\n")
                })
                .collect();
            std::fs::write(dir.join(format!("f{frame:04}.chunks")), rows).expect("write dump");
        }
        let reference = self
            .reference
            .get(&(game.clone(), frame))
            .unwrap_or_else(|| panic!("{game}: no reference for frame {frame}"));
        self.seen.push(frame);

        let mut own: BTreeMap<u32, Vec<&CrcChunk>> = BTreeMap::new();
        for chunk in trace.iter().filter(|c| c.0 == "objects") {
            own.entry(chunk.1).or_default().push(chunk);
        }
        let of = |id: i32| {
            own.get(&(id as u32))
                .map(|chunks| digest(chunks.iter().copied()) as u16)
        };
        let port: Vec<i32> = deep.objects.iter().map(|o| o.0 .0).collect();
        let theirs: Vec<i32> = reference.objects.iter().map(|o| o.0).collect();
        self.objects_all += theirs.len() as u32;
        let mut differing = None;
        for &(id, expected) in &reference.objects {
            if of(id) == Some(expected) {
                self.objects_ok += 1;
            } else if differing.is_none() {
                let what = if of(id).is_some() {
                    "its transfers"
                } else {
                    "missing"
                };
                differing = Some((id, what.to_owned()));
            }
        }
        if differing.is_none() && port != theirs {
            let at = port
                .iter()
                .zip(&theirs)
                .position(|(a, b)| a != b)
                .unwrap_or(port.len().min(theirs.len()));
            let id = port.get(at).or_else(|| theirs.get(at)).copied().unwrap_or(0);
            differing = Some((id, "list order or count".to_owned()));
        }
        if self.first_object.is_none() {
            self.first_object = differing.clone().map(|(id, what)| (frame, id, what));
        }

        let section = |name: &str| digest(trace.iter().filter(|c| c.0 == name));
        // The AI section's parts are its keys 0, 1 and 2.
        let part = |key: u32| digest(trace.iter().filter(|c| c.0 == "ai" && c.1 == key));
        let found = [
            differing.is_some(),
            section("seed") != reference.own[0],
            section("partition") != reference.own[1],
            section("players") != reference.own[2],
            part(0) != reference.own[3],
            part(1) != reference.own[4],
            part(2) != reference.own[5],
            deep.total() != reference.deep[4],
            plain.total() != reference.plain[4],
        ];
        // Equal transfers must give equal running values, up to the first difference.
        let ai = found[4] || found[5] || found[6];
        for (i, differs) in found.into_iter().take(4).chain([ai]).enumerate() {
            if differs {
                break;
            }
            assert_eq!(sections(&deep)[i], reference.deep[i], "{game} {frame}");
            assert_eq!(sections(&plain)[i], reference.plain[i], "{game} {frame}");
        }
        for (first, differs) in self.first.iter_mut().zip(found) {
            if differs && first.is_none() {
                *first = Some(frame);
            }
        }
    }

    fn line(&self) -> String {
        let mut line = self.game.clone();
        for (name, first) in FIELDS.iter().zip(self.first) {
            match first {
                Some(frame) => line.push_str(&format!(" {name}={frame}")),
                None => line.push_str(&format!(" {name}=-")),
            }
        }
        line.push_str(&format!(" objects_ok={}", self.objects_ok));
        line
    }

    /// One line for the log: the ratchet's fields, and the first differing object.
    fn report(&self) -> String {
        let object = self.first_object.as_ref().map_or_else(
            || "no object differs".to_owned(),
            |(frame, id, what)| format!("first object {id} at {frame} ({what})"),
        );
        format!("{} of {}; {object}", self.line(), self.objects_all)
    }
}

/// `field=value` words, `-` counting as past every frame.
fn words(line: &str) -> BTreeMap<&str, u32> {
    line.split_whitespace()
        .skip(1)
        .map(|word| {
            let (field, value) = word.split_once('=').expect("field=value");
            (field, value.parse().unwrap_or(u32::MAX))
        })
        .collect()
}

/// Compares the runs with the ratchet, or rewrites it.
pub fn check(runs: &[CrcRun]) {
    for run in runs {
        eprintln!("crc {}", run.report());
        assert_eq!(run.seen.len(), CHECKPOINTS, "{}: checkpoints", run.game);
    }
    if std::env::var("GAME_CRC_RATCHET").is_ok_and(|v| v == "write") {
        assert_eq!(runs.len(), GAMES, "a partial run cannot rewrite the file");
        let head = "# Per game, the first CRC checkpoint at which each section differs\n\
                    # (`-`: none), and the object checkpoints that match. See\n\
                    # game_crc_support/mod.rs.\n";
        let lines: Vec<String> = runs.iter().map(CrcRun::line).collect();
        std::fs::write(AGREEMENT_PATH, format!("{head}{}\n", lines.join("\n")))
            .expect("write ratchet");
        return;
    }
    let mut worse = Vec::new();
    let mut better = Vec::new();
    for run in runs {
        let held = AGREEMENT
            .lines()
            .find(|l| l.split_whitespace().next() == Some(run.game.as_str()))
            .unwrap_or_else(|| panic!("{}: not in the CRC ratchet", run.game));
        let held = words(held);
        for (field, found) in words(&run.line()) {
            let expected = held[field];
            let report = format!(
                "{} {field}: found {found}, ratchet {expected}",
                run.game
            );
            if found < expected {
                worse.push(report);
            } else if found > expected {
                better.push(report);
            }
        }
    }
    if !better.is_empty() {
        eprintln!(
            "CRC agreement improved; record it with GAME_CRC_RATCHET=write:\n{}",
            better.join("\n")
        );
    }
    assert!(
        worse.is_empty(),
        "CRC agreement got worse:\n{}",
        worse.join("\n")
    );
}

#[test]
fn crc_cadence() {
    let due = |interval| -> Vec<u32> { (0..=250).filter(|&f| crc_due(f, interval)).collect() };
    assert_eq!(due(None), [0, 100, 200]);
    let network = due(Some(120));
    if cfg!(feature = "retail-crc") {
        assert_eq!(network, [120, 240]);
    } else {
        assert_eq!(network, [0, 120, 240]);
    }
    assert_eq!(due(Some(0)), [0u32; 0]);
}

#[test]
fn golden_crc_and_ratchet_list_every_game_and_checkpoint() {
    let reference = reference();
    assert_eq!(reference.len(), GAMES * CHECKPOINTS);
    let held: Vec<&str> = AGREEMENT.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(held.len(), GAMES);
    for line in held {
        let game = line.split_whitespace().next().expect("game");
        assert_eq!(words(line).len(), FIELDS.len() + 1, "{game}");
        for checkpoint in 0..CHECKPOINTS as u32 {
            let key = (game.to_owned(), checkpoint * 100);
            assert!(reference.contains_key(&key), "{game} {checkpoint}");
        }
    }
}
