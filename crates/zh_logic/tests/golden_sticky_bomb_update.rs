//! `StickyBombUpdate` against the reference
//! (`tests/cpp_harness/gen_sticky_bomb_update.cpp`): a script of operations on a bomb,
//! comparing the world and the module's save bytes and CRC after each.

use std::fmt::Write;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{ObjectId, TeamId, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::modules::contain::open_contain::kill_object;
use zh_logic::object::weapon::WeaponTemplate;
use zh_logic::rules::combat_types::{DamageType, DeathType};
use zh_logic::sim::{SimApi, SimContext, SimView};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/PKT-375.json");

const TEMPLATES: [&str; 7] = [
    "SB_Timed",
    "SB_Remote",
    "SB_Plain",
    "SB_Truck",
    "SB_House",
    "SB_Hole",
    "SB_Guy",
];
/// Neutral, then the owner of everything.
const TEAMS: [TeamId; 2] = [TeamId(3), TeamId(1)];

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
    for (player, team) in TEAMS.into_iter().enumerate() {
        w.team_players.insert(team, player as i32);
        w.player_default_teams.insert(player as i32, team);
    }
    w.team_is_neutral.insert(TEAMS[0], TRUE);
    w.neutral_team_id = TEAMS[0];
    w.local_player_index = 5;
    sim
}

fn template_index(sim: &SimContext, slot: ObjectSlot) -> usize {
    let id = sim.object_template_id(slot).expect("template id");
    TEMPLATES
        .iter()
        .position(|name| sim.rules.thing_factory.find_template_id(name) == Some(id))
        .expect("template")
}

fn bomb_module(sim: &mut SimContext, bomb: ObjectId) -> Option<ModuleSlot> {
    let slot = sim.find_object(bomb)?;
    let modules: Vec<ModuleSlot> = sim
        .object(slot)?
        .behaviors
        .iter()
        .map(|&(m, _)| m)
        .collect();
    modules
        .into_iter()
        .find(|&m| sim.dispatch_module(m, |m, _, _| m.as_sticky_bomb_mut().is_some()) == Ok(true))
}

fn row(sim: &mut SimContext, bomb: ObjectId) -> String {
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
        let p = o.thing.get_position();
        let _ = write!(
            out,
            ";{}:{}:{}:{}:{}:{:08x}:{:08x}{:08x}{:08x}",
            o.id.0,
            template,
            status,
            o.producer_id.0,
            u8::from(o.is_effectively_dead() != 0),
            health.to_bits(),
            p.x.to_bits(),
            p.y.to_bits(),
            p.z.to_bits()
        );
    }
    if let Some(module) = bomb_module(sim, bomb) {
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

struct Scene {
    bomb: ObjectId,
    target: ObjectId,
    bomber: ObjectId,
    other: ObjectId,
    current: ObjectId,
    at: (f32, f32),
}

fn bomb_target(sim: &mut SimContext, module: ModuleSlot) -> ObjectId {
    sim.dispatch_module(module, |m, _, _| {
        m.as_any_mut()
            .and_then(|a| {
                a.downcast_mut::<zh_logic::modules::update::sticky_bomb_update::StickyBombUpdate>()
            })
            .map(|b| b.target_id)
    })
    .expect("dispatch")
    .expect("bomb module")
}

fn apply(sim: &mut SimContext, op: char, arg: u32, scene: &mut Scene) {
    let module = bomb_module(sim, scene.bomb).expect("module");
    let bomb = sim.find_object(scene.bomb).expect("bomb");
    let target = sim.find_object(scene.current);
    let bomber = sim.find_object(scene.bomber);
    sim.update_partition();
    match op {
        'I' | 'N' | 'P' => {
            let target = target.expect("target");
            let bomber = if op == 'N' { None } else { bomber };
            let at = (op == 'P').then(|| Coord3D {
                x: scene.at.0 + arg as f32 * 0.5,
                y: scene.at.1 - arg as f32 * 0.25,
                z: 99.0,
            });
            sim.dispatch_module(module, |m, sim, ctx| {
                m.as_sticky_bomb_mut()
                    .expect("facet")
                    .init_sticky_bomb_with(sim, ctx, target, bomber, at);
            })
            .expect("dispatch");
        }
        'U' => {
            sim.dispatch_module(module, |m, sim, ctx| {
                m.as_update_mut().expect("update").update(sim, ctx);
            })
            .expect("dispatch");
        }
        'F' => sim.world.frame += arg,
        'M' => {
            if let Some(target) = target {
                let mut pos = *sim.object(target).expect("record").thing.get_position();
                pos.x += (arg as i32 - 100) as f32 * 0.25;
                pos.z = (arg % 17) as f32 * 0.75;
                sim.set_object_position(target, &pos);
            }
        }
        'T' => {
            let before = bomb_target(sim, module);
            let to = ObjectId(arg as i32);
            let to = if sim.find_object(to).is_some() {
                to
            } else {
                ObjectId::INVALID
            };
            sim.transfer_sticky_bombs(scene.current, to);
            let after = bomb_target(sim, module);
            if before != after && after != ObjectId::INVALID {
                scene.current = after;
            }
        }
        'D' => assert!(sim.sticky_bomb_detonate(bomb) != 0),
        'K' => {
            if let Some(target) = target {
                kill_object(sim, target, DamageType::Unresistable, DeathType::Normal);
            }
        }
        'X' => {
            if let Some(target) = target {
                sim.destroy_object(target);
            }
        }
        'R' => sim.destroy_object(bomb),
        'Q' => {
            scene.current = if scene.current == scene.target {
                scene.other
            } else {
                scene.target
            };
        }
        other => panic!("unknown operation {other}"),
    }
    sim.process_destroy_list();
}

#[test]
fn golden_sticky_bomb_update() {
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
                x: f32::from_bits(v[1]),
                y: f32::from_bits(v[2]),
                z: f32::from_bits(v[3]),
            };
            sim.spawn_object(template, TEAMS[1], pos, 0.0);
        }
        let id = |key: &str| ObjectId(number(key) as i32);
        let mut scene = Scene {
            bomb: id("bomb"),
            target: id("target"),
            bomber: id("bomber"),
            other: id("other"),
            current: id("target"),
            at: (f32::from_bits(number("tx")), f32::from_bits(number("ty"))),
        };

        let rows = get_str(line, "rows").expect("rows");
        let mut rows = rows.split('|');
        let got = row(&mut sim, scene.bomb);
        assert_eq!(got, rows.next().expect("row"), "vector {index}: start");
        let ops = get_str(line, "ops").expect("ops");
        for (step, op) in ops.split(' ').enumerate() {
            let name = op.chars().next().expect("op");
            let arg: u32 = op[1..].parse().expect("argument");
            apply(&mut sim, name, arg, &mut scene);
            let got = row(&mut sim, scene.bomb);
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
