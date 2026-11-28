//! `DemoTrapUpdate` against the reference
//! (`tests/cpp_harness/gen_demo_trap_update.cpp`): a script of operations around a
//! trap, comparing the world and the module's save bytes and CRC after each.

use std::fmt::Write;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{ObjectId, Relationship, TeamId, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::modules::contain::open_contain::kill_object;
use zh_logic::modules::update::demo_trap_update::DemoTrapUpdate;
use zh_logic::object::weapon::WeaponTemplate;
use zh_logic::object::weapon_set::{WeaponLockType, WeaponSlotType};
use zh_logic::rules::combat_types::{DamageType, DeathType};
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/PKT-318.json");

const TEMPLATES: [&str; 9] = [
    "DT_TrapA",
    "DT_TrapB",
    "DT_TrapC",
    "DT_Inf",
    "DT_Veh",
    "DT_Drone",
    "DT_Dozer",
    "DT_Worker",
    "DT_Block",
];
/// The owner, the enemy and the neutral team.
const TEAMS: [TeamId; 3] = [TeamId(1), TeamId(2), TeamId(3)];
/// Their players.
const PLAYERS: [i32; 3] = [1, 2, 0];

fn text(key: &str) -> String {
    get_str(VECTORS, key).expect("text").replace("\\n", "\n")
}

fn world() -> SimContext {
    let mut sim = SimContext::new();
    for block in text("weapons").split_inclusive("End\n") {
        let mut weapon = WeaponTemplate::new();
        weapon.parse_ini_block(block).expect("weapon");
        sim.rules.weapon_store.add_template(weapon);
    }
    let ini = text("objects");
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.init_partition(
        20.0,
        Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1000.0, 1000.0, 100.0),
        },
    );
    let w = &mut sim.world;
    for (team, player) in TEAMS.into_iter().zip(PLAYERS) {
        w.team_players.insert(team, player);
        w.player_default_teams.insert(player, team);
    }
    w.team_is_neutral.insert(TEAMS[2], TRUE);
    w.neutral_team_id = TEAMS[2];
    w.local_player_index = 5;
    for i in 0..3 {
        for j in 0..3 {
            let relation = if i == j {
                Relationship::Allies
            } else if i == 0 || j == 0 {
                Relationship::Neutral
            } else {
                Relationship::Enemies
            };
            w.set_player_relation(i, j, relation);
        }
    }
    sim
}

fn template_index(sim: &SimContext, slot: ObjectSlot) -> usize {
    let id = sim.object_template_id(slot).expect("template id");
    TEMPLATES
        .iter()
        .position(|name| sim.rules.thing_factory.find_template_id(name) == Some(id))
        .expect("template")
}

fn trap_module(sim: &mut SimContext, trap: ObjectId) -> Option<ModuleSlot> {
    let slot = sim.find_object(trap)?;
    let modules: Vec<ModuleSlot> = sim
        .object(slot)?
        .behaviors
        .iter()
        .map(|&(m, _)| m)
        .collect();
    modules.into_iter().find(|&m| {
        sim.dispatch_module(m, |m, _, _| {
            m.as_any().is_some_and(|a| a.is::<DemoTrapUpdate>())
        }) == Ok(true)
    })
}

fn row(sim: &mut SimContext, trap: ObjectId) -> String {
    let mut out = format!("{:08x}", sim.world.rng.get_game_logic_random_seed_crc());
    let mut slots = sim.world_object_slots();
    slots.sort_by_key(|&slot| sim.object(slot).map(|o| o.id.0));
    for slot in slots {
        let template = template_index(sim, slot);
        let health = sim.object_health(slot);
        let o = sim.object(slot).expect("record");
        let mut status = String::new();
        for bit in 0..45 {
            if o.status.test(bit) != 0 {
                let _ = write!(status, "{bit}.");
            }
        }
        let current = o.weapon_set.get_cur_weapon_slot() as usize;
        let slot = if o.weapon_set.weapons[current].is_some() {
            current as i32
        } else {
            -1
        };
        let _ = write!(
            out,
            ";{}:{}:{}:{}:{:08x}:{}",
            o.id.0,
            template,
            status,
            u8::from(o.is_effectively_dead() != 0),
            health.to_bits(),
            slot
        );
    }
    if let Some(module) = trap_module(sim, trap) {
        let (crc, save) = sim
            .dispatch_module(module, |m, sim, _| {
                let mut save = XferSave::new();
                m.xfer(&mut save, sim).expect("save");
                let mut crc = XferCrc::new();
                m.crc(&mut crc);
                let mut hex = String::new();
                for byte in save.as_bytes() {
                    let _ = write!(hex, "{byte:02x}");
                }
                (crc.get_crc(), hex)
            })
            .expect("dispatch");
        let _ = write!(out, ";m{crc:08x}:{save}");
    }
    out
}

fn apply(sim: &mut SimContext, op: char, args: [u32; 3], trap: ObjectId) {
    let module = trap_module(sim, trap).expect("module");
    let me = sim.find_object(trap).expect("trap");
    let [a, b, c] = args;
    let other = sim.find_object(ObjectId(a as i32));
    sim.update_partition();
    match op {
        'U' => {
            sim.dispatch_module(module, |m, sim, ctx| {
                m.as_update_mut().expect("update").update(sim, ctx);
            })
            .expect("dispatch");
        }
        'M' => {
            if let Some(other) = other {
                let pos = Coord3D {
                    x: 500.0 + (b as i32 - 60) as f32,
                    y: 500.0 + (c as i32 - 60) as f32,
                    z: if b % 7 == 0 { 3.0 } else { 0.0 },
                };
                sim.set_object_position(other, &pos);
            }
        }
        'W' => {
            let slot = [
                WeaponSlotType::Primary,
                WeaponSlotType::Secondary,
                WeaponSlotType::Tertiary,
            ][a as usize];
            sim.object_mut(me)
                .expect("record")
                .weapon_set
                .set_weapon_lock(slot, WeaponLockType::LockedTemporarily);
        }
        'C' | 'S' => {
            let status = if op == 'C' {
                ObjectStatusType::UnderConstruction
            } else {
                ObjectStatusType::Sold
            };
            if a != 0 {
                sim.set_status(me, status);
            } else {
                sim.clear_status(me, status);
            }
        }
        'A' => {
            if let Some(other) = other {
                if b != 0 {
                    sim.set_status(other, ObjectStatusType::IsAttacking);
                } else {
                    sim.clear_status(other, ObjectStatusType::IsAttacking);
                }
            }
        }
        'K' => {
            if let Some(other) = other {
                kill_object(sim, other, DamageType::Unresistable, DeathType::Normal);
            }
        }
        'H' => kill_object(sim, me, DamageType::Unresistable, DeathType::Normal),
        other => panic!("unknown operation {other}"),
    }
    sim.process_destroy_list();
}

#[test]
fn golden_demo_trap_update() {
    let lines: Vec<&str> = VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"i\":"))
        .collect();
    assert_eq!(
        lines.len() as u32,
        get_u32(VECTORS, "vector_count").expect("count")
    );
    let mut sim = world();
    let mut rows_compared = 0;
    for line in lines {
        let index = get_u32(line, "i").expect("i");
        let number = |key: &str| get_u32(line, key).expect("number");
        sim.world.frame = number("frame");
        sim.world.rng.init_random_with_seed(number("seed"));
        sim.world.next_object_id = 1000;
        for entry in get_str(line, "spawns").expect("spawns").split(' ') {
            let v: Vec<u32> = entry.split(',').map(|n| n.parse().expect("n")).collect();
            let template = sim
                .rules
                .thing_factory
                .find_template_id(TEMPLATES[v[0] as usize])
                .expect("template");
            let pos = Coord3D {
                x: f32::from_bits(v[2]),
                y: f32::from_bits(v[3]),
                z: f32::from_bits(v[4]),
            };
            sim.spawn_object(template, TEAMS[v[1] as usize], pos, 0.0);
        }
        let trap = ObjectId(1000);

        let rows = get_str(line, "rows").expect("rows");
        let mut rows = rows.split('|');
        let got = row(&mut sim, trap);
        assert_eq!(got, rows.next().expect("row"), "vector {index}: start");
        let ops = get_str(line, "ops").expect("ops");
        for (step, op) in ops.split(' ').enumerate() {
            let name = op.chars().next().expect("op");
            let mut args = [0u32; 3];
            for (slot, n) in args.iter_mut().zip(op[1..].split('.')) {
                *slot = n.parse().expect("argument");
            }
            apply(&mut sim, name, args, trap);
            let got = row(&mut sim, trap);
            assert_eq!(
                got,
                rows.next().expect("row"),
                "vector {index} step {step} op {op} ({ops})"
            );
            rows_compared += 1;
        }
        assert_eq!(rows.next(), None, "vector {index}: rows left");

        for slot in sim.world_object_slots() {
            sim.destroy_object(slot);
        }
        sim.process_destroy_list();
        sim.update_partition();
    }
    assert!(rows_compared > 3000, "{rows_compared}");
}
