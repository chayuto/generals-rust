//! `PKT-270` `FlightDeckBehavior` against a trace of the unmodified reference: the
//! `deck` mode of `tests/cpp_harness/gen_s17_jet_ai.cpp` (`gen_s17_flight_deck.inc`).
//! A carrier is asked the questions of its parking interface directly; per call:
//! the answer, every jet (AI state, transform, health, status, save digest and
//! CRC, producer, player), the carrier's save digest and CRC (save bytes at
//! intervals) and the RNG seed. `update` is not part of the trace.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use zh_common::golden_json::{get_str, get_u32};
use zh_logic::arena::ModuleContext;
use zh_logic::modules::contain::open_contain::kill_object;
use zh_logic::modules::module::{ParkingPlaceFacet, ParkingPlaceInfo, RunwayReservationType};
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, TeamId, FALSE, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::global_data::BodyDamageType;
use zh_logic::modules::module::CommandSourceType;
use zh_logic::modules::update::ai_update::{
    self, AiCall, AiCommandParms, AiCommandType, AiUpdate, DerivedAi,
};
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::object::weapon::{WeaponTemplate, NO_MAX_SHOTS_LIMIT};
use zh_logic::object::weapon_set::WeaponSlotType;
use zh_logic::pathfinder::pathfind_constants::PathfindLayerEnum;
use zh_logic::rules::combat_types::{DamageType, DeathType};
use zh_logic::rules::model_state::MODELCONDITION_COUNT;
use zh_logic::rules::object_status_types::OBJECT_STATUS_COUNT;
use zh_logic::sim::{SimApi, SimContext, SimView};
use zh_logic::terrain::TerrainLogic;

const VECTORS: &str = include_str!("../../../docs/golden_vectors/S17_FlightDeck.json");
const TEAMS: [TeamId; 3] = [TeamId(1), TeamId(2), TeamId(3)];

fn bits(value: Real) -> String {
    format!("{:08x}", value.to_bits())
}

fn real(text: &str) -> Real {
    Real::from_bits(u32::from_str_radix(text, 16).expect("bits"))
}

fn coord(f: &[&str]) -> Coord3D {
    Coord3D::new(real(f[0]), real(f[1]), real(f[2]))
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

fn text(vectors: &str, key: &str) -> String {
    get_str(vectors, key).expect("text").replace("\\n", "\n")
}

fn world(vectors: &str, cells: Int) -> SimContext {
    let mut sim = SimContext::new();
    for block in text(vectors, "locomotors").split_inclusive("End\n") {
        let mut t = LocomotorTemplate::new();
        t.parse_ini_block(block).expect("locomotor");
        t.name = block.split_whitespace().nth(1).expect("name").to_owned();
        t.validate().expect("valid locomotor");
        sim.rules.locomotor_store.add_template(t);
    }
    for block in text(vectors, "weapons").split_inclusive("End\n") {
        let mut weapon = WeaponTemplate::new();
        weapon.parse_ini_block(block).expect("weapon");
        sim.rules.weapon_store.add_template(weapon);
    }
    let ini = text(vectors, "objects");
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    // Only the `fly` trace names its own.
    sim.rules.global_data.gravity = get_str(vectors, "gravity").map_or(-1.0, real);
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

const FIELDS: [&str; 9] = [
    "state",
    "idle",
    "transform",
    "health",
    "ammo",
    "model conditions",
    "status",
    "save digest",
    "CRC",
];

/// The record of a unit with an AI and its save bytes.
fn observe(sim: &mut SimContext, id: ObjectId, is_jet: bool) -> Option<(String, String)> {
    let slot = sim.find_object(id)?;
    let health = bits(sim.object_health(slot));
    let now = sim.world.frame;
    let ammo = sim
        .world
        .objects
        .get_mut(slot)?
        .weapon_set
        .get_weapon_in_weapon_slot_mut(WeaponSlotType::Primary)
        .map_or(-1, |w| w.clone().get_remaining_ammo(now) as Int);
    let record = sim.object(slot).expect("object");
    let mut matrix = String::new();
    for row in &record.thing.get_transform_matrix().rows {
        for value in row {
            let _ = write!(matrix, "{}.", bits(*value));
        }
    }
    let mut conditions = String::new();
    for bit in 0..MODELCONDITION_COUNT as Int {
        if record.model_condition.test(bit) != FALSE {
            let _ = write!(conditions, "{bit}.");
        }
    }
    let mut status = String::new();
    for bit in 0..OBJECT_STATUS_COUNT as Int {
        if record.status.test(bit) != FALSE {
            let _ = write!(status, "{bit}.");
        }
    }
    let ms = record.ai_slot.expect("an AI");
    let (state, idle, save, crc) = sim
        .dispatch_module(ms, |m, sim, ctx| {
            let module = m
                .as_any_mut()
                .and_then(|a| a.downcast_mut::<AiUpdate>())
                .expect("AI module");
            assert_eq!(matches!(module.derived, DerivedAi::Jet(_)), is_jet);
            let mut save = XferSave::new();
            module
                .xfer_as_version(&mut save, sim, ctx.owner_id, 4)
                .expect("save");
            let mut crc = XferCrc::new();
            module
                .xfer_as_version(&mut crc, sim, ctx.owner_id, 4)
                .expect("crc");
            (
                module.machine.current_state_id(),
                u8::from(module.is_idle() != FALSE),
                hex(save.as_bytes()),
                crc.get_crc(),
            )
        })
        .expect("dispatch");
    let record = format!(
        "{state},{idle},{matrix},{health},{ammo},{conditions},{status},{:016x},{crc:08x}",
        fnv(&save)
    );
    Some((record, save))
}

fn template(sim: &SimContext, name: &str) -> zh_logic::arena::ThingTemplateId {
    sim.rules
        .thing_factory
        .find_template_id(name)
        .expect("template")
}

fn c3(p: &Coord3D) -> String {
    format!("{},{},{}", bits(p.x), bits(p.y), bits(p.z))
}

fn pp_text(i: &ParkingPlaceInfo) -> String {
    [
        c3(&i.parking_space),
        bits(i.parking_orientation),
        c3(&i.runway_prep),
        c3(&i.runway_start),
        c3(&i.runway_end),
        c3(&i.runway_exit),
        c3(&i.runway_landing_start),
        c3(&i.runway_landing_end),
        c3(&i.runway_approach),
        bits(i.runway_takeoff_dist),
    ]
    .join("/")
}

fn points(list: Option<Vec<Coord3D>>) -> String {
    list.map_or_else(
        || "none".to_owned(),
        |l| l.iter().map(|p| format!("{}/", c3(p))).collect(),
    )
}

fn parking_zero() -> ParkingPlaceInfo {
    ParkingPlaceInfo::default()
}

fn ask(
    sim: &mut SimContext,
    field: ObjectId,
    f: impl FnOnce(&mut dyn ParkingPlaceFacet, &mut dyn SimApi, ModuleContext) -> String,
) -> String {
    let slot = sim.find_object(field).expect("carrier");
    let mut f = Some(f);
    let mut out = String::new();
    let asked = sim.with_parking_place(slot, &mut |pp, sim, ctx| {
        if let Some(f) = f.take() {
            out = f(pp, sim, ctx);
        }
    });
    assert_eq!(asked, TRUE, "parking place");
    out
}

/// One wanted record `delta[|save]` against the observed one.
fn check(wanted: &str, observed: &(String, String), last: &mut String, place: &str) {
    let (record, save) = match wanted.split_once('|') {
        Some((record, save)) => (record, Some(save)),
        None => (wanted, None),
    };
    if record != "~" {
        *last = record.to_owned();
    }
    if let Some(save) = save {
        assert_eq!(observed.1, save, "{place}: save bytes");
    }
    for (i, (a, b)) in last.split(',').zip(observed.0.split(',')).enumerate() {
        assert_eq!(a, b, "{place}: {}", FIELDS[i]);
    }
}

fn run(vectors: &str, scene: &str, rows: &[&str], cells: Int, seen: &mut BTreeMap<String, usize>) {
    let index = get_u32(scene, "s").expect("scene");
    let mut sim = world(vectors, cells);
    sim.world.frame = get_u32(scene, "frame").expect("frame");
    sim.world
        .rng
        .init_random_with_seed(get_u32(scene, "seed").expect("seed"));
    sim.world.next_object_id = 1000 + 100 * index as Int;
    sim.new_pathfind_map(&extent(cells), 0.0);
    let name = get_str(scene, "field").expect("field");
    for bone in get_str(scene, "bones").expect("bones").split(';') {
        let (bone_name, values) = bone.split_once('=').expect("bone");
        let v: Vec<Real> = values.split(',').map(real).collect();
        let mut m = Matrix3D::identity();
        for r in 0..3 {
            for c in 0..4 {
                m.rows[r][c] = v[r * 4 + c];
            }
        }
        sim.world
            .pristine_bones
            .insert((name.to_owned(), bone_name.to_owned()), vec![m]);
    }
    let at: Vec<&str> = get_str(scene, "at").expect("at").split(',').collect();
    let angle = real(get_str(scene, "angle").expect("angle"));
    let field_template = template(&sim, name);
    let field = sim.spawn_object(field_template, TEAMS[1], Coord3D::default(), 0.0);
    sim.set_object_orientation(field, angle);
    sim.set_object_position(field, &coord(&at));
    let field_id = sim.object(field).expect("carrier").id;
    if get_u32(scene, "building") == Some(1) {
        sim.set_status(field, ObjectStatusType::UnderConstruction);
    }
    let jet_template = template(&sim, get_str(scene, "kind").expect("kind"));
    let mut jets: Vec<ObjectId> = Vec::new();
    for loose in get_str(scene, "loose").expect("loose").split(';') {
        let jet = sim.spawn_object(jet_template, TEAMS[1], Coord3D::default(), 0.0);
        let p: Vec<&str> = loose.split(',').collect();
        sim.set_object_position(jet, &coord(&p));
        jets.push(sim.object(jet).expect("jet").id);
    }

    let mut last: Vec<String> = Vec::new();
    let mut last_field = String::new();
    for row in rows {
        let frame = get_u32(row, "f").expect("row");
        sim.world.frame = get_u32(row, "now").expect("now");
        let op = get_str(row, "op").expect("op");
        let f: Vec<&str> = op.split(',').collect();
        let what: u32 = f[0].parse().expect("op");
        let id = jets[f[1].parse::<usize>().expect("jet")];
        let flag = f[2] == "1";
        let place = format!("scene {index} row {frame} [{op}]");
        *seen.entry(f[0].to_owned()).or_default() += 1;
        let jet = sim.find_object(id);
        let result = match what {
            0 | 1 => ask(&mut sim, field_id, |pp, sim, ctx| {
                let mut info = parking_zero();
                let offset = if flag { 3.0 } else { 0.0 };
                let got = pp.reserve_space(sim, ctx, id, offset, Some(&mut info));
                format!("{got}:{}", pp_text(&info))
            }),
            2 => ask(&mut sim, field_id, |pp, sim, ctx| {
                let landing = Bool::from(flag);
                pp.reserve_runway(sim, ctx, id, landing).to_string()
            }),
            3 => ask(&mut sim, field_id, |pp, sim, ctx| {
                pp.release_runway(sim, ctx, id);
                String::new()
            }),
            4 => ask(&mut sim, field_id, |pp, sim, ctx| {
                let runway = pp.get_runway_index(sim, ctx, id);
                format!("{runway},{}", pp.get_runway_count())
            }),
            5 => {
                let r: Int = f[3].parse().expect("runway");
                ask(&mut sim, field_id, |pp, sim, ctx| {
                    let kind = if flag {
                        RunwayReservationType::Landing
                    } else {
                        RunwayReservationType::Takeoff
                    };
                    pp.get_runway_reservation(sim, ctx, r, kind).0.to_string()
                })
            }
            6 => ask(&mut sim, field_id, |pp, sim, ctx| {
                let mut info = parking_zero();
                pp.calc_pp_info(&*sim, ctx, id, &mut info);
                pp_text(&info)
            }),
            7 => ask(&mut sim, field_id, |pp, sim, _| {
                format!(
                    "{},{},{},{},{},{}",
                    pp.has_reserved_space(id),
                    pp.get_space_index(id),
                    pp.has_available_space_for(&*sim, jet_template),
                    bits(pp.get_approach_height()),
                    bits(pp.get_landing_deck_height_offset()),
                    pp.should_reserve_door_when_queued(&*sim, jet_template),
                )
            }),
            8 => ask(&mut sim, field_id, |pp, sim, ctx| {
                if let Some(jet) = jet {
                    pp.set_healee(sim, ctx, jet, Bool::from(flag));
                }
                String::new()
            }),
            9 => {
                if let Some(jet) = jet {
                    if sim.object(jet).expect("jet").is_effectively_dead() == FALSE {
                        kill_object(&mut sim, jet, DamageType::Unresistable, DeathType::Normal);
                    }
                }
                String::new()
            }
            10 => ask(&mut sim, field_id, |pp, sim, ctx| {
                let mut pos = Coord3D::default();
                let (mut old, mut new) = (-7, -7);
                let wanted = flag.then_some(&mut pos);
                let got = pp.calc_best_parking_assignment(
                    sim,
                    ctx,
                    id,
                    wanted,
                    Some(&mut old),
                    Some(&mut new),
                );
                format!("{got},{old},{new},{}", c3(&pos))
            }),
            11 => ask(&mut sim, field_id, |pp, _, _| {
                format!(
                    "{}|{}",
                    points(pp.get_taxi_locations(id)),
                    points(pp.get_creation_locations(id))
                )
            }),
            12 => ask(&mut sim, field_id, |pp, sim, ctx| {
                pp.kill_all_parked_units(sim, ctx);
                String::new()
            }),
            13 => ask(&mut sim, field_id, |pp, sim, ctx| {
                let team = if flag { TEAMS[2] } else { TEAMS[1] };
                pp.defect_all_parked_units(sim, ctx, team, 30);
                String::new()
            }),
            14 => ask(&mut sim, field_id, |pp, sim, ctx| {
                pp.release_space(sim, ctx, id);
                String::new()
            }),
            15 | 16 => {
                if let Some(jet) = jet {
                    let mut p = *sim.object(jet).expect("jet").thing.get_position();
                    p.z = if flag { 60.0 } else { 0.0 };
                    sim.set_object_position(jet, &p);
                    if flag {
                        sim.set_status(jet, ObjectStatusType::AirborneTarget);
                    } else {
                        sim.clear_status(jet, ObjectStatusType::AirborneTarget);
                    }
                }
                String::new()
            }
            17 | 18 => {
                let order: u32 = f[3].parse().expect("order");
                let goal = coord(&f[4..]);
                let cmd = [
                    AiCommandType::GuardPosition,
                    AiCommandType::AttackPosition,
                    AiCommandType::AttackMoveToPosition,
                    AiCommandType::Idle,
                    AiCommandType::MoveToPosition,
                    AiCommandType::ForceAttackObject,
                ][order as usize];
                if order != 5 || jet.is_some() {
                    let mut parms = AiCommandParms::new(cmd, CommandSourceType::FromScript);
                    parms.pos = goal;
                    if order == 5 {
                        parms.obj = Some(id);
                    }
                    if order == 1 || order == 2 || order == 5 {
                        parms.int_value = NO_MAX_SHOTS_LIMIT;
                    }
                    let ctx = sim.ai_context(field).expect("carrier AI");
                    ai_update::execute(&mut sim, ctx, &AiCall::Command(parms));
                }
                String::new()
            }
            99 => {
                sim.clear_status(field, ObjectStatusType::UnderConstruction);
                String::new()
            }
            _ => String::new(),
        };
        if f.last() == Some(&"die") {
            kill_object(&mut sim, field, DamageType::Unresistable, DeathType::Normal);
            *seen.entry("die".to_owned()).or_default() += 1;
        }
        assert_eq!(result, get_str(row, "r").expect("result"), "{place}: result");

        let wanted: Vec<&str> = get_str(row, "j").expect("jets").split("~~").collect();
        // New aircraft are the ones the deck made.
        for record in &wanted {
            let id = ObjectId(record.split_once('=').expect("jet id").0.parse().expect("id"));
            if !jets.contains(&id) {
                jets.push(id);
            }
        }
        last.resize(jets.len(), String::new());
        assert_eq!(wanted.len(), jets.len(), "{place}: jets");
        for (n, record) in wanted.iter().enumerate() {
            let place = format!("{place} jet {n}");
            let (_, record) = record.split_once('=').expect("jet");
            if record == "gone" {
                assert!(sim.find_object(jets[n]).is_none(), "{place}: still there");
                continue;
            }
            let (record, extra) = record.split_once('@').expect("extra");
            let observed = observe(&mut sim, jets[n], true).expect("jet");
            check(record, &observed, &mut last[n], &place);
            let slot = sim.find_object(jets[n]).expect("jet");
            let (producer, team, position) = {
                let o = sim.object(slot).expect("jet");
                (o.producer_id.0, o.team_id, *o.thing.get_position())
            };
            let found = format!("{producer},{},{}", sim.player_index(team), c3(&position));
            assert_eq!(found, extra, "{place}: producer, player, position");
        }
        let observed = observe(&mut sim, field_id, false).expect("carrier");
        let place = format!("{place} carrier");
        check(
            get_str(row, "c").expect("carrier"),
            &observed,
            &mut last_field,
            &place,
        );
        assert_eq!(
            format!("{:08x}", sim.world.rng.get_game_logic_random_seed_crc()),
            get_str(row, "seed").expect("seed"),
            "{place}: seed"
        );
    }
}

#[test]
fn carrier_parking_and_runways_match_the_reference() {
    let cells = get_u32(VECTORS, "cells").expect("cells") as Int;
    let lines: Vec<&str> = VECTORS
        .lines()
        .map(|l| l.strip_prefix(',').unwrap_or(l))
        .filter(|l| l.starts_with("{\"s\":"))
        .collect();
    let mut seen = BTreeMap::new();
    let mut scenes = 0;
    for (i, line) in lines.iter().enumerate() {
        if get_str(line, "kind").is_none() {
            continue;
        }
        let rows: Vec<&str> = lines[i + 1..]
            .iter()
            .take_while(|l| get_str(l, "kind").is_none())
            .copied()
            .collect();
        run(VECTORS, line, &rows, cells, &mut seen);
        scenes += 1;
    }
    assert_eq!(scenes, get_u32(VECTORS, "vector_count").expect("count"));
    for op in ["0", "2", "5", "9", "10", "12", "13", "17", "99", "die"] {
        assert!(seen.contains_key(op), "no op {op}: {seen:?}");
    }
}
