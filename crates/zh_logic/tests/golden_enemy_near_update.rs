//! `EnemyNearUpdate` against the reference
//! (`tests/cpp_harness/gen_enemy_near_update.cpp`): watchers among a crowd, comparing the
//! logic seed and the modules' save bytes and CRC after each operation.

use std::fmt::Write;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{ObjectId, Relationship, TeamId, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::modules::contain::open_contain::kill_object;
use zh_logic::modules::update::enemy_near_update::EnemyNearUpdate;
use zh_logic::rules::combat_types::{DamageType, DeathType};
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/PKT-325.json");

const TEMPLATES: [&str; 5] = ["EN_Watch", "EN_Sleepy", "EN_Inf", "EN_Bldg", "EN_Gun"];
const TEAMS: [TeamId; 3] = [TeamId(1), TeamId(2), TeamId(3)];
const PLAYERS: [i32; 3] = [1, 2, 0];

fn world() -> SimContext {
    let mut sim = SimContext::new();
    let ini = get_str(VECTORS, "objects")
        .expect("objects")
        .replace("\\n", "\n");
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

fn watcher_module(sim: &mut SimContext, slot: ObjectSlot) -> Option<ModuleSlot> {
    let modules: Vec<ModuleSlot> = sim
        .object(slot)?
        .behaviors
        .iter()
        .map(|&(m, _)| m)
        .collect();
    modules.into_iter().find(|&m| {
        sim.dispatch_module(m, |m, _, _| {
            m.as_any().is_some_and(|a| a.is::<EnemyNearUpdate>())
        }) == Ok(true)
    })
}

fn row(sim: &mut SimContext) -> String {
    let mut out = format!("{:08x}", sim.world.rng.get_game_logic_random_seed_crc());
    let mut slots = sim.world_object_slots();
    slots.sort_by_key(|&slot| sim.object(slot).map(|o| o.id.0));
    for slot in slots {
        let _ = write!(out, ";{}", sim.object(slot).expect("record").id.0);
        if let Some(module) = watcher_module(sim, slot) {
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
            let _ = write!(out, ":m{crc:08x},{save}");
        }
    }
    out
}

fn apply(sim: &mut SimContext, op: char, args: [u32; 3]) {
    let [a, b, c] = args;
    let target = sim.find_object(ObjectId(a as i32));
    sim.update_partition();
    match (op, target) {
        ('U', Some(me)) => {
            if let Some(module) = watcher_module(sim, me) {
                sim.dispatch_module(module, |m, sim, ctx| {
                    m.as_update_mut().expect("update").update(sim, ctx);
                })
                .expect("dispatch");
            }
        }
        ('M', Some(other)) => {
            sim.set_object_position(other, &Coord3D::new(b as f32, c as f32, 0.0));
        }
        ('K', Some(other)) => {
            kill_object(sim, other, DamageType::Unresistable, DeathType::Normal);
        }
        ('S', Some(other)) => {
            if b != 0 {
                sim.set_status(other, ObjectStatusType::Stealthed);
            } else {
                sim.clear_status(other, ObjectStatusType::Stealthed);
            }
        }
        _ => {}
    }
    sim.process_destroy_list();
}

#[test]
fn golden_enemy_near_update() {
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
            let pos = Coord3D::new(f32::from_bits(v[2]), f32::from_bits(v[3]), 0.0);
            sim.spawn_object(template, TEAMS[v[1] as usize], pos, 0.0);
        }

        let rows = get_str(line, "rows").expect("rows");
        let mut rows = rows.split('|');
        let got = row(&mut sim);
        assert_eq!(got, rows.next().expect("row"), "vector {index}: start");
        let ops = get_str(line, "ops").expect("ops");
        for (step, op) in ops.split(' ').enumerate() {
            let name = op.chars().next().expect("op");
            let mut args = [0u32; 3];
            for (slot, n) in args.iter_mut().zip(op[1..].split('.')) {
                *slot = n.parse().expect("argument");
            }
            apply(&mut sim, name, args);
            let got = row(&mut sim);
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
    assert!(rows_compared >= 10000, "{rows_compared}");
}
