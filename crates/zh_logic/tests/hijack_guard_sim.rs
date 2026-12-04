//! A guarding unit with `EnterGuard` and `HijackGuard` (the GLA hijacker,
//! `GLAInfantry.ini`) looks for an enemy vehicle it can hijack instead of something
//! to shoot (`AIGuardMachine::lookForInnerTarget`, `AIGuard.cpp`), and its inner
//! state enters it (`AIGuardInnerState::onEnter` with an `AIEnterState`). The world is
//! written below: no golden vector holds a guarding hijacker.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{ObjectId, Real, Relationship, TeamId, TRUE};
use zh_logic::ai::ai_state_machine::state_id;
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::modules::update::ai_update::{self, AiCall, AiCommandParms, AiCommandType, AiUpdate};
use zh_logic::modules::CommandSourceType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const HIJACKERS: TeamId = TeamId(1);
const DRIVERS: TeamId = TeamId(2);
const FRIENDS: TeamId = TeamId(3);

fn extent() -> Region3D {
    Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(400.0, 400.0, 100.0),
    }
}

fn object_ini(name: &str, kind: &str, locomotor: &str, extra: &str) -> String {
    format!(
        "Object {name}\n  KindOf = {kind}\n{extra}  Geometry = CYLINDER\n  \
         GeometryMajorRadius = 5.0\n  GeometryHeight = 10.0\n  VisionRange = 150\n  \
         Body = ActiveBody ModuleTag_Body\n    MaxHealth = 100\n    InitialHealth = 100\n  End\n  \
         Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 5\n  End\n  \
         Behavior = AIUpdateInterface ModuleTag_AI\n  End\n  \
         Locomotor = SET_NORMAL {locomotor}\nEnd\n"
    )
}

fn world() -> SimContext {
    let mut sim = SimContext::new();
    for (name, appearance) in [("Legs", "TWO_LEGS"), ("Treads", "TREADS")] {
        let mut locomotor = LocomotorTemplate::new();
        locomotor
            .parse_ini_block(&format!(
                "Locomotor {name}\n  Surfaces = GROUND\n  Appearance = {appearance}\n  \
                 Speed = 40\n  TurnRate = 360\n  Acceleration = 120\n  Braking = 120\n  \
                 MinSpeed = 0\nEnd\n"
            ))
            .expect("locomotor");
        locomotor.name = name.to_owned();
        sim.rules.locomotor_store.add_template(locomotor);
    }
    let hijack = "  EnterGuard = Yes\n  HijackGuard = Yes\n  \
                  Behavior = ConvertToHijackedVehicleCrateCollide ModuleTag_Hijack\n    \
                  RequiredKindOf = VEHICLE\n  End\n";
    let ini = object_ini("Hijacker", "SELECTABLE INFANTRY", "Legs", hijack)
        + &object_ini("Truck", "SELECTABLE VEHICLE", "Treads", "");
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.global_data.gravity = -1.0;
    sim.rules.global_data.partition_cell_size = 20.0;
    // `AIData.ini`'s guard ranges and scan rates; the constructor's are zero.
    let ai_data = &mut sim.rules.ai_data;
    ai_data.guard_inner_modifier_human = 1.8;
    ai_data.guard_outer_modifier_human = 2.2;
    ai_data.guard_inner_modifier_ai = 1.1;
    ai_data.guard_outer_modifier_ai = 1.333;
    ai_data.guard_enemy_scan_rate = 15;
    ai_data.guard_enemy_return_scan_rate = 30;
    ai_data.guard_chase_unit_frames = 300;
    for (player, team) in [(1, HIJACKERS), (2, DRIVERS), (3, FRIENDS)] {
        sim.world.player_default_teams.insert(player, team);
        sim.world.team_players.insert(team, player);
        sim.world.set_team_human(team, TRUE);
    }
    for (a, b, relation) in [
        (1, 2, Relationship::Enemies),
        (2, 1, Relationship::Enemies),
        (1, 3, Relationship::Allies),
        (3, 1, Relationship::Allies),
        (2, 3, Relationship::Enemies),
        (3, 2, Relationship::Enemies),
    ] {
        sim.world.set_player_relation(a, b, relation);
    }
    sim.init_partition(20.0, extent());
    sim.new_pathfind_map(&extent(), 12.0);
    sim
}

fn spawn(sim: &mut SimContext, name: &str, team: TeamId, x: Real) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    let slot = sim.spawn_object(template, team, Coord3D::default(), 0.0);
    sim.set_object_position(slot, &Coord3D::new(x, 200.0, 0.0));
    slot
}

fn ai_slot(sim: &SimContext, unit: ObjectSlot) -> ModuleSlot {
    sim.object(unit).and_then(|o| o.ai_slot).expect("AI")
}

fn ai(sim: &mut SimContext, unit: ObjectSlot) -> &mut AiUpdate {
    let ms = ai_slot(sim, unit);
    sim.resident_state_mut(ms)
        .and_then(|a| a.downcast_mut::<AiUpdate>())
        .expect("AIUpdate")
}

fn guard_here(sim: &mut SimContext, unit: ObjectSlot) {
    let ms = ai_slot(sim, unit);
    let ctx = sim.world.modules.meta(ms).context(ms);
    let mut parms = AiCommandParms::new(AiCommandType::GuardPosition, CommandSourceType::FromAi);
    parms.pos = *sim.object(unit).expect("unit").thing.get_position();
    ai_update::execute(sim, ctx, &AiCall::Command(parms));
}

fn id(sim: &SimContext, slot: ObjectSlot) -> ObjectId {
    sim.object(slot).expect("object").id
}

/// The guard machine's nemesis and goal object, while it runs.
fn guard_targets(sim: &mut SimContext, unit: ObjectSlot) -> Option<(ObjectId, ObjectId)> {
    let machine = ai(sim, unit).machine.guard.machine.as_ref()?;
    Some((machine.nemesis, machine.goal_object_id))
}

fn x(sim: &SimContext, unit: ObjectSlot) -> Real {
    sim.object(unit).expect("unit").thing.get_position().x
}

#[test]
fn a_guarding_hijacker_goes_for_the_enemy_vehicle_not_a_friendly_one() {
    let mut sim = world();
    let hijacker = spawn(&mut sim, "Hijacker", HIJACKERS, 200.0);
    // The friendly truck is the closer one; only the enemy's can be hijacked.
    let friendly = spawn(&mut sim, "Truck", FRIENDS, 170.0);
    let enemy = spawn(&mut sim, "Truck", DRIVERS, 260.0);
    for _ in 0..3 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    guard_here(&mut sim, hijacker);
    assert_eq!(
        ai(&mut sim, hijacker).machine.current_state_id(),
        state_id::GUARD
    );
    let start = x(&sim, hijacker);
    let mut found = None;
    for _ in 0..60 {
        run_frame(&mut sim, &mut NoFrameSeams);
        if let Some(targets) = guard_targets(&mut sim, hijacker) {
            if targets.0 != ObjectId::INVALID {
                found = Some(targets);
                break;
            }
        }
    }
    let enemy_id = id(&sim, enemy);
    assert_eq!(
        found,
        Some((enemy_id, enemy_id)),
        "the enemy truck is the nemesis and goal"
    );
    assert_ne!(found.map(|t| t.0), Some(id(&sim, friendly)));
    for _ in 0..30 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    assert!(
        x(&sim, hijacker) > start + 10.0,
        "the hijacker walks to the truck to enter it"
    );
}

#[test]
fn a_guarding_hijacker_with_no_enemy_vehicle_stays_put() {
    let mut sim = world();
    let hijacker = spawn(&mut sim, "Hijacker", HIJACKERS, 200.0);
    spawn(&mut sim, "Truck", FRIENDS, 230.0);
    for _ in 0..3 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    guard_here(&mut sim, hijacker);
    // The return state first walks to the guard spot's cell centre.
    for _ in 0..30 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    let start = x(&sim, hijacker);
    for _ in 0..90 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    assert_eq!(
        guard_targets(&mut sim, hijacker).map(|t| t.0),
        Some(ObjectId::INVALID),
        "nothing to hijack"
    );
    assert!((x(&sim, hijacker) - start).abs() < 1.0);
}
