//! `OpenContain::redeployOccupants` / `putObjAtNextFirePoint` (PKT-282): riders of a
//! container whose art has `FIREPOINT` bones stand on them, not at its centre.
//! The expected places follow from the C++: the list is walked from its last rider to
//! its first, each taking the next bone, wrapping; a bone's local place goes through
//! the container's transform. The reference engine's whole-replay checkpoints
//! (`golden_game_crc_long`) cover the same code with the retail art.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Matrix3D};
use zh_common::types::{TeamId, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::rules::object_status_types::ObjectStatusMaskType;
use zh_logic::sim::{RulesRegistry, SimApi, SimContext, SimView};

const TEAM: TeamId = TeamId(2);

const OBJECTS: &str = "\
Object FP_Rider
  KindOf = INFANTRY
  TransportSlotCount = 1
End
Object FP_Carrier
  KindOf = VEHICLE
  Behavior = TransportContain ModuleTag_Contain
    Slots = 3
    AllowInsideKindOf = INFANTRY
    PassengersAllowedToFire = Yes
  End
End
Object FP_Truck
  KindOf = VEHICLE
  Behavior = TransportContain ModuleTag_Contain
    Slots = 3
    AllowInsideKindOf = INFANTRY
    ExitBone = WeaponA01
  End
End
";

fn bone(x: f32, y: f32, z: f32) -> Matrix3D {
    let mut m = Matrix3D::identity();
    m.rows[0][3] = x;
    m.rows[1][3] = y;
    m.rows[2][3] = z;
    m
}

fn world() -> SimContext {
    let mut sim = SimContext::new();
    let mut rules = RulesRegistry::new();
    let mut ini = IniReader::new("object.ini", OBJECTS.as_bytes(), IniLoadType::Overwrite);
    rules
        .load_thing_templates_from_ini(&mut ini)
        .expect("templates");
    sim.rules = rules;
    sim.world.team_players.insert(TEAM, 0);
    sim.world.player_default_teams.insert(0, TEAM);
    sim.world.frame = 100;
    sim
}

fn spawn(sim: &mut SimContext, name: &str) -> ObjectSlot {
    let id = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    sim.spawn_object_with_status(
        id,
        TEAM,
        Coord3D::default(),
        0.0,
        ObjectStatusMaskType::new(),
    )
}

fn place(sim: &SimContext, slot: ObjectSlot) -> (f32, f32, f32) {
    let p = sim.object(slot).expect("object").thing.get_position();
    (p.x, p.y, p.z)
}

/// A carrier at `(100, 200, 0)` holding three riders.
fn loaded(sim: &mut SimContext) -> (ObjectSlot, [ObjectSlot; 3]) {
    let carrier = spawn(sim, "FP_Carrier");
    sim.set_object_position(carrier, &Coord3D::new(100.0, 200.0, 0.0));
    let riders = [(); 3].map(|()| spawn(sim, "FP_Rider"));
    for rider in riders {
        sim.contain_add(carrier, rider);
    }
    assert_eq!(sim.contain_count(carrier), 3);
    assert_eq!(sim.object_has_drawable(carrier), TRUE);
    (carrier, riders)
}

#[test]
fn riders_take_the_fire_points_last_first_and_follow_the_container() {
    let mut sim = world();
    sim.world.pristine_bones.insert(
        ("FP_Carrier".to_owned(), "FIREPOINT".to_owned()),
        vec![bone(4.0, 1.0, 8.0), bone(-3.0, 2.0, 9.0)],
    );
    let (carrier, [first, second, third]) = loaded(&mut sim);
    // Two bones for three riders: the first listed wraps back to the first bone.
    assert_eq!(place(&sim, third), (104.0, 201.0, 8.0));
    assert_eq!(place(&sim, second), (97.0, 202.0, 9.0));
    assert_eq!(place(&sim, first), (104.0, 201.0, 8.0));

    sim.set_object_position(carrier, &Coord3D::new(500.0, 600.0, 10.0));
    assert_eq!(place(&sim, third), (504.0, 601.0, 18.0));
    assert_eq!(place(&sim, second), (497.0, 602.0, 19.0));
    assert_eq!(place(&sim, first), (504.0, 601.0, 18.0));
}

#[test]
fn riders_of_art_without_fire_points_stand_at_the_centre() {
    let mut sim = world();
    let (carrier, riders) = loaded(&mut sim);
    sim.set_object_position(carrier, &Coord3D::new(500.0, 600.0, 10.0));
    for rider in riders {
        assert_eq!(place(&sim, rider), (500.0, 600.0, 10.0));
    }
}
