//! `PKT-345` `NeutronMissileUpdate` and `PKT-344` `NeutronMissileSlowDeathBehavior`
//! against a trace of the unmodified reference:
//! `tests/cpp_harness/gen_s17_neutron_missile.cpp`. Per frame and missile:
//! transform and position bits, health, status, deadness, save bytes (wake frame
//! included) and CRC of both modules; health, burned look, status and topple state
//! of the units; the scorch marks and the RNG seed.

use std::fmt::Write as _;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, TeamId, FALSE, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::combat::damage::DamageInfo;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::gamelogic::global_data::BodyDamageType;
use zh_logic::modules::module::BehaviorModule;
use zh_logic::modules::update::neutron_missile_slow_death_update::NeutronMissileSlowDeathBehavior;
use zh_logic::modules::update::neutron_missile_update::NeutronMissileUpdate;
use zh_logic::modules::update::physics_update;
use zh_logic::modules::update::topple_update::ToppleUpdate;
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::object::weapon::WeaponTemplate;
use zh_logic::object::weapon_fire;
use zh_logic::pathfinder::pathfind_constants::PathfindLayerEnum;
use zh_logic::rules::combat_types::{DamageType, DeathType};
use zh_logic::rules::model_state::ModelConditionFlagType;
use zh_logic::rules::object_status_types::OBJECT_STATUS_COUNT;
use zh_logic::sim::{SimApi, SimContext, SimView};
use zh_logic::terrain::TerrainLogic;

const VECTORS: &str = include_str!("../../../docs/golden_vectors/S17_NeutronMissile.json");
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
    sim.rules.global_data.gravity = -1.0;
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.rules.global_data.movement_penalty_damage_state = BodyDamageType::ReallyDamaged;
    let mut map = TerrainLogic::new();
    map.set_synthetic_bounds(cells, cells, 100.0);
    sim.terrain = Box::new(Terrain { map, cells });
    sim.init_partition(20.0, extent(cells));
    let w = &mut sim.world;
    w.ai_enable_repulsors = FALSE;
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

/// The save bytes and CRC of the module of type `T`, as `hex,crc`.
fn module_save<T: 'static>(sim: &mut SimContext, slot: ObjectSlot) -> Option<String> {
    let modules: Vec<ModuleSlot> = sim
        .object(slot)?
        .behaviors
        .iter()
        .map(|&(ms, _)| ms)
        .collect();
    modules.into_iter().find_map(|ms| {
        sim.dispatch_module(ms, |m, sim, _| {
            m.as_any().and_then(|a| a.downcast_ref::<T>())?;
            let mut save = XferSave::new();
            BehaviorModule::xfer(m, &mut save, sim).expect("save");
            let mut crc = XferCrc::new();
            BehaviorModule::crc(m, &mut crc);
            let mut hex = String::new();
            for byte in save.as_bytes() {
                let _ = write!(hex, "{byte:02x}");
            }
            Some(format!("{hex},{:08x}", crc.get_crc()))
        })
        .ok()
        .flatten()
    })
}

fn status_text(sim: &SimContext, slot: ObjectSlot) -> String {
    let record = sim.object(slot).expect("object");
    let mut status = String::new();
    for bit in 0..OBJECT_STATUS_COUNT as Int {
        if record.status.test(bit) != FALSE {
            let _ = write!(status, "{bit}.");
        }
    }
    status
}

const FIELDS: [&str; 12] = [
    "id",
    "transform",
    "x",
    "y",
    "z",
    "health",
    "status",
    "dead",
    "flight save",
    "flight CRC",
    "death save",
    "death CRC",
];

fn observe(sim: &mut SimContext, id: ObjectId) -> Option<String> {
    let slot = sim.find_object(id)?;
    let flight = module_save::<NeutronMissileUpdate>(sim, slot).expect("flight module");
    let death = module_save::<NeutronMissileSlowDeathBehavior>(sim, slot).expect("death module");
    let record = sim.object(slot).expect("object");
    let mut matrix = String::new();
    for row in &record.thing.get_transform_matrix().rows {
        for value in row {
            let _ = write!(matrix, "{}.", bits(*value));
        }
    }
    let pos = c3(record.thing.get_position());
    let dead = u8::from(record.is_effectively_dead() != FALSE);
    let health = bits(sim.object_health(slot));
    let status = status_text(sim, slot);
    Some(format!(
        "{},{matrix},{pos},{health},{status},{dead},{flight},{death}",
        id.0
    ))
}

fn unit(sim: &mut SimContext, id: ObjectId) -> String {
    let Some(slot) = sim.find_object(id) else {
        return "gone".to_owned();
    };
    let burned = u8::from(
        sim.object(slot)
            .expect("unit")
            .model_condition
            .test(ModelConditionFlagType::Burned as Int)
            != FALSE,
    );
    let mut out = format!(
        "{},0,{burned},{}",
        bits(sim.object_health(slot)),
        status_text(sim, slot)
    );
    if let Some(topple) = module_save::<ToppleUpdate>(sim, slot) {
        let _ = write!(out, ",{:016x}", fnv(&topple));
    }
    out
}

#[derive(Default)]
struct Seen {
    scorches: usize,
    burned: usize,
    missile_rows: usize,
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
    let mut last_units = String::new();
    for row in frames {
        let frame = get_u32(row, "f").expect("frame");
        let ops = get_str(row, "ops").expect("ops");
        let at = format!("scene {index} frame {frame} [{ops}]");
        sim.world.scorches.clear();
        for op in ops.split(';').filter(|o| !o.is_empty()) {
            let f: Vec<&str> = op.split(',').collect();
            let silo = sim.find_object(units[0]);
            match f[0] {
                "force" => {
                    physics_update::apply_force(&mut sim, silo.expect("carrier"), &coord(&f[1..4]))
                }
                "destroy" => sim.destroy_object(silo.expect("silo")),
                "kill" => {
                    let id = ObjectId(f[1].parse().expect("id"));
                    let slot = sim.find_object(id).expect("killed missile");
                    let mut damage = DamageInfo::default();
                    damage.input.damage_type = DamageType::Unresistable;
                    damage.input.death_type = DeathType::Normal;
                    damage.input.source_id = ObjectId::INVALID;
                    damage.input.amount = sim.object_max_health(slot);
                    damage.input.kill = TRUE;
                    sim.attempt_damage(slot, &mut damage);
                }
                "fire" => {
                    let target = sim.find_object(units[1]).expect("target");
                    weapon_fire::create_and_fire_temp_weapon_at_object(
                        &mut sim,
                        silo.expect("silo"),
                        &format!("S17_NW{}", f[1]),
                        target,
                    );
                }
                "firepos" => weapon_fire::create_and_fire_temp_weapon(
                    &mut sim,
                    silo.expect("silo"),
                    &format!("S17_NW{}", f[1]),
                    &coord(&f[2..5]),
                ),
                other => panic!("unknown operation {other}"),
            }
        }
        run_frame(&mut sim, &mut NoFrameSeams);

        let mut ids: Vec<ObjectId> = sim.world.projectile_launches.iter().map(|l| l.0).collect();
        ids.sort_by_key(|id| id.0);
        let got: Vec<String> = ids.iter().filter_map(|&id| observe(&mut sim, id)).collect();
        let want = get_str(row, "m").expect("missiles");
        let want: Vec<&str> = want.split('~').filter(|m| !m.is_empty()).collect();
        for (n, (w, g)) in want.iter().zip(&got).enumerate() {
            for (i, name) in FIELDS.iter().enumerate() {
                assert_eq!(
                    g.split(',').nth(i),
                    w.split(',').nth(i),
                    "{at}: missile {n} {name}\n got {g}\nwant {w}"
                );
            }
        }
        assert_eq!(got.len(), want.len(), "{at}: missiles\n{got:?}\n{want:?}");
        seen.missile_rows += got.len();

        let states: Vec<String> = units.iter().map(|&id| unit(&mut sim, id)).collect();
        let states = states.join(";");
        let mut want_units = get_str(row, "units").expect("units").to_owned();
        if want_units == "=" {
            want_units = last_units.clone();
        }
        assert_eq!(states, want_units, "{at}: units");
        seen.burned += states.split(';').filter(|u| u.split(',').nth(2) == Some("1")).count();
        last_units = want_units;

        let scorches: Vec<String> = sim
            .world
            .scorches
            .iter()
            .map(|(pos, radius)| format!("{},{}", c3(pos), bits(*radius)))
            .collect();
        seen.scorches += scorches.len();
        assert_eq!(
            scorches.join(";"),
            get_str(row, "scorch").expect("scorch"),
            "{at}: scorch marks"
        );
        assert_eq!(
            format!("{:08x}", sim.world.rng.get_game_logic_random_seed_crc()),
            get_str(row, "seed").expect("seed"),
            "{at}: random seed"
        );
    }
}

#[test]
fn neutron_missiles_fly_detonate_and_blast_as_the_reference_does() {
    let rows: Vec<&str> = VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"s\":"))
        .collect();
    let cells = get_u32(VECTORS, "cells").expect("cells") as Int;
    let starts: Vec<usize> = (0..rows.len())
        .filter(|&i| get_str(rows[i], "spawns").is_some())
        .collect();
    assert_eq!(starts.len(), 20);
    let mut seen = Seen::default();
    for (n, &start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(rows.len());
        assert_eq!(end - start, 151, "scene {n} is cut short");
        run(rows[start], &rows[start + 1..end], cells, &mut seen);
    }
    assert!(seen.scorches > 10, "scorch marks: {}", seen.scorches);
    assert!(seen.burned > 100, "burned: {}", seen.burned);
    assert!(seen.missile_rows > 1000, "missile rows: {}", seen.missile_rows);
}
