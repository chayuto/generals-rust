//! `WanderAIUpdate` and `AnimationSteeringUpdate`, two behaviours that were module data only
//! (`docs/UNPORTED_INVENTORY.md` gap 12).
//!
//! `WanderAIUpdate::update` (vendor/GeneralsX `WanderAIUpdate.cpp`) draws two logic random
//! values and moves to the point when the unit is idle, then runs `AIUpdateInterface::update`
//! and never sleeps. `AnimationSteeringUpdate::update` (`AnimationSteeringUpdate.cpp`) walks the
//! turn animation states `CENTER_TO_LEFT` .. `RIGHT_TO_CENTER` from the physics' turning, waiting
//! `MinTransitionTime` between steps. Neither saves a member: each saves a version byte and
//! the update header (the wanderer's AI base follows its version).

use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{TeamId, TRUE};
use zh_common::xfer::{XferCrc, XferSave};
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::modules::update::ai_update::{AiUpdate, DerivedAi};
use zh_logic::modules::update::animation_steering_update::AnimationSteeringUpdate;
use zh_logic::modules::update::physics_update::{TURN_NEGATIVE, TURN_NONE, TURN_POSITIVE};
use zh_logic::rules::model_state::ModelConditionFlagType as Mc;
use zh_logic::sim::{SimApi, SimContext, SimView};

const INI: &str = "\
Object T_Wanderer
  KindOf = INFANTRY
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = WanderAIUpdate ModuleTag_AI
  End
End

Object T_Boat
  KindOf = VEHICLE
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = PhysicsBehavior ModuleTag_Physics
  End
  Behavior = AnimationSteeringUpdate ModuleTag_Steer
    MinTransitionTime = 100
  End
End
";

const NEUTRAL: TeamId = TeamId(3);
const OWNER: TeamId = TeamId(1);

fn world() -> SimContext {
    let mut loader = GameDataLoader::new();
    loader.load_bytes("fixture.ini", INI.as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    let mut sim = SimContext::new();
    sim.rules = loader.rules;
    sim.world.map_extent_hi = Coord3D::new(1000.0, 1000.0, 100.0);
    sim.init_partition(
        20.0,
        Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1000.0, 1000.0, 100.0),
        },
    );
    sim.world.neutral_team_id = NEUTRAL;
    for (player, team) in [NEUTRAL, OWNER].into_iter().enumerate() {
        sim.world.team_players.insert(team, player as i32);
        sim.world.player_default_teams.insert(player as i32, team);
    }
    sim.world.team_is_neutral.insert(NEUTRAL, TRUE);
    sim.world.local_player_index = 5;
    sim
}

fn spawn(sim: &mut SimContext, name: &str) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    sim.spawn_object(template, OWNER, Coord3D::new(100.0, 100.0, 0.0), 0.0)
}

#[test]
fn wander_draws_two_values_while_idle() {
    let mut sim = world();
    let unit = spawn(&mut sim, "T_Wanderer");
    let module = sim.object(unit).and_then(|o| o.ai_slot).expect("AI");
    let derived = sim
        .resident_state_mut(module)
        .and_then(|a| a.downcast_mut::<AiUpdate>())
        .map(|a| a.derived.clone());
    assert!(matches!(derived, Some(DerivedAi::Wander)));

    // The first update that runs finds the unit idle: two draws of -50..=50 (5..=50 in a
    // `retail-crc` build), whatever happens to the move after that.
    let before = sim.world.rng.clone();
    let mut expected = before.clone();
    let (low, high) = if cfg!(feature = "retail-crc") {
        (5, 50)
    } else {
        (-50, 50)
    };
    let _ = expected.get_game_logic_random_value(low, high);
    let _ = expected.get_game_logic_random_value(low, high);
    for frame in 0..4 {
        sim.world.frame = frame;
        sim.step_sleepy_updates();
        if sim.world.rng != before {
            break;
        }
    }
    assert!(sim.world.rng != before, "the wanderer never moved");
    assert_eq!(
        sim.world.rng, expected,
        "exactly two draws, x then y, in the reference's order"
    );
}

#[test]
fn wander_saves_a_version_byte_before_the_ai_base() {
    let mut sim = world();
    let unit = spawn(&mut sim, "T_Wanderer");
    let module = sim.object(unit).and_then(|o| o.ai_slot).expect("AI");
    let mut save = XferSave::new();
    let mut crc = XferCrc::new();
    sim.dispatch_module(module, |m, s, _| {
        m.xfer(&mut save, s).expect("xfer");
        m.crc(&mut crc);
    })
    .expect("dispatch");
    assert!(!save.as_bytes().is_empty());
    // The version of `WanderAIUpdate` comes first (`AIUpdateInterface::xfer` then follows).
    assert_eq!(save.as_bytes()[0], 1);
}

/// The slot of the object's `AnimationSteeringUpdate`.
fn steering_slot(sim: &mut SimContext, unit: ObjectSlot) -> ModuleSlot {
    let slots: Vec<ModuleSlot> = sim
        .object(unit)
        .expect("unit")
        .behaviors
        .iter()
        .map(|(slot, _)| *slot)
        .collect();
    for slot in slots {
        let found = sim
            .dispatch_module(slot, |m, _, _| {
                m.as_any()
                    .is_some_and(|a| a.downcast_ref::<AnimationSteeringUpdate>().is_some())
            })
            .unwrap_or(false);
        if found {
            return slot;
        }
    }
    panic!("no AnimationSteeringUpdate");
}

fn steering_anim(sim: &mut SimContext, slot: ModuleSlot) -> (Mc, u32) {
    sim.dispatch_module(slot, |m, _, _| {
        let s = m
            .as_any()
            .and_then(|a| a.downcast_ref::<AnimationSteeringUpdate>())
            .expect("steering");
        (s.current_turn_anim, s.next_transition_frame)
    })
    .expect("dispatch")
}

fn turn(sim: &mut SimContext, unit: ObjectSlot, turning: i32) {
    sim.object_mut(unit)
        .and_then(|o| o.physics.as_mut())
        .expect("physics")
        .turning = turning;
}

fn has(sim: &SimContext, unit: ObjectSlot, flag: Mc) -> bool {
    sim.object(unit)
        .expect("unit")
        .model_condition
        .test(flag.as_i32())
        != 0
}

fn run(sim: &mut SimContext, frame: u32) {
    sim.world.frame = frame;
    sim.step_sleepy_updates();
}

#[test]
fn steering_walks_the_turn_animation_states() {
    let mut sim = world();
    let unit = spawn(&mut sim, "T_Boat");
    let slot = steering_slot(&mut sim, unit);

    // `MinTransitionTime = 100` ms is 3 frames.
    run(&mut sim, 10);
    assert_eq!(steering_anim(&mut sim, slot).0, Mc::Invalid, "straight");

    // A negative turn starts a right turn and sets the delay.
    turn(&mut sim, unit, TURN_NEGATIVE);
    run(&mut sim, 11);
    assert_eq!(steering_anim(&mut sim, slot), (Mc::CenterToRight, 14));
    assert!(has(&sim, unit, Mc::CenterToRight));

    // Still inside the delay: nothing changes even though the turn ended.
    turn(&mut sim, unit, TURN_NONE);
    run(&mut sim, 13);
    assert_eq!(steering_anim(&mut sim, slot).0, Mc::CenterToRight);

    // Recentre once the delay has passed.
    run(&mut sim, 14);
    assert_eq!(steering_anim(&mut sim, slot), (Mc::RightToCenter, 17));
    assert!(!has(&sim, unit, Mc::CenterToRight));
    assert!(has(&sim, unit, Mc::RightToCenter));

    // While recentring a new turn is ignored until the delay is over and the turn is none.
    turn(&mut sim, unit, TURN_POSITIVE);
    run(&mut sim, 17);
    assert_eq!(steering_anim(&mut sim, slot).0, Mc::RightToCenter);
    turn(&mut sim, unit, TURN_NONE);
    run(&mut sim, 18);
    assert_eq!(steering_anim(&mut sim, slot), (Mc::Invalid, 18));
    assert!(!has(&sim, unit, Mc::RightToCenter));

    // A positive turn starts a left turn, and the way back is symmetric.
    turn(&mut sim, unit, TURN_POSITIVE);
    run(&mut sim, 19);
    assert_eq!(steering_anim(&mut sim, slot), (Mc::CenterToLeft, 22));
    turn(&mut sim, unit, TURN_NONE);
    run(&mut sim, 22);
    assert_eq!(steering_anim(&mut sim, slot), (Mc::LeftToCenter, 25));
    assert!(has(&sim, unit, Mc::LeftToCenter));
}

#[test]
fn steering_saves_only_its_version_and_update_header() {
    let mut sim = world();
    let unit = spawn(&mut sim, "T_Boat");
    let slot = steering_slot(&mut sim, unit);
    run(&mut sim, 10);
    turn(&mut sim, unit, TURN_NEGATIVE);
    run(&mut sim, 11);

    let save = |sim: &mut SimContext| {
        let mut save = XferSave::new();
        sim.dispatch_module(slot, |m, s, _| m.xfer(&mut save, s).expect("xfer"))
            .expect("dispatch");
        save.into_bytes()
    };
    let with_turn = save(&mut sim);
    // The turn state and the delay are not saved: the bytes are the same after the module has
    // gone back to straight.
    turn(&mut sim, unit, TURN_NONE);
    run(&mut sim, 14);
    run(&mut sim, 17);
    run(&mut sim, 18);
    assert_eq!(steering_anim(&mut sim, slot).0, Mc::Invalid);
    let straight = save(&mut sim);
    assert_eq!(with_turn[0], 1, "version");
    assert_eq!(with_turn.len(), straight.len());
}
