//! `ParticleUplinkCannonUpdate` against the reference
//! (`tests/cpp_harness/gen_particle_uplink_cannon_update.cpp`): cannons fired by players
//! and scripts at crowds, comparing the logic seed, the scorch marks (the beam's position
//! and radius), every object's health and position, and the cannon's save bytes, CRC,
//! special power module, model conditions and queries.

use crate::l9_world;

use std::fmt::Write;

use l9_world::*;
use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{ObjectId, FALSE};
use zh_common::xfer::XferSave;
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::modules::contain::open_contain::kill_object;
use zh_logic::modules::special_power::special_ability::SpecialAbility;
use zh_logic::modules::update::particle_uplink_cannon_update::ParticleUplinkCannonUpdate;
use zh_logic::rules::combat_types::{DamageType, DeathType};
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::rules::model_state::ModelConditionFlagType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{prelude::*, RulesRegistry, SimContext};

const VECTORS: &str = include_str!("../../../../docs/golden_vectors/PKT-347.json");

fn definitions(rules: &mut RulesRegistry) {
    rules
        .module_registry
        .register_w3d_draw_stubs(&mut rules.name_keys);
    let powers = "SpecialPower P_SP0\n  Enum = SPECIAL_DAISY_CUTTER\n  ReloadTime = 3000\nEnd\n";
    let mut reader = IniReader::new("sp.ini", powers.as_bytes(), IniLoadType::Overwrite);
    rules
        .special_power_store
        .load_from_ini(&mut reader, &rules.science_store, &mut rules.name_keys)
        .expect("special power");
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The CRC and save in the oracle's form: version 3, the unset node block as `N`, then the
/// beam radius, which the port writes itself as version 4 and the reference does not save.
fn full_state(sim: &mut SimContext, module: ModuleSlot) -> String {
    let radius = sim
        .dispatch_module(module, |m, _, _| {
            let cannon = m
                .as_any()
                .and_then(|a| a.downcast_ref::<ParticleUplinkCannonUpdate>())
                .expect("cannon");
            let mut radius = cannon.orbit_to_target_laser_radius;
            let mut save = XferSave::new();
            radius.xfer(&mut save).expect("radius");
            hex(save.as_bytes())
        })
        .expect("dispatch");
    let mut saved = state(sim, module);
    if !cfg!(feature = "retail-xfer-save") {
        assert!(saved.ends_with(&radius), "version 4 ends with the radius");
        saved.truncate(saved.len() - radius.len());
        let version = saved.find(',').expect("state") + 1;
        assert_eq!(&saved[version..version + 2], "04");
        saved.replace_range(version..version + 2, "03");
    }
    pack(saved) + &radius
}

/// The oracle's short form of the node block while it is unset.
fn pack(state: String) -> String {
    let (crc, save) = state.split_once(',').expect("state");
    let mut unset = "0".repeat(384);
    for _ in 0..16 {
        for value in [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0] {
            unset.push_str(if value == 1 { "0000803f" } else { "00000000" });
        }
    }
    let from = (save.len() / 2 - 1221 + 156) * 2;
    let mut save = save.to_owned();
    if save.get(from..from + unset.len()) == Some(unset.as_str()) {
        save.replace_range(from..from + unset.len(), "N");
    }
    format!("{crc},{save}")
}

fn row_of(sim: &mut SimContext, did: &str) -> String {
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
            ";{}:{health},{},{}",
            o.id.0,
            pos.x.to_bits(),
            pos.y.to_bits()
        );
        let Some(cannon) = module_of::<ParticleUplinkCannonUpdate>(sim, slot) else {
            continue;
        };
        let saved = full_state(sim, cannon);
        let _ = write!(out, ":m{saved}");
        let power = module_of::<SpecialAbility>(sim, slot).expect("power");
        let saved = sim
            .dispatch_module(power, |m, sim, _| {
                let mut save = XferSave::new();
                m.xfer(&mut save, sim).expect("save");
                hex(save.as_bytes())
            })
            .expect("dispatch");
        let _ = write!(out, ":p{saved}");
        let o = sim.object(slot).expect("record");
        let flag =
            |f: ModelConditionFlagType| u8::from(o.model_condition.test(f.as_i32()) != FALSE);
        let _ = write!(
            out,
            ":f{}{}{}",
            flag(ModelConditionFlagType::Packing),
            flag(ModelConditionFlagType::Unpacking),
            flag(ModelConditionFlagType::Deployed)
        );
        let queries = sim
            .dispatch_module(cannon, |m, sim, _| {
                let u = m.as_special_power_update().expect("special power update");
                format!(
                    "{}{}{}",
                    u8::from(u.is_active() != FALSE),
                    u8::from(u.is_power_currently_in_use(sim, None) != FALSE),
                    u8::from(u.has_overridable_destination_active() != FALSE)
                )
            })
            .expect("dispatch");
        let _ = write!(out, ":q{queries}");
    }
    out
}

fn apply(sim: &mut SimContext, cannon_id: ObjectId, op: char, args: [u32; 3]) -> String {
    let [a, b, c] = args;
    sim.update_partition();
    let cannon: Option<ObjectSlot> = sim.find_object(cannon_id);
    sim.world.frame = a;
    sim.world.scorches.clear();
    let mut did = String::new();
    let point = |x: u32, y: u32| Coord3D::new(x as f32, y as f32, 0.0);
    let module = cannon.and_then(|slot| module_of::<ParticleUplinkCannonUpdate>(sim, slot));
    match op {
        'U' => {
            if let Some(module) = module {
                let sleep = sim
                    .dispatch_module(module, |m, sim, ctx| {
                        m.as_update_mut().expect("update").update(sim, ctx)
                    })
                    .expect("dispatch");
                did = sleep.0.to_string();
            }
        }
        'I' => {
            let script = b >= 100_000;
            let at = point(b % 100_000, c);
            if let Some(cannon) = cannon {
                let power = module_of::<SpecialAbility>(sim, cannon).expect("power");
                sim.with_special_power_module(power, &mut |spm, sim, ctx| {
                    spm.do_special_power_at_location(
                        sim,
                        ctx,
                        &at,
                        -100.0,
                        if script { 0x0004_0000 } else { 0 },
                    );
                });
            }
        }
        'O' => {
            if let Some(module) = module {
                let to = point(b, c);
                sim.dispatch_module(module, |m, sim, ctx| {
                    m.as_special_power_update_mut()
                        .expect("special power update")
                        .set_special_power_overridable_destination(sim, ctx, &to);
                })
                .expect("dispatch");
            }
        }
        'D' => {
            let kind = [
                DisabledType::Subdued,
                DisabledType::Underpowered,
                DisabledType::Emp,
                DisabledType::Hacked,
            ][c as usize];
            if let Some(cannon) = cannon {
                if b != 0 {
                    sim.set_disabled(cannon, kind);
                } else {
                    sim.clear_disabled(cannon, kind);
                }
            }
        }
        'S' => {
            let which = if c != 0 {
                ObjectStatusType::Sold
            } else {
                ObjectStatusType::UnderConstruction
            };
            if let Some(cannon) = cannon {
                if b != 0 {
                    sim.set_status(cannon, which);
                } else {
                    sim.clear_status(cannon, which);
                }
            }
        }
        'V' => {
            if let Some(cannon) = cannon {
                kill_object(sim, cannon, DamageType::Unresistable, DeathType::Normal);
            }
        }
        _ => {}
    }
    sim.process_destroy_list();
    for (pos, radius) in std::mem::take(&mut sim.world.scorches) {
        let _ = write!(
            did,
            " S {} {} {} {}",
            pos.x.to_bits(),
            pos.y.to_bits(),
            pos.z.to_bits(),
            radius.to_bits()
        );
    }
    did
}

#[test]
fn golden_particle_uplink_cannon_update() {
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
        let mut sim = world(VECTORS, "OraclePucAI", definitions);
        sim.world.local_player_index = if number("watcher") != 0 {
            PLAYERS[2]
        } else {
            PLAYERS[0]
        };
        sim.world.next_object_id = 1000;
        sim.world.frame = number("start");
        let mut spawns = get_str(line, "spawns").expect("spawns").split(' ');
        let first: Vec<u32> = spawns
            .next()
            .expect("cannon")
            .split(',')
            .map(|n| n.parse().expect("n"))
            .collect();
        // The reference makes the object and then moves it.
        let cannon = spawn(&mut sim, &format!("PUC_Cannon{}", first[0]), 0, 0.0, 0.0);
        let at = Coord3D::new(f32::from_bits(first[1]), f32::from_bits(first[2]), 0.0);
        sim.set_object_position(cannon, &at);
        let cannon_id = sim.object(cannon).expect("cannon").id;
        for entry in spawns {
            let v: Vec<u32> = entry.split(',').map(|n| n.parse().expect("n")).collect();
            let name = if v[0] == 0 { "PUC_Tank" } else { "PUC_Prop" };
            let slot = spawn(&mut sim, name, v[1] as usize, 0.0, 0.0);
            let at = Coord3D::new(f32::from_bits(v[2]), f32::from_bits(v[3]), 0.0);
            sim.set_object_position(slot, &at);
        }
        sim.update_partition();
        sim.world.rng.init_random_with_seed(number("seed"));

        let rows: Vec<&str> = get_str(line, "rows").expect("rows").split('|').collect();
        assert_eq!(row_of(&mut sim, ""), rows[0], "scenario {index} start");
        for (step, entry) in get_str(line, "ops").expect("ops").split('|').enumerate() {
            let (op, args) = parse_op(entry);
            let did = apply(&mut sim, cannon_id, op, args);
            assert_eq!(
                row_of(&mut sim, &did),
                rows[step + 1],
                "scenario {index} step {step} {entry}"
            );
            rows_compared += 1;
        }
    }
    assert_eq!(rows_compared, 64 * 60);
}
