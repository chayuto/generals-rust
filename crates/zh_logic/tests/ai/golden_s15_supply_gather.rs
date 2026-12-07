//! The supply gathering loop (`PKT-380`, `PKT-422`, `PKT-407`) against a frame
//! trace of the unmodified reference: `tests/cpp_harness/gen_s15_supply_gather.cpp`.
//! Per frame: truck position, heading, velocity, path, state, AI CRC and save
//! digest, boxes, dock boxes and save digests, money, unit cells and RNG seed.
//!
//! The same harness with the `worker` argument traces `WorkerAIUpdate`
//! (`PKT-389`): its supply half, the switch to the dozer half and back, and the
//! GLA shoes boost; per frame also both worker machines, the dozer task, the
//! mine clearing weapon set and the house worked on.
//!
//! With the `transport` argument it traces `TransportAIUpdate` (`PKT-384`):
//! attack orders to a loaded transport; per frame every unit and the target's
//! health and the RNG seed.
//!
//! With the `hack` argument it traces `HackInternetAIUpdate` (`PKT-332`):
//! hackers in the open and in an internet center under random orders; per frame
//! every unit, whether it is idle, its experience and level, money, money
//! earned and the RNG seed.
//!
//! With the `chinook` argument it traces `ChinookAIUpdate` (`PKT-312`): the
//! units as above, and per chinook its flight status, held back order, original
//! position, riders and the idle and availability answers.

use std::fmt::Write as _;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::gamemath::real_to_int_floor;
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, TeamId, FALSE, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::ai::seams::{shared, AiActionQuery, AiSeams};
use zh_logic::arena::{ModuleContext, ModuleSlot, ObjectSlot};
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::gamelogic::global_data::BodyDamageType;
use zh_logic::modules::module::SupplyRole;
use zh_logic::modules::update::ai_update::{self, AiCommandParms, AiCommandType, AiUpdate};
use zh_logic::modules::update::physics_update;
use zh_logic::modules::update::ai_update::DerivedAi;
use zh_logic::modules::update::chinook_ai_update;
use zh_logic::modules::CommandSourceType;
use zh_logic::object::weapon::WeaponTemplate;
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::rules::object_status_types::{
    ObjectStatusMaskType, ObjectStatusType, OBJECT_STATUS_COUNT,
};
use zh_logic::rules::combat_types::WeaponSetType;
use zh_logic::rules::model_state::{
    ModelConditionFlagType, ModelConditionFlags, MODELCONDITION_COUNT,
};
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::pathfinder::pathfind_constants::PathfindLayerEnum;
use zh_logic::pathfinder::Path;
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::terrain::TerrainLogic;

const VECTORS: &str = include_str!("../../../../docs/golden_vectors/S15_SupplyGather.json");
const WORKER_VECTORS: &str = include_str!("../../../../docs/golden_vectors/S15_WorkerSupply.json");
const TRANSPORT_VECTORS: &str = include_str!("../../../../docs/golden_vectors/S15_Transport.json");
const HACK_VECTORS: &str = include_str!("../../../../docs/golden_vectors/S15_HackInternet.json");
const HACK_TEMPLATES: [&str; 5] = [
    "S15_HackA", "S15_HackB", "S15_HackC", "S15_Plain", "S15_Net",
];
const TRANSPORT_TEMPLATES: [&str; 5] = [
    "S15_Open", "S15_Shut", "S15_Rifle", "S15_Turret", "S15_Target",
];
const TEMPLATES: [&str; 9] = [
    "S15_Big", "S15_Small", "S15_One", "S15_Center", "S15_Home", "S15_Truck", "S15_Lorry",
    "S15_Worker", "S15_House",
];


const CHINOOK_VECTORS: &str = include_str!("../../../../docs/golden_vectors/S17_Chinook.json");
const CHINOOK_TEMPLATES: [&str; 8] = [
    "S15_Big", "S15_Small", "S15_One", "S15_Center", "S15_Home", "S17_Chinook", "S17_Ranger",
    "S17_Target",
];

const TEAMS: [TeamId; 3] = [TeamId(1), TeamId(2), TeamId(3)];

const MODEL_CONDITIONS: Int = MODELCONDITION_COUNT as Int;

fn bits(value: Real) -> String {
    format!("{:08x}", value.to_bits())
}

fn real(text: &str) -> Real {
    Real::from_bits(u32::from_str_radix(text, 16).expect("real bits"))
}

fn c3(p: &Coord3D) -> String {
    format!("{},{},{}", bits(p.x), bits(p.y), bits(p.z))
}

fn coord(f: &[&str]) -> Coord3D {
    Coord3D::new(real(f[0]), real(f[1]), real(f[2]))
}

fn number(text: &str) -> i64 {
    text.parse().expect("number")
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(1_469_598_103_934_665_603, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(1_099_511_628_211)
    })
}

/// Flat ground with cliff cells.
struct Terrain {
    cells: Int,
    cliff: Vec<u8>,
    /// Holds the waypoints.
    map: TerrainLogic,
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
    fn is_cliff_cell(&self, x: Real, y: Real) -> Bool {
        let cell = |v: Real| real_to_int_floor(v / 10.0).clamp(0, self.cells - 1);
        Bool::from(self.cliff[(cell(y) * self.cells + cell(x)) as usize] == b'1')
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

fn text(vectors: &str, key: &str) -> String {
    get_str(vectors, key).expect("text").replace("\\n", "\n")
}

fn empty_map(cells: Int) -> TerrainLogic {
    let mut map = TerrainLogic::new();
    map.set_synthetic_bounds(cells, cells, 100.0);
    map
}

fn ai_module(sim: &SimContext, id: ObjectId) -> Option<(ObjectSlot, ModuleSlot)> {
    let slot = sim.find_object(id)?;
    Some((slot, sim.object(slot)?.ai_slot?))
}

fn context(sim: &SimContext, ms: ModuleSlot) -> ModuleContext {
    sim.world.modules.meta(ms).context(ms)
}

fn state(sim: &mut SimContext, ms: ModuleSlot) -> &mut AiUpdate {
    sim.resident_state_mut(ms)
        .and_then(|a| a.downcast_mut::<AiUpdate>())
        .expect("AI module")
}

fn path_text(path: Option<&Path>) -> String {
    let Some(path) = path else {
        return "-".to_owned();
    };
    let mut nodes = Vec::new();
    let mut node = path.first_node();
    while let Some(n) = node {
        nodes.push(n);
        node = path.node(n).next();
    }
    let mut text = nodes.len().to_string();
    for &n in &nodes {
        let node = path.node(n);
        let next = node
            .next_optimized()
            .and_then(|to| nodes.iter().position(|&k| k == to))
            .map_or(-1, |k| k as i64);
        let _ = write!(
            text,
            "/{},{},{next}",
            c3(node.position()),
            node.layer() as Int
        );
    }
    text
}

fn observe(sim: &mut SimContext, id: ObjectId) -> String {
    let Some(slot) = sim.find_object(id) else {
        return "gone".to_owned();
    };
    let record = sim.object(slot).expect("object");
    let pos = c3(record.thing.get_position());
    let heading = bits(record.thing.get_orientation());
    let layer = record.layer as Int;
    let Some(ms) = record.ai_slot else {
        return pos;
    };
    let velocity =
        physics_update::physics_mut(sim, slot).map_or_else(|| "-".to_owned(), |p| c3(&p.vel));
    let path = path_text(state(sim, ms).path.as_ref());
    let (save, crc) = sim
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
            (hex, crc.get_crc())
        })
        .expect("dispatch");
    // Read after the save, which gives an empty machine its default state, as
    // the harness does.
    let mut flags = format!("{},", state(sim, ms).machine.current_state_id());
    let condition = &sim.object(slot).expect("object").model_condition;
    for bit in 0..MODEL_CONDITIONS {
        if condition.test(bit) != FALSE {
            let _ = write!(flags, "{bit}.");
        }
    }
    let ai = state(sim, ms);
    format!(
        "{pos}|{heading}|{velocity}|{}{}{}{}{}{}|{},{}|{},{},{}|{},{},{},{},{layer}|{path}|{flags}|{crc:08x}|{:016x}",
        ai.blocked_frames,
        i32::from(ai.is_blocked != FALSE),
        i32::from(ai.is_blocked_and_stuck != FALSE),
        i32::from(ai.retry_path != FALSE),
        i32::from(ai.waiting_for_path != FALSE),
        i32::from(ai.is_moving() != FALSE),
        bits(ai.cur_max_blocked_speed),
        bits(ai.bump_speed_limit),
        ai.path_timestamp,
        ai.queue_for_path_frame,
        ai.ignore_collisions_until,
        ai.pathfind_goal_cell.x,
        ai.pathfind_goal_cell.y,
        ai.pathfind_cur_cell.x,
        ai.pathfind_cur_cell.y,
        fnv(&save)
    )
}

const FIELDS: [&str; 11] = [
    "position",
    "heading",
    "velocity",
    "blocked frames, blocked, stuck, retry, waiting, moving",
    "blocked and bump speed",
    "path time, queue frame, ignore collisions",
    "goal cell, current cell, layer",
    "path",
    "state, model conditions",
    "AI crc",
    "AI save digest",
];

fn check(context: &str, unit: usize, want: &str, got: &str) {
    if want == got {
        return;
    }
    for (i, (w, g)) in want.split('|').zip(got.split('|')).enumerate() {
        assert_eq!(
            g,
            w,
            "{context}: unit {unit}, {}",
            FIELDS.get(i).unwrap_or(&"?")
        );
    }
    assert_eq!(got, want, "{context}: unit {unit}");
}

/// Which unit stands in and wants which ground cell.
fn cells_digest(sim: &SimContext, cells: Int) -> String {
    let pathfinder = sim.world.pathfinder.as_ref().expect("map");
    let mut text = String::new();
    for y in 0..cells {
        for x in 0..cells {
            let Some(cell) = pathfinder.get_cell(PathfindLayerEnum::Ground, x, y) else {
                continue;
            };
            let (goal, present) = (
                pathfinder.goal_unit(cell).0,
                pathfinder.unit_present(cell).0,
            );
            if goal != 0 || present != 0 {
                let _ = write!(text, "{x},{y},{goal},{present};");
            }
        }
    }
    format!("{:016x}", fnv(&text))
}

fn world(vectors: &str, cells: Int) -> SimContext {
    let mut sim = SimContext::new();
    for block in text(vectors, "locomotors").split_inclusive("End\n") {
        let mut t = LocomotorTemplate::new();
        t.parse_ini_block(block).expect("locomotor");
        t.name = block.split_whitespace().nth(1).expect("name").to_owned();
        sim.rules.locomotor_store.add_template(t);
    }
    if get_str(vectors, "weapons").is_some() {
        for block in text(vectors, "weapons").split_inclusive("End\n") {
            let mut weapon = WeaponTemplate::new();
            weapon.parse_ini_block(block).expect("weapon");
            sim.rules.weapon_store.add_template(weapon);
        }
    }
    let ini = text(vectors, "objects");
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.global_data.gravity = -1.0;
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.rules.global_data.base_value_per_supply_box = 75;
    sim.rules.global_data.movement_penalty_damage_state = BodyDamageType::ReallyDamaged;
    sim.rules.ai_data.force_idle_frames_count = 45;
    // Set only by the worker trace, which is the one that builds.
    if vectors.len() == WORKER_VECTORS.len() {
        sim.rules.global_data.max_low_energy_production_speed = 0.8;
        sim.rules.global_data.min_low_energy_production_speed = 0.5;
        sim.rules.global_data.low_energy_penalty_modifier = 0.4;
    }
    sim.terrain = Box::new(Terrain {
        cells,
        cliff: vec![b'0'; (cells * cells) as usize],
        map: empty_map(cells),
    });
    sim.rules.ai_data.enable_repulsors = FALSE;
    sim.init_partition(20.0, extent(cells));
    let w = &mut sim.world;
    for (player, team) in TEAMS.into_iter().enumerate() {
        w.team_players.insert(team, player as i32);
        w.player_default_teams.insert(player as i32, team);
        w.players
            .player_mut(player as i32)
            .expect("player")
            .has_economy_trackers = true;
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

fn build_complete(sim: &mut SimContext, slot: ObjectSlot) {
    let modules: Vec<ModuleSlot> = sim
        .world
        .objects
        .get(slot)
        .expect("object")
        .behaviors
        .iter()
        .map(|&(ms, _)| ms)
        .collect();
    for ms in modules {
        let _ = sim.dispatch_module(ms, |m, sim, ctx| {
            if let Some(create) = m.as_create_mut() {
                create.on_build_complete(sim, ctx);
            }
        });
    }
}

/// A dock's boxes and save digest.
fn dock_text(sim: &mut SimContext, id: ObjectId) -> String {
    let Some(slot) = sim.find_object(id) else {
        return "gone".to_owned();
    };
    let Some(ds) = sim.dock_slot(slot) else {
        return String::new();
    };
    let mut role = SupplyRole::None;
    sim.with_dock(slot, &mut |dock, _, _| role = dock.supply_role());
    let digest = sim
        .dispatch_module(ds, |m, sim, _| {
            let mut save = XferSave::new();
            m.xfer(&mut save, sim).expect("save");
            let mut hex = String::new();
            for byte in save.as_bytes() {
                let _ = write!(hex, "{byte:02x}");
            }
            format!("{:016x}", fnv(&hex))
        })
        .expect("dispatch");
    match role {
        SupplyRole::Warehouse(boxes) => format!("{boxes},{digest}"),
        _ => digest,
    }
}

/// Health, construction percent, status and builder.
fn house_text(sim: &SimContext, id: ObjectId) -> String {
    let Some(slot) = sim.find_object(id) else {
        return "gone".to_owned();
    };
    let record = sim.object(slot).expect("object");
    let mut status = String::new();
    for bit in 0..OBJECT_STATUS_COUNT as Int {
        if record.status.test(bit) != FALSE {
            let _ = write!(status, "{bit}.");
        }
    }
    format!(
        "{},{},{status},{}",
        bits(sim.object_health(slot)),
        bits(sim.object_construction_percent(slot)),
        record.builder_id.0
    )
}

/// Boxes, whether ferrying, preferred dock; for a worker also both machines, the
/// dozer task and the mine clearing weapon set.
fn supply_text(sim: &mut SimContext, id: ObjectId) -> String {
    let Some((slot, ms)) = ai_module(sim, id) else {
        return "gone".to_owned();
    };
    let mines = sim
        .object(slot)
        .expect("object")
        .weapon_set_flags
        .test(WeaponSetType::MineClearingDetail.as_i32());
    let (truck, worker) = match &state(sim, ms).derived {
        ai_update::DerivedAi::SupplyTruck(truck) => (&**truck, None),
        ai_update::DerivedAi::Worker(worker) => (&worker.supply, Some(&**worker)),
        ai_update::DerivedAi::Chinook(chinook) => (&chinook.supply, None),
        _ => panic!("no supply unit"),
    };
    let mut text = format!(
        "{},{},{}",
        truck.number_boxes,
        i32::from(truck.is_ferrying()),
        truck.preferred_dock.0
    );
    if let Some(worker) = worker {
        let _ = write!(
            text,
            ",{},{},{},{}",
            worker.state,
            worker.supply.state,
            worker.brain.current_task,
            i32::from(mines != FALSE)
        );
    }
    text
}

fn apply(sim: &mut SimContext, ids: &[ObjectId], op: &str) {
    let f: Vec<&str> = op.split(',').collect();
    let id = ids[number(f[0]) as usize];
    let Some((slot, ms)) = ai_module(sim, id) else {
        return;
    };
    let cmd = match number(f[1]) {
        4 => {
            let house = sim.find_object(ids[number(f[2]) as usize]).expect("house");
            let unbuilt = sim
                .object(house)
                .expect("house")
                .status
                .test(ObjectStatusType::UnderConstruction as Int);
            if unbuilt != FALSE {
                AiCommandType::ResumeConstruction
            } else {
                AiCommandType::Repair
            }
        }
        5 => {
            let house = sim.find_object(ids[number(f[2]) as usize]).expect("house");
            sim.body_internal_change_health(house, -40.0);
            return;
        }
        0 => {
            sim.with_supply_truck(slot, &mut |truck, _, _| truck.set_force_wanting_state(TRUE));
            return;
        }
        1 => AiCommandType::Dock,
        2 => AiCommandType::Idle,
        3 => AiCommandType::MoveToPosition,
        other => panic!("unknown order {other}"),
    };
    let mut parms = AiCommandParms::new(cmd, CommandSourceType::FromPlayer);
    if matches!(
        cmd,
        AiCommandType::Dock | AiCommandType::Repair | AiCommandType::ResumeConstruction
    ) {
        parms.obj = Some(ids[number(f[2]) as usize]);
    }
    if cmd == AiCommandType::MoveToPosition {
        parms.pos = coord(&f[3..6]);
    }
    let ctx = context(sim, ms);
    ai_update::execute_command(sim, ctx, &parms);
}

fn run(vectors: &str, scene: &str, frames: &[&str], cells: Int) {
    let index = get_u32(scene, "s").expect("scene");
    let mut sim = world(vectors, cells);
    sim.world.frame = get_u32(scene, "frame").expect("frame");
    sim.world
        .rng
        .init_random_with_seed(get_u32(scene, "seed").expect("seed"));
    sim.world.next_object_id = 1000 + 100 * index as Int;
    sim.new_pathfind_map(&extent(cells), 0.0);

    let side = get_u32(scene, "side").expect("side") as usize;
    let structures = get_u32(scene, "structures").expect("structures") as usize;
    // The worker trace only.
    let house = get_u32(scene, "house").map(|h| h as usize);
    let mode = get_u32(scene, "mode").unwrap_or(0);
    if house.is_some() {
        let mask = sim
            .rules
            .upgrade_center
            .new_upgrade("Upgrade_GLAWorkerShoes", &mut sim.rules.name_keys)
            .upgrade_mask()
            .clone();
        if get_u32(scene, "shoes").expect("shoes") != 0 {
            sim.world
                .players
                .player_mut(side as i32)
                .expect("player")
                .upgrades_completed = mask;
        }
    }
    let mut ids = Vec::new();
    for (n, spawn) in get_str(scene, "spawns").expect("spawns").split(';').enumerate() {
        let f: Vec<&str> = spawn.split(',').collect();
        let template = sim
            .rules
            .thing_factory
            .find_template_id(TEMPLATES[number(f[0]) as usize])
            .expect("template");
        let team = TEAMS[number(f[1]) as usize];
        let unbuilt = house == Some(n) && mode == 2;
        let slot = if unbuilt {
            let mut status = ObjectStatusMaskType::new();
            status.set(ObjectStatusType::UnderConstruction as Int, 1);
            sim.factory_new_object_with_status(template, team, status)
        } else {
            sim.spawn_object(template, team, Coord3D::default(), 0.0)
        };
        sim.set_object_orientation(slot, real(f[5]));
        sim.set_object_position(slot, &coord(&f[2..5]));
        if n < structures {
            sim.pathfinder_add_object(slot);
        }
        build_complete(&mut sim, slot);
        if unbuilt {
            sim.set_object_construction_percent(slot, 0.0);
            let health = sim.object_health(slot);
            sim.body_internal_change_health(slot, -health + 1.0);
            let mut old = ModelConditionFlags::new();
            let mut awaiting = ModelConditionFlags::new();
            old.set(ModelConditionFlagType::PartiallyConstructed as Int, 1);
            old.set(ModelConditionFlagType::ActivelyBeingConstructed as Int, 1);
            awaiting.set(ModelConditionFlagType::AwaitingConstruction as Int, 1);
            sim.clear_and_set_model_condition_flags(slot, &old, &awaiting);
        } else if house == Some(n) && mode == 1 {
            let damage = real(get_str(scene, "damage").expect("damage"));
            sim.body_internal_change_health(slot, -damage);
        }
        ids.push(sim.object(slot).expect("spawned").id);
    }
    let money = sim.player_money(TEAMS[side]);

    let mut seen = vec![String::new(); ids.len() - structures];
    for row in frames {
        let frame = get_u32(row, "f").expect("frame");
        let ops = get_str(row, "ops").expect("ops");
        let context_text = format!("scene {index} frame {frame} [{ops}]");
        for op in ops.split(';').filter(|o| !o.is_empty()) {
            apply(&mut sim, &ids, op);
        }
        run_frame(&mut sim, &mut NoFrameSeams);
        let supplies: Vec<String> = ids[structures..]
            .iter()
            .map(|&id| supply_text(&mut sim, id))
            .collect();
        assert_eq!(
            supplies.join(";"),
            get_str(row, "supply").expect("supply"),
            "{context_text}: boxes"
        );
        let docks: Vec<String> = ids[..structures]
            .iter()
            .enumerate()
            .map(|(n, &id)| {
                if house == Some(n) {
                    house_text(&sim, id)
                } else {
                    dock_text(&mut sim, id)
                }
            })
            .collect();
        let units = get_str(row, "u").expect("units");
        for (i, want) in units.split('~').enumerate() {
            if want != "=" {
                seen[i] = want.to_owned();
            }
            let got = observe(&mut sim, ids[structures + i]);
            check(&context_text, i, &seen[i], &got);
        }
        assert_eq!(
            docks.join(";"),
            get_str(row, "docks").expect("docks"),
            "{context_text}: docks"
        );
        assert_eq!(
            sim.player_money(TEAMS[side]).wrapping_sub(money),
            get_u32(row, "money").expect("money"),
            "{context_text}: money"
        );
        assert_eq!(
            format!("{:08x}", sim.world.rng.get_game_logic_random_seed_crc()),
            get_str(row, "seed").expect("seed"),
            "{context_text}: random seed"
        );
        assert_eq!(
            cells_digest(&sim, cells),
            get_str(row, "map").expect("map"),
            "{context_text}: unit cells"
        );
    }
}

/// An order to the transport (unit 0), or a passenger disabled.
fn apply_transport(sim: &mut SimContext, ids: &[ObjectId], start: u32, op: &str) {
    let f: Vec<&str> = op.split(',').collect();
    let id = ids[number(f[0]) as usize];
    if number(f[1]) == 9 {
        let slot = sim.find_object(id).expect("passenger");
        let kind = [
            DisabledType::Hacked,
            DisabledType::Emp,
            DisabledType::Subdued,
            DisabledType::Paralyzed,
        ][number(f[2]) as usize];
        sim.set_disabled_until(slot, kind, start + number(f[3]) as u32);
        return;
    }
    let cmd = [
        AiCommandType::AttackObject,
        AiCommandType::ForceAttackObject,
        AiCommandType::AttackPosition,
        AiCommandType::MoveToPosition,
        AiCommandType::Idle,
    ][number(f[1]) as usize];
    let source = [
        CommandSourceType::FromPlayer,
        CommandSourceType::FromScript,
        CommandSourceType::FromAi,
    ]
    .into_iter()
    .find(|&s| s as i64 == number(f[2]))
    .expect("source");
    let (_, ms) = ai_module(sim, id).expect("transport");
    let mut parms = AiCommandParms::new(cmd, source);
    if matches!(
        cmd,
        AiCommandType::AttackObject | AiCommandType::ForceAttackObject
    ) {
        parms.obj = ids.last().copied();
    }
    parms.pos = coord(&f[4..7]);
    parms.int_value = number(f[3]) as Int;
    let ctx = context(sim, ms);
    ai_update::execute_command(sim, ctx, &parms);
}

fn run_transport(scene: &str, frames: &[&str], cells: Int) {
    let index = get_u32(scene, "s").expect("scene");
    let mut sim = world(TRANSPORT_VECTORS, cells);
    let start = get_u32(scene, "frame").expect("frame");
    sim.world.frame = start;
    sim.world
        .rng
        .init_random_with_seed(get_u32(scene, "seed").expect("seed"));
    sim.world.next_object_id = 1000 + 100 * index as Int;
    sim.new_pathfind_map(&extent(cells), 0.0);
    let mut ids = Vec::new();
    let mut slots = Vec::new();
    for spawn in get_str(scene, "spawns").expect("spawns").split(';') {
        let f: Vec<&str> = spawn.split(',').collect();
        let template = sim
            .rules
            .thing_factory
            .find_template_id(TRANSPORT_TEMPLATES[number(f[0]) as usize])
            .expect("template");
        let slot = sim.spawn_object(
            template,
            TEAMS[number(f[1]) as usize],
            Coord3D::default(),
            0.0,
        );
        sim.set_object_orientation(slot, real(f[5]));
        sim.set_object_position(slot, &coord(&f[2..5]));
        ids.push(sim.object(slot).expect("spawned").id);
        slots.push(slot);
    }
    let riders = get_u32(scene, "riders").expect("riders") as usize;
    for n in 1..=riders {
        sim.contain_add(slots[0], slots[n]);
    }
    let mut seen = vec![String::new(); ids.len()];
    for row in frames {
        let frame = get_u32(row, "f").expect("frame");
        let ops = get_str(row, "ops").expect("ops");
        let context_text = format!("transport scene {index} frame {frame} [{ops}]");
        for op in ops.split(';').filter(|o| !o.is_empty()) {
            apply_transport(&mut sim, &ids, start, op);
        }
        run_frame(&mut sim, &mut NoFrameSeams);
        let units = get_str(row, "u").expect("units");
        for (i, want) in units.split('~').enumerate() {
            if want != "=" {
                seen[i] = want.to_owned();
            }
            let got = observe(&mut sim, ids[i]);
            check(&context_text, i, &seen[i], &got);
        }
        let health = sim
            .find_object(ids[ids.len() - 1])
            .map_or_else(|| "gone".to_owned(), |t| bits(sim.object_health(t)));
        assert_eq!(
            health,
            get_str(row, "health").expect("health"),
            "{context_text}: target health"
        );
        assert_eq!(
            format!("{:08x}", sim.world.rng.get_game_logic_random_seed_crc()),
            get_str(row, "seed").expect("seed"),
            "{context_text}: random seed"
        );
    }
}

#[test]
fn transport_attack_orders_match_the_reference() {
    let rows: Vec<&str> = TRANSPORT_VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"s\":"))
        .collect();
    let cells = get_u32(TRANSPORT_VECTORS, "cells").expect("cells") as Int;
    let starts: Vec<usize> = (0..rows.len())
        .filter(|&i| get_str(rows[i], "spawns").is_some())
        .collect();
    assert_eq!(starts.len(), 12);
    for (n, &start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(rows.len());
        assert_eq!(end - start, 91, "scene {n} is cut short");
        run_transport(rows[start], &rows[start + 1..end], cells);
    }
}

fn replay(vectors: &str, scenes_at_least: usize, frames: usize) {
    let rows: Vec<&str> = vectors
        .lines()
        .filter(|l| l.starts_with("{\"s\":"))
        .collect();
    let cells = get_u32(vectors, "cells").expect("cells") as Int;
    let scenes = get_u32(vectors, "vector_count").expect("count") as usize;
    let starts: Vec<usize> = (0..rows.len())
        .filter(|&i| get_str(rows[i], "spawns").is_some())
        .collect();
    assert!(scenes >= scenes_at_least);
    assert_eq!(starts.len(), scenes);
    for (n, &start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(rows.len());
        assert_eq!(end - start, frames + 1, "scene {n} is cut short");
        run(vectors, rows[start], &rows[start + 1..end], cells);
    }
}

#[test]
fn supply_gathering_matches_the_reference() {
    replay(VECTORS, 12, 520);
}

#[test]
fn worker_supply_and_switch_match_the_reference() {
    replay(WORKER_VECTORS, 16, 600);
}

/// `ActionManager::canEnterObject`, which is not ported. Every hacker here may
/// enter the internet center.
struct EnterAllowed;

impl AiSeams for EnterAllowed {
    fn can_act_on(
        &mut self,
        query: AiActionQuery,
        _owner: ObjectId,
        _target: ObjectId,
        _source: CommandSourceType,
    ) -> Option<Bool> {
        Some(Bool::from(matches!(
            query,
            AiActionQuery::Enter | AiActionQuery::EnterWithRoom | AiActionQuery::CombatDropInto
        )))
    }
}

/// `u,what,source,extra,point` or, for a path, `u,7,source,0,point,point`.
fn apply_hack(sim: &mut SimContext, ids: &[ObjectId], start: u32, op: &str) {
    let f: Vec<&str> = op.split(',').collect();
    let id = ids[number(f[0]) as usize];
    let slot = sim.find_object(id).expect("unit");
    let what = number(f[1]);
    let extra = number(f[3]) as u32;
    match what {
        5 => return sim.set_disabled_until(slot, DisabledType::Hacked, start + extra),
        6 => return sim.add_experience_points(slot, extra as Int),
        _ => {}
    }
    let cmd = match what {
        0 => AiCommandType::HackInternet,
        1 => AiCommandType::Idle,
        2 => AiCommandType::MoveToPosition,
        3 => AiCommandType::Exit,
        4 => AiCommandType::Enter,
        7 => AiCommandType::FollowPath,
        _ => AiCommandType::AttackPosition,
    };
    let source = [
        CommandSourceType::FromPlayer,
        CommandSourceType::FromScript,
        CommandSourceType::FromAi,
    ]
    .into_iter()
    .find(|&s| s as i64 == number(f[2]))
    .expect("source");
    let (_, ms) = ai_module(sim, id).expect("unit with an AI");
    let mut parms = AiCommandParms::new(cmd, source);
    match what {
        2 => parms.pos = coord(&f[4..7]),
        3 => {
            let slot = sim.find_object(id).expect("unit");
            let container = sim.object(slot).and_then(|o| o.contained_by).expect("inside");
            parms.obj = sim.object(container).map(|o| o.id);
        }
        4 => parms.obj = Some(ids[0]),
        7 => parms.coords = vec![coord(&f[4..7]), coord(&f[7..10])],
        8 => {
            parms.pos = coord(&f[4..7]);
            parms.int_value = extra as Int;
        }
        _ => {}
    }
    let ctx = context(sim, ms);
    ai_update::execute_command(sim, ctx, &parms);
}

fn hack_text(sim: &mut SimContext, id: ObjectId) -> String {
    let Some(slot) = sim.find_object(id) else {
        return "gone".to_owned();
    };
    let record = sim.object(slot).expect("object");
    let experience = record.experience_tracker.current_experience;
    let level = record.experience_tracker.current_level as Int;
    let inside = i32::from(record.contained_by.is_some());
    let ms = record.ai_slot.expect("AI");
    let idle = i32::from(state(sim, ms).is_idle() != FALSE);
    format!("{idle},{experience},{level},{inside}")
}

fn run_hack(scene: &str, frames: &[&str], cells: Int) {
    let index = get_u32(scene, "s").expect("scene");
    let mut sim = world(HACK_VECTORS, cells);
    sim.ai_seams = shared(EnterAllowed);
    let start = get_u32(scene, "frame").expect("frame");
    sim.world.frame = start;
    sim.world
        .rng
        .init_random_with_seed(get_u32(scene, "seed").expect("seed"));
    sim.world.next_object_id = 1000 + 100 * index as Int;
    sim.new_pathfind_map(&extent(cells), 0.0);
    let side = get_u32(scene, "side").expect("side") as usize;
    let mut ids = Vec::new();
    let mut slots = Vec::new();
    for spawn in get_str(scene, "spawns").expect("spawns").split(';') {
        let f: Vec<&str> = spawn.split(',').collect();
        let template = sim
            .rules
            .thing_factory
            .find_template_id(HACK_TEMPLATES[number(f[0]) as usize])
            .expect("template");
        let slot = sim.spawn_object(
            template,
            TEAMS[number(f[1]) as usize],
            Coord3D::default(),
            0.0,
        );
        sim.set_object_orientation(slot, real(f[5]));
        sim.set_object_position(slot, &coord(&f[2..5]));
        if ids.is_empty() {
            sim.pathfinder_add_object(slot);
        }
        ids.push(sim.object(slot).expect("spawned").id);
        slots.push(slot);
    }
    let inside = get_u32(scene, "inside").expect("inside") as usize;
    for n in 1..=inside {
        sim.contain_add(slots[0], slots[n]);
    }
    let money = sim.player_money(TEAMS[side]);
    let earned = |sim: &SimContext| {
        sim.world
            .players
            .player(side as i32)
            .map_or(0, |p| p.score_keeper.total_money_earned)
    };
    let earned_before = earned(&sim);
    let mut seen = vec![String::new(); ids.len() - 1];
    for row in frames {
        let frame = get_u32(row, "f").expect("frame");
        let ops = get_str(row, "ops").expect("ops");
        let context_text = format!("hack scene {index} frame {frame} [{ops}]");
        for op in ops.split(';').filter(|o| !o.is_empty()) {
            apply_hack(&mut sim, &ids, start, op);
        }
        run_frame(&mut sim, &mut NoFrameSeams);
        let units = get_str(row, "u").expect("units");
        for (i, want) in units.split('~').enumerate() {
            if want != "=" {
                seen[i] = want.to_owned();
            }
            let got = observe(&mut sim, ids[i + 1]);
            check(&context_text, i + 1, &seen[i], &got);
        }
        let hack: Vec<String> = ids[1..].iter().map(|&id| hack_text(&mut sim, id)).collect();
        assert_eq!(
            hack.join(";"),
            get_str(row, "hack").expect("hack"),
            "{context_text}: idle, experience, level, inside"
        );
        assert_eq!(
            sim.player_money(TEAMS[side]) - money,
            get_u32(row, "money").expect("money"),
            "{context_text}: money"
        );
        assert_eq!(
            (earned(&sim) - earned_before) as u32,
            get_u32(row, "earned").expect("earned"),
            "{context_text}: money earned"
        );
        assert_eq!(
            format!("{:08x}", sim.world.rng.get_game_logic_random_seed_crc()),
            get_str(row, "seed").expect("seed"),
            "{context_text}: random seed"
        );
    }
}

#[test]
fn hackers_match_the_reference() {
    let rows: Vec<&str> = HACK_VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"s\":"))
        .collect();
    let cells = get_u32(HACK_VECTORS, "cells").expect("cells") as Int;
    let starts: Vec<usize> = (0..rows.len())
        .filter(|&i| get_str(rows[i], "spawns").is_some())
        .collect();
    assert_eq!(starts.len(), 16);
    for (n, &start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(rows.len());
        assert_eq!(end - start, 361, "scene {n} is cut short");
        run_hack(rows[start], &rows[start + 1..end], cells);
    }
}

// --- the chinook trace -------------------------------------------------------

/// `u,what,other,point`.
fn apply_chinook(sim: &mut SimContext, ids: &[ObjectId], op: &str) {
    let f: Vec<&str> = op.split(',').collect();
    let id = ids[number(f[0]) as usize];
    let Some((slot, ms)) = ai_module(sim, id) else {
        return;
    };
    let other = usize::try_from(number(f[2])).ok().map(|i| ids[i]);
    let (what, point) = (number(f[1]), coord(&f[3..6]));
    let mut source = CommandSourceType::FromPlayer;
    let cmd = match what {
        0 => {
            sim.with_supply_truck(slot, &mut |truck, _, _| truck.set_force_wanting_state(TRUE));
            return;
        }
        1 => AiCommandType::Dock,
        2 => AiCommandType::Idle,
        3 => AiCommandType::MoveToPosition,
        4 => AiCommandType::Evacuate,
        5 => AiCommandType::MoveToPositionAndEvacuate,
        6 => AiCommandType::MoveToPositionAndEvacuateAndExit,
        7 => AiCommandType::Enter,
        8 => {
            source = CommandSourceType::FromScript;
            AiCommandType::CombatDrop
        }
        9 => AiCommandType::Exit,
        10 => AiCommandType::AttackObject,
        unknown => panic!("unknown order {unknown}"),
    };
    let mut parms = AiCommandParms::new(cmd, source);
    // `aiExit` of the container the unit is in.
    parms.obj = match what {
        9 => sim
            .object(slot)
            .and_then(|o| o.contained_by)
            .and_then(|c| sim.object(c).map(|o| o.id))
            .or(other),
        _ => other,
    };
    if matches!(what, 3 | 5 | 6 | 8) {
        parms.pos = point;
    }
    if what == 10 {
        parms.int_value = 999;
    }
    let ctx = context(sim, ms);
    ai_update::execute_command(sim, ctx, &parms);
}

fn chinook_text(sim: &mut SimContext, id: ObjectId) -> String {
    let Some(slot) = sim.find_object(id) else {
        return "gone".to_owned();
    };
    let contained = sim
        .object(slot)
        .and_then(|o| o.contained_by)
        .and_then(|c| sim.object(c))
        .map_or(0, |o| o.id.0);
    let Some((_, ms)) = ai_module(sim, id) else {
        return contained.to_string();
    };
    if !matches!(state(sim, ms).derived, DerivedAi::Chinook(_)) {
        return contained.to_string();
    }
    let supply = supply_text(sim, id);
    let ctx = context(sim, ms);
    let idle = state(sim, ms).is_idle() != FALSE;
    let available = chinook_ai_update::is_available_for_supplying(sim, ctx);
    let count = sim.contain_count(slot);
    let held = sim
        .object(slot)
        .is_some_and(|o| o.is_disabled_by_type(DisabledType::Held) != FALSE);
    let DerivedAi::Chinook(chinook) = &state(sim, ms).derived else {
        unreachable!();
    };
    format!(
        "{supply},{},{},{},{count},{},{},{}",
        chinook.flight_status,
        u8::from(chinook.pending.is_some()),
        c3(&chinook.original_pos),
        u8::from(idle),
        u8::from(available),
        u8::from(held)
    )
}

fn run_chinook(scene: &str, frames: &[&str], cells: Int) {
    let index = get_u32(scene, "s").expect("scene");
    let mut sim = world(CHINOOK_VECTORS, cells);
    sim.ai_seams = shared(EnterAllowed);
    sim.world.frame = get_u32(scene, "frame").expect("frame");
    sim.world
        .rng
        .init_random_with_seed(get_u32(scene, "seed").expect("seed"));
    sim.world.next_object_id = 1000 + 100 * index as Int;
    sim.new_pathfind_map(&extent(cells), 0.0);

    let side = get_u32(scene, "side").expect("side") as usize;
    let structures = get_u32(scene, "structures").expect("structures") as usize;
    let mask = sim
        .rules
        .upgrade_center
        .new_upgrade("Upgrade_AmericaSupplyLines", &mut sim.rules.name_keys)
        .upgrade_mask()
        .clone();
    if get_u32(scene, "lines").expect("lines") != 0 {
        sim.world
            .players
            .player_mut(side as i32)
            .expect("player")
            .upgrades_completed = mask;
    }
    let mut ids = Vec::new();
    for (n, spawn) in get_str(scene, "spawns").expect("spawns").split(';').enumerate() {
        let f: Vec<&str> = spawn.split(',').collect();
        let template = sim
            .rules
            .thing_factory
            .find_template_id(CHINOOK_TEMPLATES[number(f[0]) as usize])
            .expect("template");
        let slot = sim.spawn_object(template, TEAMS[number(f[1]) as usize], Coord3D::default(), 0.0);
        sim.set_object_orientation(slot, real(f[5]));
        sim.set_object_position(slot, &coord(&f[2..5]));
        if n < structures {
            sim.pathfinder_add_object(slot);
        }
        build_complete(&mut sim, slot);
        ids.push(sim.object(slot).expect("spawned").id);
    }
    let money = sim.player_money(TEAMS[side]);

    let mut seen = vec![String::new(); ids.len() - structures];
    for row in frames {
        let frame = get_u32(row, "f").expect("frame");
        let ops = get_str(row, "ops").expect("ops");
        let context_text = format!("scene {index} frame {frame} [{ops}]");
        for op in ops.split(';').filter(|o| !o.is_empty()) {
            apply_chinook(&mut sim, &ids, op);
        }
        run_frame(&mut sim, &mut NoFrameSeams);
        let states: Vec<String> = ids[structures..]
            .iter()
            .map(|&id| chinook_text(&mut sim, id))
            .collect();
        assert_eq!(
            states.join(";"),
            get_str(row, "state").expect("state"),
            "{context_text}: chinooks and riders"
        );
        let units = get_str(row, "u").expect("units");
        for (i, want) in units.split('~').enumerate() {
            if want != "=" {
                seen[i] = want.to_owned();
            }
            let got = observe(&mut sim, ids[structures + i]);
            check(&context_text, i, &seen[i], &got);
        }
        let docks: Vec<String> = ids[..2].iter().map(|&id| dock_text(&mut sim, id)).collect();
        assert_eq!(
            docks.join(";"),
            get_str(row, "docks").expect("docks"),
            "{context_text}: docks"
        );
        assert_eq!(
            sim.player_money(TEAMS[side]).wrapping_sub(money),
            get_u32(row, "money").expect("money"),
            "{context_text}: money"
        );
        assert_eq!(
            format!("{:08x}", sim.world.rng.get_game_logic_random_seed_crc()),
            get_str(row, "seed").expect("seed"),
            "{context_text}: random seed"
        );
        assert_eq!(
            cells_digest(&sim, cells),
            get_str(row, "map").expect("map"),
            "{context_text}: unit cells"
        );
    }
}

#[test]
fn chinooks_match_the_reference() {
    let rows: Vec<&str> = CHINOOK_VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"s\":"))
        .collect();
    let cells = get_u32(CHINOOK_VECTORS, "cells").expect("cells") as Int;
    let scenes = get_u32(CHINOOK_VECTORS, "vector_count").expect("count") as usize;
    let starts: Vec<usize> = (0..rows.len())
        .filter(|&i| get_str(rows[i], "spawns").is_some())
        .collect();
    assert!(scenes >= 24);
    assert_eq!(starts.len(), scenes);
    for (n, &start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(rows.len());
        assert_eq!(end - start, 601, "scene {n} is cut short");
        run_chinook(rows[start], &rows[start + 1..end], cells);
    }
}
