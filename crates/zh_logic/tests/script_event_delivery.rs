//! What the sim records for the script engine reaches it before it next looks.
//!
//! The reference calls `ScriptEngine::notifyOfTriggeredSpecialPower` from
//! `SpecialPowerModule::aboutToDoSpecialPower` (`SpecialPowerModule.cpp:562`) and
//! `notifyOfCompletedUpgrade` as an upgrade finishes. The sim keeps both as records
//! (`special_power_triggered_events`, `completed_upgrades`); `GameScripts` hands them
//! on. Without it the skirmish scripts that wait for a special power (the computer
//! general's "Demo Trap By Tech Bldg", which builds a demo trap after a rebel starts
//! to capture a building) never run, and the stock engine's objects are missing from
//! the port's list (games g1_020, g1_003, g1_011, g1_015, g1_004 and others).

use zh_common::types::{ObjectId, TeamId};
use zh_logic::gamelogic::game_engine::StartupStores;
use zh_logic::player::team::TeamFactory;
use zh_logic::scripts::{GameScripts, ScriptGame};
use zh_logic::sim::SimContext;

#[test]
fn recorded_events_reach_the_script_engine() {
    let mut sim = SimContext::new();
    let stores = StartupStores::default();
    let mut teams = TeamFactory::new();
    let mut named = Vec::new();
    let mut scripts = GameScripts::default();
    // With no recorded team, the controlling player of `TeamId(2)` is player 2.
    sim.world.special_power_triggered_events.push((
        TeamId(2),
        "SpecialAbilityRebelCaptureBuilding".to_string(),
        ObjectId(7),
    ));
    sim.world
        .completed_upgrades
        .push((3, "Upgrade_Test".to_string(), ObjectId(9)));
    scripts.with_world(
        &mut sim,
        ScriptGame {
            teams: &mut teams,
            stores: &stores,
            waypoints: &[],
            named_objects: &mut named,
        },
        |_, _| (),
    );
    assert_eq!(
        scripts.engine.triggered_special_powers[2],
        vec![(
            "SpecialAbilityRebelCaptureBuilding".to_string(),
            ObjectId(7)
        )]
    );
    assert_eq!(
        scripts.engine.completed_upgrades[3],
        vec![("Upgrade_Test".to_string(), ObjectId(9))]
    );
    assert!(sim.world.special_power_triggered_events.is_empty());
    assert!(sim.world.completed_upgrades.is_empty());
}
