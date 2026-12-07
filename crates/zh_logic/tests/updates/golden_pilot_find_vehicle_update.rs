//! `PilotFindVehicleUpdate` against the reference
//! (`tests/cpp_harness/gen_pilot_find_vehicle_update.cpp`): pilots among vehicles,
//! comparing the logic seed, the orders and sleep time of each update and the modules'
//! save bytes and CRC.

use crate::l9_world;

use l9_world::*;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::math::Coord3D;
use zh_common::types::{Bool, ObjectId, VeterancyLevel, FALSE};
use zh_logic::ai::ai_player::AiPlayer;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::modules::contain::open_contain::kill_object;
use zh_logic::modules::update::pilot_find_vehicle_update::PilotFindVehicleUpdate;
use zh_logic::player::seams::AiKind;
use zh_logic::rules::combat_types::{DamageType, DeathType};
use zh_logic::sim::{prelude::*, SimContext};

const VECTORS: &str = include_str!("../../../../docs/golden_vectors/PKT-349.json");

const TEMPLATES: [&str; 8] = [
    "PF_Pilot", "PF_Eager", "PF_NoAI", "PF_Tank", "PF_Truck", "PF_Dozer", "PF_Inf", "PF_Hulk",
];

fn level(value: u32) -> VeterancyLevel {
    [
        VeterancyLevel::Regular,
        VeterancyLevel::Veteran,
        VeterancyLevel::Elite,
        VeterancyLevel::Heroic,
    ][value as usize]
}

fn apply(sim: &mut SimContext, op: char, args: [u32; 3]) -> String {
    let [a, b, c] = args;
    let target = sim.find_object(ObjectId(a as i32));
    sim.update_partition();
    take_orders();
    let mut did = String::new();
    match (op, target) {
        ('U', Some(me)) => {
            if let Some(module) = module_of::<PilotFindVehicleUpdate>(sim, me) {
                let sleep = sim
                    .dispatch_module(module, |m, sim, ctx| {
                        m.as_update_mut().expect("update").update(sim, ctx)
                    })
                    .expect("dispatch");
                did = format!("{}{}", sleep.0, take_orders());
            }
        }
        ('B', _) => set_busy(a as i32, b != 0),
        ('P', _) => {
            // The owner's AI is there only when it is a computer player.
            if let Some(ai) = sim.world.ai_players.get_mut(&PLAYERS[0]) {
                ai.base_center_set = Bool::from(b != 0);
                ai.base_center = Coord3D::new(c as f32, c as f32 + 0.5, 3.0);
            }
        }
        ('M', Some(other)) => {
            sim.set_object_position(other, &Coord3D::new(b as f32, c as f32, 0.0));
        }
        ('Z', Some(other)) => {
            let mut pos = *sim.object(other).expect("object").thing.get_position();
            pos.z = b as f32;
            sim.set_object_position(other, &pos);
        }
        ('H', Some(other)) => {
            let mut damage = DamageInfo::default();
            damage.input.damage_type = DamageType::Unresistable;
            damage.input.death_type = DeathType::Normal;
            damage.input.source_id = ObjectId::INVALID;
            damage.input.amount = b as f32;
            sim.attempt_damage(other, &mut damage);
        }
        ('V', Some(other)) => sim.set_veterancy_level(other, level(b), FALSE, FALSE),
        ('K', Some(other)) => {
            kill_object(sim, other, DamageType::Unresistable, DeathType::Normal);
        }
        _ => {}
    }
    sim.process_destroy_list();
    did
}

#[test]
fn golden_pilot_find_vehicle_update() {
    let lines: Vec<&str> = VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"i\":"))
        .collect();
    assert_eq!(
        lines.len() as u32,
        get_u32(VECTORS, "vector_count").expect("count")
    );
    let mut sim = world(VECTORS, "OraclePilotAI", |_| {});
    let mut rows_compared = 0;
    for line in lines {
        let index = get_u32(line, "i").expect("i");
        let number = |key: &str| get_u32(line, key).expect("number");
        let human = number("human") != 0;
        sim.world.set_team_human(TEAMS[0], Bool::from(human));
        sim.world.ai_players.clear();
        if !human {
            sim.world.ai_players.insert(
                PLAYERS[0],
                AiPlayer::new(AiKind::Standard, PLAYERS[0], 0, 1, 0),
            );
        }
        sim.world.frame = number("frame");
        sim.world.rng.init_random_with_seed(number("seed"));
        sim.world.next_object_id = 1000;
        for entry in get_str(line, "spawns").expect("spawns").split(' ') {
            let v: Vec<u32> = entry.split(',').map(|n| n.parse().expect("n")).collect();
            let slot = spawn(
                &mut sim,
                TEMPLATES[v[0] as usize],
                v[1] as usize,
                f32::from_bits(v[2]),
                f32::from_bits(v[3]),
            );
            if v[4] != 0 {
                sim.set_veterancy_level(slot, level(v[4]), FALSE, FALSE);
            }
        }

        let rows = get_str(line, "rows").expect("rows");
        let mut rows = rows.split('|');
        let got = row::<PilotFindVehicleUpdate>(&mut sim, "");
        assert_eq!(got, rows.next().expect("row"), "vector {index}: start");
        let ops = get_str(line, "ops").expect("ops");
        for (step, op) in ops.split(' ').enumerate() {
            let (name, args) = parse_op(op);
            let did = apply(&mut sim, name, args);
            let got = row::<PilotFindVehicleUpdate>(&mut sim, &did);
            assert_eq!(
                got,
                rows.next().expect("row"),
                "vector {index} step {step} op {op} ({ops})"
            );
            rows_compared += 1;
        }
        assert_eq!(rows.next(), None, "vector {index}: rows left");
        clear(&mut sim);
    }
    assert_eq!(rows_compared, 500 * 30);
}
