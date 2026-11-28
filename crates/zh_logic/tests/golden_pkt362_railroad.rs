//! `RailroadBehavior` (`PKT-362`) against the reference: trains on made-up tracks
//! driven through `update`, comparing every car's transform each frame, and at
//! intervals each module's save bytes and CRC. Recorded by
//! `tests/cpp_harness/gen_pkt362_railroad.cpp`.

use std::fmt::Write as _;
use std::sync::Arc;

use zh_common::golden_json::get_str;
use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{Bool, ObjectId, Real, TeamId, FALSE, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::modules::update::railroad_guide_ai_update::{
    RailroadBehavior, RailroadBehaviorModuleData, TrackPoint, TrainTrack,
};
use zh_logic::modules::update::railroad_train;
use zh_logic::object::thing::ThingTerrainAccess;
use zh_logic::pathfinder::pathfind_constants::PathfindLayerEnum;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{RulesRegistry, SimApi, SimContext, SimView, SimWorld};

const VECTORS: &str = include_str!("../../../docs/golden_vectors/PKT362_Railroad.json");

struct Slope;

impl ThingTerrainAccess for Slope {
    fn get_ground_height(&self, x: Real, y: Real, normal: Option<&mut Coord3D>) -> Real {
        if let Some(n) = normal {
            *n = Coord3D::new(0.0, 0.0, 1.0);
        }
        x * 0.01 + y * 0.02
    }
    fn align_on_terrain(
        &self,
        _angle: Real,
        _pos: &Coord3D,
        _stick: Bool,
        _mtx: &mut zh_common::math::Matrix3D,
    ) -> PathfindLayerEnum {
        unreachable!("no car sticks to the slope");
    }
    fn is_cliff_cell(&self, _x: Real, _y: Real) -> Bool {
        FALSE
    }
    fn is_underwater(
        &self,
        _x: Real,
        _y: Real,
        _water_z: Option<&mut Real>,
        _ground_z: Option<&mut Real>,
    ) -> Bool {
        FALSE
    }
}

fn templates() -> String {
    let object = |name: String, radius: &str, extra: &str| {
        format!(
            "Object {name}\n  KindOf = PRELOAD VEHICLE\n  Geometry = BOX\n  GeometryMajorRadius = {radius}\n  GeometryMinorRadius = 5\n  GeometryHeight = 8\n  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n  Behavior = RailroadBehavior ModuleTag_Rail\n{extra}  End\nEnd\n"
        )
    };
    let locos = [
        "    WaitAtStationTime = 100\n",
        "    SpeedMax = 11\n    Acceleration = 1.07\n    Braking = 0.5\n    Friction = 0.9\n    WaitAtStationTime = 500\n",
        "    SpeedMax = 2\n    Braking = 0.8\n    WaitAtStationTime = 0\n",
    ];
    let mut text = String::new();
    for (i, loco) in locos.iter().enumerate() {
        let radius = if i == 1 { "17.5" } else { "12" };
        text += &object(
            format!("P362_Loco{i}"),
            radius,
            &format!("    IsLocomotive = Yes\n{loco}"),
        );
    }
    for i in 0..2 {
        let radius = if i == 1 { "23.5" } else { "8" };
        text += &object(format!("P362_Car{i}"), radius, "");
    }
    text
}

fn float(token: &str) -> Real {
    Real::from_bits(u32::from_str_radix(token, 16).expect("float"))
}

struct Car {
    slot: ObjectSlot,
    module: ModuleSlot,
    data: RailroadBehaviorModuleData,
}

fn data_of(sim: &mut SimContext, module: ModuleSlot) -> RailroadBehaviorModuleData {
    let (payload, _, generation) = sim.world.modules.take_payload(module).expect("payload");
    let data = payload
        .as_any()
        .and_then(|a| a.downcast_ref::<RailroadBehavior>())
        .expect("railroad")
        .data
        .clone();
    sim.world
        .modules
        .restore_payload(module, generation, payload);
    data
}

fn save_and_crc(sim: &mut SimContext, module: ModuleSlot) -> String {
    let (mut payload, _, generation) = sim.world.modules.take_payload(module).expect("payload");
    let mut save = XferSave::new();
    payload.xfer(&mut save, &*sim).expect("save");
    let mut crc = XferCrc::new();
    payload.crc(&mut crc);
    sim.world
        .modules
        .restore_payload(module, generation, payload);
    let mut text = String::new();
    for byte in save.as_bytes() {
        let _ = write!(text, "{byte:02x}");
    }
    let _ = write!(text, ":{}", crc.get_crc());
    text
}

#[test]
fn trains_run_as_in_the_reference() {
    let mut rules = RulesRegistry::new();
    let text = templates();
    let mut ini = IniReader::new("object.ini", text.as_bytes(), IniLoadType::Overwrite);
    rules
        .load_thing_templates_from_ini(&mut ini)
        .expect("templates");
    let mut sim = SimContext::new();
    sim.rules = rules;
    sim.terrain = Box::new(Slope);

    let lines: Vec<&str> = VECTORS.split("\n{\"v\":").skip(1).collect();
    assert_eq!(lines.len(), 120);
    let mut compared = 0;
    for (v, line) in lines.iter().enumerate() {
        sim.world = SimWorld::new();
        sim.world.frame = 10;
        let setup: Vec<&str> = get_str(line, "setup").expect("setup").split(' ').collect();
        let looping = if setup[0] == "1" { TRUE } else { FALSE };
        let npoints: usize = setup[1].parse().unwrap();
        let mut track = TrainTrack {
            is_looping: looping,
            ..TrainTrack::default()
        };
        for p in setup[2..2 + npoints * 6].chunks(6) {
            let flags: u32 = p[5].parse().unwrap();
            let has = |bit| Bool::from(flags & bit != 0);
            track.length = float(p[3]);
            track.points.push(TrackPoint {
                position: Coord3D::new(float(p[0]), float(p[1]), float(p[2])),
                distance_from_prev: 0.0,
                distance_from_first: float(p[3]),
                handle: p[4].parse().unwrap(),
                is_first_point: FALSE,
                is_last_point: FALSE,
                is_tunnel_or_bridge: has(1),
                is_station: has(2),
                is_disembark: has(4),
                is_ping_pong: has(8),
            });
        }
        let track = Arc::new(track);
        let mut cars: Vec<Car> = Vec::new();
        for o in setup[3 + npoints * 6..].chunks(6) {
            let template: usize = o[0].parse().unwrap();
            let name = if template < 3 {
                format!("P362_Loco{template}")
            } else {
                format!("P362_Car{}", template - 3)
            };
            let id = sim
                .rules
                .thing_factory
                .find_template_id(&name)
                .expect("template");
            let pos = Coord3D::new(float(o[2]), float(o[3]), float(o[4]));
            let slot = sim.spawn_object(id, TeamId(1), pos, float(o[5]));
            let object = sim.world.objects.get_mut(slot).expect("object");
            assert_eq!(object.id, ObjectId(o[1].parse().unwrap()), "vector {v}");
            let (id, module) = (
                object.id,
                object.physics.as_ref().expect("physics").mod_slot,
            );
            let state = object.railroad.as_mut().expect("railroad");
            state.track = Some(track.clone());
            state.track_data_loaded = TRUE;
            if let Some(previous) = cars.last() {
                let previous = sim.world.objects.get_mut(previous.slot).expect("previous");
                previous.railroad.as_mut().expect("railroad").trailer_id = id;
            }
            let data = data_of(&mut sim, module);
            cars.push(Car { slot, module, data });
        }

        let rows = &line[line.find("\"rows\":[").expect("rows")..];
        for (f, expected) in rows.split('"').skip(3).step_by(2).enumerate() {
            sim.world.frame = 11 + f as u32;
            for car in &cars {
                railroad_train::update(&mut sim, car.slot, &car.data);
            }
            let mut row = String::new();
            let mut gone = false;
            for car in &cars {
                let matrix = sim.object_transform(car.slot).expect("transform");
                for (r, values) in matrix.rows.iter().enumerate() {
                    for (c, value) in values.iter().enumerate() {
                        let comma = if r == 2 && c == 3 { "" } else { "," };
                        let _ = write!(row, "{:08x}{comma}", value.to_bits());
                    }
                }
                let destroyed = sim
                    .object(car.slot)
                    .is_none_or(|o| o.status.test(ObjectStatusType::Destroyed as i32) != FALSE);
                row += if destroyed { "x " } else { " " };
                gone |= destroyed;
            }
            if gone || f + 1 == 90 || f % 11 == 0 {
                for car in &cars {
                    row += &save_and_crc(&mut sim, car.module);
                    row.push(' ');
                }
            }
            assert_eq!(
                row,
                expected,
                "vector {v} frame {f}: {}",
                get_str(line, "setup").unwrap()
            );
            compared += 1;
        }
    }
    assert!(compared > 5000, "{compared}");
}
