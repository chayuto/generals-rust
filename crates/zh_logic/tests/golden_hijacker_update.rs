//! `HijackerUpdate` against the reference
//! (`tests/cpp_harness/gen_hijacker_update.cpp`): a script of operations on hijackers
//! among enemy vehicles, comparing the world and the modules' save bytes and CRC after each.

use std::fmt::Write;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{ObjectId, Relationship, TeamId, VeterancyLevel, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::modules::update::hijacker_update::HijackerUpdate;
use zh_logic::sim::{SimApi, SimContext, SimView};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/PKT-335.json");

const TEMPLATES: [&str; 5] = ["HJ_Jacker", "HJ_Walker", "HJ_Tank", "HJ_Car", "HJ_Chute"];
/// The hijackers', the vehicles' and the neutral team.
const TEAMS: [TeamId; 3] = [TeamId(1), TeamId(2), TeamId(3)];
/// Their players.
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

fn hijacker_module(sim: &mut SimContext, slot: ObjectSlot) -> Option<ModuleSlot> {
    let modules: Vec<ModuleSlot> = sim
        .object(slot)?
        .behaviors
        .iter()
        .map(|&(m, _)| m)
        .collect();
    modules.into_iter().find(|&m| {
        sim.dispatch_module(m, |m, _, _| {
            m.as_any().is_some_and(|a| a.is::<HijackerUpdate>())
        }) == Ok(true)
    })
}

fn row(sim: &mut SimContext) -> String {
    sim.update_partition();
    let mut out = format!("{:08x}", sim.world.rng.get_game_logic_random_seed_crc());
    let mut slots = sim.world_object_slots();
    slots.sort_by_key(|&slot| sim.object(slot).map(|o| o.id.0));
    for slot in slots {
        let template_id = sim.object_template_id(slot).expect("template id");
        let template = TEMPLATES
            .iter()
            .position(|name| sim.rules.thing_factory.find_template_id(name) == Some(template_id))
            .expect("template");
        let health = sim.object_health(slot);
        let veterancy = sim.object_veterancy_level(slot).as_i32();
        let pos = *sim.object(slot).expect("record").thing.get_position();
        let found = sim.find_objects_in_range(&pos, 1.0).contains(&slot);
        let container = sim
            .object(slot)
            .and_then(|o| o.contained_by)
            .and_then(|c| sim.object(c))
            .map_or(0, |c| c.id.0);
        let o = sim.object(slot).expect("record");
        let mut status = String::new();
        for bit in 0..45 {
            if o.status.test(bit) != 0 {
                let _ = write!(status, "{bit}.");
            }
        }
        let team = TEAMS
            .iter()
            .position(|&t| t == o.team_id)
            .map_or(-1, |i| i as i32);
        let _ = write!(
            out,
            ";{}:{}:{}:{:08x},{:08x},{:08x}:{}:{}:{:08x}:{}:{}:{}",
            o.id.0,
            template,
            status,
            pos.x.to_bits(),
            pos.y.to_bits(),
            pos.z.to_bits(),
            veterancy,
            o.experience_tracker.current_experience,
            health.to_bits(),
            team,
            container,
            u8::from(found)
        );
        if let Some(module) = hijacker_module(sim, slot) {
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

fn apply(sim: &mut SimContext, op: char, args: [u32; 4]) {
    let [a, b, c, d] = args;
    let me = sim.find_object(ObjectId(a as i32));
    let other = sim.find_object(ObjectId(b as i32));
    sim.update_partition();
    match op {
        'C' => {
            if c != 0 {
                return sim.process_destroy_list();
            }
            let (me, other) = (me.expect("hijacker"), other.expect("vehicle"));
            let pos = *sim.object(other).expect("record").thing.get_position();
            let normal = Coord3D::new(0.0, 0.0, 1.0);
            sim.dispatch_on_collide(me, Some(other), Some(&pos), Some(&normal));
        }
        'U' => {
            if let Some(module) = me.and_then(|me| hijacker_module(sim, me)) {
                sim.dispatch_module(module, |m, sim, ctx| {
                    m.as_update_mut().expect("update").update(sim, ctx);
                })
                .expect("dispatch");
            }
        }
        'M' => {
            if let Some(other) = other {
                let pos = Coord3D::new(a as f32, d as f32, c as f32);
                sim.set_object_position(other, &pos);
            }
        }
        'V' => {
            if let Some(me) = me {
                let level = VeterancyLevel::from_i32(b as i32);
                sim.set_veterancy_level(me, level, 0, TRUE);
            }
        }
        'K' | 'D' => {
            if let Some(other) = other {
                sim.destroy_object(other);
            }
        }
        'S' => {
            if let Some(module) = me.and_then(|me| hijacker_module(sim, me)) {
                let target = (b != 0 && other.is_some()).then_some(ObjectId(b as i32));
                sim.dispatch_module(module, |m, _, _| {
                    let h = m
                        .as_any_mut()
                        .and_then(|a| a.downcast_mut::<HijackerUpdate>())
                        .expect("hijacker");
                    h.set_target_object(target);
                    h.update_flag = i32::from(c & 1 != 0) as _;
                    h.is_in_vehicle = i32::from(c & 2 != 0) as _;
                })
                .expect("dispatch");
            }
        }
        'P' => {
            if let Some(module) = me.and_then(|me| hijacker_module(sim, me)) {
                sim.dispatch_module(module, |m, sim, ctx| m.load_post_process(sim, ctx))
                    .expect("dispatch");
            }
        }
        other => panic!("unknown operation {other}"),
    }
    // `D` leaves the destroyed object findable until the next operation ends.
    if op != 'D' {
        sim.process_destroy_list();
    }
}

#[test]
fn golden_hijacker_update() {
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
            let mut args = [0u32; 4];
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

        sim.process_destroy_list();
        for slot in sim.world_object_slots() {
            sim.destroy_object(slot);
        }
        sim.process_destroy_list();
        sim.update_partition();
    }
    assert!(rows_compared > 7000, "{rows_compared}");
}
