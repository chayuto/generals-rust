//! The frame `GameLogic` holds for `getFrameObjectsChangedTriggerAreas`:
//! `Object::initObject` and `Object::~Object` set it for every object that is
//! neither a projectile nor inert, with no trigger area involved. A guard of an
//! area stops looking for targets a scan interval after that frame.
//!
//! Reference: `Object.cpp`, the end of `initObject` and the head of `~Object`. A
//! write watch on the member in the stock engine (`chosen_spots`) stopped in both
//! (frames 6544, 6550 and 6608).

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::TeamId;
use zh_logic::arena::{ObjectSlot, ThingTemplateId};
use zh_logic::sim::{SimApi, SimContext, SimView};

const OBJECTS: &str = "\
Object CountUnit
  KindOf = INFANTRY
End
Object CountShell
  KindOf = PROJECTILE
End
Object CountRock
  KindOf = INERT
End
";

fn world() -> SimContext {
    let mut sim = SimContext::new();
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
    sim
}

fn spawn(sim: &mut SimContext, name: &str, frame: u32) -> ObjectSlot {
    sim.world.frame = frame;
    let template = sim.rules.thing_factory.find_template(name).expect(name);
    let id = ThingTemplateId(u32::from(template.get_template_id()));
    sim.spawn_object(id, TeamId::INVALID, Coord3D::new(100.0, 100.0, 0.0), 0.0)
}

fn destroy(sim: &mut SimContext, slot: ObjectSlot, frame: u32) {
    sim.world.frame = frame;
    sim.destroy_object(slot);
    sim.process_destroy_list();
}

#[test]
fn creating_and_destroying_counted_objects_marks_the_trigger_area_frame() {
    let mut sim = world();
    let unit = spawn(&mut sim, "CountUnit", 10);
    assert_eq!(sim.frame_objects_changed_trigger_areas(), 10);
    let shell = spawn(&mut sim, "CountShell", 20);
    let rock = spawn(&mut sim, "CountRock", 21);
    assert_eq!(sim.frame_objects_changed_trigger_areas(), 10);

    destroy(&mut sim, shell, 30);
    destroy(&mut sim, rock, 31);
    assert_eq!(sim.frame_objects_changed_trigger_areas(), 10);
    destroy(&mut sim, unit, 40);
    assert_eq!(sim.frame_objects_changed_trigger_areas(), 40);
}
