//! `RebuildHoleBehavior` against the reference
//! (`tests/cpp_harness/gen_rebuild_hole_behavior.cpp`): a script of operations on a
//! hole, comparing the world and the module's save bytes and CRC after each.

use std::fmt::Write;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{ObjectId, TeamId, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::modules::update::ai_update::AiUpdate;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/PKT-293.json");

const TEMPLATES: [&str; 8] = [
    "RH_HoleA",
    "RH_HoleB",
    "RH_HoleMule",
    "RH_Worker",
    "RH_Mule",
    "RH_House",
    "RH_Tower",
    "RH_Shooter",
];
/// Neutral, then the owner of everything.
const TEAMS: [TeamId; 2] = [TeamId(3), TeamId(1)];

fn text(key: &str) -> String {
    get_str(VECTORS, key).expect("text").replace("\\n", "\n")
}

fn world() -> SimContext {
    let mut sim = SimContext::new();
    for block in text("locomotors").split_inclusive("End\n") {
        let mut t = LocomotorTemplate::new();
        t.parse_ini_block(block).expect("locomotor");
        t.name = block.split_whitespace().nth(1).expect("name").to_owned();
        sim.rules.locomotor_store.add_template(t);
    }
    let ini = text("objects");
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.global_data.gravity = -1.0;
    let w = &mut sim.world;
    for (player, team) in TEAMS.into_iter().enumerate() {
        w.team_players.insert(team, player as i32);
        w.player_default_teams.insert(player as i32, team);
    }
    w.team_is_neutral.insert(TEAMS[0], TRUE);
    w.neutral_team_id = TEAMS[0];
    w.local_player_index = 5;
    sim
}

fn find(sim: &SimContext, id: ObjectId) -> Option<ObjectSlot> {
    sim.find_object(id)
}

/// The first live object made from one of `names`, newest first as the reference
/// walks its list.
fn newest(sim: &SimContext, names: &[&str]) -> Option<ObjectSlot> {
    sim.world_object_slots()
        .into_iter()
        .filter(|&slot| names.contains(&TEMPLATES[template_index(sim, slot)]))
        .max_by_key(|&slot| sim.object(slot).map(|o| o.id.0))
}

fn template_index(sim: &SimContext, slot: ObjectSlot) -> usize {
    let id = sim.object_template_id(slot).expect("template id");
    TEMPLATES
        .iter()
        .position(|name| sim.rules.thing_factory.find_template_id(name) == Some(id))
        .expect("template")
}

fn reconstructed(sim: &mut SimContext, hole: ObjectSlot) -> Option<ObjectId> {
    let module = sim.object(hole)?.rebuild_hole_slot?;
    sim.dispatch_module(module, |m, _, _| {
        m.as_rebuild_hole()
            .map(|m| m.get_reconstructed_building_id())
    })
    .ok()?
}

fn row(sim: &mut SimContext, hole: ObjectId, shooter: ObjectId) -> String {
    let mut out = format!(
        "{:08x},{}",
        sim.world.rng.get_game_logic_random_seed_crc(),
        sim.player_money(TEAMS[1])
    );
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
        let p = o.thing.get_position();
        let _ = write!(
            out,
            ";{}:{}:{}:{}:{}:{}:{:08x}:{:08x}{:08x}{:08x}",
            o.id.0,
            template,
            u8::from(o.team_id != TEAMS[1]),
            status,
            o.producer_id.0,
            o.builder_id.0,
            health.to_bits(),
            p.x.to_bits(),
            p.y.to_bits(),
            p.z.to_bits()
        );
    }
    if let Some(slot) = find(sim, shooter) {
        let module = sim.object(slot).and_then(|o| o.ai_slot).expect("AI");
        let (victim, goal) = sim
            .resident_state_mut(module)
            .and_then(|a| a.downcast_mut::<AiUpdate>())
            .map(|ai| (ai.current_victim_id, ai.machine.goal_object_id))
            .expect("AI state");
        let live = |id: ObjectId| if find(sim, id).is_some() { id.0 } else { 0 };
        let _ = write!(out, ";v{}g{}", live(victim), live(goal));
    }
    if let Some(module) = find(sim, hole).and_then(|s| sim.object(s)?.rebuild_hole_slot) {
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

fn aim(sim: &mut SimContext, shooter: ObjectId, hole: ObjectId) {
    let Some(slot) = find(sim, shooter) else {
        return;
    };
    let module = sim.object(slot).and_then(|o| o.ai_slot).expect("AI");
    let position = sim
        .find_object(hole)
        .and_then(|s| sim.object(s))
        .map(|o| *o.thing.get_position())
        .expect("hole");
    let ai = sim
        .resident_state_mut(module)
        .and_then(|a| a.downcast_mut::<AiUpdate>())
        .expect("AI state");
    ai.current_victim_id = hole;
    ai.machine.set_goal_object(Some((hole, position)));
}

fn apply(sim: &mut SimContext, op: char, arg: u32, hole: ObjectId, shooter: ObjectId) {
    let slot = find(sim, hole).expect("hole");
    let module = sim
        .object(slot)
        .and_then(|o| o.rebuild_hole_slot)
        .expect("module");
    let building = reconstructed(sim, slot).and_then(|id| find(sim, id));
    match op {
        'S' => {
            let template = sim
                .rules
                .thing_factory
                .find_template_id(TEMPLATES[arg as usize])
                .expect("template");
            let spawner = ObjectId(900 + arg as i32);
            sim.dispatch_module(module, |m, sim, ctx| {
                m.as_rebuild_hole_mut()
                    .expect("hole facet")
                    .start_rebuild_process(sim, ctx, template, spawner);
            })
            .expect("dispatch");
        }
        'U' => {
            sim.dispatch_module(module, |m, sim, ctx| {
                m.as_update_mut().expect("update").update(sim, ctx);
            })
            .expect("dispatch");
        }
        'W' => {
            if let Some(worker) = newest(sim, &["RH_Worker", "RH_Mule"]) {
                sim.destroy_object(worker);
            }
        }
        'B' => {
            if let Some(building) = building {
                sim.destroy_object(building);
            }
        }
        'C' => {
            if let Some(building) = building {
                sim.clear_status(building, ObjectStatusType::UnderConstruction);
            }
        }
        'D' => sim.body_internal_change_health(slot, -(arg as f32)),
        'A' => aim(sim, shooter, hole),
        'X' => {
            sim.dispatch_module(module, |m, sim, ctx| {
                m.as_die_mut()
                    .expect("die")
                    .on_die(sim, ctx, &DamageInfo::default());
            })
            .expect("dispatch");
        }
        'H' => sim.destroy_object(slot),
        other => panic!("unknown operation {other}"),
    }
    sim.process_destroy_list();
}

/// The reference writes the layout without `retail-xfer-save` differences here.
#[test]
fn golden_rebuild_hole_behavior() {
    let lines: Vec<&str> = VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"i\":"))
        .collect();
    assert_eq!(
        lines.len() as u32,
        get_u32(VECTORS, "vector_count").expect("count")
    );
    let mut sim = world();
    sim.add_player_money(TEAMS[1], 5000);
    let mut rows_compared = 0;
    for line in lines {
        let index = get_u32(line, "i").expect("i");
        sim.world.frame = get_u32(line, "frame").expect("frame");
        sim.world
            .rng
            .init_random_with_seed(get_u32(line, "seed").expect("seed"));
        sim.world.next_object_id = 1000;
        let bits = |key: &str| f32::from_bits(get_u32(line, key).expect("bits"));

        let kind = get_u32(line, "hole").expect("hole") as usize;
        let spawn = |sim: &mut SimContext, kind: usize, pos: Coord3D, angle: f32| {
            let template = sim
                .rules
                .thing_factory
                .find_template_id(TEMPLATES[kind])
                .expect("template");
            let slot = sim.spawn_object(template, TEAMS[1], pos, angle);
            sim.world.objects.id_of(slot).expect("id")
        };
        let at = Coord3D {
            x: bits("x"),
            y: bits("y"),
            z: 0.0,
        };
        let hole = spawn(&mut sim, kind, at, bits("angle"));
        let far = Coord3D {
            x: 400.0,
            y: 400.0,
            z: 0.0,
        };
        let shooter = spawn(&mut sim, 7, far, 0.0);

        let rows = get_str(line, "rows").expect("rows");
        let mut rows = rows.split('|');
        let got = row(&mut sim, hole, shooter);
        assert_eq!(got, rows.next().expect("row"), "vector {index}: start");
        let ops = get_str(line, "ops").expect("ops");
        for (step, op) in ops.split(' ').enumerate() {
            let name = op.chars().next().expect("op");
            let arg: u32 = op[1..].parse().expect("argument");
            apply(&mut sim, name, arg, hole, shooter);
            let got = row(&mut sim, hole, shooter);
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
    }
    assert!(rows_compared > 2000, "{rows_compared}");
}
