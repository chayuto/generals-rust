//! Every game of `docs/golden_vectors/GameStart.json` saves late in its play, where
//! it holds states that the frame 300 comparison of `golden_save_game` never meets,
//! and in a retail transfer build each file loads into a newly started game.
//! Nothing is compared with the reference here: a block that cannot be written or
//! read fails, and so does an object or module that saves other bytes than it loaded.
//!
//! The retail test needs the game and the replays, as `golden_save_game` does.
//! `SAVE_LATE_ONLY=<game.rep,...>` runs those games, `SAVE_LATE_FRAMES=<f,f,...>`
//! saves at other frames and `SAVE_LATE_JOBS` sets the number of threads.

#[path = "game_start_support/mod.rs"]
#[allow(dead_code)]
mod support;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use support::{options_parms, percent_decode, replay_parms, retail_dirs};
use zh_common::io::file::OsDiskFileHost;
use zh_common::io::recorder::ReplayReader;
use zh_common::types::DrawableId;
use zh_common::xfer::game_state::{CampaignState, SaveDate};
use zh_common::xfer::game_state_map::MapDirs;
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::ReplayGameRules;
use zh_logic::gamelogic::load_game::load_blocks;
use zh_logic::gamelogic::save_game::{save_game, SaveInputs};
use zh_logic::gamelogic::save_object::{save_object, ObjectSaveEnv};
use zh_logic::gamelogic::session::GameSession;

const STARTS: &str = include_str!("../../../docs/golden_vectors/GameStart.json");

/// The games whose commands the variant games replay.
const VARIANT_COMMANDS: &str = "macos_2p_vanilla_map.rep";

/// The frames saved at.
const FRAMES: [u32; 2] = [9000, 12000];

/// `GameMode::GAME_REPLAY`.
const GAME_REPLAY: i32 = 3;

/// `(game, options string)` of every game.
fn games() -> Vec<(String, Option<String>)> {
    STARTS
        .lines()
        .filter_map(|line| {
            let line = line.trim().strip_prefix('"')?;
            let mut words = line.split(' ');
            let name = words.next()?.to_owned();
            if words.next()? != "stage=end" {
                return None;
            }
            let options = words
                .find_map(|w| w.strip_prefix("options="))
                .map(percent_decode);
            Some((name, options))
        })
        .collect()
}

/// A started game, its map's path and bytes.
struct Started<'a> {
    session: GameSession<'a>,
    map_path: String,
    map: Vec<u8>,
}

/// Starts a game and hands it to `f`; `None` without the replay.
fn with_started<R>(
    game: &str,
    options: Option<&str>,
    (game_dir, user_dir): (&str, &str),
    f: impl FnOnce(&mut Started<'_>) -> R,
) -> Option<R> {
    let fs = mount_game_archives(&OsDiskFileHost, game_dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let replays = PathBuf::from(user_dir).join("Replays");
    let parms = match options {
        Some(options) => options_parms(&fs, &loader, options, game_dir, user_dir),
        None => replay_parms(&fs, &loader, &replays.join(game), game_dir, user_dir),
    }?;
    let commands = options.map_or(game, |_| VARIANT_COMMANDS);
    let bytes = std::fs::read(replays.join(commands)).ok()?;
    let rules = ReplayGameRules::new(&loader);
    let commands = ReplayReader::open(&bytes, &rules).expect("replay");
    let map = parms.map.clone();
    Some(f(&mut Started {
        session: GameSession::start(loader, parms, Some(commands)).expect("start"),
        map_path: map.path,
        map: map.bytes,
    }))
}

/// Saves between frames. A file's error names only the block, so the modules that
/// cannot be saved are listed by class first.
fn save(
    started: &mut Started<'_>,
    user_dir: &str,
    context: &str,
    failures: &mut Vec<String>,
) -> Option<Vec<u8>> {
    let user_save = format!("{user_dir}/Save/");
    let user_maps = format!("{user_dir}/Maps");
    let drawable_ids = BTreeMap::new();
    let inputs = SaveInputs {
        date: SaveDate::default(),
        description: Vec::new(),
        campaign: CampaignState::default(),
        map_path: &started.map_path,
        map: &started.map,
        dirs: MapDirs {
            save: &user_save,
            maps: "Maps",
            user_maps: &user_maps,
        },
        game_mode: GAME_REPLAY,
        drawable_id_counter: DrawableId(4321),
        drawable_ids: &drawable_ids,
        wide_chars_32: true,
    };
    let (sim, parts) = started.session.save_parts();
    let env = ObjectSaveEnv {
        teams: &*parts.teams,
        named_objects: &parts.named_objects[..],
        drawable_ids: &drawable_ids,
        difficulty_bonus: 0,
    };
    let slots: Vec<_> = sim.world.objects.world_iter().collect();
    let mut classes: BTreeMap<String, usize> = BTreeMap::new();
    for slot in slots {
        match save_object(sim, &env, slot) {
            Ok(object) => {
                for module in object.modules.iter().filter(|m| m.data.is_err()) {
                    *classes.entry(module.class.clone()).or_default() += 1;
                }
            }
            Err(error) => *classes.entry(format!("object: {error:?}")).or_default() += 1,
        }
    }
    if !classes.is_empty() {
        failures.push(format!("{context}: cannot save {classes:?}"));
    }
    match save_game(sim, parts, &inputs) {
        Ok(file) => Some(file),
        Err(error) => {
            failures.push(format!("{context}: {error:?}"));
            None
        }
    }
}

/// The failures of one game's saves; `None` without its replay.
fn save_late(
    game: &str,
    options: Option<&str>,
    frames: &[u32],
    dirs: (&str, &str),
) -> Option<Vec<String>> {
    with_started(game, options, dirs, |original| {
        let mut failures = Vec::new();
        for &frame in frames {
            while original.session.frame() < frame {
                let before = original.session.frame();
                original.session.step().expect("step");
                assert_ne!(original.session.frame(), before, "{game}: frozen at {before}");
            }
            let context = format!("{game} {frame}");
            let Some(file) = save(original, dirs.1, &context, &mut failures) else {
                continue;
            };
            // Only a retail transfer build loads the objects.
            if !cfg!(feature = "retail-xfer-save") {
                continue;
            }
            with_started(game, options, dirs, |loaded| {
                let map = loaded.map.clone();
                let (sim, parts) = loaded.session.save_parts();
                match load_blocks(sim, parts, &file, &map, true) {
                    Ok(read) => {
                        for (class, failure) in read.logic.expect("objects").failed {
                            let (count, first) = (failure.count, failure.first);
                            failures.push(format!("{context}: {class}: {count} ({first})"));
                        }
                    }
                    Err(error) => failures.push(format!("{context}: load: {error:?}")),
                }
            })
            .expect("the same game again");
        }
        failures
    })
}

/// One game takes over a gigabyte. Worktrees share a machine, so the runs take turns
/// with the frame comparison.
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
fn retail_games_save_late() {
    if cfg!(feature = "retail-crc") {
        return;
    }
    let Some((game_dir, user_dir)) = retail_dirs() else {
        return;
    };
    let _turn = machine_lock();
    let only = std::env::var("SAVE_LATE_ONLY").ok();
    let frames: Vec<u32> = std::env::var("SAVE_LATE_FRAMES").ok().map_or_else(
        || FRAMES.to_vec(),
        |list| list.split(',').map(|f| f.parse().expect("frame")).collect(),
    );
    let jobs: usize = std::env::var("SAVE_LATE_JOBS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3)
        .max(1);
    let chosen: Vec<_> = games()
        .into_iter()
        .filter(|(game, _)| only.as_ref().is_none_or(|o| o.split(',').any(|o| o == game)))
        .collect();
    assert!(!chosen.is_empty(), "no such game");
    let dirs = (game_dir.as_str(), user_dir.as_str());
    let next = AtomicUsize::new(0);
    let mut failures: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..jobs)
            .map(|_| {
                scope.spawn(|| {
                    let mut failures = Vec::new();
                    while let Some((game, options)) =
                        chosen.get(next.fetch_add(1, Ordering::Relaxed))
                    {
                        match save_late(game, options.as_deref(), &frames, dirs) {
                            Some(found) => failures.extend(found),
                            None => zh_common::retail_skip!("{game}: no replay"),
                        }
                    }
                    failures
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect()
    });
    failures.sort();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
