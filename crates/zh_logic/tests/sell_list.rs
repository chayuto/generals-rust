//! Selling a structure (`BuildAssistant::sellObject` and `update`, PKT-403), checked
//! against the C++ source: the status and the construction percent at once, the
//! percent falling from the 45th frame by 100/90 a frame, and the refund and the
//! destruction once it reaches -50.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Real, TeamId, FALSE, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::player::build_assistant::{sell_object, update_sell_list};
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const TEAM: TeamId = TeamId(1);

const OBJECTS: &str = "\
Object SL_Barracks
  KindOf = STRUCTURE IMMOBILE
  Geometry = CYLINDER
  GeometryMajorRadius = 10
  GeometryHeight = 6
  BuildCost = 1000
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 200
    InitialHealth = 200
  End
End
Object SL_Soldier
  KindOf = INFANTRY
  Geometry = CYLINDER
  GeometryMajorRadius = 4
  GeometryHeight = 6
  BuildCost = 100
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 50
    InitialHealth = 50
  End
End
";

fn world() -> SimContext {
    let mut sim = SimContext::new();
    let mut reader = IniReader::new("object.ini", OBJECTS.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.global_data.sell_percentage = 0.5;
    sim.init_partition(
        20.0,
        Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1000.0, 1000.0, 100.0),
        },
    );
    sim.world.team_players.insert(TEAM, 1);
    sim.world.player_default_teams.insert(1, TEAM);
    sim
}

fn spawn(sim: &mut SimContext, name: &str) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    sim.spawn_object(template, TEAM, Coord3D::new(100.0, 100.0, 0.0), 0.0)
}

fn money(sim: &SimContext) -> u32 {
    sim.world
        .players
        .player(1)
        .expect("player")
        .money
        .count_money()
}

#[test]
fn a_structure_is_sold_over_180_frames() {
    let mut sim = world();
    let barracks = spawn(&mut sim, "SL_Barracks");
    let id = sim.world.objects.id_of(barracks).expect("id");
    let before = money(&sim);
    sim.world.frame = 1000;
    sell_object(&mut sim, id);
    sell_object(&mut sim, id);
    assert_eq!(sim.world.sell_list.len(), 1);
    let object = sim.object(barracks).expect("barracks");
    assert_eq!(object.construction_percent.to_bits(), (99.9 as Real).to_bits());
    for status in [ObjectStatusType::Sold, ObjectStatusType::Unselectable] {
        assert_eq!(object.status.test(status.as_i32()), TRUE);
    }

    let mut percent: Real = 99.9;
    for frame in 1000..1179 {
        sim.world.frame = frame;
        update_sell_list(&mut sim);
        if frame >= 1045 {
            percent -= 100.0 / 90.0;
        }
        let object = sim.object(barracks).expect("barracks");
        assert_eq!(object.construction_percent.to_bits(), percent.to_bits(), "{frame}");
        assert_eq!((money(&sim), sim.world.sell_list.len()), (before, 1), "{frame}");
    }
    sim.world.frame = 1179;
    update_sell_list(&mut sim);
    assert_eq!(money(&sim), before + 500);
    assert!(sim.world.sell_list.is_empty());
    assert!(sim.object(barracks).is_none_or(|o| o.is_destroyed()));
}

#[test]
fn only_structures_are_sold() {
    let mut sim = world();
    let soldier = spawn(&mut sim, "SL_Soldier");
    let id = sim.world.objects.id_of(soldier).expect("id");
    sell_object(&mut sim, id);
    assert!(sim.world.sell_list.is_empty());
    let object = sim.object(soldier).expect("soldier");
    assert_eq!(object.status.test(ObjectStatusType::Sold.as_i32()), FALSE);
}
