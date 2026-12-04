//! `Pathfinder::chooseBestLocomotorForPosition` where the simulation installs a
//! locomotor set itself (an object whose AI the port does not run): the first
//! locomotor that can move on the surfaces at the object's spot becomes current,
//! not simply the first of the set. A synthetic world, no retail data.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::TeamId;
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::combat::locomotor_set::LocomotorSetType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const TEAM: TeamId = TeamId(1);

fn world(with_map: bool) -> SimContext {
    let extent = Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(400.0, 400.0, 100.0),
    };
    let mut sim = SimContext::new();
    for (name, block) in [
        (
            "Boat",
            "Locomotor Boat\n  Surfaces = WATER\n  Appearance = HOVER\n  Speed = 20\nEnd\n",
        ),
        (
            "Wheels",
            "Locomotor Wheels\n  Surfaces = GROUND\n  Appearance = FOUR_WHEELS\n  Speed = 20\nEnd\n",
        ),
    ] {
        let mut locomotor = LocomotorTemplate::new();
        locomotor.parse_ini_block(block).expect("locomotor");
        locomotor.name = name.to_owned();
        sim.rules.locomotor_store.add_template(locomotor);
    }
    let ini = "Object Amphibian\n  KindOf = VEHICLE\n  \
               Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n  \
               Locomotor = SET_NORMAL Boat Wheels\nEnd\n";
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.world.player_default_teams.insert(1, TEAM);
    sim.world.team_players.insert(TEAM, 1);
    sim.init_partition(20.0, extent);
    if with_map {
        sim.new_pathfind_map(&extent, 12.0);
    }
    sim
}

fn chosen(with_map: bool) -> String {
    let mut sim = world(with_map);
    let template = sim
        .rules
        .thing_factory
        .find_template_id("Amphibian")
        .expect("template");
    let slot = sim.spawn_object(template, TEAM, Coord3D::new(100.0, 100.0, 0.0), 0.0);
    sim.ai_choose_locomotor_set(slot, LocomotorSetType::Normal);
    sim.object(slot)
        .and_then(|o| o.ai_locomotor.as_ref())
        .map(|l| l.template.name.clone())
        .expect("a locomotor")
}

#[test]
fn on_dry_ground_the_wheels_are_chosen_over_the_boat() {
    assert_eq!(chosen(true), "Wheels");
}

#[test]
fn without_a_pathfind_map_the_first_entry_stays() {
    assert_eq!(chosen(false), "Boat");
}
