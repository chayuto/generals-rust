//! A garrisoned soldier ordered to attack takes the fire point nearest the target and
//! shoots from there: the attack states and the weapon choice ask the container. The
//! points and the range answer are held to the reference by
//! `golden_garrison_fire_points.rs`.

use zh_common::ini::{IniLoadType, IniReader};
use zh_common::math::{Coord3D, Matrix3D, Region3D};
use zh_common::types::{ObjectId, Relationship, TeamId, TRUE};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::locomotor::LocomotorTemplate;
use zh_logic::gamelogic::frame::{run_frame, NoFrameSeams};
use zh_logic::modules::update::ai_update::{self, AiCall, AiCommandParms, AiCommandType};
use zh_logic::modules::CommandSourceType;
use zh_logic::object::weapon::{WeaponTemplate, NO_MAX_SHOTS_LIMIT};
use zh_logic::object::weapon_set::{able_to_use_weapon_against_target, CanAttackResult};
use zh_logic::sim::{SimApi, SimContext, SimView};

const ATTACKERS: TeamId = TeamId(1);
const DEFENDERS: TeamId = TeamId(2);

fn world() -> SimContext {
    let extent = Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(400.0, 400.0, 100.0),
    };
    let mut sim = SimContext::new();
    let mut locomotor = LocomotorTemplate::new();
    locomotor
        .parse_ini_block(
            "Locomotor Legs\n  Surfaces = GROUND\n  Appearance = TWO_LEGS\n  Speed = 40\n  \
             TurnRate = 360\n  Acceleration = 120\n  Braking = 120\n  MinSpeed = 0\nEnd\n",
        )
        .expect("locomotor");
    locomotor.name = "Legs".to_owned();
    sim.rules.locomotor_store.add_template(locomotor);
    let mut rifle = WeaponTemplate::new();
    rifle
        .parse_ini_block(
            "Weapon Rifle\n  PrimaryDamage = 15\n  PrimaryDamageRadius = 0\n  AttackRange = 80\n  \
             DelayBetweenShots = 400\n  DamageType = SMALL_ARMS\n  DeathType = NORMAL\n  \
             WeaponSpeed = 999999\n  AntiGround = Yes\nEnd\n",
        )
        .expect("weapon");
    sim.rules.weapon_store.add_template(rifle);
    let body = "  Body = ActiveBody ModuleTag_Body\n    MaxHealth = 1000\n    InitialHealth = 1000\n  End\n";
    let ini = format!(
        "Object Soldier\n  KindOf = SELECTABLE INFANTRY CAN_ATTACK\n  TransportSlotCount = 1\n  \
         Geometry = CYLINDER\n  GeometryMajorRadius = 4\n  GeometryHeight = 10\n  VisionRange = 150\n\
         {body}  Behavior = PhysicsBehavior ModuleTag_Phys\n    Mass = 5\n  End\n  \
         Behavior = AIUpdateInterface ModuleTag_AI\n  End\n  Locomotor = SET_NORMAL Legs\n  \
         WeaponSet\n    Conditions = None\n    Weapon = PRIMARY Rifle\n  End\nEnd\n\
         Object House\n  KindOf = STRUCTURE IMMOBILE\n  Geometry = CYLINDER\n  \
         GeometryMajorRadius = 15\n  GeometryHeight = 10\n{body}  \
         Behavior = GarrisonContain ModuleTag_Contain\n    ContainMax = 5\n    \
         AllowInsideKindOf = INFANTRY\n  End\nEnd\n\
         Object Bunker\n  KindOf = STRUCTURE IMMOBILE\n  Geometry = CYLINDER\n  \
         GeometryMajorRadius = 15\n  GeometryHeight = 10\n{body}  \
         Behavior = GarrisonContain ModuleTag_Contain\n    ContainMax = 5\n    \
         IsEnclosingContainer = No\n    AllowInsideKindOf = INFANTRY\n  End\nEnd\n\
         Object Dummy\n  KindOf = SELECTABLE VEHICLE\n  Geometry = CYLINDER\n  \
         GeometryMajorRadius = 7\n  GeometryHeight = 10\n{body}End\n"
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

#[test]
fn a_garrisoned_soldier_fires_from_the_point_facing_the_target() {
    let mut sim = world();
    let points = [[-12.0, 0.0], [12.0, 0.0]].map(|[x, y]: [f32; 2]| {
        let mut m = Matrix3D::identity();
        m.rows[0][3] = x;
        m.rows[1][3] = y;
        m
    });
    sim.world.pristine_bones.insert(
        ("House".to_owned(), "FIREPOINT+garrisoned".to_owned()),
        points.to_vec(),
    );
    let house = spawn(&mut sim, "House", ATTACKERS, 200.0, 200.0);
    let soldier = spawn(&mut sim, "Soldier", ATTACKERS, 100.0, 200.0);
    // In range from the near point (80 + radii from x = 212) only.
    let victim = spawn(&mut sim, "Dummy", DEFENDERS, 296.0, 200.0);
    sim.contain_add(house, soldier);
    for _ in 0..3 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }

    let at = *sim.object(victim).expect("victim").thing.get_position();
    assert_eq!(
        able_to_use_weapon_against_target(
            &sim,
            soldier,
            0,
            Some(victim),
            &at,
            CommandSourceType::FromPlayer,
        ),
        CanAttackResult::Possible,
        "the range is measured from the fire point"
    );

    // The port's attack states ask first whether the soldier reaches from where it
    // stands, so bring the target into reach of the structure centre too (this
    // approach test has no vector).
    sim.set_object_position(victim, &Coord3D::new(270.0, 200.0, 0.0));
    for _ in 0..3 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    let victim_id: ObjectId = sim.object(victim).expect("victim").id;
    let slot = sim.object(soldier).and_then(|o| o.ai_slot).expect("AI");
    let mut parms = AiCommandParms::new(AiCommandType::AttackObject, CommandSourceType::FromPlayer);
    parms.obj = Some(victim_id);
    parms.int_value = NO_MAX_SHOTS_LIMIT;
    let ctx = sim.world.modules.meta(slot).context(slot);
    ai_update::execute(&mut sim, ctx, &AiCall::Command(parms));
    for _ in 0..60 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }

    let health = sim.object_health(victim);
    assert!(health < 1000.0, "the soldier fired: {health}");
    let stood = sim.object(soldier).expect("soldier").thing.get_position();
    assert_eq!((stood.x, stood.y), (212.0, 200.0));
}

/// `GarrisonContain::loadStationGarrisonPoints`: a garrison that does not enclose its
/// occupants keeps each at a `STATION` bone of the art, in the order they came (found in
/// game g1_023, where the occupant was left at the door instead).
#[test]
fn a_soldier_in_an_open_garrison_stands_at_a_station_bone() {
    let mut sim = world();
    let stations = [[6.0, 3.0], [-6.0, 3.0]].map(|[x, y]: [f32; 2]| {
        let mut m = Matrix3D::identity();
        m.rows[0][3] = x;
        m.rows[1][3] = y;
        m
    });
    sim.world.pristine_bones.insert(
        ("Bunker".to_owned(), "STATION+garrisoned".to_owned()),
        stations.to_vec(),
    );
    let bunker = spawn(&mut sim, "Bunker", ATTACKERS, 200.0, 200.0);
    let first = spawn(&mut sim, "Soldier", ATTACKERS, 100.0, 200.0);
    let second = spawn(&mut sim, "Soldier", ATTACKERS, 100.0, 220.0);
    sim.contain_add(bunker, first);
    sim.contain_add(bunker, second);
    for _ in 0..3 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    let at = |slot| {
        let p = sim.object(slot).expect("object").thing.get_position();
        (p.x, p.y)
    };
    assert_eq!(at(first), (206.0, 203.0));
    assert_eq!(at(second), (194.0, 203.0));
}

/// `WeaponSet::getAbleToUseWeaponAgainstTarget` asks
/// `isSourceObjectWithGoalPositionWithinAttackRange` (the range as it is) of a garrisoned
/// soldier, not `isGoalPosWithinAttackRange`, which holds back a quarter of a pathfind
/// cell. A target a hair inside the range is therefore a legal shot (found in game
/// g1_016, where the port saw an enemy as out of reach and the reference tried to
/// attack it).
#[test]
fn a_garrisoned_soldier_may_shoot_at_the_very_edge_of_its_range() {
    let mut sim = world();
    let mut point = Matrix3D::identity();
    point.rows[0][3] = 12.0;
    sim.world.pristine_bones.insert(
        ("House".to_owned(), "FIREPOINT+garrisoned".to_owned()),
        vec![point],
    );
    let house = spawn(&mut sim, "House", ATTACKERS, 200.0, 200.0);
    let soldier = spawn(&mut sim, "Soldier", ATTACKERS, 100.0, 200.0);
    // From the fire point at x = 212 the target stands 88 away: inside the range by
    // less than the quarter cell (3) that the other function would hold back.
    let victim = spawn(&mut sim, "Dummy", DEFENDERS, 300.0, 200.0);
    sim.contain_add(house, soldier);
    for _ in 0..3 {
        run_frame(&mut sim, &mut NoFrameSeams);
    }
    let at = *sim.object(victim).expect("victim").thing.get_position();
    assert_eq!(
        able_to_use_weapon_against_target(
            &sim,
            soldier,
            0,
            Some(victim),
            &at,
            CommandSourceType::FromPlayer,
        ),
        CanAttackResult::Possible
    );
}

/// `DAMAGE_KILL_GARRISONED` (`ActiveBody::attemptDamage`, vendor/GeneralsX
/// `GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Body/ActiveBody.cpp:447`) kills up
/// to `floor(amount)` of a garrison's living occupants and leaves the building's health
/// alone (generated game g1_047).
#[test]
fn a_kill_garrisoned_blow_kills_that_many_occupants() {
    use zh_logic::combat::damage::DamageInfo;
    use zh_logic::rules::combat_types::DamageType;
    let mut sim = world();
    let house = spawn(&mut sim, "House", DEFENDERS, 200.0, 200.0);
    let soldiers: Vec<_> = (0..3)
        .map(|i| spawn(&mut sim, "Soldier", DEFENDERS, 100.0 + i as f32 * 10.0, 200.0))
        .collect();
    for &s in &soldiers {
        sim.contain_add(house, s);
    }
    let mut blow = DamageInfo::default();
    blow.input.damage_type = DamageType::KillGarrisoned;
    blow.input.amount = 2.5;
    sim.attempt_damage(house, &mut blow);
    let dead = soldiers
        .iter()
        .filter(|&&s| sim.object(s).is_some_and(|o| o.is_effectively_dead() == TRUE))
        .count();
    assert_eq!(dead, 2, "floor(2.5) occupants are killed");
    assert_eq!(sim.object_health(house), 1000.0, "the building is not hurt");
}
