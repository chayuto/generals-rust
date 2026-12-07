//! `CountermeasuresBehavior` against the reference
//! (`tests/cpp_harness/gen_countermeasures_behavior.cpp`): aircraft told of missiles,
//! upgraded, flying, turning, reloading and losing flares, comparing the logic seed, the
//! update's sleep, the diversion answer, every object's transform, the module's save bytes
//! and CRC, and the physics state of the aircraft and its flares.

use crate::l9_world;

use std::fmt::Write;

use l9_world::*;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{ObjectId, FALSE};
use zh_logic::modules::behavior::countermeasures_behavior::CountermeasuresBehavior;
use zh_logic::modules::contain::open_contain::kill_object;
use zh_logic::modules::update::physics_update::PhysicsBehavior;
use zh_logic::rules::combat_types::{DamageType, DeathType};
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{prelude::*, RulesRegistry, SimContext};

const VECTORS: &str = include_str!("../../../../docs/golden_vectors/PKT-266.json");

fn definitions(rules: &mut RulesRegistry) {
    let upgrades = get_str(VECTORS, "upgrades")
        .expect("upgrades")
        .replace("\\n", "\n");
    let mut reader = IniReader::new("upgrade.ini", upgrades.as_bytes(), IniLoadType::Overwrite);
    rules
        .upgrade_center
        .load_from_ini(&mut reader, &mut rules.name_keys)
        .expect("upgrades");
}

fn row_of(sim: &mut SimContext, did: &str) -> String {
    let mut out = format!(
        "{:08x};{did}",
        sim.world.rng.get_game_logic_random_seed_crc()
    );
    let mut slots = sim.world_object_slots();
    slots.sort_by_key(|&slot| sim.object(slot).map(|o| o.id.0));
    for slot in slots {
        let o = sim.object(slot).expect("record");
        let pos = *o.thing.get_position();
        let _ = write!(
            out,
            ";{}:{},{},{},{}",
            o.id.0,
            pos.x.to_bits(),
            pos.y.to_bits(),
            pos.z.to_bits(),
            o.thing.get_orientation().to_bits()
        );
        if let Some(module) = module_of::<CountermeasuresBehavior>(sim, slot) {
            let saved = state(sim, module);
            let active = sim
                .dispatch_module(module, |m, _, _| {
                    m.as_countermeasures().expect("facet").is_active()
                })
                .expect("dispatch");
            let _ = write!(out, ":m{saved}{}", if active != FALSE { '+' } else { '-' });
        }
        if let Some(physics) = module_of::<PhysicsBehavior>(sim, slot) {
            let saved = state(sim, physics);
            let _ = write!(out, ":p{saved}");
        }
    }
    out
}

fn apply(
    sim: &mut SimContext,
    plane_id: ObjectId,
    team: usize,
    op: char,
    [a, b, c]: [u32; 3],
) -> String {
    sim.update_partition();
    sim.world.frame = a;
    let plane = sim.find_object(plane_id);
    let module = plane.and_then(|slot| module_of::<CountermeasuresBehavior>(sim, slot));
    let mut did = String::new();
    if let Some(module) = module {
        let sleep = sim
            .dispatch_module(module, |m, sim, ctx| {
                m.as_update_mut().expect("update").update(sim, ctx)
            })
            .expect("dispatch");
        let _ = write!(did, "{},", sleep.0);
    }
    sim.process_destroy_list();
    match op {
        'R' => {
            let name = if b != 0 { "CM_Junk" } else { "CM_Missile" };
            let missile = spawn(sim, name, (team + 1) % 3, 0.0, 0.0);
            if let Some(plane) = plane {
                sim.report_missile_to_countermeasures(plane, missile);
            }
            sim.destroy_object(missile);
        }
        'C' => {
            if let (Some(_), Some(plane)) = (module, plane) {
                let id = sim.calculate_countermeasure_to_divert_to(plane);
                let _ = write!(did, "{}", id.0);
            }
        }
        'L' => {
            if let Some(plane) = plane {
                sim.reload_countermeasures(plane);
            }
        }
        'K' => {
            let mut slots = sim.world_object_slots();
            slots.retain(|&s| sim.object(s).map(|o| o.id) != Some(plane_id));
            slots.sort_by_key(|&slot| sim.object(slot).map(|o| o.id.0));
            if !slots.is_empty() {
                let at = if b % 2 != 0 {
                    slots.len() - 1
                } else {
                    (b as usize / 2) % slots.len()
                };
                sim.destroy_object(slots[at]);
            }
        }
        'G' => {
            if let Some(plane) = plane {
                sim.grant_upgrade(plane, "U_CM", FALSE);
            }
        }
        'A' => {
            if let Some(plane) = plane {
                if b != 0 {
                    sim.set_status(plane, ObjectStatusType::AirborneTarget);
                } else {
                    sim.clear_status(plane, ObjectStatusType::AirborneTarget);
                }
            }
        }
        'P' => {
            if let Some(plane) = plane {
                let force = Coord3D::new(b as f32 - 200.0, c as f32 - 200.0, 0.0);
                sim.physics_apply_motive_force(plane, &force);
                let physics = module_of::<PhysicsBehavior>(sim, plane).expect("physics");
                sim.dispatch_module(physics, |m, sim, ctx| {
                    m.as_update_mut().expect("update").update(sim, ctx);
                })
                .expect("dispatch");
            }
        }
        'O' => {
            if let Some(plane) = plane {
                sim.set_object_orientation(plane, f32::from_bits(b));
                let mut to = *sim.object(plane).expect("plane").thing.get_position();
                to.x = 300.0 + c as f32 * 0.5;
                sim.set_object_position(plane, &to);
            }
        }
        'V' => {
            if let Some(plane) = plane {
                kill_object(sim, plane, DamageType::Unresistable, DeathType::Normal);
            }
        }
        _ => {}
    }
    sim.process_destroy_list();
    did
}

#[test]
fn golden_countermeasures_behavior() {
    let lines: Vec<&str> = VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"i\":"))
        .collect();
    assert_eq!(
        lines.len() as u32,
        get_u32(VECTORS, "vector_count").expect("count")
    );
    let mut rows_compared = 0;
    for line in lines {
        let index = get_u32(line, "i").expect("i");
        let number = |key: &str| get_u32(line, key).expect("number");
        let mut sim = world(VECTORS, "OracleCmAI", definitions);
        sim.world.next_object_id = 1000;
        sim.world.frame = number("start");
        let team = number("team") as usize;
        let name = format!("CM_Plane{}", number("kind"));
        let plane = spawn(&mut sim, &name, team, 0.0, 0.0);
        let float = |key: &str| f32::from_bits(number(key));
        let at = Coord3D::new(float("x"), float("y"), float("z"));
        sim.set_object_position(plane, &at);
        sim.set_object_orientation(plane, float("angle"));
        let plane_id = sim.object(plane).expect("plane").id;
        sim.update_partition();
        sim.world.rng.init_random_with_seed(number("seed"));

        let rows: Vec<&str> = get_str(line, "rows").expect("rows").split('|').collect();
        assert_eq!(row_of(&mut sim, ""), rows[0], "scenario {index} start");
        for (step, entry) in get_str(line, "ops").expect("ops").split('|').enumerate() {
            let (op, args) = parse_op(entry);
            let did = apply(&mut sim, plane_id, team, op, args);
            assert_eq!(
                row_of(&mut sim, &did),
                rows[step + 1],
                "scenario {index} step {step} {entry}"
            );
            rows_compared += 1;
        }
    }
    assert_eq!(rows_compared, 80 * 60);
}

/// `Object::hasCountermeasures` needs the upgrade: a weapon only tells a plane of its
/// missile (and draws the evasion roll) once the module is active. Generated game
/// g1_002 (frame 8696) drew the roll for a plane without the upgrade.
#[test]
fn only_an_upgraded_plane_has_countermeasures() {
    let mut sim = world(VECTORS, "OracleCmAI", definitions);
    sim.world.next_object_id = 1000;
    let plane = spawn(&mut sim, "CM_Plane0", 0, 0.0, 0.0);
    assert_eq!(sim.has_countermeasures(plane), FALSE);
    sim.grant_upgrade(plane, "U_CM", FALSE);
    assert_ne!(sim.has_countermeasures(plane), FALSE);
}
