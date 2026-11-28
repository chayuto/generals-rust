//! The script conditions "special power ready" and "tech building within
//! distance" against the reference
//! (`tests/cpp_harness/gen_script_power_tech.cpp`): a real world with special
//! power modules and a partition, asked through the adapter the game uses.

use zh_common::core::dict::Dict;
use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, ICoord3D};
use zh_common::types::{Int, ObjectId, Real, Relationship, TeamId, UnsignedInt, FALSE, TRUE};
use zh_logic::arena::{FacetMask, ModuleSlot, ObjectSlot};
use zh_logic::economy::score_keeper::ScoreTemplateDesc;
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::{
    AiKind, PlayerEnv, PlayerIndex, PlayerPart, PlayerWorld, SkirmishScripts,
};
use zh_logic::player::team::TeamFactory;
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::rules::object_status_types::{ObjectStatusMaskType, ObjectStatusType};
use zh_logic::rules::science::ScienceType;
use zh_logic::rules::upgrade::UpgradeMaskType;
use zh_logic::scripts::{Condition, GameScripts, Parameter, ParameterType, ScriptGame};
use zh_logic::sim::{SimApi, SimContext, SimView};
use zh_logic::spatial::sides_list::SidesList;
use zh_logic::spatial::PolygonTrigger;
use zh_logic::terrain::TerrainLogic;

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/SCRIPT_POWER_TECH.json");
const PLAYERS: [&str; 3] = ["Neutral", "Alpha", "Bravo"];
const TEAMS: [&str; 3] = ["TeamN", "TeamA", "TeamB"];
const POWERS: [&str; 3] = ["PtPowerOwn", "PtPowerShared", "PtPowerScience"];
const SCIENCE: &str = "SCIENCE_PtScience";

fn ini() -> String {
    let body = "  Body = ActiveBody B\n    MaxHealth = 100.0\n    InitialHealth = 100.0\n  End\n";
    let geometry = "  Geometry = CYLINDER\n  GeometryMajorRadius = 15.0\n  GeometryHeight = 10.0\n";
    let power = |tag: &str, name: &str, extra: &str| {
        format!(
            "  Behavior = SpecialAbility {tag}\n    SpecialPowerTemplate = {name}\n{extra}  End\n"
        )
    };
    let object = |name: &str, kind: &str, behaviors: String| {
        format!("Object {name}\n  KindOf = {kind}\n{body}{geometry}{behaviors}End\n")
    };
    [
        format!(
            "Science {SCIENCE}\n  SciencePurchasePointCost = 1\n  IsGrantable = Yes\nEnd\n\
             SpecialPower PtPowerOwn\n  Enum = SPECIAL_CASH_HACK\n  ReloadTime = 900\nEnd\n\
             SpecialPower PtPowerShared\n  Enum = SPECIAL_SPY_SATELLITE\n  ReloadTime = 1200\n  SharedSyncedTimer = Yes\nEnd\n\
             SpecialPower PtPowerScience\n  Enum = SPECIAL_DAISY_CUTTER\n  ReloadTime = 300\n  RequiredScience = {SCIENCE}\nEnd\n\
             PlayerTemplate FactionCivilian\n  Side = Civilian\nEnd\n\
             PlayerTemplate FactionAmerica\n  Side = America\nEnd\n"
        ),
        object("PtOwn", "STRUCTURE", power("M", "PtPowerOwn", "")),
        object("PtShared", "STRUCTURE", power("M", "PtPowerShared", "")),
        object("PtScience", "STRUCTURE", power("M", "PtPowerScience", "")),
        object(
            "PtPaused",
            "STRUCTURE",
            power("M", "PtPowerOwn", "    StartsPaused = Yes\n"),
        ),
        object("PtTech", "STRUCTURE TECH_BUILDING", String::new()),
        object("PtPlain", "STRUCTURE", String::new()),
        object(
            "PtBoth",
            "STRUCTURE",
            power("M1", "PtPowerShared", "") + &power("M2", "PtPowerOwn", ""),
        ),
    ]
    .concat()
}

/// The parts of the game the players need while they are made.
struct Making<'a>(&'a mut SimContext);

impl PlayerWorld for Making<'_> {
    fn xfer_player_part(
        &mut self,
        _: PlayerIndex,
        _: PlayerPart,
        _: &mut dyn zh_common::xfer::Xfer,
    ) -> Result<(), zh_common::xfer::XferError> {
        Ok(())
    }
    fn frame(&self) -> UnsignedInt {
        self.0.world.frame
    }
    fn global_difficulty(&self) -> Int {
        1
    }
    fn starting_cash(&self) -> UnsignedInt {
        0
    }
    fn is_network(&self) -> bool {
        false
    }
    fn game_slot_occupied(&self, _: usize) -> bool {
        false
    }
    fn force_skirmish_ai(&self) -> bool {
        false
    }
    fn general_name(&self) -> Vec<u16> {
        Vec::new()
    }
    fn waypoint_location(&self, _: &str) -> Option<Coord3D> {
        None
    }
    fn waypoint_exists(&self, _: UnsignedInt) -> bool {
        false
    }
    fn score_template(&self, _: &str) -> Option<ScoreTemplateDesc> {
        None
    }
    fn upgrade_masks(&self) -> Vec<(String, UpgradeMaskType)> {
        Vec::new()
    }
    fn power_brownout_changed(&mut self, _: PlayerIndex, _: bool) {}
    fn science_added(&mut self, _: PlayerIndex, _: ScienceType) {}
    fn becoming_local_player(&mut self, _: PlayerIndex, _: bool) {}
    fn local_player_update(&mut self, _: PlayerIndex) {}
    fn create_ai(&mut self, _: PlayerIndex, _: AiKind) {}
    fn delete_ai(&mut self, _: PlayerIndex) {}
    fn set_ai_difficulty(&mut self, _: PlayerIndex, _: Int) {}
    fn ai_update(&mut self, _: PlayerIndex) {}
    fn ai_new_map(&mut self, _: PlayerIndex) {}
    fn ai_pre_team_destroy(&mut self, _: PlayerIndex, _: TeamId) {}
    fn qualify_skirmish_scripts(&mut self, _: &mut SidesList, _: &SkirmishScripts<'_>) {}
    fn create_economy_trackers(&mut self, _: PlayerIndex) {}
    fn delete_economy_trackers(&mut self, _: PlayerIndex) {}
    fn academy_init(&mut self, _: PlayerIndex) {}
    fn academy_update(&mut self, _: PlayerIndex) {}
    fn academy_record_income(&mut self, _: PlayerIndex) {}
    fn notify_team_created(&mut self, players: &PlayerList, teams: &TeamFactory, team: TeamId) {
        let Some(owner) = teams.controlling_player(team) else {
            return;
        };
        if players.player(owner).is_none() {
            return;
        }
        self.0.world.team_players.insert(team, owner);
    }
    fn notify_team_destroyed(&mut self, _: TeamId) {}
    fn detach_member(&mut self, _: ObjectId) {}
    fn member_changed_player(&mut self, _: ObjectId, _: PlayerIndex, _: PlayerIndex) {}
    fn execute_team_create_actions(&mut self, _: &mut PlayerList, _: &mut TeamFactory, _: &str) {}
    fn duplicate_script(&mut self, _: &str) -> Option<UnsignedInt> {
        None
    }
    fn evaluate_script(
        &mut self,
        _: &mut PlayerList,
        _: &mut TeamFactory,
        _: UnsignedInt,
        _: TeamId,
    ) -> bool {
        false
    }
    fn script_is_one_shot(&self, _: UnsignedInt) -> bool {
        false
    }
    fn execute_script_action(
        &mut self,
        _: &mut PlayerList,
        _: &mut TeamFactory,
        _: UnsignedInt,
        _: TeamId,
    ) {
    }
    fn run_script(&mut self, _: &mut PlayerList, _: &mut TeamFactory, _: &str, _: TeamId) {}
    fn member_is_effectively_dead(&self, _: ObjectId) -> bool {
        false
    }
    fn member_ai_idle(&self, _: ObjectId) -> Option<bool> {
        None
    }
    fn member_sees_enemy(&mut self, _: ObjectId) -> bool {
        false
    }
}

struct Game {
    sim: SimContext,
    stores: StartupStores,
    teams: TeamFactory,
    scripts: GameScripts,
    named: Vec<(String, ObjectId)>,
    team_ids: Vec<TeamId>,
    objects: Vec<ObjectSlot>,
    powers: Vec<Condition>,
    techs: Vec<Condition>,
}

fn game(areas: &[PolygonTrigger], frame: UnsignedInt, allies: bool) -> Game {
    let mut loader = GameDataLoader::new();
    loader.load_bytes("pt.ini", ini().as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    loader.rules.thing_factory.post_process_load();

    let mut terrain = TerrainLogic::new();
    terrain.set_synthetic_bounds(100, 100, 100.0);
    let extent = terrain.extent();
    assert_eq!((extent.hi.x, extent.hi.y), (1000.0, 1000.0));
    for area in areas {
        terrain.triggers_mut().add_polygon_trigger(area.clone());
    }
    let mut sim = SimContext {
        rules: loader.rules,
        ..SimContext::new()
    };
    sim.terrain = Box::new(terrain);
    sim.init_partition(20.0, extent);
    sim.world.frame = frame;
    let stores = loader.stores;

    let mut sides = SidesList::default();
    for (i, name) in PLAYERS.iter().enumerate() {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut d = Dict::default();
        d.set_ascii_string(k("playerName"), if i == 0 { "" } else { name });
        d.set_ascii_string(
            k("playerFaction"),
            if i == 0 {
                "FactionCivilian"
            } else {
                "FactionAmerica"
            },
        );
        d.set_bool(k("playerIsHuman"), if i == 1 { TRUE } else { FALSE });
        sides.add_side(Some(&d));
        let mut td = Dict::default();
        td.set_ascii_string(k("teamName"), TEAMS[i]);
        td.set_ascii_string(k("teamOwner"), if i == 0 { "" } else { name });
        td.set_bool(k("teamIsSingleton"), TRUE);
        sides.add_team(Some(&td));
    }
    let mut teams = TeamFactory::new();
    let players = {
        let mut name_keys = std::mem::take(&mut sim.rules.name_keys);
        let sciences = std::mem::take(&mut sim.rules.science_store);
        let mut world = Making(&mut sim);
        let mut env = PlayerEnv {
            templates: &stores.player_templates,
            ranks: &stores.ranks,
            sciences: &sciences,
            name_keys: &mut name_keys,
            world: &mut world,
        };
        let mut players = PlayerList::new(&mut env);
        players.new_game(&mut sides, &mut teams, &mut env);
        sim.rules.name_keys = name_keys;
        sim.rules.science_store = sciences;
        players
    };
    sim.world.players = players;
    let team_ids: Vec<TeamId> = TEAMS
        .iter()
        .map(|name| {
            let proto = teams
                .find_team_prototype(name, &mut sim.rules.name_keys)
                .expect("team prototype");
            teams.instance_ids(proto)[0]
        })
        .collect();
    for (i, &team) in team_ids.iter().enumerate() {
        sim.world.team_players.insert(team, i as Int);
    }
    let relation = if allies {
        Relationship::Allies
    } else {
        Relationship::Enemies
    };
    for (a, b) in [(1, 2), (2, 1)] {
        sim.world
            .players
            .player_mut(a)
            .unwrap()
            .set_player_relationship(b, relation);
    }
    for p in 0..3 {
        for power in POWERS {
            let id = power_id(&sim, power);
            sim.world
                .players
                .player_mut(p)
                .unwrap()
                .express_special_power_ready_frame(id, frame);
        }
    }
    Game {
        sim,
        stores,
        teams,
        scripts: GameScripts::default(),
        named: Vec::new(),
        team_ids,
        objects: Vec::new(),
        powers: Vec::new(),
        techs: Vec::new(),
    }
}

fn power_id(sim: &SimContext, name: &str) -> UnsignedInt {
    sim.rules
        .special_power_store
        .find_special_power_template(name)
        .expect("power")
        .id()
}

/// The first behavior of the object that is a special power.
fn power_module(sim: &SimContext, owner: ObjectSlot) -> Option<ModuleSlot> {
    sim.object(owner)
        .expect("object")
        .behaviors
        .iter()
        .find(|(_, m)| m.contains(FacetMask::SPECIAL_POWER))
        .map(|&(s, _)| s)
}

fn real(word: &str) -> Real {
    Real::from_bits(word.parse().unwrap())
}

fn string_parm(value: &str) -> Parameter {
    let mut p = Parameter::new(ParameterType::Int, 0);
    p.string_val = value.to_owned();
    p
}

fn condition(condition_type: Int, parms: Vec<Parameter>) -> Condition {
    Condition {
        condition_type,
        parms,
        has_warnings: 0,
        custom_data: 0,
        custom_frame: 0,
    }
}

fn apply(g: &mut Game, words: &[&str]) {
    let number = |i: usize| words[i].parse::<UnsignedInt>().unwrap();
    match words[0] {
        "obj" => {
            let team = g.team_ids[number(1) as usize];
            let template = g
                .sim
                .rules
                .thing_factory
                .find_template_id(words[2])
                .unwrap();
            let pos = Coord3D {
                x: real(words[3]),
                y: real(words[4]),
                z: 0.0,
            };
            let mut status = ObjectStatusMaskType::default();
            if words[5] == "0" {
                status.set(ObjectStatusType::UnderConstruction.as_i32(), 1);
            }
            let slot = g
                .sim
                .spawn_object_with_status(template, team, pos, 0.0, status);
            g.objects.push(slot);
        }
        "power" => {
            let player = PLAYERS[number(1) as usize];
            g.powers.push(condition(
                zh_logic::scripts::script_types::condition_type::SKIRMISH_SPECIAL_POWER_READY,
                vec![string_parm(player), string_parm(words[2])],
            ));
        }
        "tech" => {
            let mut distance = Parameter::new(ParameterType::Real, 0);
            distance.real_val = real(words[2]);
            g.techs.push(condition(
                zh_logic::scripts::script_types::condition_type::SKIRMISH_TECH_BUILDING_WITHIN_DISTANCE,
                vec![
                    string_parm(PLAYERS[number(1) as usize]),
                    distance,
                    string_parm(words[3]),
                ],
            ));
        }
        "frame" => g.sim.world.frame = number(1),
        "disable" => g
            .sim
            .set_disabled(g.objects[number(1) as usize], DisabledType::Emp),
        "enable" => {
            g.sim
                .clear_disabled(g.objects[number(1) as usize], DisabledType::Emp);
        }
        "built" => {
            let slot = g.objects[number(1) as usize];
            if words[2] == "1" {
                g.sim
                    .clear_status(slot, ObjectStatusType::UnderConstruction);
            } else {
                g.sim.set_status(slot, ObjectStatusType::UnderConstruction);
            }
        }
        "pause" | "ready" => {
            let module = power_module(&g.sim, g.objects[number(1) as usize]).expect("power module");
            let value = number(2);
            g.sim
                .dispatch_module(module, |m, sim, ctx| {
                    let power = m.as_special_power_mut().expect("special power");
                    if words[0] == "pause" {
                        power.pause_countdown(sim, ctx, u8::from(value != 0));
                    } else {
                        power.set_ready_frame(sim, ctx, value);
                    }
                })
                .expect("dispatch");
        }
        "shared" => {
            let id = power_id(&g.sim, "PtPowerShared");
            g.sim
                .world
                .players
                .player_mut(number(1) as Int)
                .unwrap()
                .express_special_power_ready_frame(id, number(2));
        }
        "science" => {
            let science = g.sim.rules.name_keys.lookup_key(SCIENCE).unwrap().0;
            let team = g.team_ids[number(1) as usize];
            g.sim.grant_player_science(team, science);
        }
        "move" => {
            let pos = Coord3D {
                x: real(words[2]),
                y: real(words[3]),
                z: 0.0,
            };
            g.sim
                .set_object_position(g.objects[number(1) as usize], &pos);
        }
        other => panic!("unknown line {other}"),
    }
}

/// `eval <power answers> <power numbers>... t <tech answers>`.
fn evaluate(g: &mut Game, words: &[&str], at: usize) {
    g.sim.update_partition();
    let Game {
        sim,
        stores,
        teams,
        scripts,
        named,
        powers,
        techs,
        ..
    } = g;
    let split = words.iter().position(|w| *w == "t").expect("tech part");
    let tech_answers = words.get(split + 1).copied().unwrap_or("");
    scripts.with_world(
        sim,
        ScriptGame {
            teams,
            stores,
            waypoints: &[],
            named_objects: named,
        },
        |engine, world| {
            for (i, c) in powers.iter_mut().enumerate() {
                let ours = engine.evaluate_condition(world, c);
                assert_eq!(
                    (ours, c.parms[1].int_val.to_string()),
                    (words[1].as_bytes()[i] == b'1', words[2 + i].to_owned()),
                    "evaluation {at}, power {i}: {c:?}"
                );
            }
            for (i, (c, want)) in techs.iter_mut().zip(tech_answers.chars()).enumerate() {
                let ours = engine.evaluate_condition(world, c);
                assert_eq!(ours, want == '1', "evaluation {at}, tech {i}: {c:?}");
            }
        },
    );
    assert!(scripts.unported.is_empty(), "{:?}", scripts.unported);
}

#[test]
fn power_and_tech_conditions_match_the_reference() {
    let mut areas = Vec::new();
    let mut current: Option<Game> = None;
    let (mut evaluations, mut ended) = (0usize, false);
    for line in GOLDEN.lines() {
        let Some(line) = line.strip_prefix('"') else {
            continue;
        };
        let line = line.trim_end_matches([',', '"']);
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            "area" => {
                let mut t = PolygonTrigger::new(areas.len() as Int + 1);
                t.trigger_name = words[1].to_owned();
                for pair in words[2..].chunks(2) {
                    t.add_point(ICoord3D {
                        x: pair[0].parse().unwrap(),
                        y: pair[1].parse().unwrap(),
                        z: 0,
                    });
                }
                t.update_bounds();
                areas.push(t);
            }
            "scene" => {
                current = Some(game(&areas, words[2].parse().unwrap(), words[3] == "1"));
            }
            "eval" => {
                evaluate(current.as_mut().expect("scene"), &words, evaluations);
                evaluations += 1;
            }
            "end" => ended = true,
            _ => apply(current.as_mut().expect("scene"), &words),
        }
    }
    assert!(ended, "vector file cut short");
    assert!(evaluations > 3000, "only {evaluations} evaluations");
}
