//! `AIGroup::groupDoSpecialPower` asks `ActionManager::canDoSpecialPower` (and its
//! location and object forms) with the source requirements, and
//! `groupOverrideSpecialPowerDestination` hands the spot to the special power
//! update whose overridable destination is active. A synthetic world, no retail
//! data.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::Coord3D;
use zh_common::types::{ObjectId, TeamId, UnsignedInt, FALSE, TRUE};
use zh_logic::ai::ai_group::{self, PowerTarget};
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::modules::update::particle_uplink_cannon_update::{
    ParticleUplinkCannonUpdate, STATUS_FIRING,
};
use zh_logic::sim::{SimApi, SimContext, SimView};

const POWERS: &str = "\
SpecialPower T_Launch
  Enum = SPECIAL_LAUNCH_BAIKONUR_ROCKET
  ReloadTime = 300
End
SpecialPower T_Daisy
  Enum = SPECIAL_DAISY_CUTTER
  ReloadTime = 300
End
SpecialPower T_Uplink
  Enum = SPECIAL_PARTICLE_UPLINK_CANNON
  ReloadTime = 300
End
";

const OBJECTS: &str = "\
Object T_Pad
  KindOf = STRUCTURE IMMOBILE
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = BaikonurLaunchPower ModuleTag_SP
    SpecialPowerTemplate = T_Launch
  End
End
Object T_Bomber
  KindOf = STRUCTURE IMMOBILE
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = BaikonurLaunchPower ModuleTag_SP
    SpecialPowerTemplate = T_Daisy
  End
End
Object T_Cannon
  KindOf = STRUCTURE IMMOBILE
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = ParticleUplinkCannonUpdate ModuleTag_Update
    SpecialPowerTemplate = T_Uplink
  End
End
";

const NEUTRAL: TeamId = TeamId(3);
const OWNER: TeamId = TeamId(1);

fn world() -> SimContext {
    let mut sim = SimContext::new();
    sim.rules
        .special_power_store
        .load_from_ini(
            &mut IniReader::new("sp.ini", POWERS.as_bytes(), IniLoadType::Overwrite),
            &sim.rules.science_store,
            &mut sim.rules.name_keys,
        )
        .expect("special powers");
    let mut reader = IniReader::new("object.ini", OBJECTS.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    let w = &mut sim.world;
    for (player, team) in [NEUTRAL, OWNER].into_iter().enumerate() {
        w.team_players.insert(team, player as i32);
        w.player_default_teams.insert(player as i32, team);
    }
    w.team_is_neutral.insert(NEUTRAL, TRUE);
    w.neutral_team_id = NEUTRAL;
    sim
}

fn spawn(sim: &mut SimContext, name: &str) -> (ObjectSlot, ObjectId) {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    let at = Coord3D {
        x: 100.0,
        y: 100.0,
        z: 0.0,
    };
    let slot = sim.spawn_object(template, OWNER, at, 0.0);
    (slot, sim.object(slot).expect("object").id)
}

fn power_id(sim: &SimContext, name: &str) -> UnsignedInt {
    sim.rules
        .special_power_store
        .find_special_power_template(name)
        .expect("power")
        .id()
}

/// The raw ready frame of the power module, after setting it to `set` if given.
fn ready_frame(
    sim: &mut SimContext,
    slot: ObjectSlot,
    power: UnsignedInt,
    set: Option<u32>,
) -> u32 {
    let module = sim.find_special_power_module(slot, power).expect("module");
    let mut frame = 0;
    sim.with_special_power_module(module, &mut |sp, sim, ctx| {
        if let Some(set) = set {
            sp.set_ready_frame(sim, ctx, set);
        }
        frame = sp.get_raw_ready_frame();
    });
    frame
}

fn order(sim: &mut SimContext, member: ObjectId, power: UnsignedInt, target: PowerTarget) {
    let group = ai_group::create_group(sim);
    ai_group::add(sim, group, member);
    ai_group::group_do_special_power(sim, group, power, target, 0);
    ai_group::destroy_group(sim, group);
}

#[test]
fn a_ready_power_fires_once_and_then_waits_for_its_recharge() {
    let mut sim = world();
    let (pad, pad_id) = spawn(&mut sim, "T_Pad");
    let launch = power_id(&sim, "T_Launch");
    assert_eq!(ready_frame(&mut sim, pad, launch, Some(0)), 0);

    order(&mut sim, pad_id, launch, PowerTarget::None);
    let after = ready_frame(&mut sim, pad, launch, None);
    assert!(after > sim.frame(), "the launch recharges");

    // Not charged: the second order does nothing.
    let mut count = sim.world.special_power_triggered_events.len();
    order(&mut sim, pad_id, launch, PowerTarget::None);
    assert_eq!(sim.world.special_power_triggered_events.len(), count);
    assert_eq!(ready_frame(&mut sim, pad, launch, None), after);

    // A launch may go anywhere, so the location form is allowed too.
    ready_frame(&mut sim, pad, launch, Some(0));
    count = sim.world.special_power_triggered_events.len();
    let location = Coord3D::new(50.0, 50.0, 0.0);
    let at = PowerTarget::Location {
        location,
        angle: 0.0,
        object_in_way: None,
    };
    order(&mut sim, pad_id, launch, at);
    assert_eq!(ready_frame(&mut sim, pad, launch, None), after);
    assert!(sim.world.special_power_triggered_events.len() >= count);
}

#[test]
fn a_power_that_needs_a_place_is_refused_without_one() {
    let mut sim = world();
    let (bomber, bomber_id) = spawn(&mut sim, "T_Bomber");
    let daisy = power_id(&sim, "T_Daisy");
    ready_frame(&mut sim, bomber, daisy, Some(0));
    order(&mut sim, bomber_id, daisy, PowerTarget::None);
    assert_eq!(ready_frame(&mut sim, bomber, daisy, None), 0);
    // Nor at an object: a daisy cutter is a location power.
    let (_, pad_id) = spawn(&mut sim, "T_Pad");
    order(&mut sim, bomber_id, daisy, PowerTarget::Object(pad_id));
    assert_eq!(ready_frame(&mut sim, bomber, daisy, None), 0);
}

#[test]
fn a_firing_cannon_takes_the_new_destination() {
    let mut sim = world();
    let (cannon, cannon_id) = spawn(&mut sim, "T_Cannon");
    let behaviors: Vec<ModuleSlot> = sim
        .object(cannon)
        .expect("cannon")
        .behaviors
        .iter()
        .map(|&(ms, _)| ms)
        .collect();
    let module = behaviors
        .into_iter()
        .find(|&ms| {
            sim.resident_state_mut(ms)
                .is_some_and(|s| s.downcast_mut::<ParticleUplinkCannonUpdate>().is_some())
        })
        .expect("cannon update");
    fn cannon_state(sim: &mut SimContext, module: ModuleSlot) -> &mut ParticleUplinkCannonUpdate {
        sim.resident_state_mut(module)
            .and_then(|s| s.downcast_mut::<ParticleUplinkCannonUpdate>())
            .expect("cannon state")
    }
    let to = Coord3D::new(70.0, 80.0, 0.0);
    let group = ai_group::create_group(&mut sim);
    ai_group::add(&mut sim, group, cannon_id);

    // Idle: no overridable destination is active.
    ai_group::group_override_special_power_destination(&mut sim, group, 0, &to);
    assert_eq!(cannon_state(&mut sim, module).manual_target_mode, FALSE);

    cannon_state(&mut sim, module).status = STATUS_FIRING;
    ai_group::group_override_special_power_destination(&mut sim, group, 0, &to);
    let state = cannon_state(&mut sim, module);
    assert_eq!(state.manual_target_mode, TRUE);
    assert_eq!(state.override_target_destination, to);
}
