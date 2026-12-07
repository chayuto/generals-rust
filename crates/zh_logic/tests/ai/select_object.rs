//! `GameLogic::selectObject`
//! (`vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/System/GameLogic.cpp`):
//! for each player of the mask it makes an AI group holding the object, makes that the
//! player's selection (or adds it), and empties the group. The group ids it takes are
//! in the CRC: without them game `g1_014` numbered its later groups one lower than the
//! reference after a Spectre gunship (whose deployment selects the new ship) arrived.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{TeamId, FALSE, TRUE};
use zh_logic::sim::{prelude::*, RulesRegistry, SimContext};

fn world() -> SimContext {
    let mut rules = RulesRegistry::new();
    let ini = "Object SO_Hut\n  KindOf = SELECTABLE STRUCTURE\nEnd\n";
    rules
        .load_thing_templates_from_ini(&mut IniReader::new(
            "so.ini",
            ini.as_bytes(),
            IniLoadType::Overwrite,
        ))
        .expect("templates");
    rules.thing_factory.post_process_load();
    let mut sim = SimContext::new();
    sim.rules = rules;
    for player in [1, 2] {
        sim.world
            .player_default_teams
            .insert(player, TeamId(player));
        sim.add_player_team(TeamId(player), player);
    }
    sim
}

#[test]
fn each_player_of_the_mask_takes_a_group_id() {
    let mut sim = world();
    let tid = sim
        .rules
        .thing_factory
        .find_template_id("SO_Hut")
        .expect("template");
    let hut = sim.spawn_object(tid, TeamId(1), Coord3D::new(10.0, 10.0, 0.0), 0.0);
    let id = sim.world.objects.id_of(hut).expect("id").0 as u32;
    let next = |sim: &SimContext| sim.world.ai_groups.next_group_id;
    let selection = |sim: &SimContext, p| {
        sim.world
            .player_squads
            .get(&p)
            .map(|s| s.selection.ids.clone())
            .unwrap_or_default()
    };

    // A structure is not mass-selectable: only a new selection takes it.
    let before = next(&sim);
    sim.select_object(hut, FALSE, 0b10);
    assert_eq!(next(&sim), before, "no group for an add of a structure");
    assert!(selection(&sim, 1).is_empty());

    sim.select_object(hut, TRUE, 0b110);
    assert_eq!(next(&sim), before.wrapping_add(2), "one group per player");
    assert_eq!(selection(&sim, 1), vec![id]);
    assert_eq!(selection(&sim, 2), vec![id]);
    assert!(
        sim.world.ai_groups.list.is_empty(),
        "the groups are emptied and gone"
    );
    assert_eq!(sim.world.objects.get(hut).expect("hut").ai_group, None);
}
