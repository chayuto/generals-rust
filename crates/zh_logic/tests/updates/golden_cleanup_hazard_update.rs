//! `CleanupHazardUpdate` against the reference
//! (`tests/cpp_harness/gen_cleanup_hazard_update.cpp`): a unit with a recording AI among
//! hazards, scanning, attacking and cleaning an area, comparing the logic seed, the update's
//! sleep, the AI orders, the module's CRC and save bytes, the veteran weapon set flag and
//! the weapon lock.

use crate::l9_world;

use l9_world::*;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::math::Coord3D;
use zh_logic::arena::ObjectSlot;
use zh_logic::modules::update::cleanup_hazard_update::CleanupHazardUpdate;
use zh_logic::modules::CommandSourceType;
use zh_logic::object::weapon::WeaponTemplate;
use zh_logic::rules::combat_types::WeaponSetType;
use zh_logic::sim::{prelude::*, RulesRegistry, SimContext};

const VECTORS: &str = include_str!("../../../../docs/golden_vectors/PKT-313.json");

fn definitions(rules: &mut RulesRegistry) {
    let weapons = get_str(VECTORS, "weapons")
        .expect("weapons")
        .replace("\\n", "\n");
    for block in weapons.split_inclusive("End\n") {
        let mut weapon = WeaponTemplate::default();
        weapon.parse_ini_block(block).expect("weapon");
        rules.weapon_store.add_template(weapon);
    }
}

fn row_of(sim: &mut SimContext, unit: ObjectSlot, did: &str) -> String {
    let module = module_of::<CleanupHazardUpdate>(sim, unit).expect("module");
    let orders = take_orders();
    let saved = state(sim, module);
    let object = sim.object(unit).expect("unit");
    format!(
        "{:08x};{did}{orders};{saved};{}{}",
        sim.world.rng.get_game_logic_random_seed_crc(),
        i32::from(object.weapon_set_flags.test(WeaponSetType::Veteran as i32)),
        object.weapon_set.is_cur_weapon_locked()
    )
}

fn source(n: u32) -> CommandSourceType {
    match n {
        0 => CommandSourceType::FromPlayer,
        1 => CommandSourceType::FromScript,
        2 => CommandSourceType::FromAi,
        _ => CommandSourceType::FromDozer,
    }
}

#[test]
fn golden_cleanup_hazard_update() {
    let lines: Vec<&str> = VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"i\":"))
        .collect();
    assert_eq!(
        lines.len() as u32,
        get_u32(VECTORS, "vector_count").expect("count")
    );
    let float = |s: &str| f32::from_bits(s.parse().expect("bits"));
    let mut rows_compared = 0;
    for line in lines {
        let index = get_u32(line, "i").expect("i");
        let number = |key: &str| get_u32(line, key).expect("number");
        let mut sim = world(VECTORS, "OracleCleanupAI", definitions);
        sim.world.next_object_id = 1000;
        sim.world.frame = 1;
        sim.world.rng.init_random_with_seed(number("seed"));
        take_orders();
        let mut setup = get_str(line, "setup").expect("setup").split(';');
        let (ux, uy) = setup.next().expect("unit").split_once(',').expect("pos");
        let name = format!("CH_Unit{}", number("kind"));
        let unit = spawn(&mut sim, &name, 0, 0.0, 0.0);
        sim.set_object_position(unit, &Coord3D::new(float(ux), float(uy), 0.0));
        let unit_id = sim.object(unit).expect("unit").id;
        let mut others = Vec::new();
        for other in setup {
            let fields: Vec<&str> = other.split(',').collect();
            let name = if fields[0] == "1" {
                "CH_Junk"
            } else {
                "CH_Hazard"
            };
            let slot = spawn(&mut sim, name, 2, 0.0, 0.0);
            let at = Coord3D::new(float(fields[1]), float(fields[2]), 0.0);
            sim.set_object_position(slot, &at);
            others.push(sim.object(slot).expect("other").id);
        }
        sim.update_partition();

        let rows: Vec<&str> = get_str(line, "rows").expect("rows").split('|').collect();
        assert_eq!(
            row_of(&mut sim, unit, ""),
            rows[0],
            "scenario {index} start"
        );
        for (step, entry) in get_str(line, "ops").expect("ops").split('|').enumerate() {
            let (op, [a, b, c]) = parse_op(entry);
            let mut did = String::new();
            let module = module_of::<CleanupHazardUpdate>(&mut sim, unit).expect("module");
            match op {
                'U' => {
                    let sleep = sim
                        .dispatch_module(module, |m, sim, ctx| {
                            m.as_update_mut().expect("update").update(sim, ctx)
                        })
                        .expect("dispatch");
                    did = sleep.0.to_string();
                }
                'S' => {
                    let at = Coord3D::new(f32::from_bits(a), f32::from_bits(b), 0.0);
                    sim.trigger_cleanup_area(unit, &at, f32::from_bits(c));
                }
                'B' => {
                    set_busy(unit_id.0, a != 0);
                    set_in_busy_state(unit_id.0, b != 0);
                }
                'C' => {
                    if sim.has_ai(unit) != 0 {
                        sim.object_mut(unit).expect("unit").ai_last_command_source = source(a);
                    }
                }
                'M' => {
                    let at = Coord3D::new(f32::from_bits(a), f32::from_bits(b), 0.0);
                    sim.set_object_position(unit, &at);
                }
                'H' | 'K' => {
                    let slot = others
                        .get(a as usize)
                        .and_then(|&id| sim.find_object(id));
                    if let Some(slot) = slot {
                        if op == 'K' {
                            sim.destroy_object(slot);
                        } else {
                            let at = Coord3D::new(f32::from_bits(b), f32::from_bits(c), 0.0);
                            sim.set_object_position(slot, &at);
                        }
                    }
                }
                'N' => {
                    let slot = spawn(&mut sim, "CH_Hazard", 2, 0.0, 0.0);
                    let at = Coord3D::new(f32::from_bits(b), f32::from_bits(c), 0.0);
                    sim.set_object_position(slot, &at);
                    others.push(sim.object(slot).expect("hazard").id);
                }
                _ => panic!("op {op}"),
            }
            sim.process_destroy_list();
            sim.update_partition();
            assert_eq!(
                row_of(&mut sim, unit, &did),
                rows[step + 1],
                "scenario {index} step {step} {entry}"
            );
            rows_compared += 1;
        }
        clear(&mut sim);
    }
    assert_eq!(rows_compared, 150 * 80);
}
