//! `SpectreGunshipUpdate` against the reference
//! (`tests/cpp_harness/gen_spectre_gunship_update.cpp`): gunships ordered over crowds of
//! targets, comparing the logic seed, the orders and sleep time, every object's health,
//! position and state, and the gunship's save bytes, CRC, special power module, model
//! conditions and locomotor.

use crate::l9_world;

use std::fmt::Write;

use l9_world::*;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{Bool, ObjectId, FALSE};
use zh_common::xfer::XferSave;
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::modules::contain::open_contain::kill_object;
use zh_logic::modules::special_power::special_ability::SpecialAbility;
use zh_logic::modules::update::spectre_gunship_update::SpectreGunshipUpdate;
use zh_logic::object::weapon::WeaponTemplate;
use zh_logic::rules::combat_types::{DamageType, DeathType};
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::rules::model_state::ModelConditionFlagType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{prelude::*, RulesRegistry, SimContext};

const VECTORS: &str = include_str!("../../../../docs/golden_vectors/PKT-371.json");

const TARGETS: [&str; 3] = ["SG_Tank", "SG_Hut", "SG_Prop"];

fn definitions(rules: &mut RulesRegistry) {
    for (name, speed, accel, height) in [("SG_Orbit", 60, 60, 70), ("SG_Rush", 120, 120, 90)] {
        let mut t = LocomotorTemplate::new();
        t.parse_ini_block(&format!(
            "Locomotor {name}\n  Surfaces = AIR\n  Speed = {speed}\n  TurnRate = 180\n  \
             Acceleration = {accel}\n  Braking = {accel}\n  MinSpeed = 0\n  Lift = 100\n  \
             PreferredHeight = {height}\nEnd\n"
        ))
        .expect("locomotor");
        t.name = name.to_owned();
        rules.locomotor_store.add_template(t);
    }
    for block in [
        "Weapon SG_ShipGun\n  PrimaryDamage = 5\n  AttackRange = 2000\n  \
         DelayBetweenShots = 500\nEnd",
        "Weapon SG_Howitzer\n  PrimaryDamage = 40\n  PrimaryDamageRadius = 45\n  \
         SecondaryDamage = 10\n  SecondaryDamageRadius = 90\n  AttackRange = 2000\n  \
         DamageType = EXPLOSION\n  DeathType = EXPLODED\n  WeaponSpeed = 999999999\n  \
         DelayBetweenShots = 500\n  ClipSize = 0\nEnd",
    ] {
        let mut t = WeaponTemplate::new();
        t.parse_ini_block(block).expect("weapon");
        rules.weapon_store.add_template(t);
    }
    let powers = "SpecialPower P_SP0\n  Enum = SPECIAL_DAISY_CUTTER\n  ReloadTime = 3000\nEnd\n";
    let mut reader = IniReader::new("sp.ini", powers.as_bytes(), IniLoadType::Overwrite);
    rules
        .special_power_store
        .load_from_ini(&mut reader, &rules.science_store, &mut rules.name_keys)
        .expect("special power");
}

fn row_of(sim: &mut SimContext, did: &str, ordered: bool) -> String {
    let mut out = format!(
        "{:08x};{did}",
        sim.world.rng.get_game_logic_random_seed_crc()
    );
    let mut slots = sim.world_object_slots();
    slots.sort_by_key(|&slot| sim.object(slot).map(|o| o.id.0));
    for slot in slots {
        let health = if sim.object(slot).is_some_and(|o| o.body_slot.is_some()) {
            sim.object_health(slot).to_bits()
        } else {
            0
        };
        let o = sim.object(slot).expect("record");
        let pos = *o.thing.get_position();
        let _ = write!(
            out,
            ";{}:{health},{},{},{}{}",
            o.id.0,
            pos.x.to_bits(),
            pos.y.to_bits(),
            u8::from(o.is_disabled_by_type(DisabledType::Paralyzed) != FALSE),
            u8::from(o.is_effectively_dead() != FALSE),
        );
        let Some(gun) = module_of::<SpectreGunshipUpdate>(sim, slot) else {
            continue;
        };
        let gun = state(sim, gun);
        let _ = write!(out, ":m{gun}");
        if let Some(power) = module_of::<SpecialAbility>(sim, slot) {
            let saved = sim
                .dispatch_module(power, |m, sim, _| {
                    let mut save = XferSave::new();
                    m.xfer(&mut save, sim).expect("save");
                    save.as_bytes()
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                })
                .expect("dispatch");
            let _ = write!(out, ":p{saved}");
        }
        let o = sim.object(slot).expect("record");
        let flag =
            |f: ModelConditionFlagType| u8::from(o.model_condition.test(f.as_i32()) != FALSE);
        let _ = write!(
            out,
            ":f{}{}{}",
            flag(ModelConditionFlagType::JetAfterburner),
            flag(ModelConditionFlagType::Door1Opening),
            flag(ModelConditionFlagType::Door1Closing)
        );
        if ordered {
            let locomotor = sim.cur_locomotor(slot).expect("locomotor");
            let speed = locomotor.get_max_speed_for_condition(
                zh_logic::gamelogic::global_data::BodyDamageType::Pristine,
                zh_logic::gamelogic::global_data::BodyDamageType::ReallyDamaged,
            );
            let _ = write!(out, ":l{},{}", speed.to_bits(), locomotor.flags);
        }
    }
    out
}

struct Scenario {
    ship: ObjectId,
    centre: (f32, f32),
    ordered: bool,
}

fn apply(sim: &mut SimContext, s: &mut Scenario, op: char, args: [u32; 3]) -> String {
    let [a, b, c] = args;
    let ship = sim.find_object(s.ship);
    sim.update_partition();
    take_orders();
    let mut did = String::new();
    sim.world.frame = a;
    let target = |sim: &SimContext| sim.find_object(ObjectId(b as i32));
    let point = |x: u32, y: u32| Coord3D::new(x as f32, y as f32, 0.0);
    let gun = |sim: &mut SimContext, ship: Option<ObjectSlot>| {
        ship.and_then(|ship| module_of::<SpectreGunshipUpdate>(sim, ship))
    };
    match op {
        'U' => {
            if let Some(module) = gun(sim, ship) {
                let sleep = sim
                    .dispatch_module(module, |m, sim, ctx| {
                        m.as_update_mut().expect("update").update(sim, ctx)
                    })
                    .expect("dispatch");
                did = format!("{}{}", sleep.0, take_orders());
            }
        }
        'I' => {
            let script = b >= 100_000;
            let at = point(b % 100_000, c);
            if let Some(ship) = ship {
                let power = module_of::<SpecialAbility>(sim, ship).expect("power");
                sim.with_special_power_module(power, &mut |spm, sim, ctx| {
                    spm.do_special_power_at_location(
                        sim,
                        ctx,
                        &at,
                        -100.0,
                        if script { 0x0004_0000 } else { 0 },
                    );
                });
                s.ordered = true;
                did = take_orders();
            }
        }
        'M' => {
            if let Some(ship) = ship {
                sim.set_object_position(ship, &point(b, c));
            }
        }
        'O' => {
            if let Some(module) = gun(sim, ship) {
                let to = point(b, c);
                sim.dispatch_module(module, |m, sim, ctx| {
                    m.as_special_power_update_mut()
                        .expect("special power update")
                        .set_special_power_overridable_destination(sim, ctx, &to);
                })
                .expect("dispatch");
            }
        }
        'G' => {
            for slot in sim.world_object_slots() {
                let gattling = sim
                    .object(slot)
                    .and_then(|o| {
                        o.thing
                            .template_override()
                            .get_final(&sim.rules.thing_factory)
                    })
                    .is_some_and(|t| t.get_name() == "SG_Gattling");
                if !gattling {
                    continue;
                }
                if b != 0 {
                    sim.set_status(slot, ObjectStatusType::IsFiringWeapon);
                } else {
                    sim.clear_status(slot, ObjectStatusType::IsFiringWeapon);
                }
            }
        }
        'R' => {
            if let Some(ship) = ship {
                sim.set_object_orientation(ship, b as f32 * 0.017_453_292_5);
            }
        }
        'D' => {
            if let Some(ship) = ship {
                if b != 0 {
                    sim.set_disabled(ship, DisabledType::Hacked);
                } else {
                    sim.clear_disabled(ship, DisabledType::Hacked);
                }
            }
        }
        'V' => {
            if let Some(ship) = ship {
                kill_object(sim, ship, DamageType::Unresistable, DeathType::Normal);
            }
        }
        'S' => {
            if let Some(other) = target(sim) {
                sim.clear_status(other, ObjectStatusType::Stealthed);
                sim.clear_status(other, ObjectStatusType::Detected);
                if c != 0 {
                    sim.set_status(other, ObjectStatusType::Stealthed);
                }
                if c == 2 {
                    sim.set_status(other, ObjectStatusType::Detected);
                }
            }
        }
        'K' => {
            if let Some(other) =
                target(sim).filter(|&o| sim.object(o).is_some_and(|o| o.body_slot.is_some()))
            {
                kill_object(sim, other, DamageType::Unresistable, DeathType::Normal);
            }
        }
        'T' => {
            if let Some(other) = target(sim) {
                let (cx, cy) = s.centre;
                let to = Coord3D::new(cx - 60.0 + c as f32, cy + 60.0 - c as f32, 0.0);
                sim.set_object_position(other, &to);
            }
        }
        _ => {}
    }
    sim.process_destroy_list();
    did
}

#[test]
fn golden_spectre_gunship_update() {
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
        let mut sim = world(VECTORS, "OracleGunAI", definitions);
        sim.world
            .set_team_human(TEAMS[0], Bool::from(number("human") != 0));
        sim.world.next_object_id = 1000;
        let mut spawns = get_str(line, "spawns").expect("spawns").split(' ');
        let first: Vec<u32> = spawns
            .next()
            .expect("ship")
            .split(',')
            .map(|n| n.parse().expect("n"))
            .collect();
        // The reference makes the object and then moves it.
        sim.world.frame = number("start");
        let ship = spawn(&mut sim, &format!("SG_Ship{}", first[0]), 0, 0.0, 0.0);
        let at = Coord3D::new(f32::from_bits(first[1]), f32::from_bits(first[2]), 0.0);
        sim.set_object_position(ship, &at);
        let mut scenario = Scenario {
            ship: sim.object(ship).expect("ship").id,
            centre: (f32::from_bits(number("cx")), f32::from_bits(number("cy"))),
            ordered: false,
        };
        for entry in spawns {
            let v: Vec<u32> = entry.split(',').map(|n| n.parse().expect("n")).collect();
            spawn(
                &mut sim,
                TARGETS[v[0] as usize],
                v[1] as usize,
                f32::from_bits(v[2]),
                f32::from_bits(v[3]),
            );
        }
        sim.update_partition();
        sim.world.rng.init_random_with_seed(number("seed"));

        let rows = get_str(line, "rows").expect("rows");
        let mut rows = rows.split('|');
        let got = row_of(&mut sim, "", false);
        assert_eq!(got, rows.next().expect("row"), "vector {index}: start");
        let ops = get_str(line, "ops").expect("ops");
        for (step, op) in ops.split(' ').enumerate() {
            let (name, args) = parse_op(op);
            let did = apply(&mut sim, &mut scenario, name, args);
            let got = row_of(&mut sim, &did, scenario.ordered);
            assert_eq!(
                got,
                rows.next().expect("row"),
                "vector {index} step {step} op {op} ({ops})"
            );
            rows_compared += 1;
        }
        assert_eq!(rows.next(), None, "vector {index}: rows left");
        BUSY.with(|b| b.borrow_mut().clear());
    }
    assert_eq!(rows_compared, 200 * 40);
}
