//! `PKT-319` `DeployStyleAIUpdate` against a trace of the unmodified reference
//! (`tests/cpp_harness/gen_s18_deploy_style.cpp`): 20 scenes of units that
//! deploy to attack and pack to move, under random orders and attack priority
//! sets, with the whole game stepped. Per frame: the logic RNG seed and every
//! object (transform, health, status, model conditions, main turret angle, and
//! the deploy module's CRC, save digest and save bytes at intervals).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, TeamId, FALSE, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::ai::ai::AttackPriorityInfo;
use zh_logic::arena::ObjectSlot;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::gamelogic::global_data::BodyDamageType;
use zh_logic::modules::contain::open_contain::kill_object;
use zh_logic::modules::module::CommandSourceType;
use zh_logic::modules::update::ai_update::{
    self, AiCall, AiCommandParms, AiCommandType, AiUpdate, DerivedAi,
};
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::pathfinder::pathfind_constants::PathfindLayerEnum;
use zh_logic::rules::combat_types::{DamageType, DeathType};
use zh_logic::rules::model_state::ModelConditionFlagType;
use zh_logic::rules::object_status_types::OBJECT_STATUS_COUNT;
use zh_logic::sim::{SimApi, SimContext, SimView};
use zh_logic::terrain::TerrainLogic;

const VECTORS: &str = include_str!("../../../docs/golden_vectors/S18_DeployStyle.json");
const TEAMS: [TeamId; 3] = [TeamId(1), TeamId(2), TeamId(3)];
const TARGETS: [&str; 3] = ["S18D_Truck", "S18D_Man", "S18D_Silo"];

const FIELDS: [&str; 14] = [
    "id",
    "template",
    "x",
    "y",
    "z",
    "orientation",
    "health",
    "status",
    "dead",
    "model",
    "turret",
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

/// The CRC, save digest and save bytes of a living deploy unit's module.
fn module_save(sim: &mut SimContext, slot: ObjectSlot) -> Option<(u32, String)> {
    let record = sim.object(slot)?;
    if record.is_effectively_dead() != FALSE {
        return None;
    }
    let ms = record.ai_slot?;
    sim.dispatch_module(ms, |m, sim, ctx| {
        let module = m.as_any_mut().and_then(|a| a.downcast_mut::<AiUpdate>())?;
        if !matches!(module.derived, DerivedAi::DeployStyle(_)) {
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

fn turret_angle(sim: &mut SimContext, slot: ObjectSlot) -> Real {
    let Some(ms) = sim.object(slot).and_then(|o| o.ai_slot) else {
        return 0.0;
    };
    sim.dispatch_module(ms, |m, _, _| {
        let module = m.as_any_mut().and_then(|a| a.downcast_mut::<AiUpdate>())?;
        module.turrets[0].as_ref().map(|t| t.angle)
    })
    .ok()
    .flatten()
    .unwrap_or(0.0)
}

/// One object as the harness writes it, without the save bytes, and those.
fn observe(sim: &mut SimContext, slot: ObjectSlot) -> (String, Option<String>) {
    let health = bits(sim.object_health(slot));
    let turret = bits(turret_angle(sim, slot));
    let record = sim.object(slot).expect("object");
    let id = record.id.0;
    let name = record
        .thing
        .get_template(&sim.rules.thing_factory)
        .get_name()
        .to_owned();
    let mut status = String::new();
    for bit in 0..OBJECT_STATUS_COUNT as Int {
        if record.status.test(bit) != FALSE {
            let _ = write!(status, "{bit}.");
        }
    }
    use ModelConditionFlagType as Flag;
    let model: String = [
        (Flag::Attacking, 'a'),
        (Flag::TurretRotate, 't'),
        (Flag::Moving, 'm'),
        (Flag::Packing, 'p'),
        (Flag::Unpacking, 'u'),
        (Flag::Deployed, 'd'),
    ]
    .into_iter()
    .map(|(flag, letter)| {
        if record.model_condition.test(flag.as_i32()) != FALSE {
            letter
        } else {
            '-'
        }
    })
    .collect();
    let mut line = format!(
        "{id},{name},{},{},{health},{status},{},{model},{turret}",
        c3(record.thing.get_position()),
        bits(record.thing.get_orientation()),
        u8::from(record.is_effectively_dead() != FALSE),
    );
    let save = module_save(sim, slot).map(|(crc, save)| {
        let _ = write!(line, ",{crc:08x},{:016x}", fnv(&save));
        save
    });
    (line, save)
}

fn apply(sim: &mut SimContext, op: &str) {
    use AiCommandType as C;
    let f: Vec<&str> = op.split(',').collect();
    let id = ObjectId(f[1].parse().expect("id"));
    let slot = sim.find_object(id).expect("object");
    if f[0] == "kill" {
        kill_object(sim, slot, DamageType::Unresistable, DeathType::Normal);
        return;
    }
    if f[0] == "info" {
        let name = if f[2] == "1" { "PrioD" } else { "" };
        let ms = sim.object(slot).and_then(|o| o.ai_slot).expect("an AI");
        sim.dispatch_module(ms, |m, _, _| {
            let module = m.as_any_mut().and_then(|a| a.downcast_mut::<AiUpdate>());
            module.expect("an AI").attack_info = name.to_owned();
        })
        .expect("dispatch");
        return;
    }
    let cmd = match f[0] {
        "move" => C::MoveToPosition,
        "attack" => C::AttackObject,
        "attackpos" => C::AttackPosition,
        "amove" => C::AttackMoveToPosition,
        "guard" => C::GuardPosition,
        "idle" => C::Idle,
        other => panic!("unknown op {other}"),
    };
    let mut parms = AiCommandParms::new(cmd, CommandSourceType::FromPlayer);
    match f[0] {
        "attack" => parms.obj = Some(ObjectId(f[2].parse().expect("victim"))),
        "idle" => {}
        _ => parms.pos = coord(&f[2..5]),
    }
    // No shot limit; a guard's number is its mode, the normal one.
    if matches!(f[0], "attack" | "attackpos" | "amove") {
        parms.int_value = 0x7fff_ffff;
    }
    let ctx = sim.ai_context(slot).expect("an AI");
    ai_update::execute(sim, ctx, &AiCall::Command(parms));
}

/// The scene's world after its spawns.
fn setup(ini: &str, scene: &str, cells: Int) -> SimContext {
    let index = get_u32(scene, "s").expect("scene");
    let mut sim = world(ini, cells);
    sim.world.frame = get_u32(scene, "frame").expect("frame");
    sim.world
        .rng
        .init_random_with_seed(get_u32(scene, "seed").expect("seed"));
    sim.world.next_object_id = 1000 + 100 * index as Int;
    sim.new_pathfind_map(&extent(cells), 0.0);
    sim.world.attack_priorities.push(AttackPriorityInfo {
        name: "PrioD".to_owned(),
        default_priority: 0,
        priorities: TARGETS
            .iter()
            .zip(get_str(scene, "prio").expect("prio").split(','))
            .map(|(name, p)| ((*name).to_owned(), p.parse().expect("priority")))
            .collect(),
    });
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
    }
    sim
}

/// Compares one scene row by row; `Err` names the first difference.
fn run(ini: &str, scene: &str, rows: &[&str], cells: Int) -> Result<usize, String> {
    let index = get_u32(scene, "s").expect("scene");
    let mut sim = setup(ini, scene, cells);
    let mut last: BTreeMap<i32, String> = BTreeMap::new();
    for row in rows {
        let frame = get_u32(row, "f").expect("row");
        let ops = get_str(row, "ops").expect("ops");
        for op in ops.split(';').filter(|o| !o.is_empty()) {
            apply(&mut sim, op);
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

// The vectors are of the build without the retail quirks, whose deploy
// condition differs.
#[cfg_attr(feature = "retail-crc", ignore = "vectors of the default build")]
#[test]
fn deploying_units_match_the_reference() {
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
