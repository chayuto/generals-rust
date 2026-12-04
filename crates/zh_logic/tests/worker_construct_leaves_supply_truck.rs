//! `WorkerAIUpdate::construct` of a worker in its supply truck state: it leaves that
//! state (`exitingSupplyTruckState`, an `aiIdle` whose idle state draws a logic random
//! value) right after the building is made, before `newTask` picks the spot to build
//! from with `findPositionAround` (a random start angle). The idle state takes the
//! first draw and the start angle the second; taken the other way round, the worker
//! walks to a different spot (generated game g1_192, frame 23024).

use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{TeamId, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::modules::update::ai_update::{AiUpdate, DerivedAi};
use zh_logic::modules::update::worker_ai_update::{AS_DOZER, AS_SUPPLY_TRUCK};
use zh_logic::sim::{SimApi, SimContext, SimView};

const INI: &str = "\
Object T_Worker
  KindOf = INFANTRY DOZER HARVESTER
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = WorkerAIUpdate ModuleTag_AI
    MaxBoxes = 1
  End
End
Object T_Building
  KindOf = STRUCTURE IMMOBILE
  Geometry = BOX
  GeometryMajorRadius = 20
  GeometryMinorRadius = 20
  GeometryHeight = 20
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 1000
    InitialHealth = 1000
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

fn ai(sim: &mut SimContext, slot: ObjectSlot) -> &mut AiUpdate {
    let module = sim.object(slot).and_then(|o| o.ai_slot).expect("AI");
    sim.resident_state_mut(module)
        .and_then(|a| a.downcast_mut::<AiUpdate>())
        .expect("AI state")
}

fn worker_state(sim: &mut SimContext, slot: ObjectSlot) -> &mut u32 {
    match &mut ai(sim, slot).derived {
        DerivedAi::Worker(w) => &mut w.state,
        _ => panic!("not a worker"),
    }
}

#[test]
fn the_idle_state_draws_before_the_spot_is_picked() {
    let mut sim = world();
    let factory = &sim.rules.thing_factory;
    let worker_template = factory.find_template_id("T_Worker").expect("worker");
    let building = factory.find_template_id("T_Building").expect("building");
    let worker = sim.spawn_object(worker_template, OWNER, Coord3D::new(300.0, 100.0, 0.0), 0.0);
    *worker_state(&mut sim, worker) = AS_SUPPLY_TRUCK;

    // The draws as the reference makes them: the idle state's, then the start angle.
    let mut expected = sim.world.rng.clone();
    let idle_offset = expected.get_game_logic_random_value(0, 60);

    let made = sim.rebuild_hole_construct(
        worker,
        building,
        &Coord3D::new(100.0, 100.0, 0.0),
        0.0,
        OWNER,
    );
    assert!(made.is_some(), "the building is made");
    assert_eq!(*worker_state(&mut sim, worker), AS_DOZER);
    assert_eq!(
        i32::from(ai(&mut sim, worker).machine.idle.initial_sleep_offset),
        idle_offset,
        "the idle state took the first draw"
    );
}
