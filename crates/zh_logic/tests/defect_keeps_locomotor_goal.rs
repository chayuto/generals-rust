//! `Object::defect` puts the unit's AI in its idle state with `aiIdle` and nothing
//! more: the locomotor goal stays as it was. The idle state clears it in its first
//! update (`doInitIdleState`), but a command given before then (a hunt) leaves it,
//! and the unit's next `doLocomotor` still steers towards the old path's end
//! (generated game g1_030, frame 22853: a Dragon tank turns a little before hunting).

use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{TeamId, FALSE, TRUE};
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::modules::update::ai_update::{AiUpdate, LocoGoalType};
use zh_logic::sim::{SimApi, SimContext, SimView};

const INI: &str = "\
Object T_Tank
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
const OTHER: TeamId = TeamId(2);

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
    for (player, team) in [NEUTRAL, OWNER, OTHER].into_iter().enumerate() {
        sim.world.team_players.insert(team, player as i32);
        sim.world.player_default_teams.insert(player as i32, team);
    }
    sim.world.team_is_neutral.insert(NEUTRAL, TRUE);
    sim.world.local_player_index = 5;
    sim
}

#[test]
fn defecting_leaves_the_locomotor_goal() {
    let mut sim = world();
    let template = sim
        .rules
        .thing_factory
        .find_template_id("T_Tank")
        .expect("template");
    let tank = sim.spawn_object(template, OWNER, Coord3D::new(100.0, 100.0, 0.0), 0.0);
    let module = sim.object(tank).and_then(|o| o.ai_slot).expect("AI");
    let ai = |sim: &mut SimContext| -> LocoGoalType {
        sim.resident_state_mut(module)
            .and_then(|a| a.downcast_mut::<AiUpdate>())
            .expect("AI state")
            .locomotor_goal_type
    };
    sim.resident_state_mut(module)
        .and_then(|a| a.downcast_mut::<AiUpdate>())
        .expect("AI state")
        .set_goal_position_on_path();

    sim.defect_object(tank, OTHER, 0, FALSE);

    assert_eq!(
        sim.object(tank).expect("tank").team_id,
        OTHER,
        "it defected"
    );
    assert_eq!(ai(&mut sim), LocoGoalType::PositionOnPath);
}
