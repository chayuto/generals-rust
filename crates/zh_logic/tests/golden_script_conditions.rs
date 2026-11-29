//! The script conditions that read the state of single objects, against the
//! reference (`tests/cpp_harness/gen_script_conditions.cpp`): attackers, status
//! bits, containers, completed waypoint paths and garrisons, evaluated by the
//! engine over the real simulation.

mod script_host;

use script_host::Making;
use zh_common::core::dict::Dict;
use zh_common::ini::IniLoadType;
use zh_common::math::Coord3D;
use zh_common::types::{Int, ObjectId, TeamId, FALSE, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::modules::update::ai_update::AiUpdate;
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::TeamFactory;
use zh_logic::rules::combat_types::DamageType;
use zh_logic::scripts::script_types::action_type as at;
use zh_logic::scripts::scripts::Condition;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::{SimApi, SimContext, SimView};
use zh_logic::spatial::sides_list::SidesList;
use zh_logic::terrain::TerrainLogic;

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/SCRIPT_CONDITIONS.json");
const PLAYERS: [&str; 3] = ["Neutral", "Alpha", "Bravo"];
/// Name in this world, name in the vectors, owner.
const TEAMS: [(&str, &str, usize); 5] = [
    ("team", "teamNeutral", 0),
    ("teamAlpha", "teamAlpha", 1),
    ("teamBravo", "teamBravo", 2),
    ("CdAlpha", "CdAlpha", 1),
    ("CdBravo", "CdBravo", 2),
];

const INI: &str = "PlayerTemplate FactionCivilian\n  Side = Civilian\nEnd\n\
PlayerTemplate FactionAmerica\n  Side = America\nEnd\n\
Object CdUnit\n  KindOf = INFANTRY SELECTABLE\n  TransportSlotCount = 1\n  Body = ActiveBody B\n    MaxHealth = 10000\n    InitialHealth = 10000\n  End\n  Behavior = AIUpdateInterface AI\n  End\nEnd\n\
Object CdTank\n  KindOf = VEHICLE SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 10000\n    InitialHealth = 10000\n  End\nEnd\n\
Object CdBunker\n  KindOf = STRUCTURE SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 10000\n    InitialHealth = 10000\n  End\n  Behavior = GarrisonContain G\n    ContainMax = 3\n  End\nEnd\n\
Object CdTruck\n  KindOf = VEHICLE SELECTABLE\n  Body = ActiveBody B\n    MaxHealth = 10000\n    InitialHealth = 10000\n  End\n  Behavior = TransportContain T\n    Slots = 2\n    AllowInsideKindOf = INFANTRY\n  End\nEnd\n\
Object CdRock\n  KindOf = INERT\nEnd\n";

struct Game {
    sim: SimContext,
    stores: StartupStores,
    teams: TeamFactory,
    scripts: GameScripts,
    waypoints: Vec<(String, Coord3D)>,
    named: Vec<(String, ObjectId)>,
    objects: Vec<(String, ObjectId)>,
    conditions: Vec<Condition>,
}

fn game(ways: &[(u32, [String; 3])]) -> Game {
    let mut loader = GameDataLoader::new();
    loader.load_bytes("cd.ini", INI.as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    loader.rules.thing_factory.post_process_load();
    let mut terrain = TerrainLogic::new();
    terrain.set_synthetic_bounds(100, 100, 100.0);
    for (id, labels) in ways {
        let at = Coord3D::new(300.0, 300.0, 0.0);
        terrain.push_waypoint_for_test(*id, &format!("WP{id}"), at, labels.clone());
    }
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
        d.set_bool(k("teamIsSingleton"), TRUE);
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
        conditions: Vec::new(),
    };
    for (i, (_, _, owner)) in TEAMS.iter().enumerate() {
        let team = game.instances(i)[0];
        game.sim.world.team_players.insert(team, *owner as Int);
        game.teams.team_mut(team).expect("team").set_active();
        // The first three are the players' default teams.
        if i < PLAYERS.len() {
            game.sim
                .world
                .player_default_teams
                .insert(*owner as Int, team);
        }
    }
    game
}

/// The vectors call the neutral default team by the reference harness's name.
fn local_team(name: &str) -> String {
    TEAMS
        .iter()
        .find(|t| t.1 == name)
        .map_or(name, |t| t.0)
        .to_owned()
}

fn text(value: &str) -> Parameter {
    let mut p = Parameter::new(ParameterType::Int, 0);
    p.string_val = value.to_owned();
    p
}

fn condition(words: &[&str]) -> Condition {
    Condition {
        condition_type: words[0].parse().expect("type"),
        parms: words[1..]
            .iter()
            .map(|w| {
                let (kind, value) = w.split_at(1);
                match kind {
                    "s" => text(&local_team(value)),
                    "i" => Parameter::new(ParameterType::Int, value.parse().expect("integer")),
                    "o" => {
                        let mut p = Parameter::new(ParameterType::ObjectStatus, 0);
                        p.object_status.set(value.parse().expect("bit"), 1);
                        p
                    }
                    other => panic!("parameter kind {other}"),
                }
            })
            .collect(),
        has_warnings: 0,
        custom_data: 0,
        custom_frame: 0,
    }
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
            parms: words.iter().map(|w| text(w)).collect(),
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

    fn evaluate(&mut self) -> String {
        let Game {
            sim,
            stores,
            teams,
            scripts,
            waypoints,
            named,
            conditions,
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
            |engine, world| {
                conditions
                    .iter_mut()
                    .map(|c| {
                        if engine.evaluate_condition(world, c) {
                            '1'
                        } else {
                            '0'
                        }
                    })
                    .collect()
            },
        )
    }

    fn make(&mut self, name: &str, template: &str, team: &str) {
        let before = self.sim.world.next_object_id;
        let team = local_team(team);
        self.run(
            at::CREATE_NAMED_ON_TEAM_AT_WAYPOINT,
            &[name, template, &team, "WP1"],
        );
        assert_eq!(self.sim.world.next_object_id, before + 1, "{name}");
        self.objects.push((name.to_owned(), ObjectId(before as _)));
    }

    fn slot(&self, word: &str) -> ObjectSlot {
        let index: usize = word.parse().expect("object");
        self.sim.find_object(self.objects[index].1).expect("object")
    }
}

#[test]
fn state_conditions_match_the_reference() {
    let mut ways: Vec<(u32, [String; 3])> = Vec::new();
    let mut g = game(&ways);
    let mut frame = 0;
    let mut evaluations = 0;
    let mut true_by_type = std::collections::BTreeMap::<Int, usize>::new();
    let mut entered = 0;
    let lines = GOLDEN
        .lines()
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\",")); // the end marker has no comma
    for (number, line) in lines.enumerate() {
        let w: Vec<&str> = line.split(' ').collect();
        match w[0] {
            "way" => {
                let labels = [w[2], w[3], w[4]].map(|l| l.replace('-', ""));
                ways.push((w[1].parse().expect("id"), labels));
            }
            "scene" => {
                g = game(&ways);
                g.sim.world.frame = frame;
            }
            "frame" => {
                frame = w[1].parse().expect("frame");
                g.sim.world.frame = frame;
            }
            "list" => g.run(at::OBJECTLIST_ADDOBJECTTYPE, &w[1..]),
            "make" => g.make(w[1], w[2], w[3]),
            "cond" => g.conditions.push(condition(&w[1..])),
            "eval" => {
                let got = g.evaluate();
                for (i, (a, b)) in got.chars().zip(w[1].chars()).enumerate() {
                    let c = &g.conditions[i];
                    assert_eq!(
                        a,
                        b,
                        "line {number}, condition {i}: type {} {:?}",
                        c.condition_type,
                        c.parms
                            .iter()
                            .map(|p| (&p.string_val, p.int_val))
                            .collect::<Vec<_>>()
                    );
                    *true_by_type.entry(c.condition_type).or_default() += usize::from(a == '1');
                }
                assert_eq!(got.len(), w[1].len(), "line {number}");
                evaluations += got.len();
            }
            "damage" => {
                let target = g.slot(w[1]);
                let by: Int = w[2].parse().expect("attacker");
                let mut info = DamageInfo::default();
                info.input.damage_type = DamageType::Unresistable;
                info.input.amount = 1.0;
                info.input.source_id =
                    usize::try_from(by).map_or(ObjectId::INVALID, |i| g.objects[i].1);
                info.input.source_player_mask = w[3].parse().expect("mask");
                if w[4] != "-" {
                    info.input.source_template = w[4].to_owned();
                }
                g.sim.attempt_damage(target, &mut info);
            }
            "status" => {
                let target = g.slot(w[1]);
                g.sim
                    .object_mut(target)
                    .expect("object")
                    .status
                    .set(w[2].parse().expect("bit"), w[3].parse().expect("on"));
            }
            "enter" => {
                let (rider, into) = (g.slot(w[1]), g.slot(w[2]));
                g.sim.contain_add(into, rider);
                entered += 1;
            }
            "leave" => {
                let (rider, from) = (g.slot(w[1]), g.slot(w[2]));
                g.sim.contain_remove(from, rider, FALSE);
            }
            "reached" => {
                let target = g.slot(w[1]);
                let id: u32 = w[2].parse().expect("waypoint");
                let at = g.sim.object(target).and_then(|o| o.ai_slot).expect("an AI");
                g.sim
                    .world
                    .modules
                    .payload_mut(at)
                    .and_then(|m| m.as_any_mut())
                    .and_then(|a| a.downcast_mut::<AiUpdate>())
                    .expect("AiUpdate")
                    .completed_waypoint = (id != 0).then_some(id);
            }
            "destroy" => {
                let target = g.slot(w[1]);
                let (name, id) = g.objects[w[1].parse::<usize>().expect("object")].clone();
                g.sim.destroy_object(target);
                g.sim.process_destroy_list();
                g.named.retain(|(_, n)| *n != id);
                g.scripts.engine.notify_of_object_destruction(&name, id);
            }
            other => panic!("unknown line {other}"),
        }
    }
    assert_eq!(evaluations, 96_000);
    assert!(entered > 50, "{entered}");
    // Every type but the one that is always false also answers true.
    assert_eq!(true_by_type.len(), 15);
    assert_eq!(
        true_by_type.values().filter(|&&n| n == 0).count(),
        1,
        "{true_by_type:?}"
    );
    assert!(
        g.scripts
            .unported
            .keys()
            .all(|&call| call == "Object::setCustomIndicatorColor"),
        "unported: {:?}",
        g.scripts.unported
    );
    assert!(
        g.scripts.engine.unported_conditions.is_empty(),
        "{:?}",
        g.scripts.engine.unported_conditions
    );
}
