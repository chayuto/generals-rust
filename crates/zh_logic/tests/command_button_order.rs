//! `AIGroup::groupDoCommandButton` over `Object::doCommandButton`, as
//! `TEAM_USE_COMMANDBUTTON_ABILITY` runs it. The recorded evidence is
//! `docs/golden_vectors/GameCrc.json` (`golden_game_frames`): the group the
//! action forms stays in the game CRC.

use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::TeamId;
use zh_logic::ai::ai_group::{add, create_group};
use zh_logic::ai::command_button_order::group_do_command_button;
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::modules::module::CommandSourceType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const INI: &str = "\
Upgrade Upgrade_Test
  Type = PLAYER
  BuildCost = 300
  BuildTime = 10
End
CommandButton Research
  Command = PLAYER_UPGRADE
  Upgrade = Upgrade_Test
End
CommandButton Special
  Command = SPECIAL_POWER
End
CommandButton Guard
  Command = GUARD
End
CommandSet FactorySet
  1 = Research
End
Object Factory
  KindOf = STRUCTURE SELECTABLE
  CommandSet = FactorySet
  Body = StructureBody Tag_Body
    MaxHealth = 1000
  End
  Behavior = ProductionUpdate Tag_Production
  End
End
Object Hut
  KindOf = STRUCTURE SELECTABLE
  Body = StructureBody Tag_Body
    MaxHealth = 100
  End
  Behavior = ProductionUpdate Tag_Production
  End
End
";

const PLAYER: i32 = 1;
const TEAM: TeamId = TeamId(2);

#[test]
fn a_group_presses_a_button_on_each_member_that_can() {
    let mut loader = GameDataLoader::new();
    loader.load_bytes("button.ini", INI.as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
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
    sim.world.team_players.insert(TEAM, PLAYER);
    sim.world.player_default_teams.insert(PLAYER, TEAM);
    let player = sim.world.players.player_mut(PLAYER).expect("player");
    player.money.set_starting_cash(1000);
    let group = create_group(&mut sim);
    for (name, x) in [("Hut", 500.0), ("Factory", 600.0)] {
        let id = sim.rules.thing_factory.find_template_id(name).expect(name);
        let slot = sim.spawn_object(id, TEAM, Coord3D::new(x, 500.0, 0.0), 0.0);
        let id = sim.object(slot).expect(name).id;
        add(&mut sim, group, id);
    }
    let press = |sim: &mut SimContext, name: &str| {
        group_do_command_button(sim, group, name, CommandSourceType::FromScript)
    };

    assert!(press(&mut sim, "Guard").is_empty());
    assert!(press(&mut sim, "NoSuchButton").is_empty());
    assert_eq!(sim.money_of(PLAYER), 1000);
    assert_eq!(
        press(&mut sim, "Special"),
        vec!["Object::doCommandButton SPECIAL_POWER"; 2]
    );
    // Only the factory's command set has the upgrade, and it is queued once.
    assert!(press(&mut sim, "Research").is_empty());
    assert_eq!(sim.money_of(PLAYER), 700);
    assert!(press(&mut sim, "Research").is_empty());
    assert_eq!(sim.money_of(PLAYER), 700);
}
