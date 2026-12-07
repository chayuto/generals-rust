//! A vehicle whose pilot is sniped loses its veterancy
//! (`Object::setDisabledUntil` for `DISABLED_UNMANNED`,
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Object.cpp`
//! lines 2265..2280: `xpTracker->setExperienceAndLevel( 0, FALSE )`), and
//! `ActiveBody::attemptDamage` for `DAMAGE_KILLPILOT` goes on to send it idle and
//! count a vehicle sniped for the neutral player's academy
//! (`ActiveBody.cpp` lines 386..440). The port left both out: a tank that had
//! crushed an infantry man kept the 10 points, and the units that had been shooting at
//! it did not go idle (`g1_186`, checkpoint 15400: `current_experience`, and two
//! `AIIdleState::onEnter` draws the port never made).

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::TeamId;
use zh_logic::arena::ObjectSlot;
use zh_logic::rules::DisabledType;
use zh_logic::sim::{prelude::*, SimContext};

const TEAM: TeamId = TeamId(1);

fn scene() -> (SimContext, ObjectSlot) {
    let mut sim = SimContext::new();
    let ini = "Object Tank\n  KindOf = VEHICLE SELECTABLE\n  IsTrainable = Yes\n  \
               ExperienceRequired = 0 100 200 400\n  ExperienceValue = 10 10 10 10\n  \
               Body = ActiveBody ModuleTag_Body\n    MaxHealth = 1000\n    InitialHealth = 1000\n  End\nEnd\n";
    sim.rules
        .load_thing_templates_from_ini(&mut IniReader::new(
            "sniped.ini",
            ini.as_bytes(),
            IniLoadType::Overwrite,
        ))
        .expect("templates");
    sim.rules.thing_factory.post_process_load();
    let id = sim
        .rules
        .thing_factory
        .find_template_id("Tank")
        .expect("template");
    let tank = sim.spawn_object(id, TEAM, Coord3D::default(), 0.0);
    (sim, tank)
}

#[test]
fn an_unmanned_vehicle_loses_its_experience() {
    let (mut sim, tank) = scene();
    sim.set_experience_and_level(tank, 10);
    let experience = |sim: &SimContext| {
        sim.world
            .objects
            .get(tank)
            .expect("tank")
            .experience_tracker
            .current_experience
    };
    assert_eq!(
        experience(&sim),
        10,
        "the scene must hold experience to lose"
    );

    sim.set_disabled(tank, DisabledType::Unmanned);
    assert_eq!(experience(&sim), 0);
}
