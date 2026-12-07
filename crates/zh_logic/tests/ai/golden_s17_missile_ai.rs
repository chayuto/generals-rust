//! `PKT-340` `MissileAIUpdate` against a trace of the unmodified reference:
//! `tests/cpp_harness/gen_s17_missile_ai.cpp`. Per frame and missile: transform
//! and position bits, state, victim, fuel, distance before turning, health,
//! status, idleness, save digest, CRC and save bytes; the health of the units
//! and the RNG seed.

use std::fmt::Write as _;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, TeamId, FALSE, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::gamelogic::global_data::BodyDamageType;
use zh_logic::modules::update::ai_update::{AiUpdate, DerivedAi};
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::object::weapon::WeaponTemplate;
use zh_logic::object::weapon_fire;
use zh_logic::pathfinder::pathfind_constants::PathfindLayerEnum;
use zh_logic::rules::object_status_types::OBJECT_STATUS_COUNT;
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::terrain::TerrainLogic;

const VECTORS: &str = include_str!("../../../../docs/golden_vectors/S17_MissileAI.json");
const TEAMS: [TeamId; 3] = [TeamId(1), TeamId(2), TeamId(3)];

fn bits(value: Real) -> String {
    format!("{:08x}", value.to_bits())
}

fn real(text: &str) -> Real {
    Real::from_bits(u32::from_str_radix(text, 16).expect("bits"))
}

fn c3(p: &Coord3D) -> String {
    format!("{},{},{}", bits(p.x), bits(p.y), bits(p.z))
}

fn coord(f: &[&str]) -> Coord3D {
    Coord3D::new(real(f[0]), real(f[1]), real(f[2]))
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(1469598103934665603, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(1099511628211)
    })
}

struct Terrain {
    map: TerrainLogic,
    cells: Int,
}

impl ThingTerrainAccess for Terrain {
    fn terrain_logic(&self) -> Option<&TerrainLogic> {
        Some(&self.map)
    }
    fn get_ground_height(&self, _x: Real, _y: Real, normal: Option<&mut Coord3D>) -> Real {
        if let Some(normal) = normal {
            *normal = Coord3D::new(0.0, 0.0, 1.0);
        }
        0.0
    }
    fn align_on_terrain(
        &self,
        angle: Real,
        pos: &Coord3D,
        stick_to_ground: Bool,
        mtx: &mut Matrix3D,
    ) -> PathfindLayerEnum {
        zh_logic::sim::FlatTerrain.align_on_terrain(angle, pos, stick_to_ground, mtx)
    }
    fn is_cliff_cell(&self, _x: Real, _y: Real) -> Bool {
        FALSE
    }
    fn is_underwater(
        &self,
        _x: Real,
        _y: Real,
        water_z: Option<&mut Real>,
        terrain_z: Option<&mut Real>,
    ) -> Bool {
        if let Some(z) = water_z {
            *z = 0.0;
        }
        if let Some(z) = terrain_z {
            *z = 0.0;
        }
        FALSE
    }
    fn playable_extent(&self) -> Option<Region3D> {
        Some(extent(self.cells))
    }
}

fn extent(cells: Int) -> Region3D {
    let side = cells as Real * 10.0;
    Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(side, side, 100.0),
    }
}

fn text(key: &str) -> String {
    get_str(VECTORS, key).expect("text").replace("\\n", "\n")
}

fn world(cells: Int) -> SimContext {
    let mut sim = SimContext::new().recording();
    for block in text("locomotors").split_inclusive("End\n") {
        let mut t = LocomotorTemplate::new();
        t.parse_ini_block(block).expect("locomotor");
        t.name = block.split_whitespace().nth(1).expect("name").to_owned();
        t.validate().expect("valid locomotor");
        sim.rules.locomotor_store.add_template(t);
    }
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
    sim.rules.global_data.gravity = -1.0;
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.rules.global_data.movement_penalty_damage_state = BodyDamageType::ReallyDamaged;
    let mut map = TerrainLogic::new();
    map.set_synthetic_bounds(cells, cells, 100.0);
    sim.terrain = Box::new(Terrain { map, cells });
    sim.init_partition(20.0, extent(cells));
    let w = &mut sim.world;
    for (player, team) in TEAMS.into_iter().enumerate() {
        w.team_players.insert(team, player as i32);
        w.player_default_teams.insert(player as i32, team);
    }
    w.set_team_human(TEAMS[1], FALSE);
    w.set_team_human(TEAMS[2], FALSE);
    w.team_is_neutral.insert(TEAMS[0], TRUE);
    w.neutral_team_id = TEAMS[0];
    w.local_player_index = 5;
    for i in 0..3 {
        for j in 0..3 {
            let rel = if i == j {
                Relationship::Allies
            } else if i == 0 || j == 0 {
                Relationship::Neutral
            } else {
                Relationship::Enemies
            };
            w.set_player_relation(i, j, rel);
        }
    }
    sim
}

const FIELDS: [&str; 15] = [
    "id",
    "transform",
    "x",
    "y",
    "z",
    "state",
    "victim",
    "fuel",
    "distance before turning",
    "health",
    "status",
    "idle",
    "save digest",
    "CRC",
    "save bytes",
];

fn observe(sim: &mut SimContext, id: ObjectId) -> Option<String> {
    let slot = sim.find_object(id)?;
    let record = sim.object(slot).expect("object");
    let mtx = record.thing.get_transform_matrix();
    let mut matrix = String::new();
    for row in &mtx.rows {
        for value in row {
            let _ = write!(matrix, "{}.", bits(*value));
        }
    }
    let pos = c3(record.thing.get_position());
    let mut status = String::new();
    for bit in 0..OBJECT_STATUS_COUNT as Int {
        if record.status.test(bit) != FALSE {
            let _ = write!(status, "{bit}.");
        }
    }
    let ms = record.ai_slot.expect("a missile has an AI");
    let health = bits(sim.object_health(slot));
    let (state, victim, fuel, turn, idle, save, crc) = sim
        .dispatch_module(ms, |m, sim, ctx| {
            let module = m
                .as_any_mut()
                .and_then(|a| a.downcast_mut::<AiUpdate>())
                .expect("AI module");
            let mut save = XferSave::new();
            module
                .xfer_as_version(&mut save, sim, ctx.owner_id, 4)
                .expect("save");
            let mut crc = XferCrc::new();
            module
                .xfer_as_version(&mut crc, sim, ctx.owner_id, 4)
                .expect("crc");
            let mut hex = String::new();
            for byte in save.as_bytes() {
                let _ = write!(hex, "{byte:02x}");
            }
            let idle = u8::from(module.is_idle() != FALSE);
            let DerivedAi::Missile(m) = &module.derived else {
                panic!("not a missile");
            };
            (
                m.state,
                m.victim_id.0,
                m.fuel_expiration_date,
                m.no_turn_dist_left,
                idle,
                hex,
                crc.get_crc(),
            )
        })
        .expect("dispatch");
    Some(format!(
        "{},{matrix},{pos},{state},{victim},{fuel},{},{health},{status},{idle},{:016x},{crc:08x},{save}",
        id.0,
        bits(turn),
        fnv(&save)
    ))
}

#[derive(Default)]
struct Seen {
    states: [usize; 8],
}

fn run(scene: &str, frames: &[&str], cells: Int, seen: &mut Seen) {
    let index = get_u32(scene, "s").expect("scene");
    let mut sim = world(cells);
    sim.world.frame = get_u32(scene, "frame").expect("frame");
    sim.world
        .rng
        .init_random_with_seed(get_u32(scene, "seed").expect("seed"));
    sim.world.next_object_id = 1000 + 100 * index as Int;
    sim.new_pathfind_map(&extent(cells), 0.0);
    let mut units = Vec::new();
    for spawn in get_str(scene, "spawns").expect("spawns").split(';') {
        let f: Vec<&str> = spawn.split(',').collect();
        let template = sim
            .rules
            .thing_factory
            .find_template_id(f[0])
            .expect("template");
        let team = TEAMS[f[1].parse::<usize>().expect("team")];
        let slot = sim.spawn_object(template, team, Coord3D::default(), 0.0);
        sim.set_object_orientation(slot, real(f[5]));
        sim.set_object_position(slot, &coord(&f[2..5]));
        units.push(sim.object(slot).expect("spawned").id);
    }
    let weapon = format!("S17_W{}", index % 7);
    for row in frames {
        let frame = get_u32(row, "f").expect("frame");
        let ops = get_str(row, "ops").expect("ops");
        let at = format!("scene {index} frame {frame} [{ops}]");
        for op in ops.split(';').filter(|o| !o.is_empty()) {
            let f: Vec<&str> = op.split(',').collect();
            let launcher = sim.find_object(units[0]);
            let target = sim.find_object(units[1]);
            match f[0] {
                "move" => sim.set_object_position(target.expect("target"), &coord(&f[1..4])),
                "destroy" => sim.destroy_object(target.expect("target")),
                "jam" => {
                    let id = ObjectId(f[1].parse().expect("id"));
                    let slot = sim.find_object(id).expect("jammed missile");
                    sim.projectile_now_jammed(slot);
                }
                "fire" => weapon_fire::create_and_fire_temp_weapon_at_object(
                    &mut sim,
                    launcher.expect("launcher"),
                    &weapon,
                    target.expect("target"),
                ),
                "firepos" => weapon_fire::create_and_fire_temp_weapon(
                    &mut sim,
                    launcher.expect("launcher"),
                    &weapon,
                    &coord(&f[2..5]),
                ),
                other => panic!("unknown operation {other}"),
            }
        }
        run_frame(&mut sim, &mut NoFrameSeams);

        let mut ids: Vec<ObjectId> = sim.observed().projectile_launches.iter().map(|l| l.0).collect();
        ids.sort_by_key(|id| id.0);
        let got: Vec<String> = ids.iter().filter_map(|&id| observe(&mut sim, id)).collect();
        let want = get_str(row, "m").expect("missiles");
        let want: Vec<&str> = want.split('~').filter(|m| !m.is_empty()).collect();
        for (n, (w, g)) in want.iter().zip(&got).enumerate() {
            let w_fields: Vec<&str> = w.split(',').collect();
            let g_fields: Vec<&str> = g.split(',').collect();
            for (i, name) in FIELDS.iter().enumerate() {
                assert_eq!(
                    g_fields.get(i),
                    w_fields.get(i),
                    "{at}: missile {n} ({}) {name}\n got {g}\nwant {w}",
                    w_fields[0]
                );
            }
            seen.states[w_fields[5].parse::<usize>().expect("state")] += 1;
        }
        assert_eq!(got.len(), want.len(), "{at}: missiles\n{got:?}\n{want:?}");

        let health: Vec<String> = units
            .iter()
            .map(|&id| {
                sim.find_object(id)
                    .map_or_else(|| "gone".to_owned(), |o| bits(sim.object_health(o)))
            })
            .collect();
        assert_eq!(
            health.join(";"),
            get_str(row, "health").expect("health"),
            "{at}: unit health"
        );
        assert_eq!(
            format!("{:08x}", sim.world.rng.get_game_logic_random_seed_crc()),
            get_str(row, "seed").expect("seed"),
            "{at}: random seed"
        );
    }
}

#[test]
fn missiles_fly_and_detonate_as_the_reference_does() {
    let rows: Vec<&str> = VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"s\":"))
        .collect();
    let cells = get_u32(VECTORS, "cells").expect("cells") as Int;
    let starts: Vec<usize> = (0..rows.len())
        .filter(|&i| get_str(rows[i], "spawns").is_some())
        .collect();
    assert_eq!(starts.len(), 56);
    let mut seen = Seen::default();
    for (n, &start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(rows.len());
        assert_eq!(end - start, 121, "scene {n} is cut short");
        run(rows[start], &rows[start + 1..end], cells, &mut seen);
    }
    // Launch, both attack states, the lock-on kill and the kill-self wait.
    for state in [1, 3, 4, 6, 7] {
        assert!(seen.states[state] > 100, "state {state}: {:?}", seen.states);
    }
}

/// `DeliverPayloadAIUpdate` fires a missile it drops with
/// `projectileFireAtObjectOrPosition` (`DeliverPayloadAIUpdate.cpp:844-860`): the
/// missile is launched at the target, and an object that is no projectile is not.
#[test]
fn a_dropped_missile_is_fired_at_its_target() {
    let cells = get_u32(VECTORS, "cells").expect("cells") as Int;
    let mut sim = world(cells);
    let template = sim
        .rules
        .thing_factory
        .find_template_id("S17_Speedy")
        .expect("template");
    let missile = sim.spawn_object(template, TEAMS[1], Coord3D::default(), 0.0);
    sim.set_object_position(missile, &Coord3D::new(100.0, 100.0, 50.0));
    let id = sim.object(missile).expect("missile").id;
    let state_of = |sim: &mut SimContext| {
        observe(sim, id)
            .expect("observed")
            .split(',')
            .nth(5)
            .expect("state")
            .to_owned()
    };
    // Prelaunch.
    assert_eq!(state_of(&mut sim), "0");
    let target = Coord3D::new(300.0, 300.0, 0.0);
    assert_ne!(
        sim.fire_projectile(missile, None, &target, "S17_W0", ""),
        FALSE
    );
    assert_eq!(state_of(&mut sim), "1", "launch");
    let tank_template = sim
        .rules
        .thing_factory
        .find_template_id("S17_Tank")
        .expect("template");
    let tank = sim.spawn_object(tank_template, TEAMS[2], Coord3D::default(), 0.0);
    assert_eq!(
        sim.fire_projectile(tank, None, &target, "S17_W0", ""),
        FALSE
    );
}
