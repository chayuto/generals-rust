//! `FireOCLAfterWeaponCooldownUpdate` against the reference
//! (`tests/cpp_harness/gen_fire_ocl_after_weapon_cooldown_update.cpp`): units whose weapons
//! look as if they fired and cooled down, with weapon locks and upgrades, comparing the
//! logic seed, the update's sleep, the module's CRC and save bytes, and every object the
//! creation list makes with its lifetime module.

use crate::l9_world;

use std::fmt::Write;

use l9_world::*;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::types::FALSE;
use zh_logic::arena::ObjectSlot;
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::modules::update::fire_ocl_after_weapon_cooldown_update::FireOclAfterWeaponCooldownUpdate;
use zh_logic::modules::update::lifetime_update::LifetimeUpdate;
use zh_logic::object::weapon::WeaponTemplate;
use zh_logic::object::weapon_set::{WeaponLockType, WeaponSlotType};
use zh_logic::sim::{prelude::*, RulesRegistry, SimContext};

const VECTORS: &str = include_str!("../../../../docs/golden_vectors/PKT-326.json");

fn text(key: &str) -> String {
    get_str(VECTORS, key).expect(key).replace("\\n", "\n")
}

fn definitions(rules: &mut RulesRegistry) {
    let upgrades = text("upgrades");
    let mut reader = IniReader::new("upgrade.ini", upgrades.as_bytes(), IniLoadType::Overwrite);
    rules
        .upgrade_center
        .load_from_ini(&mut reader, &mut rules.name_keys)
        .expect("upgrades");
    for block in text("weapons").split_inclusive("End\n") {
        let mut weapon = WeaponTemplate::default();
        weapon.parse_ini_block(block).expect("weapon");
        rules.weapon_store.add_template(weapon);
    }
    let mut loader = GameDataLoader::new();
    loader.load_bytes("ocl.ini", text("ocl").as_bytes(), IniLoadType::Overwrite);
    assert!(loader.report.failures.is_empty(), "ocl");
    rules.ocl_store = loader.rules.ocl_store;
    rules.ocl_names = loader.rules.ocl_names;
}

fn row_of(sim: &mut SimContext, unit: ObjectSlot, did: &str, next: &mut i32) -> String {
    let module = module_of::<FireOclAfterWeaponCooldownUpdate>(sim, unit).expect("module");
    let saved = state(sim, module);
    let mut out = format!(
        "{:08x};{did};{saved}",
        sim.world.rng.get_game_logic_random_seed_crc()
    );
    let mut slots = sim.world_object_slots();
    slots.sort_by_key(|&slot| sim.object(slot).map(|o| o.id.0));
    for slot in slots {
        let id = sim.object(slot).expect("record").id.0;
        if id < *next {
            continue;
        }
        let life = module_of::<LifetimeUpdate>(sim, slot).expect("lifetime");
        let saved = state(sim, life);
        let _ = write!(out, ";{id}:{saved}");
    }
    *next = sim.world.next_object_id as i32;
    out
}

#[test]
fn golden_fire_ocl_after_weapon_cooldown_update() {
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
        let mut sim = world(VECTORS, "OracleFireOclAI", definitions);
        sim.world.next_object_id = 1000;
        sim.world.frame = number("start");
        sim.world.rng.init_random_with_seed(number("seed"));
        let name = format!("FO_Unit{}", number("kind"));
        let unit = spawn(&mut sim, &name, 0, 500.0, 500.0);
        let team = sim.object(unit).expect("unit").team_id;
        sim.update_partition();

        let mut next = sim.world.next_object_id as i32;
        let rows: Vec<&str> = get_str(line, "rows").expect("rows").split('|').collect();
        assert_eq!(
            row_of(&mut sim, unit, "", &mut next),
            rows[0],
            "scenario {index} start"
        );
        for (step, entry) in get_str(line, "ops").expect("ops").split('|').enumerate() {
            let (op, [frame, a, b]) = parse_op(entry);
            sim.world.frame = frame;
            match op {
                'F' => {
                    let set = &mut sim.object_mut(unit).expect("unit").weapon_set;
                    let slot = set.get_cur_weapon_slot();
                    if set.has_any_weapon() != FALSE {
                        if let Some(weapon) = set.get_weapon_in_weapon_slot_mut(slot) {
                            weapon.last_fire_frame = a;
                            weapon.when_we_can_fire_again = b;
                        }
                    }
                }
                'L' => {
                    let slot = if a == 0 {
                        WeaponSlotType::Primary
                    } else {
                        WeaponSlotType::Secondary
                    };
                    sim.lock_weapon_slot(unit, slot, WeaponLockType::LockedTemporarily);
                }
                'G' => sim.grant_upgrade(unit, "U_FO_A", FALSE),
                'R' => sim.remove_upgrade(unit, "U_FO_A"),
                'P' => sim.grant_player_upgrade(team, "U_FO_P"),
                'Q' => sim
                    .world
                    .players
                    .player_mut(PLAYERS[0])
                    .expect("player")
                    .remove_upgrade("U_FO_P"),
                _ => panic!("op {op}"),
            }
            let module =
                module_of::<FireOclAfterWeaponCooldownUpdate>(&mut sim, unit).expect("module");
            let sleep = sim
                .dispatch_module(module, |m, sim, ctx| {
                    m.as_update_mut().expect("update").update(sim, ctx)
                })
                .expect("dispatch");
            assert_eq!(
                row_of(&mut sim, unit, &sleep.0.to_string(), &mut next),
                rows[step + 1],
                "scenario {index} step {step} {entry}"
            );
            rows_compared += 1;
        }
    }
    assert_eq!(rows_compared, 120 * 90);
}
