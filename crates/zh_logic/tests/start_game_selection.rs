//! The end of `startNewGame` in a multiplayer game (`findAndSelectCommandCenter`):
//! each active player with a command center selects it, which forms a group and
//! destroys it again. The recorded evidence is `docs/golden_vectors/GameCrc.json`
//! (`golden_game_frames`), where the later groups' ids count these.

use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{ObjectId, TeamId};
use zh_logic::gamelogic::command_target::select_at_start;
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::gamelogic::game_logic::find_and_select_command_centers;
use zh_logic::sim::{SimApi, SimContext, SimView};

const INI: &str = "\
Object Center
  KindOf = STRUCTURE SELECTABLE COMMANDCENTER
  Body = StructureBody Tag_Body
    MaxHealth = 1000
  End
End
Object Hut
  KindOf = STRUCTURE SELECTABLE
  Body = StructureBody Tag_Body
    MaxHealth = 100
  End
End
";

fn spawn(sim: &mut SimContext, name: &str, player: i32) -> ObjectId {
    let team = TeamId(player + 10);
    sim.world.team_players.insert(team, player);
    sim.world.player_default_teams.insert(player, team);
    let id = sim.rules.thing_factory.find_template_id(name).expect(name);
    let slot = sim.spawn_object(id, team, Coord3D::new(500.0, 500.0, 0.0), 0.0);
    sim.object(slot).expect(name).id
}

#[test]
fn each_active_player_selects_a_command_center_and_uses_up_a_group_id() {
    let mut loader = GameDataLoader::new();
    loader.load_bytes("start.ini", INI.as_bytes(), IniLoadType::Overwrite);
    assert!(loader.report.failures.is_empty());
    let mut sim = SimContext::new();
    sim.rules = loader.rules;
    sim.rules.global_data.partition_cell_size = 20.0;
    sim.init_partition(
        20.0,
        Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(2000.0, 2000.0, 100.0),
        },
    );

    // Player 1 has two command centers, 2 only a hut, 3 observes, 4 is dead.
    spawn(&mut sim, "Hut", 1);
    let first = spawn(&mut sim, "Center", 1);
    let second = spawn(&mut sim, "Center", 1);
    spawn(&mut sim, "Hut", 2);
    spawn(&mut sim, "Center", 3);
    spawn(&mut sim, "Center", 4);
    let fifth = spawn(&mut sim, "Center", 5);
    sim.world.players.player_mut(3).expect("player").observer = true;
    sim.world.players.player_mut(4).expect("player").is_dead = true;

    let selections = find_and_select_command_centers(&mut sim);

    // The member list is newest first, so the later center is met first.
    assert_ne!(first, second);
    assert_eq!(selections, vec![(1, second), (5, fifth)]);
    assert_eq!(sim.world.ai_groups.next_group_id, 2);
    assert!(sim.world.ai_groups.list.is_empty());
    for id in [second, fifth] {
        let slot = sim.find_object(id).expect("center");
        assert_eq!(sim.object(slot).expect("center").ai_group, None);
    }

    select_at_start(&mut sim.world.player_squads, &selections);
    let squads = &sim.world.player_squads;
    assert_eq!(squads[&1].selection.ids, vec![second.0 as u32]);
    assert_eq!(squads[&5].selection.ids, vec![fifth.0 as u32]);
    assert_eq!(squads.len(), 2);
}
