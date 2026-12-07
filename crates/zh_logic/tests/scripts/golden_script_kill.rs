//! The script actions that kill or remove, against the reference
//! (`tests/cpp_harness/gen_script_kill.cpp`): every object's team, life and health
//! after each NAMED_KILL, TEAM_KILL, TEAM_DELETE and TEAM_DELETE_LIVING.

use crate::script_host;

use script_host::Making;
use zh_common::core::dict::Dict;
use zh_common::ini::IniLoadType;
use zh_common::math::Coord3D;
use zh_common::types::{Int, ObjectId, TeamId, FALSE, TRUE};
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::TeamFactory;
use zh_logic::scripts::script_types::action_type as at;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::spatial::sides_list::SidesList;
use zh_logic::terrain::TerrainLogic;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SCRIPT_KILL.json");
const PLAYERS: [&str; 3] = ["Neutral", "Alpha", "Bravo"];
/// Name in this world, name in the vectors, owner.
const TEAMS: [(&str, &str, usize); 6] = [
    ("team", "teamNeutral", 0),
    ("teamAlpha", "teamAlpha", 1),
    ("teamBravo", "teamBravo", 2),
    ("TeamA", "TeamA", 1),
    ("Multi1", "Multi1", 1),
    ("TeamB", "TeamB", 2),
];

const INI: &str = "PlayerTemplate FactionCivilian\n  Side = Civilian\nEnd\n\
PlayerTemplate FactionAmerica\n  Side = America\nEnd\n\
Object ScUnit\n  KindOf = INFANTRY SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n\
Object ScTank\n  KindOf = VEHICLE SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 350\n    InitialHealth = 200\n  End\nEnd\n\
Object ScAi\n  KindOf = INFANTRY SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n  Behavior = AIUpdateInterface ModuleTag_AI\n  End\nEnd\n\
Object ScTech\n  KindOf = STRUCTURE TECH_BUILDING\n  Body = ActiveBody B\n    MaxHealth = 500\n    InitialHealth = 500\n  End\nEnd\n";

struct Game {
    sim: SimContext,
    stores: StartupStores,
    teams: TeamFactory,
    scripts: GameScripts,
    waypoints: Vec<(String, Coord3D)>,
    named: Vec<(String, ObjectId)>,
    objects: Vec<ObjectId>,
}

fn game() -> Game {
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
    for (team, _, owner) in TEAMS {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut d = Dict::default();
        d.set_ascii_string(k("teamName"), team);
        let owner = if owner == 0 { "" } else { PLAYERS[owner] };
        d.set_ascii_string(k("teamOwner"), owner);
        d.set_bool(
            k("teamIsSingleton"),
            if team == "Multi1" { FALSE } else { TRUE },
        );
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
        waypoints: vec![("WP1".to_owned(), Coord3D::new(300.0, 300.0, 0.0))],
        named: Vec::new(),
        objects: Vec::new(),
    };
    for (i, (_, _, owner)) in TEAMS.iter().enumerate() {
        if i == 4 {
            continue;
        }
        let team = game.instances(i)[0];
        game.sim.world.team_players.insert(team, *owner as Int);
        game.teams.team_mut(team).expect("team").set_active();
    }
    game
}

impl Game {
    fn instances(&mut self, index: usize) -> Vec<TeamId> {
        let id = self
            .teams
            .find_team_prototype(TEAMS[index].0, &mut self.sim.rules.name_keys)
            .expect("prototype");
        self.teams.instance_ids(id)
    }

    fn run(&mut self, kind: Int, words: &[&str]) {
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

    fn make(&mut self, words: &[&str]) {
        let before = self.sim.world.next_object_id;
        // The vectors call the neutral default team by the reference harness's name.
        let team = TEAMS.iter().find(|t| t.1 == words[2]).expect("team").0;
        self.run(
            at::CREATE_NAMED_ON_TEAM_AT_WAYPOINT,
            &[words[0], words[1], team, "WP1"],
        );
        for id in before..self.sim.world.next_object_id {
            self.objects.push(ObjectId(id as _));
        }
    }

    fn states(&mut self) -> String {
        let mut out = String::new();
        for at in 0..self.objects.len() {
            let Some(slot) = self.sim.find_object(self.objects[at]) else {
                out += " -";
                continue;
            };
            let o = self.sim.object(slot).expect("object");
            let (team, dead, destroyed) = (
                o.team_id,
                o.is_effectively_dead() != FALSE,
                o.is_destroyed(),
            );
            let team = (0..TEAMS.len())
                .find(|&i| self.instances(i).contains(&team))
                .map_or("?", |i| TEAMS[i].1);
            out += &format!(
                " {team},{},{},{:08x}",
                i32::from(dead),
                i32::from(destroyed),
                self.sim.object_health(slot).to_bits()
            );
        }
        out
    }

    /// The end of a frame: the destroyed go, and their names with them.
    fn sweep(&mut self) {
        self.sim.process_destroy_list();
        let gone: Vec<(String, ObjectId)> = self
            .named
            .iter()
            .filter(|(_, id)| self.sim.find_object(*id).is_none())
            .cloned()
            .collect();
        for (name, id) in gone {
            self.named.retain(|(_, n)| *n != id);
            self.scripts.engine.notify_of_object_destruction(&name, id);
        }
    }
}

#[test]
fn kills_and_removals_match_the_reference() {
    let mut g = game();
    let mut actions = 0;
    let lines = GOLDEN
        .lines()
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\",")); // the end marker has no comma
    for (number, line) in lines.enumerate() {
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            "defaults" => assert_eq!(words[1..], ["teamNeutral", "teamAlpha", "teamBravo"]),
            "make" => g.make(&words[1..]),
            "die" => {
                let id = g.objects[words[1].parse::<usize>().expect("object")];
                let slot = g.sim.find_object(id).expect("object");
                g.sim
                    .object_mut(slot)
                    .expect("object")
                    .set_effectively_dead(TRUE);
            }
            "act" => {
                let (head, want) = line.split_once(" =").expect("answer");
                let head: Vec<&str> = head.split(' ').collect();
                g.run(head[1].parse().expect("type"), &head[2..]);
                assert_eq!(g.states(), want, "line {number}: {head:?}");
                g.sweep();
                actions += 1;
            }
            other => panic!("unknown line {other}"),
        }
    }
    assert!(actions > 150, "{actions}");
    // Creating copies an indicator colour, which has no port; the actions under test
    // tally nothing.
    assert!(
        g.scripts.unported.is_empty(),
        "unported: {:?}",
        g.scripts.unported
    );
}

/// `TEAM_FACE_NAMED` (`doTeamFaceNamed`) orders each member with AI to face the named object, and
/// `DELETE_ALL_UNMANNED` (`ScriptActions::deleteAllUnmanned`) destroys what is disabled as
/// unmanned. Neither is in the vectors.
#[test]
fn face_named_and_delete_unmanned() {
    use zh_logic::rules::disabled_types::DisabledType;
    let mut g = game();
    g.make(&["walker", "ScAi", "teamAlpha"]);
    g.make(&["mark", "ScUnit", "teamBravo"]);
    g.make(&["bystander", "ScUnit", "teamBravo"]);
    let slot = |g: &Game, i: usize| g.sim.find_object(g.objects[i]).expect("object");
    let walker = slot(&g, 0);
    let ai = |g: &Game| {
        g.sim
            .object(walker)
            .and_then(|o| o.ai_slot)
            .expect("the walker has AI")
    };
    let _ = ai(&g);
    // A new unit idles; facing an object is an order.
    let idle = |g: &mut Game| {
        let module = ai(g);
        g.sim
            .resident_state_mut(module)
            .and_then(|a| a.downcast_mut::<zh_logic::modules::update::ai_update::AiUpdate>())
            .map(|a| a.is_idle())
    };
    assert_eq!(idle(&mut g), Some(TRUE));
    g.run(at::TEAM_FACE_NAMED, &["teamAlpha", "mark"]);
    assert_eq!(idle(&mut g), Some(FALSE), "the walker was given an order");
    // An unknown object, or an unknown team, orders nothing and counts nothing.
    assert!(g.scripts.unported.is_empty(), "{:?}", g.scripts.unported);

    let marked = slot(&g, 1);
    g.sim.set_disabled(marked, DisabledType::Unmanned);
    g.run(at::DELETE_ALL_UNMANNED, &[]);
    g.sweep();
    assert!(g.sim.find_object(g.objects[1]).is_none(), "unmanned is gone");
    assert!(g.sim.find_object(g.objects[2]).is_some(), "the others stay");
    assert!(g.sim.find_object(g.objects[0]).is_some());
}
