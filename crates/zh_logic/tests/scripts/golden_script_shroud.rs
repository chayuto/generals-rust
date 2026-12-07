//! The script reveals and shrouds against the reference
//! (`tests/cpp_harness/gen_script_shroud.cpp`): after each action, the cells whose
//! shroud levels it changed.

use crate::script_host;

use script_host::Making;
use zh_common::core::dict::Dict;
use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Bool, Int, Real};
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::TeamFactory;
use zh_logic::scripts::script_types::action_type as at;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::SimContext;
use zh_logic::spatial::sides_list::SidesList;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SCRIPT_SHROUD.json");
/// The neutral player is named `""` here. Players 1 and 3 are human.
const PLAYERS: [&str; 4] = ["", "Alpha", "Bravo", "Charlie"];
const CELLS: usize = 100;

const INI: &str = "PlayerTemplate FactionCivilian\n  Side = Civilian\nEnd\n\
PlayerTemplate FactionAmerica\n  Side = America\nEnd\n";

struct Game {
    sim: SimContext,
    stores: StartupStores,
    teams: TeamFactory,
    scripts: GameScripts,
    waypoints: Vec<(String, Coord3D)>,
    levels: Vec<[(i16, i16); PLAYERS.len()]>,
}

fn game() -> Game {
    let mut loader = GameDataLoader::new();
    loader.load_bytes("sh.ini", INI.as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    let mut sim = SimContext {
        rules: loader.rules,
        ..SimContext::new()
    };
    let stores = loader.stores;
    sim.init_partition(
        100.0,
        Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1000.0, 1000.0, 100.0),
        },
    );

    let mut sides = SidesList::default();
    for (i, name) in PLAYERS.iter().enumerate() {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut d = Dict::default();
        d.set_ascii_string(k("playerName"), name);
        let faction = if i == 0 {
            "FactionCivilian"
        } else {
            "FactionAmerica"
        };
        d.set_ascii_string(k("playerFaction"), faction);
        d.set_bool(k("playerIsHuman"), Bool::from(i == 1 || i == 3));
        sides.add_side(Some(&d));
    }
    for name in PLAYERS {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut d = Dict::default();
        d.set_ascii_string(k("teamName"), &format!("team{name}"));
        d.set_ascii_string(k("teamOwner"), name);
        d.set_bool(k("teamIsSingleton"), Bool::from(true));
        sides.add_team(Some(&d));
    }
    let mut teams = TeamFactory::new();
    let players = {
        let mut name_keys = std::mem::take(&mut sim.rules.name_keys);
        let sciences = std::mem::take(&mut sim.rules.science_store);
        let mut world = Making(&mut sim);
        let mut env = PlayerEnv {
            templates: &stores.player_templates,
            ranks: &stores.ranks,
            sciences: &sciences,
            name_keys: &mut name_keys,
            world: &mut world,
        };
        let mut players = PlayerList::new(&mut env);
        players.new_game(&mut sides, &mut teams, &mut env);
        sim.rules.name_keys = name_keys;
        sim.rules.science_store = sciences;
        players
    };
    sim.world.players = players;
    for index in 0..PLAYERS.len() as Int {
        let player = sim.world.players.player(index).expect("player");
        let default = player.default_team.expect("default team");
        sim.world.player_default_teams.insert(index, default);
    }
    let mut game = Game {
        sim,
        stores,
        teams,
        scripts: GameScripts::default(),
        waypoints: Vec::new(),
        levels: vec![[(0, 0); PLAYERS.len()]; CELLS],
    };
    game.changes();
    game
}

impl Game {
    /// The cells whose levels changed since the last call.
    fn changes(&mut self) -> String {
        let mut out = Vec::new();
        for (i, seen) in self.levels.iter_mut().enumerate() {
            let cell = self.sim.world.partition.shroud_cell(i).expect("cell");
            for (p, seen) in seen.iter_mut().enumerate() {
                let l = cell.level(p);
                let now = (l.current_shroud, l.active_shroud_level);
                if now != *seen {
                    *seen = now;
                    out.push(format!("{i}.{p}:{}/{}", now.0, now.1));
                }
            }
        }
        if out.is_empty() {
            "-".to_owned()
        } else {
            out.join(",")
        }
    }

    fn run(&mut self, kind: Int, words: &[&str], radius: Real) {
        let mut action = ScriptAction {
            action_type: kind,
            parms: words
                .iter()
                .map(|w| {
                    let mut p = Parameter::new(ParameterType::Int, 0);
                    p.string_val = (*w).to_owned();
                    p
                })
                .collect(),
            has_warnings: 0,
        };
        if action.parms.len() > 1 {
            action.parms[1].real_val = radius;
        }
        let Game {
            sim,
            stores,
            teams,
            scripts,
            waypoints,
            ..
        } = self;
        let mut named = Vec::new();
        scripts.with_world(
            sim,
            ScriptGame {
                teams,
                stores,
                waypoints,
                named_objects: &mut named,
            },
            |engine, world| engine.execute_action(world, &mut action),
        );
    }
}

#[test]
fn script_map_reveals_match_the_reference() {
    // A retail build's mask of human players is not known.
    if cfg!(feature = "retail-crc") {
        return;
    }
    let mut g = game();
    let (mut asked, mut changed) = (0, 0);
    let lines = GOLDEN
        .lines()
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\",")); // the end marker has no comma
    let real = |word: &str| Real::from_bits(word.parse().expect("bits"));
    for (number, line) in lines.enumerate() {
        let words: Vec<&str> = line.split(' ').collect();
        if words[0] == "way" {
            g.waypoints.push((
                words[1].to_owned(),
                Coord3D::new(real(words[2]), real(words[3]), 0.0),
            ));
            continue;
        }
        let want = line.split_once(" = ").expect("answer").1;
        if words[0] == "reset" {
            g.sim.init_partition(
                100.0,
                Region3D {
                    lo: Coord3D::new(0.0, 0.0, 0.0),
                    hi: Coord3D::new(1000.0, 1000.0, 100.0),
                },
            );
            // A new partition keeps what was fogged; the reference's `reset` does not.
            g.sim.world.partition = zh_logic::spatial::partition_grid::PartitionGrid::new(
                100.0,
                Region3D {
                    lo: Coord3D::new(0.0, 0.0, 0.0),
                    hi: Coord3D::new(1000.0, 1000.0, 100.0),
                },
            );
            g.levels = vec![[(0, 0); PLAYERS.len()]; CELLS];
            // The harness forgets its copy and then reads nothing as changed.
            g.changes();
            continue;
        }
        let who = if words[1] == "-" { "" } else { words[1] };
        let (way, radius, look) = (words[2], real(words[3]), words[4]);
        match words[0] {
            "reveal" => g.run(at::MAP_REVEAL_AT_WAYPOINT, &[way, "", who], radius),
            "shroud" => g.run(at::MAP_SHROUD_AT_WAYPOINT, &[way, "", who], radius),
            "all" => g.run(at::MAP_REVEAL_ALL, &[who], 0.0),
            "shroudall" => g.run(at::MAP_SHROUD_ALL, &[who], 0.0),
            "perm" => g.run(at::MAP_REVEAL_ALL_PERM, &[who], 0.0),
            "unperm" => g.run(at::MAP_REVEAL_ALL_UNDO_PERM, &[who], 0.0),
            "look" => g.run(
                at::MAP_REVEAL_PERMANENTLY_AT_WAYPOINT,
                &[way, "", who, look],
                radius,
            ),
            "unlook" => g.run(at::MAP_UNDO_REVEAL_PERMANENTLY_AT_WAYPOINT, &[look], 0.0),
            other => panic!("unknown line {other}"),
        }
        assert_eq!(g.changes(), want, "line {number}: {line}");
        asked += 1;
        changed += usize::from(want != "-");
    }
    assert!(asked > 450 && changed > 200, "{asked} {changed}");
    assert!(g.scripts.unported.is_empty(), "{:?}", g.scripts.unported);
}
