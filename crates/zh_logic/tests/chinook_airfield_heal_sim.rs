//! A Chinook healing at an airfield (`ChinookAIUpdate::update`, `getPP`,
//! `setAirfieldForHealing`): landed, it is on the airfield's healing list
//! (`ParkingPlaceBehavior::setHealee`) and the airfield heals it; once whole it
//! leaves the list and takes off. An order leaves the airfield. A synthetic world,
//! no retail data.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{ObjectId, TeamId, TRUE};
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::combat::damage::DamageInfo;
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::modules::behavior::parking_place_behavior::ParkingPlaceBehavior;
use zh_logic::modules::update::ai_update::{
    self, AiCall, AiCommandParms, AiCommandType, AiUpdate, DerivedAi,
};
use zh_logic::modules::update::chinook_ai_update::{ChinookAi, LANDED};
use zh_logic::modules::CommandSourceType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const TEAM: TeamId = TeamId(1);

fn world() -> SimContext {
    let extent = Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(400.0, 400.0, 100.0),
    };
    let mut sim = SimContext::new();
    let mut locomotor = LocomotorTemplate::new();
    locomotor
        .parse_ini_block(
            "Locomotor Rotor\n  Surfaces = AIR\n  Appearance = HOVER\n  Speed = 60\n  \
             TurnRate = 180\n  Acceleration = 60\n  Braking = 60\n  MinSpeed = 0\n  Lift = 100\n  \
             PreferredHeight = 60\nEnd\n",
        )
        .expect("locomotor");
    locomotor.name = "Rotor".to_owned();
    sim.rules.locomotor_store.add_template(locomotor);
    let body =
        "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n";
    let ini = format!(
        "Object Chinook\n  KindOf = SELECTABLE VEHICLE AIRCRAFT TRANSPORT\n  \
         Geometry = CYLINDER\n  GeometryMajorRadius = 10\n  GeometryHeight = 10\n\
         {body}  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 50\n  End\n  \
         Behavior = ChinookAIUpdate ModuleTag_AI\n  End\n  \
         Behavior = TransportContain ModuleTag_Contain\n    Slots = 5\n    \
         AllowInsideKindOf = INFANTRY\n  End\n  Locomotor = SET_NORMAL Rotor\nEnd\n\
         Object Airfield\n  KindOf = STRUCTURE IMMOBILE FS_AIRFIELD\n  \
         Geometry = BOX\n  GeometryMajorRadius = 40\n  GeometryMinorRadius = 40\n  \
         GeometryHeight = 10\n\
         {body}  Behavior = ParkingPlaceBehavior ModuleTag_PP\n    NumRows = 1\n    \
         NumCols = 1\n    HealAmountPerSecond = 30\n  End\nEnd\n"
    );
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.world.player_default_teams.insert(1, TEAM);
    sim.world.team_players.insert(TEAM, 1);
    sim.world.set_team_human(TEAM, TRUE);
    sim.init_partition(20.0, extent);
    sim.new_pathfind_map(&extent, 12.0);
    sim
}

fn spawn(sim: &mut SimContext, name: &str, at: Coord3D) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    let slot = sim.spawn_object(template, TEAM, Coord3D::default(), 0.0);
    sim.set_object_position(slot, &at);
    slot
}

fn ai_slot(sim: &SimContext, slot: ObjectSlot) -> ModuleSlot {
    sim.object(slot).and_then(|o| o.ai_slot).expect("AI")
}

fn chinook(sim: &mut SimContext, slot: ObjectSlot) -> &mut ChinookAi {
    let ms = ai_slot(sim, slot);
    let ai = sim
        .world
        .modules
        .payload_mut(ms)
        .and_then(|m| m.as_any_mut())
        .and_then(|a| a.downcast_mut::<AiUpdate>())
        .expect("chinook AI");
    match &mut ai.derived {
        DerivedAi::Chinook(c) => c,
        _ => panic!("not a chinook"),
    }
}

fn healing_list(sim: &mut SimContext, airfield: ObjectSlot) -> Vec<ObjectId> {
    let ms = sim
        .object(airfield)
        .and_then(|o| o.parking_slot)
        .expect("pp");
    sim.resident_state_mut(ms)
        .and_then(|s| s.downcast_mut::<ParkingPlaceBehavior>())
        .expect("parking place")
        .healing
        .iter()
        .map(|h| h.getting_healed_id)
        .collect()
}

/// A damaged Chinook landed at the airfield, which it has chosen for healing.
fn landed_at_airfield(sim: &mut SimContext) -> (ObjectSlot, ObjectSlot) {
    let airfield = spawn(sim, "Airfield", Coord3D::new(200.0, 200.0, 0.0));
    let unit = spawn(sim, "Chinook", Coord3D::new(200.0, 200.0, 0.0));
    let airfield_id = sim.object(airfield).expect("airfield").id;
    let state = chinook(sim, unit);
    state.flight_status = LANDED;
    state.airfield_for_healing = airfield_id;
    let mut damage = DamageInfo::default();
    damage.input.amount = 50.0;
    sim.attempt_damage(unit, &mut damage);
    assert!(sim.object_health(unit) < sim.object_max_health(unit));
    // The new Chinook's AI first updates a frame later.
    for _ in 0..2 {
        run_frame(sim, &mut NoFrameSeams);
    }
    (unit, airfield)
}

#[test]
fn a_landed_chinook_heals_at_its_airfield_and_takes_off_when_whole() {
    let mut sim = world();
    let (unit, airfield) = landed_at_airfield(&mut sim);
    let id = sim.object(unit).expect("chinook").id;
    assert_eq!(healing_list(&mut sim, airfield), [id]);
    let hurt = sim.object_health(unit);

    let mut frames = 0;
    while chinook(&mut sim, unit).flight_status == LANDED {
        run_frame(&mut sim, &mut NoFrameSeams);
        frames += 1;
        assert!(frames < 600, "the chinook never took off");
    }
    assert!(sim.object_health(unit) > hurt);
    assert_eq!(sim.object_health(unit), sim.object_max_health(unit));
    assert!(healing_list(&mut sim, airfield).is_empty());
}

#[test]
fn an_order_leaves_the_airfield() {
    let mut sim = world();
    let (unit, airfield) = landed_at_airfield(&mut sim);
    assert_eq!(healing_list(&mut sim, airfield).len(), 1);

    let mut parms =
        AiCommandParms::new(AiCommandType::MoveToPosition, CommandSourceType::FromPlayer);
    parms.pos = Coord3D::new(300.0, 300.0, 0.0);
    let ms = ai_slot(&sim, unit);
    let ctx = sim.world.modules.meta(ms).context(ms);
    ai_update::execute(&mut sim, ctx, &AiCall::Command(parms));
    assert_eq!(
        chinook(&mut sim, unit).airfield_for_healing,
        ObjectId::INVALID
    );
    assert!(healing_list(&mut sim, airfield).is_empty());
}
