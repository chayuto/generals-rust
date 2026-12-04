//! `OpenContain::monitorConditionChanges` compares the *drawable's* model condition flags
//! with the ones it last saw (vendor/GeneralsX
//! `GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Contain/OpenContain.cpp:1248`).
//! `Object::onDrawableBoundToObject` (`Object.cpp:3088`) gives every drawable the snow state
//! on a snowy map, so a container's first update sees a change and redeploys its riders to
//! its own position. A supply-drop parachute does this on the frame it leaves the plane,
//! before it positions its crate (generated game g1_014).

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{Int, Relationship, TeamId, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::gamelogic::global_data::Weather;
use zh_logic::rules::object_status_types::ObjectStatusMaskType;
use zh_logic::sim::{RulesRegistry, SimApi, SimContext, SimView, SimWorld};

const TEAM: TeamId = TeamId(2);

const INI: &str = "\
Object DC_Box
  KindOf = PRELOAD VEHICLE
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100.0
    InitialHealth = 100.0
  End
  Behavior = HealContain ModuleTag_Contain
    ContainMax = 1
    TimeForFullHeal = 10000
  End
End
Object DC_Rider
  KindOf = PRELOAD INFANTRY
  TransportSlotCount = 1
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100.0
    InitialHealth = 10.0
  End
End
";

fn spawn(sim: &mut SimContext, name: &str, pos: Coord3D) -> ObjectSlot {
    let tid = sim.rules.thing_factory.find_template_id(name).expect(name);
    sim.spawn_object_with_status(tid, TEAM, pos, 0.0, ObjectStatusMaskType::new())
}

/// The rider's position after its container's first update, the rider having been moved
/// off the container's position since it was put in.
fn rider_after_first_update(weather: Weather) -> Coord3D {
    let mut rules = RulesRegistry::new();
    let mut ini = IniReader::new("object.ini", INI.as_bytes(), IniLoadType::Overwrite);
    rules
        .load_thing_templates_from_ini(&mut ini)
        .unwrap_or_else(|e| panic!("line {}: {e:?}", ini.get_line_num()));
    rules.global_data.force_models_to_follow_weather = TRUE;
    rules.global_data.weather = weather;
    let mut sim = SimContext::new();
    sim.rules = rules;
    sim.world = SimWorld::new();
    sim.world.team_players.insert(TEAM, 0 as Int);
    sim.world.player_default_teams.insert(0, TEAM);
    sim.world.set_player_relation(0, 0, Relationship::Allies);
    sim.world.frame = 10;

    let box_pos = Coord3D::new(100.0, 200.0, 0.0);
    let container = spawn(&mut sim, "DC_Box", box_pos);
    let rider = spawn(&mut sim, "DC_Rider", Coord3D::default());
    sim.contain_add(container, rider);
    assert_eq!(
        sim.object(rider).and_then(|o| o.contained_by),
        Some(container)
    );
    sim.set_object_position(rider, &Coord3D::new(5.0, 6.0, 0.0));
    sim.step_sleepy_updates();
    *sim.object(rider).expect("rider").thing.get_position()
}

#[test]
fn a_snowy_drawable_redeploys_the_riders_on_the_first_update() {
    let snowy = rider_after_first_update(Weather::Snowy);
    assert_eq!(
        (snowy.x, snowy.y),
        (100.0, 200.0),
        "snowy map: the riders are redeployed"
    );
    let normal = rider_after_first_update(Weather::Normal);
    assert_eq!(
        (normal.x, normal.y),
        (5.0, 6.0),
        "no change in the flags: no redeploy"
    );
}
