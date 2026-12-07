//! The discovered and sighted script conditions, against the reference
//! (`tests/cpp_harness/gen_script_sighted.cpp`): `NAMED_DISCOVERED`,
//! `TEAM_DISCOVERED`, `ENEMY_SIGHTED` and `TYPE_SIGHTED`, evaluated by the
//! engine over the real simulation, its partition, its shroud and its range
//! search.

use crate::script_host;

use script_host::Making;
use zh_common::core::dict::Dict;
use zh_common::ini::IniLoadType;
use zh_common::math::Coord3D;
use zh_common::types::{Int, ObjectId, TeamId, FALSE, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::TeamFactory;
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::scripts::script_types::{action_type as at, condition_type as ct};
use zh_logic::scripts::scripts::Condition;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::spatial::sides_list::SidesList;
use zh_logic::terrain::TerrainLogic;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SCRIPT_SIGHTED.json");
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
Object CdUnit\n  KindOf = INFANTRY SELECTABLE\n  TransportSlotCount = 1\n  VisionRange = 250\n  ShroudClearingRange = 0\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n  Behavior = AIUpdateInterface AI\n  End\nEnd\n\
Object CdEye\n  KindOf = VEHICLE SELECTABLE\n  VisionRange = 200\n  ShroudClearingRange = 150\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n\
Object CdBlock\n  KindOf = STRUCTURE SELECTABLE IMMOBILE\n  VisionRange = 300\n  ShroudClearingRange = 0\n  Geometry = BOX\n  GeometryMajorRadius = 130\n  GeometryMinorRadius = 70\n  GeometryHeight = 20\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n\
Object CdTruck\n  KindOf = VEHICLE SELECTABLE\n  VisionRange = 180\n  ShroudClearingRange = 0\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n  Behavior = TransportContain T\n    Slots = 3\n    AllowInsideKindOf = INFANTRY\n  End\nEnd\n\
Object CdBeacon\n  KindOf = INERT ALWAYS_VISIBLE\n  VisionRange = 400\n  ShroudClearingRange = 0\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n\
Object CdMast\n  KindOf = STRUCTURE IMMOBILE\n  VisionRange = 0\n  ShroudClearingRange = 0\n  Body = ActiveBody B\n    MaxHealth = 100\n    InitialHealth = 100\n  End\nEnd\n";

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

fn game() -> Game {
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
    let at = Coord3D::new(300.0, 300.0, 0.0);
    terrain.push_waypoint_for_test(1, "WP1", at, [String::new(), String::new(), String::new()]);
    let extent = terrain.extent();
    assert_eq!((extent.hi.x, extent.hi.y), (1000.0, 1000.0));
    let mut sim = SimContext {
        rules: loader.rules,
        ..SimContext::new()
    };
    sim.rules.global_data.unlook_persist_duration = 2;
    sim.terrain = Box::new(terrain);
    sim.init_partition(100.0, extent);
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
        if i > 0 {
            d.set_ascii_string(k("playerEnemies"), PLAYERS[3 - i]);
        }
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
        waypoints: vec![("WP1".to_owned(), at)],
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

    fn act(&mut self, kind: Int, parms: Vec<Parameter>) {
        let mut action = ScriptAction {
            action_type: kind,
            parms,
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

    fn relate(&mut self, from: &str, to: &str, relation: &str) {
        let parms = vec![
            text(&local_team(from)),
            text(&local_team(to)),
            Parameter::new(ParameterType::Int, relation.parse().expect("relation")),
        ];
        self.act(at::TEAM_SET_OVERRIDE_RELATION_TO_TEAM, parms);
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
        let words = [name, template, &team, "WP1"].map(text).to_vec();
        self.act(at::CREATE_NAMED_ON_TEAM_AT_WAYPOINT, words);
        assert_eq!(self.sim.world.next_object_id, before + 1, "{name}");
        self.objects.push((name.to_owned(), ObjectId(before as _)));
    }

    fn slot(&self, word: &str) -> ObjectSlot {
        let index: usize = word.parse().expect("object");
        self.sim.find_object(self.objects[index].1).expect("object")
    }

    fn shroud(&mut self, w: &[&str]) {
        let n: Vec<Int> = w[1..].iter().map(|v| v.parse().expect("number")).collect();
        let players = self.sim.partition_player_count();
        let (x, y, radius) = (n[0] as f32, n[1] as f32, n[2] as f32);
        let mask = n[3] as u16;
        let partition = &mut self.sim.world.partition;
        match w[0] {
            "look" => partition.do_shroud_reveal(x, y, radius, mask, players),
            _ => partition.undo_shroud_reveal(x, y, radius, mask, players),
        }
    }
}

#[test]
fn discovered_and_sighted_conditions_match_the_reference() {
    let mut g = game();
    // The reference keeps its teams, and so their overrides, across scenes.
    let mut relations: Vec<[String; 3]> = Vec::new();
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
            "scene" => {
                g = game();
                g.sim.world.frame = frame;
                for [from, to, relation] in &relations {
                    g.relate(from, to, relation);
                }
            }
            "frame" => {
                frame = w[1].parse().expect("frame");
                g.sim.world.frame = frame;
            }
            "list" => g.act(at::OBJECTLIST_ADDOBJECTTYPE, vec![text(w[1]), text(w[2])]),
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
            "move" => {
                let target = g.slot(w[1]);
                let at = Coord3D::new(w[2].parse().expect("x"), w[3].parse().expect("y"), 0.0);
                g.sim.set_object_position(target, &at);
            }
            "update" => g.sim.update_partition(),
            "look" | "unlook" => g.shroud(&w),
            "relate" => {
                g.relate(w[1], w[2], w[3]);
                relations.push([w[1], w[2], w[3]].map(str::to_owned));
            }
            "status" => {
                let target = g.slot(w[1]);
                g.sim
                    .object_mut(target)
                    .expect("object")
                    .status
                    .set(w[2].parse().expect("bit"), w[3].parse().expect("on"));
            }
            "held" => {
                let target = g.slot(w[1]);
                if w[2] == "1" {
                    g.sim.set_disabled(target, DisabledType::Held);
                } else {
                    g.sim.clear_disabled(target, DisabledType::Held);
                }
            }
            "dead" => {
                let target = g.slot(w[1]);
                let on = w[2].parse().expect("on");
                g.sim
                    .object_mut(target)
                    .expect("object")
                    .set_effectively_dead(on);
            }
            "defector" => {
                let target = g.slot(w[1]);
                let on = w[2].parse().expect("on");
                g.sim
                    .object_mut(target)
                    .expect("object")
                    .set_undetected_defector(on);
            }
            "vision" => {
                let target = g.slot(w[1]);
                g.sim.set_vision_range(target, w[2].parse().expect("range"));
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
    assert_eq!(evaluations, 90_000);
    assert!(entered >= 40, "{entered}");
    for (kind, at_least) in [
        (ct::NAMED_DISCOVERED, 4_000),
        (ct::TEAM_DISCOVERED, 6_000),
        (ct::ENEMY_SIGHTED, 3_000),
        (ct::TYPE_SIGHTED, 900),
    ] {
        assert!(true_by_type[&kind] >= at_least, "{true_by_type:?}");
    }
    assert!(
        g.scripts.engine.unported_conditions.is_empty(),
        "{:?}",
        g.scripts.engine.unported_conditions
    );
}
