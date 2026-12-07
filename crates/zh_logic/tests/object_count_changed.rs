//! The frame the script engine is told the object count changed
//! (`ScriptEngine::notifyOfObjectCreationOrDestruction`).
//!
//! `Object::initObject` and `Object::~Object`
//! (`vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Object.cpp`
//! lines 585 and 612) tell it for anything but a projectile or an inert thing. The
//! count conditions of the scripts (`PLAYER_HAS_COMPARISON_UNIT_TYPE_IN_TRIGGER_AREA`
//! and the rest) keep their answer until it moves, so a notice for a missile in
//! flight made the AI re-evaluate a production condition the reference had cached,
//! and the AI built a team the reference did not (`g1_061`, checkpoint 6100).

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::TeamId;
use zh_logic::arena::ObjectSlot;
use zh_logic::sim::{prelude::*, SimContext};

const TEAM: TeamId = TeamId(1);

fn scene() -> SimContext {
    let mut sim = SimContext::new();
    let ini = "Object Tank\n  KindOf = VEHICLE\nEnd\n\
               Object Missile\n  KindOf = PROJECTILE\nEnd\n\
               Object Rock\n  KindOf = INERT\nEnd\n";
    sim.rules
        .load_thing_templates_from_ini(&mut IniReader::new(
            "count.ini",
            ini.as_bytes(),
            IniLoadType::Overwrite,
        ))
        .expect("templates");
    sim.rules.thing_factory.post_process_load();
    sim
}

fn spawn(sim: &mut SimContext, name: &str) -> ObjectSlot {
    let id = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    sim.spawn_object(id, TEAM, Coord3D::default(), 0.0)
}

fn destroy(sim: &mut SimContext, slot: ObjectSlot) {
    sim.destroy_object(slot);
    sim.process_destroy_list();
}

#[test]
fn only_what_the_reference_counts_moves_the_frame() {
    let mut sim = scene();
    assert_eq!(sim.world.object_count_changed_frame, 0);

    sim.world.frame = 100;
    let tank = spawn(&mut sim, "Tank");
    assert_eq!(sim.world.object_count_changed_frame, 100);

    sim.world.frame = 110;
    let missile = spawn(&mut sim, "Missile");
    let rock = spawn(&mut sim, "Rock");
    assert_eq!(sim.world.object_count_changed_frame, 100, "creation");

    sim.world.frame = 120;
    destroy(&mut sim, missile);
    destroy(&mut sim, rock);
    assert_eq!(sim.world.object_count_changed_frame, 100, "destruction");

    sim.world.frame = 130;
    destroy(&mut sim, tank);
    assert_eq!(sim.world.object_count_changed_frame, 130);
}
