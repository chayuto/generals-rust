//! The movement, guard, stop, attack-area, load transports and team command
//! button script actions against the reference (`tests/cpp_harness/gen_script_orders.cpp`): the same actions on
//! real teams and units, comparing every order each unit's AI is given, and
//! each unit's group, locomotor set and waypoint queue afterwards.

use crate::script_host;

use script_host::Making;
use std::sync::{Arc, Mutex}; // determinism-ok: the harness log

use zh_common::core::dict::Dict;
use zh_common::golden_json::get_str;
use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, ICoord3D};
use zh_common::types::{Bool, Int, ObjectId, Real, TeamId, FALSE, TRUE};
use zh_logic::scripts::script_types::action_type as at;
use zh_logic::ai::ai_group;
use zh_logic::ai::seams::{shared, AiSeams};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::locomotor_set::LocomotorSetType;
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::gamelogic::global_data::PlayerType;
use zh_logic::modules::module::CommandSourceType;
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::modules::update::ai_update::{AiCommandParms, AiCommandType, AiUpdate};
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::TeamFactory;
use zh_logic::scripts::script_engine::ScriptTeamId;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::spatial::sides_list::SidesList;
use zh_logic::spatial::PolygonTrigger;
use zh_logic::terrain::TerrainLogic;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SCRIPT_ORDERS.json");
const PLAYERS: [&str; 3] = ["Neutral", "Alpha", "Bravo"];
const TEAMS: [&str; 4] = ["TeamN", "TeamA", "TeamB", "TeamE"];
const OWNERS: [usize; 4] = [0, 1, 2, 1];
const TEMPLATES: [&str; 7] = [
    "SoInf", "SoVeh", "SoTank", "SoAir", "SoFixed", "SoHouse", "SoRock",
];

#[derive(Default)]
struct Log {
    ids: Vec<ObjectId>,
    orders: Vec<String>,
}

type SharedLog = Arc<Mutex<Log>>; // determinism-ok: the harness log

struct Recorder(SharedLog);

/// Takes no order, so the unit's own AI carries it out.
struct Through;

impl AiSeams for Through {}

fn hex(value: Real) -> String {
    format!("{:08x}", value.to_bits())
}

fn c3(p: &Coord3D) -> String {
    format!("{},{},{}", hex(p.x), hex(p.y), hex(p.z))
}

fn command_name(cmd: AiCommandType) -> String {
    use AiCommandType as C;
    match cmd {
        C::MoveToPosition => "move",
        C::MoveToObject => "moveobj",
        C::TightenToPosition => "tighten",
        C::Idle => "idle",
        C::FollowPath => "path",
        C::FollowWaypointPath => "way",
        C::FollowWaypointPathAsTeam => "wayteam",
        C::FollowWaypointPathExact => "wayexact",
        C::FollowWaypointPathAsTeamExact => "wayteamexact",
        C::GuardPosition => "guardpos",
        C::GuardObject => "guardobj",
        C::GuardArea => "guardarea",
        C::GuardTunnelNetwork => "guardtunnel",
        C::Hunt => "hunt",
        C::AttackArea => "attackarea",
        C::Enter => "enter",
        C::HackInternet => "hack",
        C::AttackPosition => "attackpos",
        C::Exit => "exit",
        C::Evacuate => "evacuate",
        C::MoveToPositionAndEvacuate => "moveevacuate",
        other => return format!("{other:?}"),
    }
    .to_owned()
}

impl Log {
    fn who(&self, id: Option<ObjectId>) -> String {
        match id.filter(|&id| id != ObjectId::INVALID) {
            None => "-".to_owned(),
            Some(id) => self
                .ids
                .iter()
                .position(|&o| o == id)
                .map_or_else(|| "?".to_owned(), |i| i.to_string()),
        }
    }
}

impl AiSeams for Recorder {
    fn group_order(&mut self, owner: ObjectId, p: &AiCommandParms) -> Bool {
        let mut log = self.0.lock().expect("log");
        let mut entry = format!(
            "{},{},{},{},{},{},{}",
            log.who(Some(owner)),
            command_name(p.cmd),
            p.source as i32,
            c3(&p.pos),
            log.who(p.obj),
            p.int_value,
            p.coords.len()
        );
        if let Some((id, name)) = &p.waypoint {
            entry += &format!(",w{id}:{name}");
        }
        // The reference's order holds the polygon, so an area name without its
        // center is only what the attack orders carry: they ignore the center.
        if let Some((name, center)) = &p.area {
            entry += &format!(",a{name}:{}", c3(center));
        }
        log.orders.push(entry);
        TRUE
    }
}

/// The map: the areas and waypoints the vectors open with.
#[derive(Default)]
struct Map {
    areas: Vec<PolygonTrigger>,
    ways: Vec<(u32, String, Coord3D, String)>,
}

struct Game {
    sim: SimContext,
    stores: StartupStores,
    teams: TeamFactory,
    scripts: GameScripts,
    waypoints: Vec<(String, Coord3D)>,
    named: Vec<(String, ObjectId)>,
    team_ids: Vec<TeamId>,
    objects: Vec<ObjectSlot>,
    log: SharedLog,
    group_base: u32,
    /// `ScriptEngine::m_currentPlayer` for the next action.
    current: Option<Int>,
}

fn text(key: &str) -> String {
    get_str(GOLDEN, key).expect("text").replace("\\n", "\n")
}

fn game(map: &Map) -> Game {
    let mut loader = GameDataLoader::new();
    let ini = text("locomotors") + &text("objects");
    loader.load_bytes("so.ini", ini.as_bytes(), IniLoadType::Overwrite);
    loader.load_bytes(
        "players.ini",
        b"PlayerTemplate FactionCivilian\n  Side = Civilian\nEnd\n\
          PlayerTemplate FactionAmerica\n  Side = America\nEnd\n",
        IniLoadType::Overwrite,
    );
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    loader.rules.thing_factory.post_process_load();

    let mut terrain = TerrainLogic::new();
    terrain.set_synthetic_bounds(100, 100, 100.0);
    let extent = terrain.extent();
    for area in &map.areas {
        terrain.triggers_mut().add_polygon_trigger(area.clone());
    }
    for (id, name, at, label) in &map.ways {
        terrain.push_waypoint_for_test(
            *id,
            name,
            *at,
            [label.clone(), String::new(), String::new()],
        );
    }
    let waypoints = map
        .ways
        .iter()
        .rev()
        .map(|(_, name, at, _)| (name.clone(), *at))
        .collect();
    let mut sim = SimContext {
        rules: loader.rules,
        ..SimContext::new()
    };
    sim.terrain = Box::new(terrain);
    sim.init_partition(20.0, extent);
    let log = SharedLog::default();
    sim.ai_seams = shared(Recorder(log.clone()));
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
    }
    for (i, team) in TEAMS.iter().enumerate() {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut td = Dict::default();
        let owner = OWNERS[i];
        td.set_ascii_string(k("teamName"), team);
        td.set_ascii_string(k("teamOwner"), if owner == 0 { "" } else { PLAYERS[owner] });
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
        sim.world.team_players.insert(team, OWNERS[i] as Int);
        teams.team_mut(team).expect("team").set_active();
    }
    let probe = ai_group::create_group(&mut sim);
    let group_base = probe;
    ai_group::destroy_group(&mut sim, probe);
    Game {
        sim,
        stores,
        teams,
        scripts: GameScripts::default(),
        waypoints,
        named: Vec::new(),
        team_ids,
        objects: Vec::new(),
        log,
        group_base,
        current: None,
    }
}

fn float(word: &str) -> Real {
    Real::from_bits(u32::from_str_radix(word, 16).expect("bits"))
}

fn number(word: &str) -> usize {
    word.parse().expect("number")
}

impl Game {
    fn spawn(&mut self, words: &[&str]) {
        let template = self
            .sim
            .rules
            .thing_factory
            .find_template_id(words[2])
            .expect("template");
        let at = Coord3D::new(float(words[3]), float(words[4]), 0.0);
        let team = self.team_ids[number(words[1])];
        let slot = self
            .sim
            .spawn_object(template, team, Coord3D::default(), 0.0);
        self.sim.set_object_position(slot, &at);
        let id = self.sim.object(slot).expect("object").id;
        self.log.lock().expect("log").ids.push(id);
        self.objects.push(slot);
        if words[5] != "-" {
            self.named.insert(0, (words[5].to_owned(), id));
        }
    }

    fn ai(&mut self, index: usize) -> Option<&mut AiUpdate> {
        let module = self
            .sim
            .object(self.objects[index])
            .expect("object")
            .ai_slot?;
        self.sim
            .resident_state_mut(module)
            .and_then(|a| a.downcast_mut::<AiUpdate>())
    }

    /// `idle <team> <isIdle> <isGroupAiDead>`: the sequential scripts' checks.
    fn idle(&mut self, words: &[&str]) {
        let want = (words[2] == "1", words[3] == "1");
        let team = self.team_ids[TEAMS.iter().position(|&t| t == words[1]).expect("team")];
        let Game {
            sim,
            stores,
            teams,
            scripts,
            waypoints,
            named,
            ..
        } = self;
        let mut got = (false, false);
        scripts.with_world(
            sim,
            ScriptGame {
                teams,
                stores,
                waypoints,
                named_objects: named,
            },
            |_, world| {
                let id = team.0 as ScriptTeamId;
                let idle = world.team_group_is_idle(id);
                // As the sequential scripts do after an action: a second group,
                // asked idle again and then, with no third one, whether it is dead.
                world.team_group_is_idle(id);
                got = (idle, world.team_group_is_ai_dead(id));
            },
        );
        assert_eq!(got, want, "{}", words[1]);
    }

    fn execute(&mut self, action: &mut ScriptAction) {
        let Game {
            sim,
            stores,
            teams,
            scripts,
            waypoints,
            named,
            current,
            ..
        } = self;
        scripts.with_world(
            sim,
            ScriptGame {
                teams,
                stores,
                waypoints,
                named_objects: named,
            },
            |engine, world| {
                engine.create_named_cache(world);
                engine.current_player = *current;
                engine.execute_action(world, action);
            },
        );
    }

    /// `prio <type> <first> <second> <third> = <sets> / <units> / <teams>`: a
    /// priority set action, then each set's priority for each template (as the
    /// searches read it), each unit's set and each team's.
    fn priority(&mut self, line: &str) {
        let (head, want) = line.split_once(" =").expect("answer");
        let words: Vec<&str> = head.split(' ').collect();
        let kind: Int = words[1].parse().expect("type");
        let parm = |text: &str, number: Int| {
            let mut p = Parameter::new(ParameterType::Int, 0);
            p.string_val = text.to_owned();
            p.int_val = number;
            p
        };
        let third: Int = words[4].parse().expect("number");
        let second = match kind {
            at::SET_ATTACK_PRIORITY_KIND_OF | at::SET_DEFAULT_ATTACK_PRIORITY => {
                parm("", words[3].parse().expect("number"))
            }
            _ => parm(words[3], 0),
        };
        let mut action = ScriptAction {
            action_type: kind,
            parms: vec![parm(words[2], 0), second, parm("", third)],
            has_warnings: 0,
        };
        self.execute(&mut action);
        let mut got = String::new();
        for set in ["PrioA", "PrioB", "PrioC"] {
            got += " ";
            match self.sim.attack_priority_set(set) {
                None => got += "-",
                Some(info) => {
                    let priorities: Vec<String> = TEMPLATES
                        .iter()
                        .map(|t| info.get_priority(Some(t)).to_string())
                        .collect();
                    got += &priorities.join(",");
                }
            }
        }
        got += " /";
        for i in 0..self.objects.len() {
            let name = self.ai(i).map_or_else(String::new, |a| a.attack_info.clone());
            got += " ";
            got += if name.is_empty() { "-" } else { &name };
        }
        got += " /";
        for &team in &self.team_ids[1..3] {
            let prototype = self.teams.team(team).expect("team").prototype;
            let name = &self
                .teams
                .prototype(prototype)
                .expect("prototype")
                .attack_priority_name;
            got += " ";
            got += if name.is_empty() { "-" } else { name };
        }
        assert_eq!(got, want, "{head}");
    }

    /// `act <type> <first> <second> <third> = <orders> / <units>`.
    fn act(&mut self, line: &str) {
        let (head, answer) = line.split_once(" = ").expect("answer");
        let words: Vec<&str> = head.split(' ').collect();
        let parm = |i: usize| {
            let mut p = Parameter::new(ParameterType::Int, 0);
            p.string_val = words[i].to_owned();
            p
        };
        let mut third = Parameter::new(ParameterType::Int, 0);
        // The third parameter is an integer, or the area of a move towards the
        // nearest object.
        match words[4].parse() {
            Ok(value) => third.int_val = value,
            Err(_) => third.string_val = words[4].to_owned(),
        }
        // An attitude is the second parameter's integer.
        let mut second = parm(3);
        second.int_val = third.int_val;
        let mut action = ScriptAction {
            action_type: words[1].parse().expect("type"),
            parms: vec![parm(2), second, third],
            has_warnings: 0,
        };
        // As the reference does before its nearest object searches.
        if action.action_type == at::TEAM_MOVE_TOWARDS_NEAREST_OBJECT_TYPE {
            self.sim.update_partition();
        }
        self.execute(&mut action);
        let orders = std::mem::take(&mut self.log.lock().expect("log").orders);
        let mut got = if orders.is_empty() {
            "-".to_owned()
        } else {
            orders.join(";")
        };
        // The reference sends an attack area's polygon, whose center nobody
        // reads; the port's order carries a zero center there.
        let (want_orders, want_units) = answer.split_once(" /").expect("units");
        let want_orders = if got.contains(",attackarea,") {
            let center = format!(":{}", c3(&Coord3D::default()));
            want_orders
                .split(';')
                .map(|o| match o.find(",a") {
                    Some(at) if o.contains(",attackarea,") => {
                        let colon = at + o[at..].find(':').expect("center");
                        format!("{}{center}", &o[..colon])
                    }
                    _ => o.to_owned(),
                })
                .collect::<Vec<_>>()
                .join(";")
        } else {
            want_orders.to_owned()
        };
        got += " /";
        for i in 0..self.objects.len() {
            let group = self.sim.object(self.objects[i]).expect("object").ai_group;
            got += &format!(" {}", group.map_or(0, |g| g - self.group_base));
            if let Some(ai) = self.ai(i) {
                got += &format!(
                    ".{}.{}.{}",
                    ai.cur_locomotor_set as i32, ai.waypoint_count, ai.attitude as i32
                );
            }
        }
        assert_eq!(got, format!("{want_orders} /{want_units}"), "{head}");
    }
}

fn lines() -> impl Iterator<Item = &'static str> {
    GOLDEN
        .lines()
        .skip_while(|l| !l.starts_with("\"vectors\""))
        .skip(1)
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\",")) // the end marker has no comma
}

#[test]
fn orders_match_the_reference() {
    let mut map = Map::default();
    let mut current: Option<Game> = None;
    let mut actions = 0;
    let mut probes = 0;
    let mut idles = 0;
    let mut priorities = 0;
    for line in lines() {
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            "area" => {
                let mut t = PolygonTrigger::new(map.areas.len() as Int + 1);
                t.trigger_name = words[1].to_owned();
                for pair in words[2..].chunks(2) {
                    t.add_point(ICoord3D {
                        x: pair[0].parse().expect("x"),
                        y: pair[1].parse().expect("y"),
                        z: 0,
                    });
                }
                t.update_bounds();
                map.areas.push(t);
            }
            "way" => {
                let label = if words[5] == "-" { "" } else { words[5] };
                map.ways.push((
                    words[1].parse().expect("id"),
                    words[2].to_owned(),
                    Coord3D::new(float(words[3]), float(words[4]), 0.0),
                    label.to_owned(),
                ));
            }
            "scene" => current = Some(game(&map)),
            "obj" => current.as_mut().expect("scene").spawn(&words),
            "wander" => {
                let g = current.as_mut().expect("scene");
                let slot = g.objects[number(words[1])];
                g.sim
                    .ai_choose_locomotor_set(slot, LocomotorSetType::Wander);
            }
            "queue" => {
                let g = current.as_mut().expect("scene");
                g.ai(number(words[1])).expect("AI").waypoint_count =
                    words[2].parse().expect("count");
            }
            "move" => {
                let g = current.as_mut().expect("scene");
                let slot = g.objects[number(words[1])];
                let at = Coord3D::new(float(words[2]), float(words[3]), 0.0);
                g.sim.set_object_position(slot, &at);
            }
            "busy" => {
                let g = current.as_mut().expect("scene");
                let slot = g.objects[number(words[1])];
                let parms =
                    AiCommandParms::new(AiCommandType::Busy, CommandSourceType::FromScript);
                // Past the recorder, to the unit's own AI.
                let recorder = std::mem::replace(&mut g.sim.ai_seams, shared(Through));
                ai_group::send_order(&mut g.sim, slot, parms);
                g.sim.ai_seams = recorder;
            }
            "dead" => {
                let g = current.as_mut().expect("scene");
                let slot = g.objects[number(words[1])];
                let object = g.sim.world.objects.get_mut(slot).expect("object");
                object.set_effectively_dead(TRUE);
            }
            "disable" => {
                let g = current.as_mut().expect("scene");
                let slot = g.objects[number(words[1])];
                g.sim.set_disabled(slot, DisabledType::Hacked);
            }
            "entered" => {
                let g = current.as_mut().expect("scene");
                let slot = g.objects[number(words[1])];
                let mask = words[2].parse().expect("mask");
                let module = g.sim.object(slot).and_then(|o| o.contain_slot);
                g.sim
                    .dispatch_module(module.expect("contain"), |m, _, _| {
                        m.as_contain_mut()
                            .expect("contain")
                            .set_player_entered_mask(mask);
                    })
                    .expect("dispatch");
            }
            "idle" => {
                current.as_mut().expect("scene").idle(&words);
                idles += 1;
            }
            "player" => {
                let g = current.as_mut().expect("scene");
                let player = g.sim.world.players.player_mut(number(words[1]) as Int);
                let player = player.expect("player");
                player.player_type = if words[2] == "1" {
                    PlayerType::Human
                } else {
                    PlayerType::Computer
                };
                player.mp_start_index = words[3].parse().expect("start");
            }
            "current" => {
                let g = current.as_mut().expect("scene");
                g.current = usize::try_from(words[1].parse::<i64>().expect("player"))
                    .ok()
                    .map(|p| p as Int);
            }
            "prio" => {
                current.as_mut().expect("scene").priority(line);
                priorities += 1;
            }
            "act" => {
                current.as_mut().expect("scene").act(line);
                actions += 1;
            }
            "probe" => {
                let g = current.as_mut().expect("scene");
                let next = ai_group::create_group(&mut g.sim);
                assert_eq!(next - g.group_base, words[1].parse().expect("group"));
                ai_group::destroy_group(&mut g.sim, next);
                probes += 1;
            }
            other => panic!("unknown line {other}"),
        }
    }
    assert_eq!(probes, 210);
    assert_eq!(priorities, 960);
    assert!(actions > 2000, "{actions}");
    assert!(idles > 300, "{idles}");
}
