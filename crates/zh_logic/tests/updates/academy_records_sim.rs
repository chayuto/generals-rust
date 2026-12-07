//! What a skirmish game records that only a save holds: the academy counts of a
//! structure a dozer finishes (`AcademyStats::recordProduction` in
//! `DozerAIUpdate.cpp`) and of a unit entering a tunnel network
//! (`TunnelContain::onContaining`), and the radar list order after an object's look
//! changes (`TheRadar->removeObject` and `addObject` in `StealthUpdate::changeVisualDisguise`
//! and `ConvertToCarBombCrateCollide::executeCrateBehavior`). The world is written below.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Int, TeamId};
use zh_logic::arena::ObjectSlot;
use zh_logic::sim::{prelude::*, SimContext};

const TEAM: TeamId = TeamId(1);
const PLAYER: Int = 1;

fn world() -> SimContext {
    let extent = Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(400.0, 400.0, 100.0),
    };
    let mut sim = SimContext::new();
    let body =
        "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n";
    let ini = format!(
        "Object SupplyCenter\n  KindOf = STRUCTURE IMMOBILE FS_SUPPLY_CENTER\n  \
         RadarPriority = STRUCTURE\n  Geometry = BOX\n  GeometryMajorRadius = 20\n  \
         GeometryMinorRadius = 20\n  GeometryHeight = 10\n{body}End\n\
         Object Rebel\n  KindOf = SELECTABLE INFANTRY\n  RadarPriority = UNIT\n  \
         Geometry = CYLINDER\n  GeometryMajorRadius = 4\n  GeometryHeight = 10\n{body}End\n"
    );
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.thing_factory.post_process_load();
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.add_player_team(TEAM, PLAYER);
    sim.init_partition(20.0, extent);
    sim
}

fn spawn(sim: &mut SimContext, name: &str, x: f32) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    let slot = sim.spawn_object(template, TEAM, Coord3D::default(), 0.0);
    sim.set_object_position(slot, &Coord3D::new(x, 200.0, 0.0));
    slot
}

fn academy(sim: &SimContext) -> &zh_logic::economy::academy_stats::AcademyStats {
    &sim.world.players.player(PLAYER).expect("player").academy
}

#[test]
fn a_finished_structure_and_a_tunnel_entry_reach_the_academy() {
    let mut sim = world();
    let center = spawn(&mut sim, "SupplyCenter", 100.0);
    let rebel = spawn(&mut sim, "Rebel", 200.0);
    assert_eq!(academy(&sim).supply_centers_built, 0);
    sim.record_structure_production(center);
    assert_eq!(academy(&sim).supply_centers_built, 1);
    assert_eq!(academy(&sim).units_entered_tunnel_network, 0);
    sim.record_unit_entered_tunnel_network(rebel);
    assert_eq!(academy(&sim).units_entered_tunnel_network, 1);
}

#[test]
fn an_object_whose_look_changes_is_linked_again_ahead_of_its_peers_on_the_radar() {
    let mut sim = world();
    let first = spawn(&mut sim, "Rebel", 100.0);
    let second = spawn(&mut sim, "Rebel", 200.0);
    let ids = |sim: &SimContext| -> Vec<i32> {
        let radar = &sim.world.radar;
        radar
            .local_object_list()
            .iter()
            .chain(radar.object_list())
            .map(|o| o.object_id())
            .collect()
    };
    let id =
        |sim: &SimContext, slot: ObjectSlot| sim.world.objects.get(slot).expect("o").id.0 as i32;
    let (a, b) = (id(&sim, first), id(&sim, second));
    // `linkRadarObject` puts an object ahead of the others of its priority.
    assert_eq!(ids(&sim), vec![b, a]);
    sim.radar_readd_object(first);
    assert_eq!(ids(&sim), vec![a, b], "the re-added object leads again");
}
