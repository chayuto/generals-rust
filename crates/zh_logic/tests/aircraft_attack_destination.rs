//! `Weapon::computeApproachTarget` for an aircraft that adjusts its destination:
//! on a pathfind map the spot is moved to a free cell the weapon reaches from
//! (`Pathfinder::adjustTargetDestination`, held to the reference by the pathfinder
//! goal vectors). A thrust locomotor keeps the computed spot.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Real, TeamId, FALSE};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::object::weapon::{Weapon, WeaponTemplate};
use zh_logic::object::weapon_queries::compute_approach_target;
use zh_logic::object::weapon_set::WeaponSlotType;
use zh_logic::sim::{SimApi, SimContext, SimView};

fn extent() -> Region3D {
    Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(800.0, 800.0, 100.0),
    }
}

fn gun() -> WeaponTemplate {
    let mut gun = WeaponTemplate::new();
    gun.parse_ini_block(
        "Weapon Gun\n  PrimaryDamage = 15\n  AttackRange = 80\n  DamageType = SMALL_ARMS\n  \
         AntiGround = Yes\nEnd\n",
    )
    .expect("weapon");
    gun
}

/// One flyer with a locomotor of `appearance`.
fn world(appearance: &str) -> (SimContext, ObjectSlot) {
    let mut sim = SimContext::new();
    let mut locomotor = LocomotorTemplate::new();
    locomotor
        .parse_ini_block(&format!(
            "Locomotor Air\n  Surfaces = AIR\n  Appearance = {appearance}\n  Speed = 40\n  \
             TurnRate = 360\n  Acceleration = 120\n  Braking = 120\n  MinSpeed = 0\nEnd\n"
        ))
        .expect("locomotor");
    locomotor.name = "Air".to_owned();
    sim.rules.locomotor_store.add_template(locomotor);
    let ini = "Object Flyer\n  KindOf = VEHICLE AIRCRAFT\n  Geometry = CYLINDER\n  \
               GeometryMajorRadius = 4\n  GeometryHeight = 10.0\n  \
               Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  \
               End\n  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 5\n  End\n  \
               Behavior = AIUpdateInterface ModuleTag_AI\n  End\n  Locomotor = SET_NORMAL Air\n\
               End\n";
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.world.player_default_teams.insert(1, TeamId(1));
    sim.world.team_players.insert(TeamId(1), 1);
    sim.init_partition(20.0, extent());
    sim.new_pathfind_map(&extent(), 12.0);
    let template = sim
        .rules
        .thing_factory
        .find_template_id("Flyer")
        .expect("template");
    let flyer = sim.spawn_object(template, TeamId(1), Coord3D::default(), 0.0);
    sim.set_object_position(flyer, &Coord3D::new(603.0, 207.0, 0.0));
    for _ in 0..3 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    (sim, flyer)
}

/// Where the flyer goes to attack the point (203, 207).
fn approach(appearance: &str) -> Coord3D {
    let (sim, flyer) = world(appearance);
    assert!(sim.cur_locomotor(flyer).is_some(), "no locomotor");
    let weapon = Weapon::new(gun(), WeaponSlotType::Primary, 0);
    let aim = Coord3D::new(203.0, 207.0, 0.0);
    let (close, spot) = compute_approach_target(&weapon, &sim, flyer, None, &aim, 0.0);
    assert_eq!(close, FALSE);
    spot
}

#[test]
fn an_adjusting_aircraft_takes_a_free_cell() {
    let plain = approach("THRUST");
    // Nine tenths of the range along the line back to the flyer.
    let range: Real = plain.x - 203.0;
    assert!(range > 60.0 && range < 80.0, "{plain:?}");
    assert_eq!(plain.y, 207.0);

    for appearance in ["WINGS", "HOVER"] {
        let spot = approach(appearance);
        // The centre of a cell, on the ground.
        assert_eq!(
            (spot.x % 10.0, spot.y % 10.0, spot.z),
            (5.0, 5.0, 0.0),
            "{appearance} {spot:?}"
        );
        // The range is judged from the computed spot, not from the aim.
        let dx = spot.x - plain.x;
        let dy = spot.y - plain.y;
        assert!(dx * dx + dy * dy < 80.0 * 80.0, "{appearance} {spot:?}");
    }
}
