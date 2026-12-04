//! The radar events the simulation raises (`Radar::createEvent`, `createPlayerEvent`,
//! `tryEvent`, `tryUnderAttackEvent`, `tryInfiltrationEvent` of vendor/GeneralsX
//! `Radar.cpp`), and the event list saved in `CHUNK_Radar` (`Radar::xfer`). The radar is in
//! no CRC. Callers held here: damage to the local player's unit, infiltration, the
//! script actions, the player colored event, the `tryEvent` rate limit and the frame update.

use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Int, ObjectId, TeamId, FALSE, TRUE};
use zh_common::xfer::{Snapshot, XferLoad, XferSave};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::player::radar::{Radar, RadarEventType};
use zh_logic::player::team::TeamFactory;
use zh_logic::rules::combat_types::DamageType;
use zh_logic::rules::object_status_types::ObjectStatusMaskType;
use zh_logic::scripts::script_types::action_type as at;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::{RadarEventCall, SimApi, SimContext, SimView};

const INI: &str = "\
Object Unit
  KindOf = INFANTRY
  RadarPriority = UNIT
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
End
Object Quiet
  KindOf = INFANTRY NO_ATTACK_WARNING
  RadarPriority = UNIT
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
End
";

/// The team of player 1, who is the local player.
const TEAM: TeamId = TeamId(1);

struct Game {
    sim: SimContext,
    stores: StartupStores,
    teams: TeamFactory,
    scripts: GameScripts,
    named: Vec<(String, ObjectId)>,
}

impl Game {
    fn new() -> Self {
        let mut loader = GameDataLoader::new();
        loader.load_bytes("fixture.ini", INI.as_bytes(), IniLoadType::Overwrite);
        assert!(loader.report.failures.is_empty());
        let mut sim = SimContext::new();
        sim.rules = loader.rules;
        let extent = Region3D {
            lo: Coord3D::new(0.0, 0.0, 0.0),
            hi: Coord3D::new(1280.0, 1280.0, 100.0),
        };
        sim.init_partition(20.0, extent);
        sim.world.radar.configure_extent(&extent);
        sim.world.team_players.insert(TEAM, 1);
        sim.world.player_default_teams.insert(1, TEAM);
        sim.world.local_player_index = 1;
        Self {
            sim,
            stores: loader.stores,
            teams: TeamFactory::new(),
            scripts: GameScripts::default(),
            named: Vec::new(),
        }
    }

    fn spawn(&mut self, name: &str, x: f32, y: f32) -> ObjectSlot {
        let template = self
            .sim
            .rules
            .thing_factory
            .find_template_id(name)
            .expect("template");
        let slot =
            self.sim
                .factory_new_object_with_status(template, TEAM, ObjectStatusMaskType::new());
        self.sim.set_object_position(slot, &Coord3D::new(x, y, 0.0));
        slot
    }

    fn hit(&mut self, slot: ObjectSlot, mask: u16, kind: DamageType) {
        let mut dmg = DamageInfo::default();
        dmg.input.amount = 5.0;
        dmg.input.damage_type = kind;
        dmg.input.source_player_mask = mask;
        self.sim.attempt_damage(slot, &mut dmg);
    }

    fn run_action(&mut self, action: &mut ScriptAction) {
        let Game {
            sim,
            stores,
            teams,
            scripts,
            named,
        } = self;
        let mut waypoints = Vec::new();
        scripts.with_world(
            sim,
            ScriptGame {
                teams,
                stores,
                waypoints: &mut waypoints,
                named_objects: named,
            },
            |engine, world| engine.execute_action(world, action),
        )
    }

    fn events(&self) -> Vec<RadarEventType> {
        (0..64)
            .filter_map(|i| self.sim.world.radar.event(i))
            .filter(|e| e.event_type != RadarEventType::Invalid)
            .map(|e| e.event_type)
            .collect()
    }
}

#[test]
fn damage_to_the_local_players_unit_makes_one_under_attack_event_in_ten_seconds() {
    let mut g = Game::new();
    let unit = g.spawn("Unit", 640.0, 320.0);
    assert_eq!(
        g.sim.world.radar.object_list().len() + g.sim.world.radar.local_object_list().len(),
        1
    );
    g.sim.world.frame = 100;
    g.hit(unit, 0, DamageType::SmallArms);
    assert_eq!(g.events(), vec![RadarEventType::UnderAttack]);
    let e = g.sim.world.radar.event(0).expect("event");
    assert_eq!(e.active, TRUE);
    assert_eq!((e.create_frame, e.die_frame, e.fade_frame), (100, 220, 205));
    assert_eq!((e.world_loc.x, e.world_loc.y), (640.0, 320.0));
    // 1280 units over 128 cells.
    assert_eq!((e.radar_loc.x, e.radar_loc.y), (64, 32));
    assert_eq!(g.sim.world.radar.last_radar_event(), 0);
    assert_eq!(g.sim.world.radar.next_free_radar_event(), 1);

    // Another hit within ten seconds, anywhere on the map: no new event.
    g.sim.world.frame = 399;
    g.hit(unit, 0, DamageType::SmallArms);
    assert_eq!(g.events().len(), 1);
    // After the ten seconds: a new one.
    g.sim.world.frame = 400;
    g.hit(unit, 0, DamageType::SmallArms);
    assert_eq!(g.events().len(), 2);
}

#[test]
fn some_damage_never_asks_for_an_event() {
    let mut g = Game::new();
    let unit = g.spawn("Unit", 100.0, 100.0);
    let quiet = g.spawn("Quiet", 200.0, 200.0);
    // The unit's own player is the source, the damage is a penalty or a healing,
    // and the unit is `NO_ATTACK_WARNING`.
    g.hit(unit, 1 << 1, DamageType::SmallArms);
    g.hit(unit, 0, DamageType::Penalty);
    g.hit(quiet, 0, DamageType::SmallArms);
    assert!(g.events().is_empty());
    // Not the local player's.
    g.sim.world.local_player_index = 2;
    g.hit(unit, 0, DamageType::SmallArms);
    assert!(g.events().is_empty());
}

#[test]
fn an_infiltration_event_is_for_the_local_players_object_alone() {
    let mut g = Game::new();
    let unit = g.spawn("Unit", 10.0, 20.0);
    assert_eq!(g.sim.radar_event(RadarEventCall::Infiltration(unit)), TRUE);
    assert_eq!(g.events(), vec![RadarEventType::Infiltration]);
    g.sim.world.local_player_index = 0;
    assert_eq!(g.sim.radar_event(RadarEventCall::Infiltration(unit)), FALSE);
    assert_eq!(g.events().len(), 1);
}

#[test]
fn a_player_event_takes_the_players_color_and_a_darker_second() {
    let mut g = Game::new();
    g.sim.world.players.player_mut(1).expect("player").color = 0xff80_40c0u32 as i32;
    let pos = Coord3D::new(5.0, 5.0, 0.0);
    let made = g.sim.radar_event(RadarEventCall::CreatePlayer {
        team: TEAM,
        pos,
        kind: RadarEventType::BattlePlan,
    });
    assert_eq!(made, TRUE);
    let e = g.sim.world.radar.event(0).expect("event");
    assert_eq!(e.event_type, RadarEventType::BattlePlan);
    assert_eq!(
        (e.color1.alpha, e.color1.red, e.color1.green, e.color1.blue),
        (255, 128, 64, 192)
    );
    // `color - REAL_TO_INT(color * 0.75)`.
    assert_eq!((e.color2.red, e.color2.green, e.color2.blue), (32, 16, 48));
}

#[test]
fn try_event_rejects_a_close_recent_one_of_its_kind() {
    let mut g = Game::new();
    let near = Coord3D::new(100.0, 100.0, 0.0);
    let far = Coord3D::new(1000.0, 1000.0, 0.0);
    let call = |pos| RadarEventCall::Try {
        pos,
        kind: RadarEventType::StealthDiscovered,
    };
    g.sim.world.frame = 50;
    assert_eq!(g.sim.radar_event(call(near)), TRUE);
    g.sim.world.frame = 60;
    assert_eq!(
        g.sim.radar_event(call(Coord3D::new(300.0, 100.0, 0.0))),
        FALSE
    );
    assert_eq!(g.sim.radar_event(call(far)), TRUE);
    g.sim.world.frame = 350;
    assert_eq!(g.sim.radar_event(call(near)), TRUE);
    assert_eq!(g.events().len(), 3);
}

#[test]
fn an_event_goes_inactive_after_its_die_frame_and_stays_in_the_list() {
    let mut g = Game::new();
    g.sim.world.frame = 10;
    g.sim.radar_event(RadarEventCall::Create {
        pos: Coord3D::new(1.0, 1.0, 0.0),
        kind: RadarEventType::Information,
    });
    g.sim.world.frame = 130;
    g.sim.radar_update();
    assert_eq!(g.sim.world.radar.active_event_count(), 1);
    g.sim.world.frame = 131;
    g.sim.radar_update();
    assert_eq!(g.sim.world.radar.active_event_count(), 0);
    assert_eq!(g.events(), vec![RadarEventType::Information]);
    assert!(g.sim.world.radar.get_last_event_loc().is_some());
}

#[test]
fn the_radar_script_actions_make_events_at_a_place_a_unit_and_a_team() {
    let mut g = Game::new();
    let unit = g.spawn("Unit", 320.0, 640.0);
    let id = g.sim.world.objects.id_of(unit).expect("id");
    g.named.push(("hero".to_owned(), id));
    g.scripts.engine.add_object_to_cache("hero", id);

    let mut coord = Parameter::new(ParameterType::Coord3D, 0);
    coord.coord = Coord3D::new(128.0, 256.0, 0.0);
    let kind = |k: RadarEventType| Parameter::new(ParameterType::Int, k as Int);
    let mut at_place = ScriptAction {
        action_type: at::RADAR_CREATE_EVENT,
        parms: vec![coord, kind(RadarEventType::Upgrade)],
        has_warnings: 0,
    };
    g.run_action(&mut at_place);
    let mut name = Parameter::new(ParameterType::Int, 0);
    name.string_val = "hero".to_owned();
    let mut at_unit = ScriptAction {
        action_type: at::OBJECT_CREATE_RADAR_EVENT,
        parms: vec![name, kind(RadarEventType::Information)],
        has_warnings: 0,
    };
    g.run_action(&mut at_unit);
    assert_eq!(
        g.events(),
        vec![RadarEventType::Upgrade, RadarEventType::Information]
    );
    let e = g.sim.world.radar.event(1).expect("event");
    assert_eq!((e.world_loc.x, e.world_loc.y), (320.0, 640.0));
    // A name that is no unit makes nothing.
    let mut nobody = Parameter::new(ParameterType::Int, 0);
    nobody.string_val = "nobody".to_owned();
    let mut missing = ScriptAction {
        action_type: at::OBJECT_CREATE_RADAR_EVENT,
        parms: vec![nobody, kind(RadarEventType::Information)],
        has_warnings: 0,
    };
    g.run_action(&mut missing);
    assert_eq!(g.events().len(), 2);
    assert!(g.scripts.unported.is_empty(), "{:?}", g.scripts.unported);
}

#[test]
fn the_event_list_survives_a_save_and_load() {
    let mut g = Game::new();
    let unit = g.spawn("Unit", 640.0, 320.0);
    g.sim.world.frame = 77;
    g.hit(unit, 0, DamageType::SmallArms);
    g.sim.radar_event(RadarEventCall::Create {
        pos: Coord3D::new(10.0, 900.0, 0.0),
        kind: RadarEventType::Construction,
    });
    g.sim.world.radar.set_local_player_index(1);
    let mut save = XferSave::new();
    g.sim.world.radar.xfer(&mut save).expect("save");
    let bytes = save.as_bytes().to_vec();

    let mut loaded = Radar::new();
    loaded.set_local_player_index(1);
    let mut load = XferLoad::new(&bytes);
    loaded.xfer(&mut load).expect("load");
    for i in 0..64 {
        assert_eq!(loaded.event(i), g.sim.world.radar.event(i), "event {i}");
    }
    assert_eq!(loaded.next_free_radar_event(), 2);
    assert_eq!(loaded.last_radar_event(), 1);
}

/// `~Team` hands each member left `Object::setTeam(nullptr)` (`ScriptWorld::detach_member`):
/// the object leaves the team's member list and has no team, with no capture between.
#[test]
fn an_object_given_no_team_leaves_its_team() {
    let mut g = Game::new();
    let unit = g.spawn("Unit", 10.0, 10.0);
    assert!(g.sim.team_members_of(TEAM).contains(&unit));
    let id = g.sim.world.objects.id_of(unit).expect("id");
    g.sim.world.detached_team_members.push((id, TEAM));
    g.sim.detach_destroyed_team_members();
    assert_eq!(g.sim.object(unit).expect("object").team_id, TeamId::INVALID);
    assert!(!g.sim.team_members_of(TEAM).contains(&unit));
}

#[test]
fn the_feedback_log_holds_what_the_radar_tells_the_player_beside_an_event() {
    use zh_logic::sim::{RadarFeedback, UnderAttackKind};
    let mut g = Game::new();
    let unit = g.spawn("Unit", 640.0, 320.0);
    g.sim.world.frame = 100;
    // An attack that makes an event: the unit's message and sound.
    g.hit(unit, 0, DamageType::SmallArms);
    assert_eq!(
        g.sim.world.radar_feedback,
        vec![RadarFeedback::UnderAttack {
            pos: Coord3D::new(640.0, 320.0, 0.0),
            kind: UnderAttackKind::Unit { harvester: false },
        }]
    );
    // One the rate limit refuses leaves nothing: `tryUnderAttackEvent` stops at `tryEvent`.
    g.sim.world.frame = 200;
    g.hit(unit, 0, DamageType::SmallArms);
    assert_eq!(g.sim.world.radar_feedback.len(), 1);
    // An infiltration and the announcer's line for a unit the local player views.
    assert_eq!(g.sim.radar_event(RadarEventCall::Infiltration(unit)), TRUE);
    assert_eq!(
        g.sim.radar_event(RadarEventCall::Eva {
            object: unit,
            message: "BUILDINGSABOTAGED",
        }),
        TRUE
    );
    assert_eq!(
        &g.sim.world.radar_feedback[1..],
        &[
            RadarFeedback::Infiltration {
                pos: Coord3D::new(640.0, 320.0, 0.0)
            },
            RadarFeedback::Eva {
                message: "BUILDINGSABOTAGED"
            },
        ]
    );
    // Not for another player's object, and the client's drain empties the log.
    g.sim.world.local_player_index = 2;
    assert_eq!(
        g.sim.radar_event(RadarEventCall::Eva {
            object: unit,
            message: "BUILDINGSABOTAGED",
        }),
        FALSE
    );
    assert_eq!(g.sim.world.radar_feedback.len(), 3);
    g.sim.world.drain_client_events();
    assert!(g.sim.world.radar_feedback.is_empty());
}
