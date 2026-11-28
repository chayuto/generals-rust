//! `PKT-317` `DeliverPayloadAIUpdate` against a trace of the unmodified
//! reference (`tests/cpp_harness/gen_s18_deliver_payload.cpp`): 14 scenes of
//! transports made by `DeliverPayload` creation lists, or ordered to move,
//! evacuate and exit, with the whole game stepped. Per frame: the logic RNG seed
//! and every object (transform, health, container, status, door conditions,
//! velocity, and the delivery module's CRC, save digest and save bytes at
//! intervals).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, TeamId, FALSE, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::arena::ObjectSlot;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::gamelogic::global_data::BodyDamageType;
use zh_logic::modules::contain::open_contain::kill_object;
use zh_logic::modules::module::CommandSourceType;
use zh_logic::modules::update::ai_update::{
    self, AiCall, AiCommandParms, AiCommandType, AiUpdate, DerivedAi,
};
use zh_logic::modules::update::physics_update;
use zh_logic::object::ocl_runtime::OclCreateArgs;
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::pathfinder::pathfind_constants::PathfindLayerEnum;
use zh_logic::rules::combat_types::{DamageType, DeathType};
use zh_logic::rules::model_state::ModelConditionFlagType;
use zh_logic::rules::object_status_types::OBJECT_STATUS_COUNT;
use zh_logic::sim::{SimApi, SimContext, SimView};
use zh_logic::terrain::TerrainLogic;

const VECTORS: &str = include_str!("../../../docs/golden_vectors/S18_DeliverPayload.json");
const TEAMS: [TeamId; 3] = [TeamId(1), TeamId(2), TeamId(3)];

const FIELDS: [&str; 17] = [
    "id",
    "template",
    "x",
    "y",
    "z",
    "orientation",
    "health",
    "container",
    "status",
    "dead",
    "doors",
    "vx",
    "vy",
    "vz",
    "CRC",
    "save digest",
    "save bytes",
];

fn bits(value: Real) -> String {
    format!("{:08x}", value.to_bits())
}

fn real(text: &str) -> Real {
    Real::from_bits(u32::from_str_radix(text, 16).expect("bits"))
}

fn coord(f: &[&str]) -> Coord3D {
    Coord3D::new(real(f[0]), real(f[1]), real(f[2]))
}

fn c3(p: &Coord3D) -> String {
    format!("{},{},{}", bits(p.x), bits(p.y), bits(p.z))
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(1469598103934665603, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(1099511628211)
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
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

fn world(ini: &str, cells: Int) -> SimContext {
    let mut loader = GameDataLoader::new();
    loader.load_bytes("fixture.ini", ini.as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "fixture INI failures: {:?}",
        loader.report.failures
    );
    let mut sim = SimContext::new();
    sim.rules = loader.rules;
    sim.rules.global_data.gravity = -1.0;
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.rules.global_data.movement_penalty_damage_state = BodyDamageType::ReallyDamaged;
    let mut map = TerrainLogic::new();
    map.set_synthetic_bounds(cells, cells, 100.0);
    sim.terrain = Box::new(Terrain { map, cells });
    sim.init_partition(20.0, extent(cells));
    let w = &mut sim.world;
    w.map_extent_hi = extent(cells).hi;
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

/// The CRC, save digest and save bytes of the object's delivery module.
fn module_save(sim: &mut SimContext, slot: ObjectSlot) -> Option<(u32, String)> {
    let ms = sim.object(slot)?.ai_slot?;
    sim.dispatch_module(ms, |m, sim, ctx| {
        let module = m.as_any_mut().and_then(|a| a.downcast_mut::<AiUpdate>())?;
        if !matches!(module.derived, DerivedAi::DeliverPayload(_)) {
            return None;
        }
        // The reference writes the retail layout of the base class.
        let mut save = XferSave::new();
        module
            .xfer_as_version(&mut save, sim, ctx.owner_id, 4)
            .expect("save");
        let mut crc = XferCrc::new();
        module
            .xfer_as_version(&mut crc, sim, ctx.owner_id, 4)
            .expect("crc");
        Some((crc.get_crc(), hex(save.as_bytes())))
    })
    .ok()
    .flatten()
}

/// One object as the harness writes it, without the save bytes, and those.
fn observe(sim: &mut SimContext, slot: ObjectSlot) -> (String, Option<String>) {
    let health = bits(sim.object_health(slot));
    let velocity = physics_update::physics(sim, slot)
        .is_some()
        .then(|| sim.physics_velocity(slot));
    let record = sim.object(slot).expect("object");
    let id = record.id.0;
    let name = record
        .thing
        .get_template(&sim.rules.thing_factory)
        .get_name()
        .to_owned();
    let container = record
        .contained_by
        .and_then(|c| sim.object(c))
        .map_or(0, |c| c.id.0);
    let mut status = String::new();
    for bit in 0..OBJECT_STATUS_COUNT as Int {
        if record.status.test(bit) != FALSE {
            let _ = write!(status, "{bit}.");
        }
    }
    let door = |flag: ModelConditionFlagType, letter: &'static str| {
        if record.model_condition.test(flag.as_i32()) != FALSE {
            letter
        } else {
            "-"
        }
    };
    let doors = format!(
        "{}{}",
        door(ModelConditionFlagType::Door1Opening, "o"),
        door(ModelConditionFlagType::Door1Closing, "c")
    );
    let mut line = format!(
        "{id},{name},{},{},{health},{container},{status},{},{doors},{}",
        c3(record.thing.get_position()),
        bits(record.thing.get_orientation()),
        u8::from(record.is_effectively_dead() != FALSE),
        velocity.map_or_else(|| ",,".to_owned(), |v| c3(&v)),
    );
    let save = module_save(sim, slot).map(|(crc, save)| {
        let _ = write!(line, ",{crc:08x},{:016x}", fnv(&save));
        save
    });
    (line, save)
}

fn command(sim: &mut SimContext, id: i32, cmd: AiCommandType, source: CommandSourceType, to: Coord3D) {
    let Some(slot) = sim.find_object(ObjectId(id)) else {
        return;
    };
    let ctx = sim.ai_context(slot).expect("an AI");
    let mut parms = AiCommandParms::new(cmd, source);
    parms.pos = to;
    ai_update::execute(sim, ctx, &AiCall::Command(parms));
}

/// The scene's world after its spawns, and the ids of the spawned objects.
fn setup(ini: &str, scene: &str, cells: Int) -> (SimContext, Vec<ObjectId>) {
    let index = get_u32(scene, "s").expect("scene");
    let mut sim = world(ini, cells);
    sim.world.frame = get_u32(scene, "frame").expect("frame");
    sim.world
        .rng
        .init_random_with_seed(get_u32(scene, "seed").expect("seed"));
    sim.world.next_object_id = 1000 + 100 * index as Int;
    sim.new_pathfind_map(&extent(cells), 0.0);
    // The three bones the harness gives the prefix "Bone".
    let bones: Vec<Matrix3D> = (1..=3)
        .map(|i| {
            let mut m = Matrix3D::identity();
            m.rows[0][3] = 2.0 * i as Real;
            m.rows[1][3] = if i % 2 == 1 { 3.0 } else { -3.0 };
            m.rows[2][3] = -1.5 * i as Real;
            m
        })
        .collect();
    sim.world
        .pristine_bones
        .insert(("S18_Bomber".to_owned(), "Bone".to_owned()), bones);
    let mut units: Vec<ObjectId> = Vec::new();
    let mut slots = Vec::new();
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
        slots.push(slot);
        // The ordered scenes carry the three men they spawn after the plane.
        if f[0] == "S18_Man" {
            sim.contain_add(slots[2], slot);
        }
    }
    (sim, units)
}

fn apply(sim: &mut SimContext, units: &[ObjectId], op: &str) {
    let f: Vec<&str> = op.split(',').collect();
    match f[0] {
        "ocl" => {
            let name = format!("OCL_S18_{}", f[1]);
            let silo = sim.find_object(units[0]).expect("silo");
            let args = OclCreateArgs::position_create_owner(
                silo,
                coord(&f[2..5]),
                Some(coord(&f[5..8])),
                TRUE,
            );
            sim.create_ocl(&name, args);
        }
        "deliver" => command(
            sim,
            units[2].0,
            AiCommandType::MoveToPositionAndEvacuateAndExit,
            CommandSourceType::FromScript,
            coord(&f[2..5]),
        ),
        "move" => command(
            sim,
            f[1].parse().expect("id"),
            AiCommandType::MoveToPosition,
            CommandSourceType::FromPlayer,
            coord(&f[2..5]),
        ),
        "idle" => command(
            sim,
            f[1].parse().expect("id"),
            AiCommandType::Idle,
            CommandSourceType::FromPlayer,
            Coord3D::default(),
        ),
        "kill" => {
            let id = ObjectId(f[1].parse().expect("id"));
            let slot = sim.find_object(id).expect("carrier");
            kill_object(sim, slot, DamageType::Unresistable, DeathType::Normal);
        }
        other => panic!("unknown op {other}"),
    }
}

/// Compares one scene row by row; `Err` names the first difference.
fn run(ini: &str, scene: &str, rows: &[&str], cells: Int) -> Result<usize, String> {
    let index = get_u32(scene, "s").expect("scene");
    let (mut sim, units) = setup(ini, scene, cells);
    let mut last: BTreeMap<i32, String> = BTreeMap::new();
    for row in rows {
        let frame = get_u32(row, "f").expect("row");
        let ops = get_str(row, "ops").expect("ops");
        for op in ops.split(';').filter(|o| !o.is_empty()) {
            apply(&mut sim, &units, op);
        }
        run_frame(&mut sim, &mut NoFrameSeams);

        let mut all: Vec<(i32, ObjectSlot)> = sim
            .world
            .objects
            .world_iter()
            .map(|slot| (sim.object(slot).expect("object").id.0, slot))
            .collect();
        all.sort_unstable_by_key(|&(id, _)| id);
        let wanted: Vec<&str> = get_str(row, "o").expect("objects").split('~').collect();
        let wanted_ids: Vec<i32> = wanted
            .iter()
            .map(|w| w.split(',').next().unwrap_or("").parse().expect("id"))
            .collect();
        let ids: Vec<i32> = all.iter().map(|&(id, _)| id).collect();
        if ids != wanted_ids {
            return Err(format!(
                "scene {index} frame {frame}: objects {ids:?}, wanted {wanted_ids:?}"
            ));
        }
        for (want, (id, slot)) in wanted.iter().zip(all) {
            // A bare id repeats the object's last line, save bytes aside.
            let whole = if want.contains(',') {
                None
            } else {
                Some(last.get(&id).expect("earlier line").clone())
            };
            let want = whole.as_deref().unwrap_or(want);
            let mut fields: Vec<&str> = want.split(',').collect();
            // The trailing save bytes (or `-`) follow the digest.
            let bytes = (fields.len() == FIELDS.len()).then(|| fields.pop().unwrap_or("-"));
            let (line, save) = observe(&mut sim, slot);
            let got: Vec<&str> = line.split(',').collect();
            let place = format!("scene {index} frame {frame} object {id}");
            if let (Some(bytes), Some(save)) = (bytes, save.as_deref()) {
                if whole.is_none() && bytes != "-" && bytes != save {
                    let at = bytes
                        .bytes()
                        .zip(save.bytes())
                        .position(|(a, b)| a != b)
                        .unwrap_or(bytes.len().min(save.len()));
                    return Err(format!(
                        "{place}: save bytes differ at hex digit {at} (lengths {} and {})\n \
                         want {}\n got  {}",
                        bytes.len(),
                        save.len(),
                        &bytes[at.saturating_sub(24)..(at + 24).min(bytes.len())],
                        &save[at.saturating_sub(24)..(at + 24).min(save.len())],
                    ));
                }
            }
            if fields != got {
                let differ: Vec<String> = (0..fields.len().max(got.len()))
                    .filter(|&i| fields.get(i) != got.get(i))
                    .map(|i| {
                        format!(
                            "{} want {:?} got {:?}",
                            FIELDS.get(i).copied().unwrap_or("?"),
                            fields.get(i),
                            got.get(i)
                        )
                    })
                    .collect();
                return Err(format!("{place} ({}): {}", got[1], differ.join("; ")));
            }
            last.insert(id, want.to_owned());
        }
        let seed = format!("{:08x}", sim.world.rng.get_game_logic_random_seed_crc());
        let wanted_seed = get_str(row, "seed").expect("seed");
        if seed != wanted_seed {
            return Err(format!(
                "scene {index} frame {frame}: seed {seed}, wanted {wanted_seed}"
            ));
        }
    }
    Ok(rows.len())
}

#[test]
fn deliveries_match_the_reference() {
    let cells = get_u32(VECTORS, "cells").expect("cells") as Int;
    let ini = get_str(VECTORS, "ini").expect("ini").replace("\\n", "\n");
    let lines: Vec<&str> = VECTORS
        .lines()
        .map(|l| l.strip_prefix(',').unwrap_or(l))
        .filter(|l| l.starts_with("{\"s\":"))
        .collect();
    let mut scenes = 0;
    let mut failures = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if get_str(line, "spawns").is_none() {
            continue;
        }
        let rows: Vec<&str> = lines[i + 1..]
            .iter()
            .take_while(|l| get_str(l, "spawns").is_none())
            .copied()
            .collect();
        assert!(!rows.is_empty(), "a scene without rows");
        match run(&ini, line, &rows, cells) {
            Ok(compared) => assert_eq!(compared, rows.len()),
            Err(why) => failures.push(why),
        }
        scenes += 1;
    }
    assert_eq!(scenes, get_u32(VECTORS, "vector_count").expect("count"));
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
