//! The script actions that create one object against the reference
//! (`tests/cpp_harness/gen_script_create.cpp`): the new object's team, position
//! and orientation, the script engine's name cache, and each team prototype's
//! instances and members after every action.

use crate::script_host;

use script_host::Making;
use zh_common::core::dict::Dict;
use zh_common::ini::IniLoadType;
use zh_common::math::Coord3D;
use zh_common::types::{Int, ObjectId, Real, TeamId, FALSE, TRUE};
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::TeamFactory;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::spatial::sides_list::SidesList;
use zh_logic::terrain::TerrainLogic;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SCRIPT_CREATE.json");
const PLAYERS: [&str; 3] = ["Neutral", "Alpha", "Bravo"];
const NAMES: [&str; 4] = ["N0", "N1", "N2", "N3"];
const TEAMS: [&str; 6] = ["TeamA", "Single1", "Single2", "Multi1", "Multi2", "TeamB"];
const SINGLE: [bool; 6] = [true, true, true, false, false, true];
const OWNERS: [usize; 6] = [1, 1, 2, 1, 2, 2];

const INI: &str = "PlayerTemplate FactionCivilian\n  Side = Civilian\nEnd\n\
PlayerTemplate FactionAmerica\n  Side = America\nEnd\n\
Object ScUnit\n  KindOf = INFANTRY SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n\
Object ScRock\n  KindOf = SHRUBBERY\nEnd\n";

struct Game {
    sim: SimContext,
    stores: StartupStores,
    teams: TeamFactory,
    scripts: GameScripts,
    waypoints: Vec<(String, Coord3D)>,
    named: Vec<(String, ObjectId)>,
    objects: Vec<ObjectId>,
}

fn game(waypoints: Vec<(String, Coord3D)>) -> Game {
    let mut loader = GameDataLoader::new();
    loader.load_bytes("sc.ini", INI.as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    loader.rules.thing_factory.post_process_load();
    let mut terrain = TerrainLogic::new();
    terrain.set_synthetic_bounds(100, 100, 100.0);
    let extent = terrain.extent();
    let mut sim = SimContext {
        rules: loader.rules,
        ..SimContext::new()
    };
    sim.terrain = Box::new(terrain);
    sim.init_partition(20.0, extent);
    let stores = loader.stores;

    let mut sides = SidesList::default();
    for (i, name) in PLAYERS.iter().enumerate() {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut d = Dict::default();
        d.set_ascii_string(k("playerName"), if i == 0 { "" } else { name });
        let faction = if i == 0 {
            "FactionCivilian"
        } else {
            "FactionAmerica"
        };
        d.set_ascii_string(k("playerFaction"), faction);
        d.set_bool(k("playerIsHuman"), if i == 1 { TRUE } else { FALSE });
        sides.add_side(Some(&d));
    }
    for (i, team) in TEAMS.iter().enumerate() {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut d = Dict::default();
        d.set_ascii_string(k("teamName"), team);
        d.set_ascii_string(k("teamOwner"), PLAYERS[OWNERS[i]]);
        d.set_bool(k("teamIsSingleton"), if SINGLE[i] { TRUE } else { FALSE });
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
    let mut game = Game {
        sim,
        stores,
        teams,
        scripts: GameScripts::default(),
        waypoints,
        named: Vec::new(),
        objects: Vec::new(),
    };
    for i in [0, 5] {
        let team = game.instances(i)[0];
        game.sim.world.team_players.insert(team, OWNERS[i] as Int);
        game.teams.team_mut(team).expect("team").set_active();
    }
    game
}

fn float(word: &str) -> Real {
    Real::from_bits(u32::from_str_radix(word, 16).expect("bits"))
}

fn hex(value: Real) -> String {
    format!("{:08x}", value.to_bits())
}

impl Game {
    fn instances(&mut self, prototype: usize) -> Vec<TeamId> {
        let id = self
            .teams
            .find_team_prototype(TEAMS[prototype], &mut self.sim.rules.name_keys)
            .expect("prototype");
        self.teams.instance_ids(id)
    }

    fn kill(&mut self, index: usize, destroy: bool) {
        let id = self.objects[index];
        let slot = self.sim.find_object(id).expect("object");
        if !destroy {
            self.sim
                .object_mut(slot)
                .expect("object")
                .set_effectively_dead(TRUE);
            return;
        }
        self.sim.destroy_object(slot);
        self.sim.process_destroy_list();
        let name = self
            .named
            .iter()
            .find(|(_, n)| *n == id)
            .map(|(name, _)| name.clone());
        self.named.retain(|(_, n)| *n != id);
        if let Some(name) = name {
            self.scripts.engine.notify_of_object_destruction(&name, id);
        }
    }

    fn act(&mut self, line: &str) {
        let (head, want) = line.split_once(" = ").expect("answer");
        let w: Vec<&str> = head.split(' ').collect();
        let kind: Int = w[1].parse().expect("type");
        let text = |i: usize| {
            let mut p = Parameter::new(ParameterType::Int, 0);
            p.string_val = w[i].to_owned();
            p
        };
        let mut place = Parameter::new(ParameterType::Coord3D, 0);
        place.coord = Coord3D::new(float(w[6]), float(w[7]), float(w[8]));
        let mut angle = Parameter::new(ParameterType::Real, 0);
        angle.real_val = float(w[9]);
        use zh_logic::scripts::script_types::action_type as at;
        let (name, template, team, way) = (text(2), text(3), text(4), text(5));
        let parms = match kind {
            at::CREATE_OBJECT => vec![template, team, place, angle],
            at::CREATE_NAMED_ON_TEAM_AT_WAYPOINT => vec![name, template, team, way],
            at::CREATE_UNNAMED_ON_TEAM_AT_WAYPOINT => vec![template, team, way],
            at::UNIT_SPAWN_NAMED_LOCATION_ORIENTATION => {
                vec![name, template, team, place, angle]
            }
            other => panic!("unknown type {other}"),
        };
        let mut action = ScriptAction {
            action_type: kind,
            parms,
            has_warnings: 0,
        };
        let before = self.sim.world.next_object_id;
        let mut names = String::new();
        {
            let Game {
                sim,
                stores,
                teams,
                scripts,
                waypoints,
                named,
                ..
            } = self;
            scripts.with_world(
                sim,
                ScriptGame {
                    teams,
                    stores,
                    waypoints,
                    named_objects: named,
                },
                |engine, world| engine.execute_action(world, &mut action),
            );
        }
        let mut made = Vec::new();
        for id in before..self.sim.world.next_object_id {
            let id = ObjectId(id as _);
            let slot = self.sim.find_object(id).expect("new object");
            self.objects.push(id);
            let o = self.sim.object(slot).expect("object");
            let (team, p, turn) = (
                o.team_id,
                *o.thing.get_position(),
                o.thing.get_orientation(),
            );
            let prototype = (0..TEAMS.len())
                .find(|&i| self.instances(i).contains(&team))
                .expect("team");
            made.push(format!(
                "{},{},{},{},{}",
                TEAMS[prototype],
                hex(p.x),
                hex(p.y),
                hex(p.z),
                hex(turn)
            ));
        }
        for name in NAMES {
            let engine = &self.scripts.engine;
            let found = engine.unit_named(name).map_or(-1, |id| {
                self.objects
                    .iter()
                    .position(|&o| o == id)
                    .map_or(-2, |i| i as Int)
            });
            names += &format!(" {found}.{}", i32::from(engine.did_unit_exist(name)));
        }
        let mut teams = String::new();
        for i in 0..TEAMS.len() {
            let instances = self.instances(i);
            let active = instances
                .first()
                .is_some_and(|&t| self.teams.team_mut(t).expect("team").active);
            let members: usize = instances
                .iter()
                .map(|t| self.sim.world.team_members.get(t).map_or(0, Vec::len))
                .sum();
            teams += &format!(" {}.{}.{members}", instances.len(), i32::from(active));
        }
        let made = if made.is_empty() {
            "-".to_owned()
        } else {
            made.join(";")
        };
        assert_eq!(format!("{made} /{names} /{teams}"), want, "{head}");
    }
}

#[test]
fn creations_match_the_reference() {
    let mut waypoints = Vec::new();
    let mut current: Option<Game> = None;
    let mut actions = 0;
    let lines = GOLDEN
        .lines()
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\",")); // the end marker has no comma
    for line in lines {
        let words: Vec<&str> = line.split(' ').collect();
        if words[0] == "way" {
            let at = Coord3D::new(float(words[2]), float(words[3]), float(words[4]));
            waypoints.insert(0, (words[1].to_owned(), at));
            continue;
        }
        let g = current.get_or_insert_with(|| game(waypoints.clone()));
        match words[0] {
            "kill" | "destroy" => g.kill(words[1].parse().expect("object"), words[0] == "destroy"),
            "act" => {
                g.act(line);
                actions += 1;
            }
            other => panic!("unknown line {other}"),
        }
    }
    assert_eq!(actions, 500);
}
