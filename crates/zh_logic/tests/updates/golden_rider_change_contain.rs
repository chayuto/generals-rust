//! `RiderChangeContain` against the reference
//! (`tests/cpp_harness/gen_rider_change_contain.cpp`): bikes with the stock AI whose riders
//! mount, swap, leave, are shot off and leave the bike to scuttle.

use crate::l9_world;

use l9_world::*;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::math::Coord3D;
use zh_common::types::{ObjectId, VeterancyLevel};
use zh_logic::arena::ObjectSlot;
use zh_logic::rules::combat_types::{DamageType, WeaponSetType};
use zh_logic::combat::damage::DamageInfo;
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::sim::{prelude::*, SimContext};

const VECTORS: &str = include_str!("../../../../docs/golden_vectors/PKT-294.json");

fn list(values: impl Iterator<Item = i32>) -> String {
    values.map(|v| format!("{v} ")).collect()
}

fn row_of(sim: &mut SimContext, bike: ObjectSlot, riders: &[ObjectId], did: &str) -> String {
    let module = sim.object(bike).and_then(|o| o.contain_slot).expect("contain");
    let saved = state(sim, module);
    let contained = sim
        .dispatch_module(module, |m, sim, ctx| {
            let contain = m.as_contain().expect("contain facet");
            list(contain.get_contained_items(sim, ctx).iter().map(|id| id.0))
        })
        .expect("dispatch");
    let o = sim.object(bike).expect("bike");
    let status = list((0..45).filter(|&b| o.status.test(b) != 0));
    let models = list((0..117).filter(|&b| o.model_condition.test(b) != 0));
    let weapons = list(
        (0..32).filter(|&f| WeaponSetType::from_i32(f).is_some() && o.weapon_set_flags.test(f) != 0),
    );
    let mut out = format!(
        "{:08x};{did};{saved};{contained};{status};{models};{weapons};{};{} {};{} {} {} {};",
        sim.world.rng.get_game_logic_random_seed_crc(),
        o.command_set_override,
        o.cur_locomotor_set as i32,
        o.ai_last_command_source as i32,
        o.experience_tracker.get_veterancy_level() as i32,
        o.experience_tracker.get_current_experience(),
        i32::from(o.experience_tracker.is_trainable()),
        i32::from(o.is_effectively_dead())
    );
    for &id in riders {
        let Some(slot) = sim.find_object(id) else {
            out.push_str("- ");
            continue;
        };
        let valid = sim
            .dispatch_module(module, |m, sim, ctx| {
                m.as_contain()
                    .expect("contain facet")
                    .is_valid_container_for(sim, ctx, slot, 1)
            })
            .expect("dispatch");
        let r = sim.object(slot).expect("rider");
        out.push_str(&format!(
            "{},{},{}{}{valid} ",
            r.experience_tracker.get_veterancy_level() as i32,
            r.experience_tracker.get_current_experience(),
            i32::from(r.contained_by.is_some()),
            i32::from(r.is_effectively_dead())
        ));
    }
    out
}

#[test]
fn golden_rider_change_contain() {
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
        let mut sim = world(VECTORS, "OracleRiderAI", |rules| {
            let text = get_str(VECTORS, "locomotors")
                .expect("locomotors")
                .replace("\\n", "\n");
            for block in text.split_inclusive("End\n") {
                let mut t = LocomotorTemplate::new();
                t.parse_ini_block(block).expect("locomotor");
                t.name = block.split_whitespace().nth(1).expect("name").to_owned();
                rules.locomotor_store.add_template(t);
            }
        });
        sim.world.next_object_id = 1000;
        sim.world.frame = 1;
        sim.world.rng.init_random_with_seed(number("seed"));
        let name = format!("RC_Bike{}", number("kind"));
        let bike = spawn(&mut sim, &name, 0, 0.0, 0.0);
        sim.set_object_position(bike, &Coord3D::new(500.0, 500.0, 0.0));
        let bike_id = sim.object(bike).expect("bike").id;
        let mut riders = Vec::new();
        for (i, kind) in get_str(line, "setup").expect("setup").split(';').enumerate() {
            let slot = spawn(&mut sim, &format!("RC_Rider{kind}"), 0, 0.0, 0.0);
            let at = Coord3D::new(520.0 + 10.0 * i as f32, 500.0, 0.0);
            sim.set_object_position(slot, &at);
            riders.push(sim.object(slot).expect("rider").id);
        }
        sim.update_partition();

        let rows: Vec<&str> = get_str(line, "rows").expect("rows").split('|').collect();
        assert_eq!(
            row_of(&mut sim, bike, &riders, ""),
            rows[0],
            "scenario {index} start"
        );
        for (step, entry) in get_str(line, "ops").expect("ops").split('|').enumerate() {
            let (op, [a, b, _]) = parse_op(entry);
            let mut did = String::new();
            let module = sim.object(bike).and_then(|o| o.contain_slot).expect("contain");
            let rider = sim.find_object(riders[a as usize]);
            match op {
                'A' => {
                    if let Some(rider) = rider {
                        let free = sim
                            .object(rider)
                            .is_some_and(|o| o.contained_by.is_none() && !o.is_effectively_dead() != 0);
                        let added = sim
                            .dispatch_module(module, |m, sim, ctx| {
                                let contain = m.as_contain_mut().expect("contain facet");
                                if free && contain.is_valid_container_for(sim, ctx, rider, 1) != 0 {
                                    contain.add_to_contain(sim, ctx, rider);
                                    true
                                } else {
                                    false
                                }
                            })
                            .expect("dispatch");
                        if added {
                            did = "added".to_owned();
                        }
                    }
                }
                'R' => {
                    if let Some(rider) = rider {
                        if sim.object(rider).expect("rider").contained_by == Some(bike) {
                            sim.contain_remove(bike, rider, 0);
                        }
                    }
                }
                'U' => {
                    let sleep = sim
                        .dispatch_module(module, |m, sim, ctx| {
                            m.as_update_mut().expect("update").update(sim, ctx)
                        })
                        .expect("dispatch");
                    did = sleep.0.to_string();
                }
                'V' | 'X' => {
                    let target = if op == 'V' { rider } else { Some(bike) };
                    if let Some(target) = target {
                        let level = [
                            VeterancyLevel::Regular,
                            VeterancyLevel::Veteran,
                            VeterancyLevel::Elite,
                            VeterancyLevel::Heroic,
                        ][b as usize];
                        sim.set_veterancy_level(target, level, 0, 0);
                    }
                }
                'T' => sim.world.frame += b,
                'Q' => {
                    did = sim
                        .dispatch_module(module, |m, sim, ctx| {
                            let busy = m.as_exit().expect("exit").is_exit_busy(sim, ctx);
                            let contain = m.as_contain().expect("contain facet");
                            format!("{busy}{} 0", contain.get_contain_max(sim, ctx))
                        })
                        .expect("dispatch");
                }
                'K' => {
                    let mut damage = DamageInfo::default();
                    damage.input.damage_type = DamageType::KillPilot;
                    damage.input.source_id = ObjectId::INVALID;
                    damage.input.amount = 1.0;
                    sim.attempt_damage(bike, &mut damage);
                }
                _ => panic!("op {op}"),
            }
            sim.process_destroy_list();
            sim.update_partition();
            let actual = if sim.find_object(bike_id).is_some() {
                row_of(&mut sim, bike, &riders, &did)
            } else {
                "gone".to_owned()
            };
            assert_eq!(actual, rows[step + 1], "scenario {index} step {step} {entry}");
            rows_compared += 1;
            if step + 2 == rows.len() {
                break;
            }
        }
        clear(&mut sim);
    }
    assert!(rows_compared > 1000);
}
