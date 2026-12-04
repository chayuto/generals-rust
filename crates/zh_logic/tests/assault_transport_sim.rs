//! `AssaultTransportAIUpdate` (the Troop Crawler): ordered to attack, the transport
//! drives into range, its deploy weapon starts the assault, its healthy passengers
//! get out and fight and a wounded one is called back in. Also the save of the
//! module, and the attack priority set a script gives it (`setAttackInfo`, which
//! the `AssaultTransport` and `Wander` AI take as any other). No vectors hold this;
//! the world and its rules are written below.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{ObjectId, Relationship, TeamId, FALSE, TRUE};
use zh_common::xfer::{XferLoad, XferSave};
use zh_logic::ai::ai::AttackPriorityInfo;
use zh_logic::arena::{ModuleSlot, ObjectSlot};
use zh_logic::combat::damage::DamageInfo;
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::modules::update::ai_update::{
    self, AiCall, AiCommandParms, AiCommandType, AiUpdate, DerivedAi,
};
use zh_logic::modules::update::assault_transport_ai_update::AssaultTransportAi;
use zh_logic::modules::CommandSourceType;
use zh_logic::object::weapon::{WeaponTemplate, NO_MAX_SHOTS_LIMIT};
use zh_logic::rules::combat_types::DamageType;
use zh_logic::sim::{SimApi, SimContext, SimView};

const ATTACKERS: TeamId = TeamId(1);
const DEFENDERS: TeamId = TeamId(2);

fn world() -> SimContext {
    let extent = Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(400.0, 400.0, 100.0),
    };
    let mut sim = SimContext::new();
    for (name, block) in [
        (
            "Legs",
            "Locomotor Legs\n  Surfaces = GROUND\n  Appearance = TWO_LEGS\n  Speed = 30\n  \
             TurnRate = 360\n  Acceleration = 120\n  Braking = 120\n  MinSpeed = 0\nEnd\n",
        ),
        (
            "Wheels",
            "Locomotor Wheels\n  Surfaces = GROUND\n  Appearance = FOUR_WHEELS\n  Speed = 40\n  \
             TurnRate = 180\n  Acceleration = 80\n  Braking = 80\n  MinSpeed = 0\nEnd\n",
        ),
    ] {
        let mut locomotor = LocomotorTemplate::new();
        locomotor.parse_ini_block(block).expect("locomotor");
        locomotor.name = name.to_owned();
        sim.rules.locomotor_store.add_template(locomotor);
    }
    for block in [
        "Weapon Rifle\n  PrimaryDamage = 10\n  PrimaryDamageRadius = 0\n  AttackRange = 80\n  \
         DelayBetweenShots = 300\n  DamageType = SMALL_ARMS\n  DeathType = NORMAL\n  \
         WeaponSpeed = 999999\n  AntiGround = Yes\nEnd\n",
        "Weapon Deploy\n  PrimaryDamage = 0\n  PrimaryDamageRadius = 0\n  AttackRange = 120\n  \
         DelayBetweenShots = 300\n  DamageType = DEPLOY\n  DeathType = NORMAL\n  \
         WeaponSpeed = 999999\n  AntiGround = Yes\nEnd\n",
    ] {
        let mut weapon = WeaponTemplate::new();
        weapon.parse_ini_block(block).expect("weapon");
        sim.rules.weapon_store.add_template(weapon);
    }
    let body = |hp: u32| {
        format!("  Body = ActiveBody ModuleTag_Body\n    MaxHealth = {hp}\n    InitialHealth = {hp}\n  End\n")
    };
    let ini = format!(
        "Object Soldier\n  KindOf = SELECTABLE INFANTRY CAN_ATTACK\n  TransportSlotCount = 1\n  \
         Geometry = CYLINDER\n  GeometryMajorRadius = 4\n  GeometryHeight = 10\n  VisionRange = 150\n\
         {soldier}  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 5\n  End\n  \
         Behavior = AIUpdateInterface ModuleTag_AI\n  End\n  Locomotor = SET_NORMAL Legs\n  \
         WeaponSet\n    Conditions = None\n    Weapon = PRIMARY Rifle\n  End\nEnd\n\
         Object Crawler\n  KindOf = SELECTABLE VEHICLE TRANSPORT CAN_ATTACK\n  \
         Geometry = BOX\n  GeometryMajorRadius = 10\n  GeometryMinorRadius = 6\n  GeometryHeight = 10\n  \
         VisionRange = 200\n{crawler}  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 50\n  End\n  \
         Behavior = AssaultTransportAIUpdate ModuleTag_AI\n    MembersGetHealedAtLifeRatio = 0.5\n  End\n  \
         Behavior = TransportContain ModuleTag_Contain\n    Slots = 5\n    \
         AllowInsideKindOf = INFANTRY\n  End\n  Locomotor = SET_NORMAL Wheels\n  \
         WeaponSet\n    Conditions = None\n    Weapon = PRIMARY Deploy\n  End\nEnd\n\
         Object Wanderer\n  KindOf = SELECTABLE INFANTRY\n  Geometry = CYLINDER\n  \
         GeometryMajorRadius = 4\n  GeometryHeight = 10\n{soldier}  \
         Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 5\n  End\n  \
         Behavior = WanderAIUpdate ModuleTag_AI\n  End\n  Locomotor = SET_NORMAL Legs\nEnd\n\
         Object Dummy\n  KindOf = SELECTABLE VEHICLE\n  Geometry = CYLINDER\n  \
         GeometryMajorRadius = 7\n  GeometryHeight = 10\n{dummy}End\n",
        soldier = body(100),
        crawler = body(500),
        dummy = body(100000),
    );
    let mut reader = IniReader::new("object.ini", ini.as_bytes(), IniLoadType::Overwrite);
    sim.rules
        .load_thing_templates_from_ini(&mut reader)
        .expect("templates");
    sim.rules.global_data.partition_cell_size = 20.0;
    for (player, team) in [(1, ATTACKERS), (2, DEFENDERS)] {
        sim.world.player_default_teams.insert(player, team);
        sim.world.team_players.insert(team, player);
        sim.world.set_team_human(team, TRUE);
    }
    for pair in [(1, 2), (2, 1)] {
        sim.world
            .set_player_relation(pair.0, pair.1, Relationship::Enemies);
    }
    sim.init_partition(20.0, extent);
    sim.new_pathfind_map(&extent, 12.0);
    sim
}

fn spawn(sim: &mut SimContext, name: &str, team: TeamId, x: f32, y: f32) -> ObjectSlot {
    let template = sim
        .rules
        .thing_factory
        .find_template_id(name)
        .expect("template");
    let slot = sim.spawn_object(template, team, Coord3D::default(), 0.0);
    sim.set_object_position(slot, &Coord3D::new(x, y, 0.0));
    slot
}

fn ai_slot(sim: &SimContext, slot: ObjectSlot) -> ModuleSlot {
    sim.object(slot).and_then(|o| o.ai_slot).expect("AI")
}

fn ai(sim: &mut SimContext, slot: ObjectSlot) -> &mut AiUpdate {
    let ms = ai_slot(sim, slot);
    sim.world
        .modules
        .payload_mut(ms)
        .and_then(|m| m.as_any_mut())
        .and_then(|a| a.downcast_mut::<AiUpdate>())
        .expect("AIUpdateInterface")
}

fn assault(sim: &mut SimContext, slot: ObjectSlot) -> &mut AssaultTransportAi {
    match &mut ai(sim, slot).derived {
        DerivedAi::AssaultTransport(a) => a,
        _ => panic!("not an assault transport"),
    }
}

fn contained(sim: &SimContext, slot: ObjectSlot) -> bool {
    sim.object(slot).is_some_and(|o| o.contained_by.is_some())
}

/// A crawler with two soldiers inside, ordered by its player to attack the dummy.
fn assault_under_way(sim: &mut SimContext) -> (ObjectSlot, [ObjectSlot; 2], ObjectSlot) {
    let crawler = spawn(sim, "Crawler", ATTACKERS, 60.0, 200.0);
    let soldiers = [
        spawn(sim, "Soldier", ATTACKERS, 30.0, 180.0),
        spawn(sim, "Soldier", ATTACKERS, 30.0, 220.0),
    ];
    let dummy = spawn(sim, "Dummy", DEFENDERS, 300.0, 200.0);
    for soldier in soldiers {
        sim.contain_add(crawler, soldier);
    }
    for _ in 0..3 {
        run_frame(sim, &mut NoFrameSeams);
    }
    let mut parms = AiCommandParms::new(AiCommandType::AttackObject, CommandSourceType::FromPlayer);
    parms.obj = Some(sim.object(dummy).expect("dummy").id);
    parms.int_value = NO_MAX_SHOTS_LIMIT;
    let ms = ai_slot(sim, crawler);
    let ctx = sim.world.modules.meta(ms).context(ms);
    ai_update::execute(sim, ctx, &AiCall::Command(parms));
    (crawler, soldiers, dummy)
}

#[test]
fn the_crawler_sends_its_healthy_soldiers_out_and_calls_a_wounded_one_back() {
    let mut sim = world();
    let (crawler, soldiers, dummy) = assault_under_way(&mut sim);
    assert_eq!(assault(&mut sim, crawler).is_attack_object, TRUE);

    let mut out_at = None;
    for frame in 0..600 {
        run_frame(&mut sim, &mut NoFrameSeams);
        if soldiers.iter().all(|&s| !contained(&sim, s)) {
            out_at = Some(frame);
            break;
        }
    }
    assert!(out_at.is_some(), "the soldiers got out to fight");
    let own = assault(&mut sim, crawler).clone();
    assert_eq!(own.current_members, 2);
    let ids: Vec<ObjectId> = soldiers
        .iter()
        .map(|&s| sim.object(s).unwrap().id)
        .collect();
    for id in &ids {
        assert!(own.member_ids[..2].contains(id));
    }
    assert_eq!(own.designated_target, sim.object(dummy).unwrap().id);
    for soldier in soldiers {
        assert_eq!(
            ai(&mut sim, soldier).allowed_to_chase,
            TRUE,
            "members may chase"
        );
    }
    for _ in 0..240 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    assert!(sim.object_health(dummy) < 100000.0, "the soldiers fired");

    // Wounded below half: called back into the crawler to heal.
    let mut damage = DamageInfo::default();
    damage.input.amount = 60.0;
    damage.input.damage_type = DamageType::Explosion;
    sim.attempt_damage(soldiers[0], &mut damage);
    let mut back = false;
    for _ in 0..600 {
        run_frame(&mut sim, &mut NoFrameSeams);
        if contained(&sim, soldiers[0]) {
            back = true;
            break;
        }
    }
    assert!(back, "the wounded soldier came back in");
    let own = assault(&mut sim, crawler).clone();
    let slot = own.member_ids[..2]
        .iter()
        .position(|&id| id == ids[0])
        .expect("still a member");
    // The reference marks a member as healing only when it first joins wounded.
    assert_eq!(own.member_healing[slot], FALSE);
    assert!(!contained(&sim, soldiers[1]), "the healthy one fights on");
    // Not healthy, so not sent out again.
    for _ in 0..60 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    assert!(contained(&sim, soldiers[0]));
}

/// The module's save (the base, then the members) loads into another crawler and
/// saves the same bytes again.
#[test]
fn the_assault_transport_module_saves_and_loads() {
    let mut sim = world();
    let (crawler, soldiers, _) = assault_under_way(&mut sim);
    for _ in 0..600 {
        run_frame(&mut sim, &mut NoFrameSeams);
        if soldiers.iter().all(|&s| !contained(&sim, s)) {
            break;
        }
    }
    assert_eq!(assault(&mut sim, crawler).current_members, 2);
    let other = spawn(&mut sim, "Crawler", ATTACKERS, 60.0, 300.0);
    run_frame(&mut sim, &mut NoFrameSeams);

    let save = |sim: &mut SimContext, slot: ObjectSlot| {
        let ms = ai_slot(sim, slot);
        sim.dispatch_module(ms, |m, sim, _| {
            let mut save = XferSave::new();
            m.xfer(&mut save, sim).expect("save");
            save.as_bytes().to_vec()
        })
        .expect("dispatch")
    };
    let bytes = save(&mut sim, crawler);
    let ms = ai_slot(&sim, other);
    sim.dispatch_module(ms, |m, sim, _| {
        m.xfer(&mut XferLoad::new(&bytes), sim).expect("load");
    })
    .expect("dispatch");
    assert_eq!(save(&mut sim, other), bytes);
    let a = assault(&mut sim, crawler).clone();
    let b = assault(&mut sim, other).clone();
    assert_eq!(a.member_ids, b.member_ids);
    assert_eq!(a.member_healing, b.member_healing);
    assert_eq!(a.new_member, b.new_member);
    assert_eq!(a.designated_target, b.designated_target);
    assert_eq!(a.is_attack_object, b.is_attack_object);
    assert_eq!(
        b.new_occupants_are_new_members,
        a.new_occupants_are_new_members
    );
}

/// `TEAM_APPLY_ATTACK_PRIORITY_SET` gives every member's `AIUpdateInterface` the
/// set (`setAttackInfo`); the assault transport and the wanderer are such
/// interfaces, and their targeting reads it.
#[test]
fn an_attack_priority_set_reaches_the_assault_transport_and_wander_ai() {
    let mut sim = world();
    let crawler = spawn(&mut sim, "Crawler", ATTACKERS, 60.0, 200.0);
    let wanderer = spawn(&mut sim, "Wanderer", ATTACKERS, 60.0, 100.0);
    let dummy = spawn(&mut sim, "Dummy", DEFENDERS, 300.0, 200.0);
    run_frame(&mut sim, &mut NoFrameSeams);
    sim.world.attack_priorities.push(AttackPriorityInfo {
        name: "Set".to_string(),
        default_priority: 7,
        priorities: Default::default(),
    });
    for unit in [crawler, wanderer] {
        assert_eq!(sim.ai_attack_priority(unit, dummy), None, "no set yet");
        // What `set_team_attack_priority` does to each member's AI.
        let module = sim
            .world
            .modules
            .payload_mut(ai_slot(&sim, unit))
            .and_then(|m| m.as_any_mut())
            .and_then(|a| a.downcast_mut::<AiUpdate>());
        module.expect("an AIUpdateInterface").attack_info = "Set".to_owned();
        assert_eq!(sim.ai_attack_priority(unit, dummy), Some(7));
    }
    assert!(matches!(ai(&mut sim, wanderer).derived, DerivedAi::Wander));
    assert_eq!(assault(&mut sim, crawler).is_attack_move, FALSE);
}
