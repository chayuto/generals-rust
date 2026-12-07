//! `PKT-337` `JetAIUpdate` with `ParkingPlaceBehavior` against a trace of the
//! unmodified reference: `tests/cpp_harness/gen_s17_jet_ai.cpp`. Per frame and
//! jet: state, idleness, transform bits, health, ammunition, model conditions,
//! status, AI save digest and CRC, and on every state change the save bytes; the
//! airfield's parking save and CRC and the RNG seed.
//!
//! `S17_JetAttack.json` (the harness's `attack` mode) adds buildings and guns of
//! the other side, with the same observation of every gun.
//!
//! `S17_JetFlight.json` (the `fly` mode) gives the fliers a height to hold, so the
//! jets take off, climb, fly, come back and land.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, TeamId, FALSE, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::combat::damage::DamageInfo;
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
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
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::terrain::TerrainLogic;

const VECTORS: &str = include_str!("../../../../docs/golden_vectors/S17_JetAI.json");
const ATTACK_VECTORS: &str = include_str!("../../../../docs/golden_vectors/S17_JetAttack.json");
const FLIGHT_VECTORS: &str = include_str!("../../../../docs/golden_vectors/S17_JetFlight.json");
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

fn parking(sim: &mut SimContext, field: ObjectId) -> String {
    let slot = sim.find_object(field).expect("airfield");
    let ps = sim
        .object(slot)
        .and_then(|o| o.parking_slot)
        .expect("parking");
    let save = sim
        .dispatch_module(ps, |m, sim, _| {
            let mut save = XferSave::new();
            m.xfer(&mut save, &*sim).expect("save");
            hex(save.as_bytes())
        })
        .expect("dispatch");
    // `ParkingPlaceBehavior::crc` adds nothing.
    format!("{:016x},00000000", fnv(&save))
}

#[derive(Default)]
struct Seen {
    states: BTreeMap<String, usize>,
    ops: BTreeMap<String, usize>,
    dead_units: usize,
    /// Frames in which the health of a jet rose.
    healed: usize,
}

fn template(sim: &SimContext, name: &str) -> zh_logic::arena::ThingTemplateId {
    sim.rules
        .thing_factory
        .find_template_id(name)
        .expect("template")
}

fn health_of(record: &str) -> Option<Real> {
    record.split(',').nth(3).map(real)
}

/// One wanted record against the observed one; `last` carries it over `~`.
fn check_unit(wanted: &str, record: &str, save: &str, last: &mut String, place: &str) {
    let (head, want_save) = wanted
        .split_once('|')
        .map_or((wanted, None), |(a, b)| (a, Some(b)));
    if head != "~" {
        *last = head.to_owned();
    }
    let w: Vec<&str> = last.split(',').collect();
    let g: Vec<&str> = record.split(',').collect();
    for (i, name) in FIELDS.iter().enumerate().take(7) {
        assert_eq!(
            g.get(i),
            w.get(i),
            "{place} {name}\n got {record}\nwant {last}\nsave {save}"
        );
    }
    if let Some(want_save) = want_save {
        let first = save
            .bytes()
            .zip(want_save.bytes())
            .position(|(a, b)| a != b);
        assert_eq!(
            save, want_save,
            "{place} state {} save, first difference at {first:?}",
            w[0]
        );
    }
    assert_eq!(record, last, "{place}\nsave {save}");
}

/// The buildings and guns of the other side, and whether each has an AI.
fn place_targets(sim: &mut SimContext, row: &str) -> Vec<(ObjectId, bool)> {
    get_str(row, "targets")
        .expect("targets")
        .split(';')
        .map(|target| {
            let f: Vec<&str> = target.split(',').collect();
            let tmpl = template(sim, f[0]);
            let slot = sim.spawn_object(tmpl, TEAMS[2], Coord3D::default(), 0.0);
            sim.set_object_position(slot, &coord(&f[1..4]));
            let object = sim.object(slot).expect("target");
            (object.id, object.ai_slot.is_some())
        })
        .collect()
}

/// The world of a scene with its airfield placed.
fn scene_world(
    vectors: &str,
    scene: &str,
    cells: Int,
) -> (SimContext, zh_logic::arena::ObjectSlot, ObjectId) {
    let index = get_u32(scene, "s").expect("scene");
    let mut sim = world(vectors, cells);
    sim.world.frame = get_u32(scene, "frame").expect("frame");
    sim.world
        .rng
        .init_random_with_seed(get_u32(scene, "seed").expect("seed"));
    sim.world.next_object_id = 1000 + 100 * index as Int;
    sim.new_pathfind_map(&extent(cells), 0.0);
    let field_name = get_str(scene, "field").expect("field");
    for bone in get_str(scene, "bones").expect("bones").split(';') {
        let (name, values) = bone.split_once('=').expect("bone");
        let v: Vec<Real> = values.split(',').map(real).collect();
        let mut m = Matrix3D::identity();
        for r in 0..3 {
            for c in 0..4 {
                m.rows[r][c] = v[r * 4 + c];
            }
        }
        sim.world
            .pristine_bones
            .insert((field_name.to_owned(), name.to_owned()), vec![m]);
    }
    let at: Vec<&str> = get_str(scene, "at").expect("at").split(',').collect();
    let angle = real(get_str(scene, "angle").expect("angle"));
    let field_template = template(&sim, field_name);
    let field = sim.spawn_object(field_template, TEAMS[1], Coord3D::default(), 0.0);
    sim.set_object_orientation(field, angle);
    sim.set_object_position(field, &coord(&at));
    let field_id = sim.object(field).expect("field").id;
    (sim, field, field_id)
}

fn run(vectors: &str, scene: &str, rows: &[&str], cells: Int, seen: &mut Seen) {
    let index = get_u32(scene, "s").expect("scene");
    let (mut sim, field, field_id) = scene_world(vectors, scene, cells);
    let kind = get_str(scene, "kind").expect("kind");

    let (targets, frames) = match rows.first() {
        Some(row) if get_str(row, "targets").is_some() => {
            (place_targets(&mut sim, row), &rows[1..])
        }
        _ => (Vec::new(), rows),
    };

    let mut jets: Vec<ObjectId> = Vec::new();
    let mut last: Vec<String> = Vec::new();
    let mut last_units = vec![String::new(); targets.len()];
    let mut last_field = String::new();
    for row in frames {
        let frame = get_u32(row, "f").expect("frame");
        let ops = get_str(row, "ops").expect("ops");
        let place = format!("scene {index} frame {frame} [{ops}]");
        for op in ops.split(';').filter(|o| !o.is_empty()) {
            let f: Vec<&str> = op.split(',').collect();
            let n: usize = f[1].parse().expect("number");
            *seen.ops.entry(f[0].to_owned()).or_default() += 1;
            if f[0] == "gun" {
                let k: usize = f[2].parse().expect("jet");
                let gun = sim.find_object(targets[n].0).expect("gun");
                let jet = sim.find_object(jets[k]).expect("target jet");
                sim.ai_attack_object(gun, jet, NO_MAX_SHOTS_LIMIT, CommandSourceType::FromScript);
                continue;
            }
            if f[0] == "exit" {
                let tmpl = template(&sim, kind);
                let es = sim
                    .object(field)
                    .and_then(|o| o.exit_slot)
                    .expect("an exit");
                let door = sim
                    .dispatch_module(es, |m, sim, ctx| {
                        let exit = m.as_exit_mut().expect("exit");
                        exit.reserve_door_for_exit(sim, ctx, tmpl, None)
                    })
                    .expect("dispatch");
                assert_eq!(door.as_i32(), n as Int, "{place}: door");
                let jet = sim.spawn_object(tmpl, TEAMS[1], Coord3D::default(), 0.0);
                sim.world.objects.get_mut(jet).expect("jet").producer_id = field_id;
                jets.push(sim.object(jet).expect("jet").id);
                sim.exit_object_via_door(field, jet, door);
                continue;
            }
            let jet = sim.find_object(jets[n]).expect("ordered jet");
            match f[0] {
                "move" => {
                    sim.ai_move_to_position(jet, &coord(&f[2..5]), CommandSourceType::FromScript)
                }
                "idle" => sim.ai_idle(jet, CommandSourceType::FromScript),
                "enter" => sim.ai_enter(jet, field, CommandSourceType::FromScript),
                "repair" => {
                    let mut damage = DamageInfo::default();
                    damage.input.damage_type = DamageType::Unresistable;
                    damage.input.death_type = DeathType::Normal;
                    damage.input.amount = 40.0;
                    sim.attempt_damage(jet, &mut damage);
                    let ms = sim.object(jet).and_then(|o| o.ai_slot).expect("an AI");
                    let ctx = sim.world.modules.meta(ms).context(ms);
                    let mut parms = AiCommandParms::new(
                        AiCommandType::GetRepaired,
                        CommandSourceType::FromScript,
                    );
                    parms.obj = Some(field_id);
                    ai_update::execute(&mut sim, ctx, &AiCall::Command(parms));
                }
                "attack" => {
                    let victim: usize = f[2].parse().expect("target");
                    let victim = sim.find_object(targets[victim].0).expect("victim");
                    sim.ai_attack_object(
                        jet,
                        victim,
                        NO_MAX_SHOTS_LIMIT,
                        CommandSourceType::FromScript,
                    );
                }
                "amove" => {
                    let ms = sim.object(jet).and_then(|o| o.ai_slot).expect("an AI");
                    let ctx = sim.world.modules.meta(ms).context(ms);
                    let mut parms = AiCommandParms::new(
                        AiCommandType::AttackMoveToPosition,
                        CommandSourceType::FromScript,
                    );
                    parms.pos = coord(&f[2..5]);
                    parms.int_value = NO_MAX_SHOTS_LIMIT;
                    ai_update::execute(&mut sim, ctx, &AiCall::Command(parms));
                }
                // The third field is the ammunition left: none, or a quarter.
                "drain" => {
                    let now = sim.world.frame;
                    let percent = if f[2] == "0" { 0.0 } else { 0.25 };
                    sim.world
                        .objects
                        .get_mut(jet)
                        .and_then(|o| {
                            o.weapon_set
                                .get_weapon_in_weapon_slot_mut(WeaponSlotType::Primary)
                        })
                        .expect("weapon")
                        .set_clip_percent_full(percent, TRUE, now);
                }
                other => panic!("unknown operation {other}"),
            }
        }
        run_frame(&mut sim, &mut NoFrameSeams);

        let want = get_str(row, "j").expect("jets");
        let want: Vec<&str> = want.split("~~").filter(|j| !j.is_empty()).collect();
        // A row of two unchanged jets reads `~~~~`: split by count instead.
        let want = split_jets(get_str(row, "j").expect("jets"), jets.len(), want);
        assert_eq!(want.len(), jets.len(), "{place}: jets");
        last.resize(jets.len(), String::new());
        for (n, wanted) in want.iter().enumerate() {
            let (record, save) = match observe(&mut sim, jets[n], true) {
                Some(found) => found,
                None => ("gone".to_owned(), String::new()),
            };
            let before = health_of(&last[n]);
            check_unit(
                wanted,
                &record,
                &save,
                &mut last[n],
                &format!("{place}: jet {n}"),
            );
            if let (Some(before), Some(after)) = (before, health_of(&last[n])) {
                seen.healed += usize::from(after > before);
            }
            let state = last[n].split(',').next().expect("state").to_owned();
            *seen.states.entry(state).or_default() += 1;
        }

        if !targets.is_empty() {
            let units: Vec<&str> = get_str(row, "u").expect("units").split('^').collect();
            assert_eq!(units.len(), targets.len(), "{place}: units");
            for (n, wanted) in units.iter().enumerate() {
                let (id, has_ai) = targets[n];
                let place = format!("{place}: unit {n}");
                match sim.find_object(id) {
                    None => {
                        assert_eq!(*wanted, "gone", "{place}");
                        seen.dead_units += 1;
                    }
                    Some(_) if has_ai => {
                        let (record, save) = observe(&mut sim, id, false).expect("unit");
                        check_unit(wanted, &record, &save, &mut last_units[n], &place);
                    }
                    Some(slot) => {
                        if *wanted != "~" {
                            last_units[n] = (*wanted).to_owned();
                        }
                        assert_eq!(bits(sim.object_health(slot)), last_units[n], "{place}");
                        if last_units[n] == "00000000" {
                            seen.dead_units += 1;
                        }
                    }
                }
            }
        }

        let got = parking(&mut sim, field_id);
        let want = get_str(row, "p").expect("parking");
        if want != "~" {
            last_field = want.to_owned();
        }
        assert_eq!(got, last_field, "{place}: parking");
        assert_eq!(
            format!("{:08x}", sim.world.rng.get_game_logic_random_seed_crc()),
            get_str(row, "seed").expect("seed"),
            "{place}: random seed"
        );
    }
}

/// The jets of a row, joined by `~~`, where an unchanged one is `~`.
fn split_jets<'a>(text: &'a str, count: usize, simple: Vec<&'a str>) -> Vec<&'a str> {
    if !text.starts_with('~') && !text.contains("~~~") {
        return simple;
    }
    let mut rest = text;
    let mut out = Vec::new();
    for n in 0..count {
        if n > 0 {
            rest = rest.strip_prefix("~~").unwrap_or(rest);
        }
        // A record is `~`, `~|save` or fields without a tilde.
        let end = if let Some(after) = rest.strip_prefix('~') {
            if after.starts_with('|') {
                after.find('~').map_or(rest.len(), |i| i + 1)
            } else {
                1
            }
        } else {
            rest.find('~').unwrap_or(rest.len())
        };
        out.push(&rest[..end]);
        rest = &rest[end..];
    }
    out
}

/// Runs every scene of a vector file; `extra` counts the rows of a scene other
/// than its frames.
fn run_all(vectors: &str, scenes: usize, extra: usize) -> Seen {
    let rows: Vec<&str> = vectors
        .lines()
        .filter(|l| l.starts_with("{\"s\":"))
        .collect();
    let cells = get_u32(vectors, "cells").expect("cells") as Int;
    let frames = get_u32(vectors, "frames").expect("frames") as usize;
    let starts: Vec<usize> = (0..rows.len())
        .filter(|&i| get_str(rows[i], "bones").is_some())
        .collect();
    assert_eq!(starts.len(), scenes);
    let mut seen = Seen::default();
    for (n, &start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(rows.len());
        assert_eq!(end - start, frames + 1 + extra, "scene {n} is cut short");
        run(
            vectors,
            rows[start],
            &rows[start + 1..end],
            cells,
            &mut seen,
        );
    }
    seen
}

fn assert_states(seen: &Seen, states: &[u32]) {
    for state in states {
        assert!(
            seen.states.get(&state.to_string()).copied().unwrap_or(0) > 0,
            "state {state}: {:?}",
            seen.states
        );
    }
}

#[test]
fn jets_leave_fly_and_land_as_the_reference_does() {
    let seen = run_all(VECTORS, 16, 0);
    // Idle, every state from the hangar to the reload and the return, and a move.
    assert_states(
        &seen,
        &[
            0, 1, 1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008, 1009, 1010, 1011,
        ],
    );
}

#[test]
fn jets_climb_fly_and_land_as_the_reference_does() {
    let seen = run_all(FLIGHT_VECTORS, 12, 0);
    assert_states(
        &seen,
        &[
            0, 1, 1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008, 1009, 1010, 1011,
        ],
    );
    assert!(seen.ops.contains_key("repair"), "{:?}", seen.ops);
    assert!(seen.healed > 20, "only {} frames of healing", seen.healed);
    // The trace is of no use unless the jets leave the ground: count the records
    // whose height reaches the lower of the two preferred heights, less a unit.
    let high = FLIGHT_VECTORS
        .split('"')
        .flat_map(|field| field.split("~~"))
        .filter_map(|jet| jet.split(',').nth(2))
        .filter_map(|matrix| matrix.split('.').nth(11))
        .filter(|z| u32::from_str_radix(z, 16).is_ok_and(|z| Real::from_bits(z) > 49.0))
        .count();
    assert!(high > 500, "only {high} records at height");
}

#[test]
fn jets_attack_and_are_shot_at_as_the_reference_does() {
    let seen = run_all(ATTACK_VECTORS, 12, 1);
    for op in ["exit", "attack", "amove", "idle", "drain", "gun"] {
        assert!(seen.ops.contains_key(op), "no {op}: {:?}", seen.ops);
    }
    assert!(seen.dead_units > 0, "no target died");
    println!(
        "states {:?}\nops {:?}\ndead unit frames {}",
        seen.states, seen.ops, seen.dead_units
    );
}

/// A jet whose airfield is destroyed while it is out of ammunition returns to
/// the place it came from (`RETURN_TO_DEAD_AIRFIELD`) and circles there
/// (`CIRCLING_DEAD_AIRFIELD`), searching for another airfield every second.
/// `ParkingPlaceBehavior::exitObjectViaDoor` orders the new jet while it executes; the
/// jet's `aiDoCommand` asks the airfield (`getProducerLocation` asks
/// `hasReservedSpace`). The airfield lends itself back, so the call is not refused
/// and the jet finds its reserved space and taxis, as in the reference.
#[test]
fn a_jet_leaving_its_airfield_reaches_the_parking_place() {
    let rows: Vec<&str> = VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"s\":"))
        .collect();
    let cells = get_u32(VECTORS, "cells").expect("cells") as Int;
    let scene = rows
        .iter()
        .copied()
        .find(|l| get_str(l, "bones").is_some())
        .expect("a scene");
    let (mut sim, field, field_id) = scene_world(VECTORS, scene, cells);
    let tmpl = template(&sim, get_str(scene, "kind").expect("kind"));
    let es = sim.object(field).and_then(|o| o.exit_slot).expect("an exit");
    let door = sim
        .dispatch_module(es, |m, sim, ctx| {
            m.as_exit_mut()
                .expect("exit")
                .reserve_door_for_exit(sim, ctx, tmpl, None)
        })
        .expect("dispatch");
    let jet = sim.spawn_object(tmpl, TEAMS[1], Coord3D::default(), 0.0);
    sim.world.objects.get_mut(jet).expect("jet").producer_id = field_id;
    sim.exit_object_via_door(field, jet, door);
    let refused: Vec<_> = sim.world.refused_dispatches.keys().cloned().collect();
    assert!(refused.is_empty(), "refused re-entrant dispatches: {refused:?}");
    let jet_id = sim.object(jet).expect("jet").id;
    let reserved = sim
        .dispatch_module(sim.object(field).and_then(|o| o.parking_slot).expect("pp"), |m, _, _| {
            m.as_parking_place_mut().map(|pp| pp.has_reserved_space(jet_id))
        })
        .expect("dispatch");
    assert_eq!(reserved, Some(zh_common::types::TRUE));
}

#[test]
fn a_jet_returns_to_its_dead_airfield_and_circles() {
    use zh_logic::modules::update::jet_ai_update::{is_ported_state, state_id};
    assert!(is_ported_state(state_id::RETURN_TO_DEAD_AIRFIELD, true));
    assert!(is_ported_state(state_id::CIRCLING_DEAD_AIRFIELD, true));
    assert!(is_ported_state(state_id::RETURN_TO_DEAD_AIRFIELD, false));
    assert!(is_ported_state(state_id::CIRCLING_DEAD_AIRFIELD, false));

    let rows: Vec<&str> = VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"s\":"))
        .collect();
    let cells = get_u32(VECTORS, "cells").expect("cells") as Int;
    let scene = rows
        .iter()
        .copied()
        .find(|l| get_str(l, "bones").is_some())
        .expect("a scene");
    let (mut sim, field, field_id) = scene_world(VECTORS, scene, cells);
    let kind = get_str(scene, "kind").expect("kind");
    let tmpl = template(&sim, kind);
    let mut jet_id = None;
    let mut states: Vec<u32> = Vec::new();
    let mut origin = Coord3D::default();
    let mut start = Coord3D::default();
    for frame in 0..900 {
        if frame == 2 {
            let es = sim.object(field).and_then(|o| o.exit_slot).expect("an exit");
            let door = sim
                .dispatch_module(es, |m, sim, ctx| {
                    m.as_exit_mut()
                        .expect("exit")
                        .reserve_door_for_exit(sim, ctx, tmpl, None)
                })
                .expect("dispatch");
            let jet = sim.spawn_object(tmpl, TEAMS[1], Coord3D::default(), 0.0);
            sim.world.objects.get_mut(jet).expect("jet").producer_id = field_id;
            jet_id = Some(sim.object(jet).expect("jet").id);
            sim.exit_object_via_door(field, jet, door);
        }
        if frame == 90 {
            let jet = sim.find_object(jet_id.expect("jet")).expect("jet");
            sim.ai_move_to_position(
                jet,
                &Coord3D::new(
                    real("438963d7"),
                    real("428b6dc6"),
                    0.0,
                ),
                CommandSourceType::FromScript,
            );
        }
        // Airborne: the airfield dies and the jet is out of ammunition.
        if frame == 400 {
            let jet = sim.find_object(jet_id.expect("jet")).expect("jet");
            origin = *sim.object(field).expect("field").thing.get_position();
            let now = sim.world.frame;
            sim.world
                .objects
                .get_mut(jet)
                .and_then(|o| {
                    o.weapon_set
                        .get_weapon_in_weapon_slot_mut(WeaponSlotType::Primary)
                })
                .expect("weapon")
                .set_clip_percent_full(0.0, TRUE, now);
            let mut damage = DamageInfo::default();
            damage.input.damage_type = DamageType::Unresistable;
            damage.input.death_type = DeathType::Normal;
            damage.input.amount = 1.0e9;
            sim.attempt_damage(field, &mut damage);
        }
        run_frame(&mut sim, &mut NoFrameSeams);
        if let Some(id) = jet_id {
            let Some(slot) = sim.find_object(id) else {
                continue;
            };
            let ms = sim.object(slot).and_then(|o| o.ai_slot).expect("an AI");
            let state = sim
                .dispatch_module(ms, |m, _, _| {
                    m.as_any_mut()
                        .and_then(|a| a.downcast_mut::<AiUpdate>())
                        .map(|ai| ai.machine.current_state_id())
                })
                .expect("dispatch")
                .expect("state");
            if states.last() != Some(&(state as u32)) && frame >= 400 {
                states.push(state as u32);
            }
            if frame == 400 {
                start = *sim.object(slot).expect("jet").thing.get_position();
            }
        }
    }
    let at = sim.find_object(jet_id.expect("jet")).expect("the jet lives");
    let pos = *sim.object(at).expect("jet").thing.get_position();
    let ms = sim.object(at).and_then(|o| o.ai_slot).expect("an AI");
    let home = sim
        .dispatch_module(ms, |m, _, _| {
            m.as_any_mut()
                .and_then(|a| a.downcast_mut::<AiUpdate>())
                .and_then(|ai| match &ai.derived {
                    DerivedAi::Jet(jet) => Some(jet.producer_location),
                    _ => None,
                })
        })
        .expect("dispatch")
        .expect("a jet");
    // The producer location is where the airfield stood.
    assert_eq!((home.x, home.y), (origin.x, origin.y));
    let dist2 = |a: &Coord3D| (a.x - origin.x) * (a.x - origin.x) + (a.y - origin.y) * (a.y - origin.y);
    assert!(dist2(&pos) < dist2(&start) / 2.0, "{start:?} -> {pos:?}");
    let back = states.iter().position(|&s| s == 1012).expect("returns");
    assert_eq!(states.get(back + 1), Some(&1013), "{states:?}");
    assert_eq!(states.last(), Some(&1013), "{states:?}");
}
