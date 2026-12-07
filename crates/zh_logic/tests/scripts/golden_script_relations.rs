//! The relationship override actions, against the reference
//! (`tests/cpp_harness/gen_script_relations.cpp`): after each action, the relationship
//! between an object of every team and of each player toward every team, as the sim
//! answers it.

use crate::script_host;

use script_host::Making;
use zh_common::core::dict::Dict;
use zh_common::ini::IniLoadType;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, ObjectId, Relationship, TeamId, FALSE};
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::{sync_team_to_sim_world, TeamFactory};
use zh_logic::scripts::script_types::action_type as at;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::spatial::sides_list::SidesList;
use zh_logic::terrain::TerrainLogic;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SCRIPT_RELATIONS.json");
const PLAYERS: [&str; 3] = ["Neutral", "Alpha", "Bravo"];
/// Name in this world, name in the vectors, owner. The first three are the
/// players' default teams.
const TEAMS: [(&str, &str, usize); 5] = [
    ("team", "teamNeutral", 0),
    ("teamAlpha", "teamAlpha", 1),
    ("teamBravo", "teamBravo", 2),
    ("TtA", "TtA", 1),
    ("TtB", "TtB", 2),
];

const INI: &str = "PlayerTemplate FactionCivilian\n  Side = Civilian\nEnd\n\
PlayerTemplate FactionAmerica\n  Side = America\nEnd\n\
Object TtTech\n  KindOf = STRUCTURE\n  Geometry = CYLINDER\n  GeometryMajorRadius = 6\n  \
GeometryHeight = 8\n  GeometryIsSmall = No\n  Body = ActiveBody ModuleTag_Body\n    \
MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n";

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
        d.set_bool(k("playerIsHuman"), FALSE);
        sides.add_side(Some(&d));
    }
    for (name, _, owner) in TEAMS {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut d = Dict::default();
        let owner = if owner == 0 { "" } else { PLAYERS[owner] };
        d.set_ascii_string(k("teamName"), name);
        d.set_ascii_string(k("teamOwner"), owner);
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
    let mut game = Game {
        sim,
        stores,
        teams,
        scripts: GameScripts::default(),
        waypoints: vec![("WP1".to_owned(), Coord3D::new(300.0, 300.0, 0.0))],
        named: Vec::new(),
        objects: Vec::new(),
    };
    for index in 0..PLAYERS.len() as Int {
        let player = game.sim.world.players.player(index).expect("player");
        let default = player.default_team.expect("default team");
        game.sim.world.player_default_teams.insert(index, default);
    }
    for i in 0..TEAMS.len() {
        let team = game.team(i);
        let players = game.sim.world.players.clone();
        sync_team_to_sim_world(&mut game.sim.world, &players, &game.teams, team);
        game.teams.team_mut(team).expect("team").set_active();
    }
    game
}

fn rust_name(word: &str) -> &str {
    TEAMS.iter().find(|t| t.1 == word).map_or(word, |t| t.0)
}

fn digit(r: Relationship) -> char {
    match r {
        Relationship::Enemies => '0',
        Relationship::Neutral => '1',
        Relationship::Allies => '2',
    }
}

impl Game {
    fn team(&mut self, index: usize) -> TeamId {
        let id = self
            .teams
            .find_team_prototype(TEAMS[index].0, &mut self.sim.rules.name_keys)
            .expect("prototype");
        self.teams.instance_ids(id)[0]
    }

    fn run(&mut self, kind: Int, words: &[&str], value: Int) {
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
        if action.parms.len() > 2 {
            action.parms[2].int_val = value;
        }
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

    fn matrices(&mut self) -> String {
        let teams: Vec<TeamId> = (0..TEAMS.len()).map(|i| self.team(i)).collect();
        let mut out = String::new();
        for &a in &self.objects {
            for &b in &self.objects {
                let a = self.sim.find_object(a).expect("object");
                let b = self.sim.find_object(b).expect("object");
                out.push(digit(self.sim.player_relationship(a, b)));
            }
        }
        out.push(' ');
        for p in 0..PLAYERS.len() as Int {
            let player = self.sim.world.players.player(p).expect("player");
            for (i, &team) in teams.iter().enumerate() {
                let owner = TEAMS[i].2 as Int;
                out.push(digit(player.relationship(Some(team), Some(owner))));
            }
        }
        // The queries that name the other side by its player.
        let rows: Vec<char> = out.chars().collect();
        for q in 0..PLAYERS.len() {
            for p in 0..PLAYERS.len() {
                let got = self.sim.team_relationship_to_player(teams[p], q as Int);
                assert_eq!(digit(got), rows[26 + p * 5 + q], "player {p} to {q}");
            }
            for (i, &team) in teams.iter().enumerate() {
                let got = self.sim.team_to_player_relationship(team, q as Int);
                assert_eq!(digit(got), rows[i * 5 + q], "team {i} to player {q}");
                let got = self.sim.team_relationship(team, teams[q]);
                assert_eq!(digit(got), rows[i * 5 + q], "team {i} to team {q}");
            }
        }
        out
    }
}

#[test]
fn override_relations_match_the_reference() {
    let mut g = game();
    let (mut asked, mut overridden) = (0, 0);
    let lines = GOLDEN
        .lines()
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\",")); // the end marker has no comma
    for (number, line) in lines.enumerate() {
        let words: Vec<&str> = line.split(' ').collect();
        let kind = match words[0] {
            "make" => {
                let before = g.sim.world.next_object_id;
                g.run(
                    at::CREATE_NAMED_ON_TEAM_AT_WAYPOINT,
                    &[words[1], words[2], rust_name(words[3]), "WP1"],
                    0,
                );
                for id in before..g.sim.world.next_object_id {
                    g.objects.push(ObjectId(id as _));
                }
                continue;
            }
            "ally" => {
                let n: Vec<Int> = words[1..]
                    .iter()
                    .map(|w| w.parse().expect("number"))
                    .collect();
                let relation = [
                    Relationship::Enemies,
                    Relationship::Neutral,
                    Relationship::Allies,
                ][n[2] as usize];
                g.sim.world.set_player_relation(n[0], n[1], relation);
                continue;
            }
            "tt+" => at::TEAM_SET_OVERRIDE_RELATION_TO_TEAM,
            "tt-" => at::TEAM_REMOVE_OVERRIDE_RELATION_TO_TEAM,
            "t0" => at::TEAM_REMOVE_ALL_OVERRIDE_RELATIONS,
            "tp+" => at::TEAM_SET_OVERRIDE_RELATION_TO_PLAYER,
            "tp-" => at::TEAM_REMOVE_OVERRIDE_RELATION_TO_PLAYER,
            "pt+" => at::PLAYER_SET_OVERRIDE_RELATION_TO_TEAM,
            "pt-" => at::PLAYER_REMOVE_OVERRIDE_RELATION_TO_TEAM,
            other => panic!("unknown line {other}"),
        };
        // The reference harness names the neutral player and its team.
        let name = |word: &str, player: bool| -> String {
            match (player, word) {
                (true, "Neutral") => String::new(),
                (true, _) => word.to_owned(),
                (false, _) => rust_name(word).to_owned(),
            }
        };
        let (first_is_player, second_is_player) =
            (words[0].starts_with('p'), words[0].starts_with("tp"));
        let first = name(words[1], first_is_player);
        let second = name(words[2], second_is_player);
        let value = words[3].parse().expect("number");
        g.run(kind, &[&first, &second, ""], value);
        let want = line.split_once(" = ").expect("answer").1;
        assert_eq!(g.matrices(), want, "line {number}: {line}");
        overridden += usize::from(!g.sim.world.team_overrides.is_empty());
        asked += 1;
    }
    assert!(asked > 600 && overridden > 400, "{asked} {overridden}");
    assert!(g.scripts.unported.is_empty(), "{:?}", g.scripts.unported);

    // `teamAboutToBeDeleted`: the sim's copy forgets what the factory forgets.
    for i in 0..TEAMS.len() {
        let doomed = g.team(i);
        g.teams
            .team_about_to_be_deleted(doomed, &mut g.sim.world.players);
        g.sim.world.forget_team_overrides(doomed);
        let mut fresh = std::mem::take(&mut g.sim.world.team_overrides);
        for k in 0..TEAMS.len() {
            let team = g.team(k);
            g.sim.world.sync_team_overrides(&g.teams, team);
        }
        // The doomed go, though the factory still holds their own maps.
        for k in 0..=i {
            let gone = g.team(k);
            fresh.remove(&gone);
            g.sim.world.team_overrides.remove(&gone);
        }
        assert_eq!(g.sim.world.team_overrides, fresh, "team {i} {doomed:?}");
    }
}
