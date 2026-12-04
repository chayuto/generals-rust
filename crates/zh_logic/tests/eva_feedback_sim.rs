//! What the simulation tells the player beside an event, the announcer's lines among them
//! (`TheEva->setShouldPlay` of vendor/GeneralsX `Object.cpp:4797`, `ProductionUpdate.cpp:880`,
//! `StealthDetectorUpdate.cpp:225`, `SabotageSupplyCenterCrateCollide.cpp:157`,
//! `SabotageSupplyDropzoneCrateCollide.cpp:167`). `SimWorld::radar_feedback` is a client log in
//! no CRC and no save; here it is read as the client reads it.

use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::TeamId;
use zh_logic::ai::ai_group::{add, create_group, queue_upgrade};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::modules::collide::crate_collide::sabotage_steal_cash;
use zh_logic::player::radar::RadarEventType;
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::sim::{RadarFeedback, SimApi, SimContext, SimView};

const INI: &str = "\
Upgrade Upgrade_Test
  Type = PLAYER
  BuildCost = 100
  BuildTime = 1
  DisplayName = UPGRADE:Test
  ResearchSound = TestResearchDone
  UnitSpecificSound = TestUnitSays
End
Upgrade Upgrade_Quiet
  Type = PLAYER
  BuildCost = 100
  BuildTime = 1
End
Upgrade Upgrade_Plain
  Type = PLAYER
  BuildCost = 100
  BuildTime = 1
  DisplayName = UPGRADE:Plain
End
CommandButton ResearchTest
  Command = PLAYER_UPGRADE
  Upgrade = Upgrade_Test
End
CommandButton ResearchQuiet
  Command = PLAYER_UPGRADE
  Upgrade = Upgrade_Quiet
End
CommandButton ResearchPlain
  Command = PLAYER_UPGRADE
  Upgrade = Upgrade_Plain
End
CommandSet FactorySet
  1 = ResearchTest
  2 = ResearchQuiet
  3 = ResearchPlain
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
Object Footman
  KindOf = INFANTRY SELECTABLE
  RadarPriority = UNIT
  Body = ActiveBody Tag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
End
Object Tank
  KindOf = VEHICLE SELECTABLE
  RadarPriority = UNIT
  Body = ActiveBody Tag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
End
Object Base
  KindOf = STRUCTURE MP_COUNT_FOR_VICTORY SELECTABLE
  RadarPriority = STRUCTURE
  Body = StructureBody Tag_Body
    MaxHealth = 100
  End
End
Object Wall
  KindOf = STRUCTURE SELECTABLE
  RadarPriority = STRUCTURE
  Body = StructureBody Tag_Body
    MaxHealth = 100
  End
End
Object Scanner
  KindOf = INFANTRY SELECTABLE
  VisionRange = 200
  Body = ActiveBody Tag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = StealthDetectorUpdate Tag_Detector
    DetectionRate = 100
    DetectionRange = 200
  End
End
Object Ghost
  KindOf = INFANTRY SELECTABLE
  Body = ActiveBody Tag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = StealthUpdate Tag_Stealth
    StealthDelay = 100
    EnemyDetectionEvaEvent = ENEMYBLACKLOTUSDETECTED
    OwnDetectionEvaEvent = OWNBLACKLOTUSDETECTED
  End
End
";

/// The local player's team and the other player's.
const MINE: TeamId = TeamId(2);
const THEIRS: TeamId = TeamId(3);

fn game() -> SimContext {
    let mut loader = GameDataLoader::new();
    loader.load_bytes("eva.ini", INI.as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    let mut sim = SimContext::new();
    sim.rules = loader.rules;
    sim.rules.global_data.partition_cell_size = 20.0;
    let extent = Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(2000.0, 2000.0, 100.0),
    };
    sim.init_partition(20.0, extent);
    sim.world.radar.configure_extent(&extent);
    for (team, player) in [(MINE, 1), (THEIRS, 2)] {
        sim.world.team_players.insert(team, player);
        sim.world.player_default_teams.insert(player, team);
    }
    sim.world.local_player_index = 1;
    sim
}

fn spawn(sim: &mut SimContext, name: &str, team: TeamId, x: f32) -> ObjectSlot {
    let id = sim.rules.thing_factory.find_template_id(name).expect(name);
    sim.spawn_object(id, team, Coord3D::new(x, 500.0, 0.0), 0.0)
}

fn evas(sim: &SimContext) -> Vec<&'static str> {
    sim.world
        .radar_feedback
        .iter()
        .filter_map(|f| match f {
            RadarFeedback::Eva { message } => Some(*message),
            _ => None,
        })
        .collect()
}

fn events_of(sim: &SimContext, kind: RadarEventType) -> usize {
    (0..64)
        .filter_map(|i| sim.world.radar.event(i))
        .filter(|e| e.event_type == kind)
        .count()
}

fn death_by(sim: &SimContext, killer: ObjectSlot) -> DamageInfo {
    let mut dmg = DamageInfo::default();
    dmg.input.source_id = sim.object(killer).expect("killer").id;
    dmg
}

#[test]
fn a_unit_or_building_the_local_player_loses_is_announced() {
    // `Object::onDie`: a structure that counts for victory is `BUILDINGLOST`, an infantry or a
    // vehicle `UNITLOST` with the fake radar event the space bar jumps to, anything else
    // nothing; not for a self inflicted death or an object of another player.
    let mut sim = game();
    let killer = spawn(&mut sim, "Footman", THEIRS, 900.0);
    let dmg = death_by(&sim, killer);
    sim.world.frame = 100;

    let base = spawn(&mut sim, "Base", MINE, 100.0);
    sim.radar_object_died(base, &dmg);
    assert_eq!(evas(&sim), ["BUILDINGLOST"]);
    assert_eq!(events_of(&sim, RadarEventType::Fake), 0);

    let wall = spawn(&mut sim, "Wall", MINE, 120.0);
    sim.radar_object_died(wall, &dmg);
    assert_eq!(evas(&sim), ["BUILDINGLOST"], "a wall counts for nothing");

    let footman = spawn(&mut sim, "Footman", MINE, 140.0);
    sim.radar_object_died(footman, &dmg);
    assert_eq!(evas(&sim), ["BUILDINGLOST", "UNITLOST"]);
    assert_eq!(events_of(&sim, RadarEventType::Fake), 1);

    // A vehicle too, once the fake event's rate limit is past.
    sim.world.frame = 1000;
    let tank = spawn(&mut sim, "Tank", MINE, 160.0);
    sim.radar_object_died(tank, &dmg);
    assert_eq!(evas(&sim), ["BUILDINGLOST", "UNITLOST", "UNITLOST"]);
    assert_eq!(events_of(&sim, RadarEventType::Fake), 2);

    // The unit's own damage (`selfInflicted`) and another player's units say nothing.
    let own = spawn(&mut sim, "Footman", MINE, 180.0);
    let by_itself = death_by(&sim, own);
    sim.radar_object_died(own, &by_itself);
    let enemy = spawn(&mut sim, "Tank", THEIRS, 200.0);
    sim.radar_object_died(enemy, &dmg);
    assert_eq!(evas(&sim).len(), 3);
}

#[test]
fn a_death_in_the_simulation_reaches_the_announcer_through_on_die() {
    let mut sim = game();
    let killer = spawn(&mut sim, "Footman", THEIRS, 900.0);
    let victim = spawn(&mut sim, "Footman", MINE, 100.0);
    let mut dmg = death_by(&sim, killer);
    dmg.input.amount = 1000.0;
    sim.attempt_damage(victim, &mut dmg);
    assert_eq!(evas(&sim), ["UNITLOST"]);
}

#[test]
fn the_supply_crates_announce_cash_stolen_or_a_sabotaged_building_to_the_victim() {
    // `SabotageSupplyCenterCrateCollide.cpp:157` and `:178`: with cash to take, the victim hears
    // `CASHSTOLEN`; with none, `BUILDINGSABOTAGED`; only the local player hears it.
    let mut sim = game();
    let saboteur = spawn(&mut sim, "Footman", THEIRS, 100.0);
    let centre = spawn(&mut sim, "Base", MINE, 120.0);
    sim.set_player_cash(1, 500);
    sim.set_player_cash(2, 0);
    sabotage_steal_cash(&mut sim, saboteur, centre, 200);
    assert_eq!((sim.money_of(1), sim.money_of(2)), (300, 200));
    assert_eq!(evas(&sim), ["CASHSTOLEN"]);

    // The last of the cash is taken (less than the asking amount) and still counts as stolen.
    sabotage_steal_cash(&mut sim, saboteur, centre, 1000);
    assert_eq!((sim.money_of(1), sim.money_of(2)), (0, 500));
    assert_eq!(evas(&sim), ["CASHSTOLEN", "CASHSTOLEN"]);

    // Nothing left to steal: the building sabotaged line instead.
    sabotage_steal_cash(&mut sim, saboteur, centre, 200);
    assert_eq!(evas(&sim), ["CASHSTOLEN", "CASHSTOLEN", "BUILDINGSABOTAGED"]);

    // A victim the local player does not view hears nothing.
    sim.world.local_player_index = 2;
    sabotage_steal_cash(&mut sim, saboteur, centre, 200);
    assert_eq!(evas(&sim).len(), 3);
}

#[test]
fn a_finished_upgrade_tells_the_local_player_and_raises_the_upgrade_radar_event() {
    // `ProductionUpdate.cpp:880`: for the local player's building and an upgrade with a display
    // name: the radar event, and the feedback the client turns into the message, the sounds
    // and `UPGRADECOMPLETE`.
    let mut sim = game();
    sim.set_player_cash(1, 1000);
    sim.set_player_cash(2, 1000);
    let factory = spawn(&mut sim, "Factory", MINE, 300.0);
    let rival = spawn(&mut sim, "Factory", THEIRS, 700.0);
    let key = |sim: &SimContext, name: &str| {
        sim.rules
            .upgrade_center
            .lookup_upgrade(name, &sim.rules.name_keys)
            .map(|u| u.upgrade_name_key())
            .expect(name)
    };
    let (test, quiet, plain) = (
        key(&sim, "Upgrade_Test"),
        key(&sim, "Upgrade_Quiet"),
        key(&sim, "Upgrade_Plain"),
    );
    for (slot, upgrade) in [(factory, test), (rival, test), (factory, quiet), (factory, plain)] {
        let group = create_group(&mut sim);
        let id = sim.object(slot).expect("factory").id;
        add(&mut sim, group, id);
        queue_upgrade(&mut sim, group, upgrade);
    }
    let mut seen = Vec::new();
    for _ in 0..400 {
        sim.world.frame += 1;
        sim.step_sleepy_updates();
        for f in &sim.world.radar_feedback {
            if let RadarFeedback::UpgradeComplete { upgrade, .. } = f {
                seen.push(*upgrade);
            }
        }
        sim.world.radar_feedback.clear();
    }
    // The rival's research and the upgrade without a display name make nothing; the other two
    // do, one after the other (the queue is a line).
    assert_eq!(seen, vec![test, plain]);
    assert_eq!(events_of(&sim, RadarEventType::Upgrade), 2);
}

#[test]
fn a_detector_that_reveals_a_stealth_unit_tells_both_players_with_the_units_eva_lines() {
    // `StealthDetectorUpdate.cpp:225` and `:271`: the detector's player (the local one) gets the
    // discovered sound, message and the unit's `EnemyDetectionEvaEvent`; with the other player
    // local, the revealed unit's player gets the neutralized ones and its `OwnDetectionEvaEvent`.
    for (local, expect, kind) in [
        (
            1,
            RadarFeedback::StealthDiscovered {
                eva: Some("ENEMYBLACKLOTUSDETECTED"),
            },
            RadarEventType::StealthDiscovered,
        ),
        (
            2,
            RadarFeedback::StealthNeutralized {
                eva: Some("OWNBLACKLOTUSDETECTED"),
            },
            RadarEventType::StealthNeutralized,
        ),
    ] {
        let mut sim = game();
        sim.world.local_player_index = local;
        let _detector = spawn(&mut sim, "Scanner", MINE, 300.0);
        let ghost = spawn(&mut sim, "Ghost", THEIRS, 340.0);
        sim.set_status(ghost, ObjectStatusType::Stealthed);
        sim.update_partition();
        for _ in 0..10 {
            sim.world.frame += 1;
            sim.step_sleepy_updates();
        }
        let stealth: Vec<_> = sim
            .world
            .radar_feedback
            .iter()
            .filter(|f| {
                matches!(
                    f,
                    RadarFeedback::StealthDiscovered { .. }
                        | RadarFeedback::StealthNeutralized { .. }
                )
            })
            .copied()
            .collect();
        assert_eq!(stealth, vec![expect], "local player {local}");
        assert_eq!(events_of(&sim, kind), 1, "local player {local}");
    }
}
