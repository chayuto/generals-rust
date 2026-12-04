//! `ActiveBody::estimateDamage` for a `KILL_GARRISONED` weapon counts only a container that
//! can be garrisoned and is not immune to clear-building attacks
//! (vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Body/ActiveBody.cpp:293).
//! A transport with someone inside is no target for it: a microwave tank facing a combat
//! bike with a rider finds no shot, and does not leave its march to attack it.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{TeamId, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::rules::combat_types::DamageType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const TEAM: TeamId = TeamId(1);

fn world() -> SimContext {
    let extent = Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(400.0, 400.0, 100.0),
    };
    let mut sim = SimContext::new();
    let body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 1000\n    InitialHealth = 1000\n  End\n";
    let ini = format!(
        "Object Soldier\n  KindOf = SELECTABLE INFANTRY\n  TransportSlotCount = 1\n{body}End\n\
         Object House\n  KindOf = STRUCTURE IMMOBILE\n{body}  \
         Behavior = GarrisonContain ModuleTag_Contain\n    ContainMax = 5\n    \
         AllowInsideKindOf = INFANTRY\n  End\nEnd\n\
         Object Truck\n  KindOf = SELECTABLE VEHICLE TRANSPORT\n{body}  \
         Behavior = TransportContain ModuleTag_Contain\n    ContainMax = 5\n    \
         AllowInsideKindOf = INFANTRY\n  End\nEnd\n"
    );
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.world.player_default_teams.insert(1, TEAM);
    sim.world.team_players.insert(TEAM, 1);
    sim.world.set_team_human(TEAM, TRUE);
    sim.init_partition(20.0, extent);
    sim
}

fn spawn(sim: &mut SimContext, name: &str) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    sim.spawn_object(template, TEAM, Coord3D::default(), 0.0)
}

fn estimate(sim: &SimContext, target: ObjectSlot) -> f32 {
    let mut info = DamageInfo::default();
    info.input.damage_type = DamageType::KillGarrisoned;
    info.input.amount = 2.0;
    sim.estimate_object_damage(target, &info)
}

#[test]
fn only_a_garrisonable_container_with_occupants_can_be_hit() {
    let mut sim = world();
    let house = spawn(&mut sim, "House");
    let truck = spawn(&mut sim, "Truck");
    assert_eq!(estimate(&sim, house), 0.0, "an empty house");
    assert_eq!(estimate(&sim, truck), 0.0, "an empty truck");
    let in_house = spawn(&mut sim, "Soldier");
    let in_truck = spawn(&mut sim, "Soldier");
    sim.contain_add(house, in_house);
    sim.contain_add(truck, in_truck);
    assert_eq!(estimate(&sim, house), 1.0, "a garrisoned house");
    assert_eq!(estimate(&sim, truck), 0.0, "a transport is not garrisonable");
}
