//! The early returns of `SquishCollide::onCollide` (PKT-246), checked against the
//! C++ source: a victim that targets its crusher survives only as a hijacker or
//! while its Tank Hunter TNT attack is active.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Bool, Relationship, TeamId, FALSE, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::modules::update::physics_update::physics_mut;
use zh_logic::modules::update::special_ability_update::SpecialAbilityUpdate;
use zh_logic::sim::{SimApi, SimContext, SimView};

#[path = "support/resident_ai.rs"]
mod resident_ai;

const OBJECTS: &str = "\
Object SQ_Hunter
  KindOf = SELECTABLE INFANTRY
  Geometry = CYLINDER
  GeometryMajorRadius = 4
  GeometryHeight = 6
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 50
    InitialHealth = 50
  End
  Behavior = AIUpdateInterface ModuleTag_AI
  End
  Behavior = SquishCollide ModuleTag_Squish
  End
  Behavior = SpecialAbilityUpdate ModuleTag_TNT
    SpecialPowerTemplate = SQ_TNT
  End
End
Object SQ_Tank
  KindOf = SELECTABLE VEHICLE
  Geometry = CYLINDER
  GeometryMajorRadius = 6
  GeometryHeight = 6
  CrusherLevel = 2
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 200
    InitialHealth = 200
  End
  Behavior = PhysicsBehavior ModuleTag_Physics
  End
End
";

fn world() -> SimContext {
    let mut sim = SimContext::new();
    let powers = "SpecialPower SQ_TNT\n  Enum = SPECIAL_TANKHUNTER_TNT_ATTACK\nEnd\n";
    let mut reader = IniReader::new("powers.ini", powers.as_bytes(), IniLoadType::Overwrite);
    let rules = &mut sim.rules;
    rules
        .special_power_store
        .load_from_ini(&mut reader, &rules.science_store, &mut rules.name_keys)
        .expect("special powers");
    let mut reader = IniReader::new("object.ini", OBJECTS.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.init_partition(
        20.0,
        Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1000.0, 1000.0, 100.0),
        },
    );
    let w = &mut sim.world;
    for (team, player) in [(TeamId(1), 1), (TeamId(2), 2)] {
        w.team_players.insert(team, player);
        w.player_default_teams.insert(player, team);
    }
    w.set_player_relation(1, 2, Relationship::Enemies);
    w.set_player_relation(2, 1, Relationship::Enemies);
    sim
}

/// A hunter standing in the path of an enemy tank that drives at it.
fn collide(targets_tank: bool, active: Bool) -> f32 {
    let mut sim = world();
    let mut spawn = |name: &str, team, x| -> ObjectSlot {
        let template = sim
            .rules
            .thing_factory
            .find_template_id(name)
            .expect("template");
        sim.spawn_object(template, TeamId(team), Coord3D::new(x, 100.0, 0.0), 0.0)
    };
    let hunter = spawn("SQ_Hunter", 1, 103.0);
    let tank = spawn("SQ_Tank", 2, 100.0);
    sim.update_partition();
    physics_mut(&mut sim, tank)
        .expect("physics")
        .add_velocity(&Coord3D::new(1.0, 0.0, 0.0));

    let power = zh_logic::rules::special_power_types::SpecialPowerType::TankHunterTntAttack;
    let ability = sim
        .find_special_ability_update(hunter, power)
        .expect("ability");
    sim.dispatch_module(ability, |m, _, _| {
        m.as_any_mut()
            .and_then(|a| a.downcast_mut::<SpecialAbilityUpdate>())
            .expect("special ability")
            .active = active;
    })
    .expect("dispatch");
    if targets_tank {
        resident_ai::set_goal_object(&mut sim, hunter, Some(tank));
    }

    let pos = *sim.object(tank).expect("tank").thing.get_position();
    let normal = Coord3D::new(0.0, 0.0, 1.0);
    sim.dispatch_on_collide(hunter, Some(tank), Some(&pos), Some(&normal));
    sim.object_health(hunter)
}

#[test]
fn an_idle_hunter_is_crushed() {
    assert_eq!(collide(true, FALSE), 0.0);
}

#[test]
fn a_hunter_placing_a_charge_on_the_crusher_survives() {
    assert_eq!(collide(true, TRUE), 50.0);
}

#[test]
fn an_active_charge_does_not_protect_from_another_crusher() {
    assert_eq!(collide(false, TRUE), 0.0);
}
