//! `CreateObjectDie::onDie` with `TransferPreviousHealth` (the Sneak Attack tunnel
//! network start): the object it creates inherits the health the dying one had lost
//! before it died, and every AI that was attacking the dying object goes on against
//! the new one (`AIUpdateInterface::transferAttack`).

use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{ObjectId, TeamId, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::modules::update::ai_update::AiUpdate;
use zh_logic::sim::{SimApi, SimContext, SimView};

const INI: &str = "\
ObjectCreationList OCL_Real
  CreateObject
    ObjectNames = T_Real
  End
End
Object T_Start
  KindOf = STRUCTURE IMMOBILE
  Geometry = CYLINDER
  GeometryMajorRadius = 12
  GeometryHeight = 20
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 1000
    InitialHealth = 1000
  End
  Behavior = CreateObjectDie ModuleTag_Die
    CreationList = OCL_Real
    TransferPreviousHealth = Yes
  End
End
Object T_Real
  KindOf = STRUCTURE IMMOBILE
  Geometry = CYLINDER
  GeometryMajorRadius = 12
  GeometryHeight = 20
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 1000
    InitialHealth = 1000
  End
End
Object T_Shooter
  KindOf = VEHICLE
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = AIUpdateInterface ModuleTag_AI
  End
End
";

const NEUTRAL: TeamId = TeamId(3);
const OWNER: TeamId = TeamId(1);

fn world() -> SimContext {
    let mut loader = GameDataLoader::new();
    loader.load_bytes("fixture.ini", INI.as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    let mut sim = SimContext::new();
    sim.rules = loader.rules;
    sim.world.map_extent_hi = Coord3D::new(1000.0, 1000.0, 100.0);
    sim.init_partition(
        20.0,
        Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1000.0, 1000.0, 100.0),
        },
    );
    sim.world.neutral_team_id = NEUTRAL;
    for (player, team) in [NEUTRAL, OWNER].into_iter().enumerate() {
        sim.world.team_players.insert(team, player as i32);
        sim.world.player_default_teams.insert(player as i32, team);
    }
    sim.world.team_is_neutral.insert(NEUTRAL, TRUE);
    sim.world.local_player_index = 5;
    sim
}

fn spawn(sim: &mut SimContext, name: &str, x: f32) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    let position = Coord3D {
        x,
        y: 100.0,
        z: 0.0,
    };
    sim.spawn_object(template, OWNER, position, 0.0)
}

fn id(sim: &SimContext, slot: ObjectSlot) -> ObjectId {
    sim.object(slot).expect("object").id
}

fn ai(sim: &mut SimContext, slot: ObjectSlot) -> &mut AiUpdate {
    let module = sim.object(slot).and_then(|o| o.ai_slot).expect("AI");
    sim.resident_state_mut(module)
        .and_then(|a| a.downcast_mut::<AiUpdate>())
        .expect("AI state")
}

#[test]
fn attackers_of_the_dying_object_switch_to_the_one_it_creates() {
    let mut sim = world();
    let start = spawn(&mut sim, "T_Start", 100.0);
    let shooter = spawn(&mut sim, "T_Shooter", 300.0);
    let start_id = id(&sim, start);
    let position = *sim.object(start).expect("start").thing.get_position();
    let state = ai(&mut sim, shooter);
    state.current_victim_id = start_id;
    state.machine.set_goal_object(Some((start_id, position)));

    let mut damage = DamageInfo::default();
    damage.input.amount = 5000.0;
    sim.attempt_damage(start, &mut damage);

    let real_template = sim.rules.thing_factory.find_template_id("T_Real");
    let real: Vec<_> = sim
        .world_object_slots()
        .into_iter()
        .filter(|&slot| sim.object_template_id(slot) == real_template)
        .collect();
    assert_eq!(real.len(), 1, "one object is created");
    let real_id = id(&sim, real[0]);
    // The dying object lost no health before it died, so the new one keeps all of it.
    assert_eq!(sim.object_health(real[0]), 1000.0);
    let state = ai(&mut sim, shooter);
    assert_eq!(state.current_victim_id, real_id);
    assert_eq!(state.machine.goal_object_id, real_id);
}

/// The health handed over carries `oldBody->getLastDamageInfo()->in.m_sourceID`. A blow
/// with no source in the frame after an attacker's (a sneak attack's lifetime running
/// out) does not replace that attacker (`ActiveBody::attemptDamage`), so the new object
/// remembers who attacked the old one, and its tunnel guards go out to answer them
/// (generated game g1_199).
#[test]
fn the_created_object_remembers_the_attacker_of_the_dying_one() {
    let mut sim = world();
    let start = spawn(&mut sim, "T_Start", 100.0);
    let shooter = spawn(&mut sim, "T_Shooter", 300.0);
    let shooter_id = id(&sim, shooter);
    sim.world.frame = 50;
    let mut shot = DamageInfo::default();
    shot.input.amount = 100.0;
    shot.input.source_id = shooter_id;
    sim.attempt_damage(start, &mut shot);

    sim.world.frame = 51;
    let mut lifetime = DamageInfo::default();
    lifetime.input.amount = 5000.0;
    sim.attempt_damage(start, &mut lifetime);

    let real_template = sim.rules.thing_factory.find_template_id("T_Real");
    let real = sim
        .world_object_slots()
        .into_iter()
        .find(|&slot| sim.object_template_id(slot) == real_template)
        .expect("created object");
    assert_eq!(sim.object_health(real), 900.0);
    assert_eq!(sim.object_last_damage(real), Some((shooter_id, 51)));
}
