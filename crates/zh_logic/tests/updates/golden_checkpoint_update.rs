//! `CheckpointUpdate` against the reference (`tests/cpp_harness/gen_checkpoint_update.cpp`):
//! gates of box and cylinder geometry among allies, enemies and neutrals, comparing the
//! logic seed, the update's sleep, the module's CRC and save bytes, the gate's radii and
//! the drawable's door conditions.

use crate::l9_world;

use l9_world::*;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::math::Coord3D;
use zh_logic::arena::ObjectSlot;
use zh_logic::modules::update::checkpoint_update::CheckpointUpdate;
use zh_logic::rules::model_state::ModelConditionFlagType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{prelude::*, SimContext};

const VECTORS: &str = include_str!("../../../../docs/golden_vectors/PKT-311.json");

fn row_of(sim: &mut SimContext, gate: ObjectSlot, did: &str) -> String {
    let module = module_of::<CheckpointUpdate>(sim, gate).expect("module");
    let saved = state(sim, module);
    let object = sim.object(gate).expect("gate");
    let door = |flag: ModelConditionFlagType| i32::from(object.model_condition.test(flag as i32));
    format!(
        "{:08x};{did};{saved};{:08x},{:08x};{}{}",
        sim.world.rng.get_game_logic_random_seed_crc(),
        object.geometry.get_minor_radius().to_bits(),
        object.geometry.get_bounding_circle_radius().to_bits(),
        door(ModelConditionFlagType::Door1Opening),
        door(ModelConditionFlagType::Door1Closing)
    )
}

#[test]
fn golden_checkpoint_update() {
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
        let mut sim = world(VECTORS, "OracleCheckpointAI", |_| {});
        sim.world.next_object_id = 1000;
        sim.world.frame = 1;
        sim.world.rng.init_random_with_seed(number("seed"));
        let mut setup = get_str(line, "setup").expect("setup").split(';');
        let base = float(setup.next().expect("base"));
        let name = format!("CK_Gate{}", number("kind"));
        let gate = spawn(&mut sim, &name, 0, 0.0, 0.0);
        sim.set_object_position(gate, &Coord3D::new(base, base, 0.0));
        let mut others = Vec::new();
        for other in setup {
            let fields: Vec<&str> = other.split(',').collect();
            let name = format!("CK_Other{}", fields[0]);
            let slot = spawn(&mut sim, &name, fields[1].parse().expect("team"), 0.0, 0.0);
            let at = Coord3D::new(float(fields[2]), float(fields[3]), 0.0);
            sim.set_object_position(slot, &at);
            others.push(sim.object(slot).expect("other").id);
        }
        sim.update_partition();

        let rows: Vec<&str> = get_str(line, "rows").expect("rows").split('|').collect();
        assert_eq!(
            row_of(&mut sim, gate, ""),
            rows[0],
            "scenario {index} start"
        );
        for (step, entry) in get_str(line, "ops").expect("ops").split('|').enumerate() {
            let (op, [a, b, c]) = parse_op(entry);
            let at = Coord3D::new(f32::from_bits(b), f32::from_bits(c), 0.0);
            let mut did = String::new();
            let known = others.get(a as usize).and_then(|&id| sim.find_object(id));
            match op {
                'U' => {
                    let module = module_of::<CheckpointUpdate>(&mut sim, gate).expect("module");
                    let sleep = sim
                        .dispatch_module(module, |m, sim, ctx| {
                            m.as_update_mut().expect("update").update(sim, ctx)
                        })
                        .expect("dispatch");
                    did = sleep.0.to_string();
                }
                'H' => {
                    if let Some(slot) = known {
                        sim.set_object_position(slot, &at);
                    }
                }
                'N' => {
                    let name = format!("CK_Other{}", a / 4);
                    let slot = spawn(&mut sim, &name, (a % 4) as usize, 0.0, 0.0);
                    sim.set_object_position(slot, &at);
                    others.push(sim.object(slot).expect("new").id);
                }
                'K' => {
                    if let Some(slot) = known {
                        sim.destroy_object(slot);
                    }
                }
                'Q' => {
                    if let Some(slot) = known {
                        sim.set_status(slot, ObjectStatusType::Stealthed);
                    }
                }
                _ => panic!("op {op}"),
            }
            sim.process_destroy_list();
            sim.update_partition();
            assert_eq!(
                row_of(&mut sim, gate, &did),
                rows[step + 1],
                "scenario {index} step {step} {entry}"
            );
            rows_compared += 1;
        }
        clear(&mut sim);
    }
    assert_eq!(rows_compared, 160 * 60);
}
