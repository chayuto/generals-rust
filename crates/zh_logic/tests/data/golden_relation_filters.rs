//! `PartitionFilterStealthedAndUndetected` and `Object::checkAndDetonateBoobyTrap`
//! against the reference (`tests/cpp_harness/gen_relation_filters.cpp`): which
//! relationship each asks, under player relations, player-to-team relations, team
//! overrides and undetected defectors.

use zh_common::golden_json::get_str;
use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Bool, Relationship, TeamId, FALSE, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::ai::ai::allow_not_stealthed;
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{prelude::*, SimContext, SimWorld};

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/RELATION_FILTERS.json");
const TEAMS: [TeamId; 3] = [TeamId(1), TeamId(2), TeamId(3)];

fn relation(word: &str) -> Relationship {
    match word {
        "0" => Relationship::Enemies,
        "2" => Relationship::Allies,
        _ => Relationship::Neutral,
    }
}

#[test]
fn golden_relation_filters() {
    let head = GOLDEN.lines().next().expect("head");
    let ini = get_str(head, "ini").expect("ini").replace("\\n", "\n");
    let mut loader = GameDataLoader::new();
    loader.load_bytes(
        "rf.ini",
        ini.as_bytes(),
        IniLoadType::Overwrite,
    );
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    loader.rules.thing_factory.post_process_load();
    let mut sim = SimContext {
        rules: loader.rules,
        ..SimContext::new()
    };

    let lines = GOLDEN
        .lines()
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\",")); // the end marker has no comma
    let mut ran = 0;
    for (index, line) in lines.enumerate() {
        sim.world = SimWorld::new();
        sim.init_partition(
            20.0,
            Region3D {
                lo: Coord3D::new(0.0, 0.0, 0.0),
                hi: Coord3D::new(1000.0, 1000.0, 100.0),
            },
        );
        for (player, team) in TEAMS.into_iter().enumerate() {
            sim.world.team_players.insert(team, player as i32);
            sim.world.player_default_teams.insert(player as i32, team);
        }
        sim.world.team_is_neutral.insert(TEAMS[0], TRUE);
        sim.world.neutral_team_id = TEAMS[0];

        let (script, answer) = line.split_once(" = ").expect("answer");
        let mut words = script.split(' ');
        let mut objects: Vec<ObjectSlot> = Vec::new();
        let mut booby = None;
        while let Some(op) = words.next() {
            let mut next = || words.next().expect("operand");
            let mut int = || next().parse::<i32>().expect("number"); // determinism-ok: reads the test vectors
            match op {
                "pr" => {
                    let (a, b, r) = (int(), int(), int());
                    sim.world
                        .set_player_relation(a, b, relation(&r.to_string()));
                }
                "pt" => {
                    let (a, b, r) = (int(), int() as usize, int());
                    sim.world
                        .players
                        .player_mut(a)
                        .expect("player")
                        .set_team_relationship(TEAMS[b], relation(&r.to_string()));
                }
                "tp" => {
                    let (a, b, r) = (int() as usize, int(), int());
                    sim.world
                        .team_overrides
                        .entry(TEAMS[a])
                        .or_default()
                        .players
                        .set(b as u32, relation(&r.to_string()));
                }
                "tt" => {
                    let (a, b, r) = (int() as usize, int() as usize, int());
                    sim.world
                        .team_overrides
                        .entry(TEAMS[a])
                        .or_default()
                        .teams
                        .set(TEAMS[b].0 as u32, relation(&r.to_string()));
                }
                "o" => {
                    let name = next().to_owned();
                    let team: usize = next().parse().expect("team");
                    let x: i32 = next().parse().expect("x");
                    let status: i32 = next().parse().expect("status");
                    let template = sim
                        .rules
                        .thing_factory
                        .find_template_id(&name)
                        .expect("template");
                    let slot = sim.spawn_object(
                        template,
                        TEAMS[team],
                        Coord3D::new(x as f32, 500.0, 0.0),
                        0.0,
                    );
                    set_statuses(&mut sim, slot, status);
                    if status & 8 != 0 {
                        sim.object_mut(slot)
                            .expect("object")
                            .set_undetected_defector(TRUE);
                    }
                    objects.push(slot);
                }
                "d" => {
                    let (truck, like) = (int() as usize, int() as usize);
                    sim.stealth_disguise_as_object(objects[truck], Some(objects[like]));
                }
                "s" => {
                    let (at, status) = (int() as usize, int());
                    for s in [
                        ObjectStatusType::Stealthed,
                        ObjectStatusType::Detected,
                        ObjectStatusType::Disguised,
                    ] {
                        sim.clear_status(objects[at], s);
                    }
                    set_statuses(&mut sim, objects[at], status);
                }
                "in" => {
                    let (container, rider) = (int() as usize, int() as usize);
                    sim.contain_add(objects[container], objects[rider]);
                }
                "trap" => {
                    let (trap, house) = (int() as usize, int() as usize);
                    sim.sticky_bomb_init(objects[trap], objects[house], objects[trap]);
                }
                "v" => booby = Some((int() as usize, int() as usize)),
                other => panic!("unknown op {other}"),
            }
        }
        sim.update_partition();

        let (kept, detonated) = answer.split_once(' ').expect("two answers");
        let got: String = (0..kept.len())
            .map(|k| {
                if allow_not_stealthed(&sim, objects[0], objects[k]) {
                    '1'
                } else {
                    '0'
                }
            })
            .collect();
        assert_eq!(got, kept, "case {index} filter: {line}");
        let (house, victim) = booby.expect("victim");
        let hit: Bool = sim.check_and_detonate_booby_trap(objects[house], objects[victim]);
        assert_eq!(
            hit != FALSE,
            detonated == "1",
            "case {index} booby trap: {line}"
        );
        ran += 1;
    }
    assert_eq!(ran, 1500);
}

fn set_statuses(sim: &mut SimContext, slot: ObjectSlot, status: i32) {
    for (bit, s) in [
        (1, ObjectStatusType::Stealthed),
        (2, ObjectStatusType::Detected),
        (4, ObjectStatusType::Disguised),
    ] {
        if status & bit != 0 {
            sim.set_status(slot, s);
        }
    }
}
