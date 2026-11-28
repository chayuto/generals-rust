//! `PKT-337` `JetAIUpdate` with `ParkingPlaceBehavior` against a trace of the
//! unmodified reference: `tests/cpp_harness/gen_s17_jet_ai.cpp`. Per frame and
//! jet: state, idleness, transform bits, health, ammunition, model conditions,
//! status, AI save digest and CRC, and on every state change the save bytes; the
//! airfield's parking save and CRC and the RNG seed.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use zh_common::golden_json::{get_str, get_u32};
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, TeamId, FALSE, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::gamelogic::global_data::BodyDamageType;
use zh_logic::modules::module::CommandSourceType;
use zh_logic::modules::update::ai_update::{AiUpdate, DerivedAi};
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::object::weapon::WeaponTemplate;
use zh_logic::object::weapon_set::WeaponSlotType;
use zh_logic::pathfinder::pathfind_constants::PathfindLayerEnum;
use zh_logic::rules::model_state::MODELCONDITION_COUNT;
use zh_logic::rules::object_status_types::OBJECT_STATUS_COUNT;
use zh_logic::sim::{SimApi, SimContext, SimView};
use zh_logic::terrain::TerrainLogic;

const VECTORS: &str = include_str!("../../../docs/golden_vectors/S17_JetAI.json");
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

fn text(key: &str) -> String {
    get_str(VECTORS, key).expect("text").replace("\\n", "\n")
}

fn world(cells: Int) -> SimContext {
    let mut sim = SimContext::new();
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

/// The record of a jet and its save bytes.
fn observe(sim: &mut SimContext, id: ObjectId) -> Option<(String, String)> {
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
    let ms = record.ai_slot.expect("a jet has an AI");
    let (state, idle, save, crc) = sim
        .dispatch_module(ms, |m, sim, ctx| {
            let module = m
                .as_any_mut()
                .and_then(|a| a.downcast_mut::<AiUpdate>())
                .expect("AI module");
            assert!(matches!(module.derived, DerivedAi::Jet(_)));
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
}

fn template(sim: &SimContext, name: &str) -> zh_logic::arena::ThingTemplateId {
    sim.rules
        .thing_factory
        .find_template_id(name)
        .expect("template")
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
    let kind = get_str(scene, "kind").expect("kind");

    let mut jets: Vec<ObjectId> = Vec::new();
    let mut last: Vec<String> = Vec::new();
    let mut last_field = String::new();
    for row in frames {
        let frame = get_u32(row, "f").expect("frame");
        let ops = get_str(row, "ops").expect("ops");
        let place = format!("scene {index} frame {frame} [{ops}]");
        for op in ops.split(';').filter(|o| !o.is_empty()) {
            let f: Vec<&str> = op.split(',').collect();
            let n: usize = f[1].parse().expect("number");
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
            let (record, save) = match observe(&mut sim, jets[n]) {
                Some(found) => found,
                None => ("gone".to_owned(), String::new()),
            };
            let (head, want_save) = wanted
                .split_once('|')
                .map_or((*wanted, None), |(a, b)| (a, Some(b)));
            if head != "~" {
                last[n] = head.to_owned();
            }
            let w: Vec<&str> = last[n].split(',').collect();
            let g: Vec<&str> = record.split(',').collect();
            for (i, name) in FIELDS.iter().enumerate().take(7) {
                assert_eq!(
                    g.get(i),
                    w.get(i),
                    "{place}: jet {n} {name}\n got {record}\nwant {}\nsave {save}",
                    last[n]
                );
            }
            if let Some(want_save) = want_save {
                let first = save
                    .bytes()
                    .zip(want_save.bytes())
                    .position(|(a, b)| a != b);
                assert_eq!(
                    save, want_save,
                    "{place}: jet {n} state {} save, first difference at {first:?}",
                    w[0]
                );
            }
            assert_eq!(record, last[n], "{place}: jet {n}\nsave {save}");
            *seen.states.entry(w[0].to_owned()).or_default() += 1;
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

#[test]
fn jets_leave_fly_and_land_as_the_reference_does() {
    let rows: Vec<&str> = VECTORS
        .lines()
        .filter(|l| l.starts_with("{\"s\":"))
        .collect();
    let cells = get_u32(VECTORS, "cells").expect("cells") as Int;
    let frames = get_u32(VECTORS, "frames").expect("frames") as usize;
    let starts: Vec<usize> = (0..rows.len())
        .filter(|&i| get_str(rows[i], "bones").is_some())
        .collect();
    assert_eq!(starts.len(), 16);
    let mut seen = Seen::default();
    for (n, &start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(rows.len());
        assert_eq!(end - start, frames + 1, "scene {n} is cut short");
        run(rows[start], &rows[start + 1..end], cells, &mut seen);
    }
    // Idle, every state from the hangar to the reload and the return, and a move.
    for state in [
        0, 1, 1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008, 1009, 1010, 1011,
    ] {
        assert!(
            seen.states.get(&state.to_string()).copied().unwrap_or(0) > 0,
            "state {state}: {:?}",
            seen.states
        );
    }
}
