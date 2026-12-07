//! Shared by `golden_game_start.rs` and the other retail suites: finding the installed
//! game and replays, reading a replay's map, writing a started game as
//! `gen_game_start.cpp` writes the reference's, and the machine lock of the whole-game
//! runs.

use std::path::Path;
use std::sync::{Arc, OnceLock};

use zh_common::io::big_file_system::BigFileSystem;
use zh_common::io::recorder::{read_replay_header, GameOptions};
use zh_common::types::Relationship;
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::gamelogic::game_logic::{ReplayGameRules, StartParms};
#[allow(unused_imports)]
pub use zh_logic::gamelogic::start_files::percent_decode;
use zh_logic::gamelogic::start_files::{load_model_bones, start_parms};
use zh_logic::object::model_bones::ModelBoneCatalog;
use zh_logic::player::player_list::PlayerList;
use zh_logic::pathfinder::PathfindLayerEnum;
use zh_logic::player::team::TeamFactory;
use zh_logic::sim::{prelude::*, SimContext};

/// `(game directory, user data directory)`, when both exist.
pub fn retail_dirs() -> Option<(String, String)> {
    let dirs = zh_common::install_dirs::installed_dirs().map(|(game, user)| {
        (
            game.to_string_lossy().into_owned(),
            user.to_string_lossy().into_owned(),
        )
    });
    if dirs.is_none() {
        // Fails instead of skipping when ZH_REQUIRE_RETAIL=1.
        zh_common::retail_skip!("the game is not installed");
    }
    dirs
}

/// Takes this machine's turn for a whole-game run, on `$TMPDIR/zh_game_frames.lock`.
///
/// One game takes from one to over two gigabytes and a frame comparison about 5 GB.
/// Worktrees share a machine, and overlapping runs were killed for low memory, so
/// `golden_game_crc_long`, `golden_game_frames` and `golden_save_late` take turns.
/// `ZH_GAMES_NO_LOCK=1` does not wait, for a run with the memory to spare.
pub fn machine_lock() -> std::fs::File {
    let path = std::env::temp_dir().join("zh_game_frames.lock");
    let file = std::fs::File::create(&path).expect("lock file");
    if std::env::var_os("ZH_GAMES_NO_LOCK").is_some() {
        return file;
    }
    if file.try_lock().is_err() {
        eprintln!("waiting for another frame comparison ({})", path.display());
        file.lock().expect("lock");
    }
    file
}

/// The model bones of the installed game's templates, read once per process.
fn model_bones(fs: &BigFileSystem, loader: &GameDataLoader, game_dir: &str) -> Arc<ModelBoneCatalog> {
    static LOADED: OnceLock<Arc<ModelBoneCatalog>> = OnceLock::new();
    LOADED
        .get_or_init(|| load_model_bones(fs, loader, game_dir))
        .clone()
}

fn parms_for(
    fs: &BigFileSystem,
    loader: &GameDataLoader,
    options: GameOptions,
    game_dir: &str,
    user_dir: &str,
) -> Option<StartParms> {
    let mut parms = start_parms(fs, loader, options, game_dir, user_dir)?;
    parms.model_bones = Some(model_bones(fs, loader, game_dir));
    Some(parms)
}

/// What a playback of `replay` starts.
pub fn replay_parms(
    fs: &BigFileSystem,
    loader: &GameDataLoader,
    replay: &Path,
    game_dir: &str,
    user_dir: &str,
) -> Option<StartParms> {
    let bytes = std::fs::read(replay).ok()?;
    let rules = ReplayGameRules::new(loader);
    let (_, options) = read_replay_header(&bytes, &rules).expect("replay header");
    parms_for(fs, loader, options, game_dir, user_dir)
}

/// The game of an options string, with the first slot local.
pub fn options_parms(
    fs: &BigFileSystem,
    loader: &GameDataLoader,
    options: &str,
    game_dir: &str,
    user_dir: &str,
) -> Option<StartParms> {
    let rules = ReplayGameRules::new(loader);
    let mut options = GameOptions::parse(options.as_bytes(), &rules).expect("options string");
    options.local_slot = 0;
    parms_for(fs, loader, options, game_dir, user_dir)
}

fn bits(value: f32) -> String {
    format!("{:08x}", value.to_bits())
}

fn flags(count: i32, set: impl Fn(i32) -> bool) -> String {
    (0..count)
        .filter(|&i| set(i))
        .map(|i| format!("{i},"))
        .collect()
}

/// The rows `gen_game_start.cpp` writes, objects in id order.
pub fn dump(sim: &SimContext, players: &PlayerList, teams: &TeamFactory) -> Vec<String> {
    let mut out = vec![
        format!(
            "seed\t{}\t{:08x}",
            sim.world.rng.get_game_logic_random_seed(),
            sim.world.rng.get_game_logic_random_seed_crc()
        ),
        format!("game\t{}\t{}", sim.world.frame, sim.world.next_object_id),
    ];
    for i in 0..players.player_count() {
        let Some(p) = players.player(i) else {
            continue;
        };
        let (mut enemies, mut allies) = (0u32, 0u32);
        for j in 0..players.player_count() {
            let Some(team) = players.player(j).and_then(|o| o.default_team) else {
                continue;
            };
            match p.relationship(Some(team), Some(j)) {
                Relationship::Enemies => enemies |= 1 << j,
                Relationship::Allies => allies |= 1 << j,
                Relationship::Neutral => {}
            }
        }
        out.push(format!(
            "player\t{i}\t{}\t{}\t{}\t{}\t{enemies:04x}\t{allies:04x}",
            sim.rules.name_keys.key_to_name(p.name_key),
            p.side,
            sim.money_of(i),
            p.default_team.map_or(0, |t| t.0),
        ));
        for &prototype in &p.team_prototypes {
            let Some(proto) = teams.prototype(prototype) else {
                continue;
            };
            for team in &proto.instances {
                out.push(format!(
                    "team\t{}\t{}\t{}\t{i}\t{}\t{}\t{}",
                    team.id.0,
                    prototype,
                    proto.name,
                    u8::from(proto.singleton),
                    u8::from(team.active),
                    team.members.len(),
                ));
            }
        }
    }
    let mut objects: Vec<_> = sim
        .world
        .objects
        .world_iter()
        .filter_map(|slot| Some((sim.world.objects.id_of(slot)?, slot)))
        .collect();
    objects.sort_by_key(|&(id, _)| id.0);
    for (id, slot) in objects {
        let Some(o) = sim.world.objects.get(slot) else {
            continue;
        };
        let template = o
            .thing
            .template_override()
            .get_final(&sim.rules.thing_factory)
            .map_or("", |t| t.get_name());
        let team = o.team_id;
        let team_name = teams.prototype_of(team).map_or("", |p| p.name.as_str());
        let player = teams.controlling_player(team).unwrap_or(-1);
        let pos = o.thing.get_position();
        let (health, max_health) = if o.body_slot.is_some() {
            (sim.object_health(slot), sim.object_max_health(slot))
        } else {
            (0.0, 0.0)
        };
        let status = flags(
            zh_logic::rules::object_status_types::OBJECT_STATUS_COUNT as i32,
            |i| o.status.test(i) != 0,
        );
        let disabled = flags(
            zh_logic::rules::disabled_types::DISABLED_COUNT as i32,
            |i| o.disabled_mask.test(i) != 0,
        );
        out.push(format!(
            "obj\t{}\t{template}\t{}\t{team_name}\t{player}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{status}\t{disabled}\t{}\t{}",
            id.0,
            team.0,
            bits(pos.x),
            bits(pos.y),
            bits(pos.z),
            bits(o.thing.get_orientation()),
            o.layer as i32,
            bits(health),
            bits(max_health),
            bits(o.vision_range),
            // `getShroudClearingRange`: a structure under construction sees only itself.
            bits(sim.object_shroud_clearing_range(slot)),
        ));
    }
    dump_bridges(sim, &mut out);
    out
}

/// The terrain's bridges and the pathfind cells under each, two cells beyond its
/// bounds.
fn dump_bridges(sim: &SimContext, out: &mut Vec<String>) {
    let Some(bridges) = sim.bridge_list() else {
        return;
    };
    for (index, bridge) in bridges.iter().enumerate() {
        let g = &bridge.geometry;
        let towers = bridge.tower_ids.map(|id| id.0.to_string()).join(",");
        let points: Vec<String> = [
            g.from,
            g.to,
            g.from_left,
            g.from_right,
            g.to_left,
            g.to_right,
        ]
        .iter()
        .map(|p| format!("{}\t{}\t{}", bits(p.x), bits(p.y), bits(p.z)))
        .collect();
        out.push(format!(
            "bridge\t{index}\t{}\t{}\t{}\t{}\t{towers}\t{}",
            bridge.template_name,
            bridge.layer as i32,
            bridge.damage_state as i32,
            bridge.object_id.0,
            points.join("\t"),
        ));
        let x0 = (g.bounds.lo.x / 10.0) as i32 - 2;
        let y0 = (g.bounds.lo.y / 10.0) as i32 - 2;
        let nx = (g.bounds.hi.x / 10.0) as i32 + 3 - x0;
        let ny = (g.bounds.hi.y / 10.0) as i32 + 3 - y0;
        let mut cells = String::new();
        for y in y0..y0 + ny {
            for x in x0..x0 + nx {
                for layer in [bridge.layer, PathfindLayerEnum::Ground] {
                    let found = sim.world.pathfinder.as_ref().and_then(|pathfinder| {
                        let idx = pathfinder.get_cell(layer, x, y)?;
                        Some(pathfinder.map().grid().cell(idx))
                    });
                    match found {
                        Some(cell) => cells.push_str(&format!(
                            "{:x}{:x}",
                            cell.cell_type() as i32,
                            cell.connect_layer() as i32
                        )),
                        None => cells.push_str("--"),
                    }
                }
            }
        }
        out.push(format!("deck\t{index}\t{x0}\t{y0}\t{nx}\t{ny}\t{cells}"));
    }
}
