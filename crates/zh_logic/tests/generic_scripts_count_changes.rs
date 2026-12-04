//! A team's generic scripts see the object count changes of the frame they run in.
//!
//! `Player::update` (`vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/Common/RTS/
//! Player.cpp` line 684) runs `Team::updateGenericScripts` after the objects'
//! updates. The reference hears of every object made or starting to die there as it
//! happens (`ScriptEngine::notifyOfObjectCreationOrDestruction`, from
//! `AIDeadState::onEnter` in `AIStates.cpp` line 1520), so a count condition such as
//! `PLAYER_HAS_COMPARISON_UNIT_TYPE_IN_TRIGGER_AREA` works its answer out again in the
//! same frame. The port keeps the frame in the sim and hands it to the engine when it
//! next looks; the generic scripts did not ask, kept their answer one frame too long,
//! and a skirmish AI ordered its team to guard one frame late (`g1_132`, checkpoint
//! 27900).

use zh_logic::gamelogic::game_engine::StartupStores;
use zh_logic::player::team::TeamFactory;
use zh_logic::scripts::{GameScripts, ScriptGame};
use zh_logic::sim::SimContext;

#[test]
fn generic_scripts_hear_the_frames_count_changes() {
    let mut sim = SimContext::new();
    let mut teams = TeamFactory::new();
    let stores = StartupStores::default();
    let mut named = Vec::new();
    let waypoints = Vec::new();
    let mut scripts = GameScripts::default();

    sim.world.frame = 27876;
    sim.world.object_count_changed_frame = 27876;
    assert_eq!(scripts.engine.frame_object_count_changed, 0);

    scripts.update_generic_scripts(
        &mut sim,
        ScriptGame {
            teams: &mut teams,
            stores: &stores,
            waypoints: &waypoints,
            named_objects: &mut named,
        },
        0,
    );
    assert_eq!(scripts.engine.frame_object_count_changed, 27876);
}
