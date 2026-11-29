//! Garrison fire points against the reference
//! (`tests/cpp_harness/gen_garrison_fire_points.cpp`): `loadGarrisonPoints`,
//! `calcBestGarrisonPosition`, `attemptBestFirePointPosition` toward a position and a
//! victim, in the three damage states, and a container without fire points. Both
//! sides are given the same bones in place of the art's.

use zh_common::golden_json::get_str;
use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{TeamId, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::gamelogic::global_data::BodyDamageType;
use zh_logic::modules::contain::garrison_contain::attempt_best_fire_point_position;
use zh_logic::object::weapon_queries;
use zh_logic::sim::{SimApi, SimContext, SimView, SimWorld};

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/GARRISON_FIRE_POINTS.json");
const NEUTRAL: TeamId = TeamId(1);
const GUNNERS: TeamId = TeamId(2);
const VICTIMS: TeamId = TeamId(3);

/// The harness's bones, per condition state.
const BONES: [(&str, &[[f32; 3]]); 3] = [
    (
        "FIREPOINT+garrisoned",
        &[
            [10.0, 0.0, 5.0],
            [-10.0, 0.0, 5.0],
            [0.25, 10.5, 5.0],
            [0.0, -10.0, 5.125],
        ],
    ),
    (
        "FIREPOINT+garrisoned+damaged",
        &[[12.5, 3.3, 4.0], [-12.1, -3.7, 4.0], [1.9, 14.2, 2.0]],
    ),
    (
        "FIREPOINT+garrisoned+reallydamaged",
        &[[7.7, 8.8, 1.0], [-9.9, -6.6, 0.5]],
    ),
];

fn spawn(sim: &mut SimContext, name: &str, team: TeamId, x: f32, y: f32, angle: f32) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    sim.spawn_object(template, team, Coord3D::new(x, y, 0.0), angle)
}

fn answer(ok: bool, p: &Coord3D) -> String {
    format!(
        "{} {:08x} {:08x} {:08x}",
        u8::from(ok),
        p.x.to_bits(),
        p.y.to_bits(),
        p.z.to_bits()
    )
}

#[test]
fn golden_garrison_fire_points() {
    let head = GOLDEN.lines().next().expect("head");
    let ini = get_str(head, "ini").expect("ini").replace("\\n", "\n");
    let mut loader = GameDataLoader::new();
    loader.load_bytes("fp.ini", ini.as_bytes(), IniLoadType::Overwrite);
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
        for (player, team) in [NEUTRAL, GUNNERS, VICTIMS].into_iter().enumerate() {
            sim.world.team_players.insert(team, player as i32);
            sim.world.player_default_teams.insert(player as i32, team);
        }
        sim.world.team_is_neutral.insert(NEUTRAL, TRUE);
        sim.world.neutral_team_id = NEUTRAL;

        let mut parts = line.split(" ; ");
        let setup: Vec<&str> = parts.next().expect("setup").split(' ').collect();
        let number = |word: &str| word.parse::<i32>().expect("number"); // determinism-ok: reads the test vectors
        let angle = f32::from_bits(u32::from_str_radix(setup[1], 16).expect("angle"));
        for (key, bones) in BONES {
            let matrices = bones
                .iter()
                .map(|b| {
                    let mut m = Matrix3D::identity();
                    for (row, value) in m.rows.iter_mut().zip(b) {
                        row[3] = *value;
                    }
                    m
                })
                .collect();
            sim.world
                .pristine_bones
                .insert((setup[0].to_owned(), key.to_owned()), matrices);
        }
        let house = spawn(&mut sim, setup[0], NEUTRAL, 500.0, 500.0, angle);
        let riders: Vec<ObjectSlot> = (0..number(setup[2]))
            .map(|_| spawn(&mut sim, "GgGunner", GUNNERS, 300.0, 300.0, 0.0))
            .collect();
        let victim = spawn(
            &mut sim,
            "GgVictim",
            VICTIMS,
            number(setup[3]) as f32,
            number(setup[4]) as f32,
            0.0,
        );
        for &rider in &riders {
            sim.contain_add(house, rider);
        }
        sim.update_partition();

        for (step, part) in parts.enumerate() {
            let (op, want) = part.split_once(" -> ").unwrap_or((part, ""));
            let words: Vec<&str> = op.split(' ').collect();
            let at = |i: usize| number(words[i]) as f32;
            let got = match words[0] {
                "d" => {
                    let state = match words[1] {
                        "1" => BodyDamageType::Damaged,
                        _ => BodyDamageType::ReallyDamaged,
                    };
                    sim.set_body_damage_state(house, state);
                    sim.update_partition();
                    String::new()
                }
                "c" => {
                    let found =
                        sim.contain_best_garrison_position(house, &Coord3D::new(at(1), at(2), 0.0));
                    answer(found.is_some(), &found.unwrap_or_default())
                }
                kind => {
                    let rider = riders[number(words[1]) as usize];
                    let weapon = sim
                        .object(rider)
                        .and_then(|o| {
                            let set = &o.weapon_set;
                            set.get_weapon_in_weapon_slot(set.get_cur_weapon_slot())
                        })
                        .cloned()
                        .expect("weapon");
                    let (target, aim) = if kind == "v" {
                        let at = *sim.object(victim).expect("victim").thing.get_position();
                        (Some(victim), at)
                    } else {
                        (None, Coord3D::new(at(2), at(3), 0.0))
                    };
                    let ok = attempt_best_fire_point_position(
                        &mut sim,
                        house,
                        rider,
                        target,
                        aim,
                        |sim| match target {
                            Some(v) => {
                                weapon_queries::is_within_attack_range(&weapon, sim, rider, v) != 0
                            }
                            None => {
                                weapon_queries::is_within_attack_range_of_position(
                                    &weapon, sim, rider, &aim,
                                ) != 0
                            }
                        },
                    );
                    answer(ok, sim.object(rider).expect("rider").thing.get_position())
                }
            };
            assert_eq!(got, want, "case {index} step {step}: {line}");
        }
        ran += 1;
    }
    assert_eq!(ran, 300);
}
