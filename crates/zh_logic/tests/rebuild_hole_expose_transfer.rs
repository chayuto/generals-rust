//! `RebuildHoleExposeDie::onDie` hands the dying building's attackers over to the
//! hole it leaves (`TransferAttackers`, on unless the template says otherwise), and
//! `Object::onDie` hands the attackers of a building a hole was reconstructing back to
//! that hole.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{ObjectId, TeamId, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::modules::update::ai_update::AiUpdate;
use zh_logic::rules::ObjectStatusType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const OBJECTS: &str = "\
Object T_Hole
  KindOf = STRUCTURE IMMOBILE REBUILD_HOLE
  Geometry = CYLINDER
  GeometryMajorRadius = 12
  GeometryHeight = 8
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 500
    InitialHealth = 500
  End
End
Object T_House
  KindOf = STRUCTURE IMMOBILE
  Geometry = CYLINDER
  GeometryMajorRadius = 12
  GeometryHeight = 20
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = RebuildHoleExposeDie ModuleTag_Die
    HoleName = T_Hole
    HoleMaxHealth = 50
  End
End
Object T_Site
  KindOf = STRUCTURE IMMOBILE
  Geometry = CYLINDER
  GeometryMajorRadius = 12
  GeometryHeight = 20
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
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
    let mut sim = SimContext::new();
    let mut reader = IniReader::new("object.ini", OBJECTS.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    let w = &mut sim.world;
    for (player, team) in [NEUTRAL, OWNER].into_iter().enumerate() {
        w.team_players.insert(team, player as i32);
        w.player_default_teams.insert(player as i32, team);
    }
    w.team_is_neutral.insert(NEUTRAL, TRUE);
    w.neutral_team_id = NEUTRAL;
    w.local_player_index = 5;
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
fn attackers_of_a_building_switch_to_its_hole() {
    let mut sim = world();
    let house = spawn(&mut sim, "T_House", 100.0);
    let shooter = spawn(&mut sim, "T_Shooter", 300.0);
    let house_id = id(&sim, house);
    let position = *sim.object(house).expect("house").thing.get_position();
    let state = ai(&mut sim, shooter);
    state.current_victim_id = house_id;
    state.machine.set_goal_object(Some((house_id, position)));

    let mut damage = DamageInfo::default();
    damage.input.amount = 1000.0;
    sim.attempt_damage(house, &mut damage);

    let hole_template = sim.rules.thing_factory.find_template_id("T_Hole");
    let hole = sim
        .world_object_slots()
        .into_iter()
        .find(|&slot| sim.object_template_id(slot) == hole_template)
        .expect("a hole");
    let hole_id = id(&sim, hole);
    let state = ai(&mut sim, shooter);
    assert_eq!(state.current_victim_id, hole_id);
    assert_eq!(state.machine.goal_object_id, hole_id);
}

#[test]
fn attackers_of_a_lost_reconstruction_switch_back_to_the_hole() {
    let mut sim = world();
    let hole = spawn(&mut sim, "T_Hole", 100.0);
    let site = spawn(&mut sim, "T_Site", 100.0);
    let shooter = spawn(&mut sim, "T_Shooter", 300.0);
    let hole_id = id(&sim, hole);
    let site_id = id(&sim, site);
    sim.set_status(site, ObjectStatusType::Reconstructing);
    sim.object_mut(site).expect("site").producer_id = hole_id;
    let position = *sim.object(site).expect("site").thing.get_position();
    let state = ai(&mut sim, shooter);
    state.current_victim_id = site_id;
    state.machine.set_goal_object(Some((site_id, position)));

    let mut damage = DamageInfo::default();
    damage.input.amount = 1000.0;
    sim.attempt_damage(site, &mut damage);

    let state = ai(&mut sim, shooter);
    assert_eq!(state.current_victim_id, hole_id);
    assert_eq!(state.machine.goal_object_id, hole_id);
}
