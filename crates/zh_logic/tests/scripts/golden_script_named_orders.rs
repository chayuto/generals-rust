//! The script actions that press a command button on a named unit or a team and
//! that fire a named unit's special power, against the reference
//! (`tests/cpp_harness/gen_script_named_orders.cpp`): every order each unit's AI is
//! given, and each unit's group, weapon slot and lock, and special power ready
//! frames afterwards.

use crate::script_host;

use script_host::Making;
use std::sync::{Arc, Mutex}; // determinism-ok: the harness log

use zh_common::core::dict::Dict;
use zh_common::golden_json::get_str;
use zh_common::ini::IniLoadType;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, TeamId, TRUE};
use zh_logic::ai::ai_group;
use zh_logic::ai::seams::{shared, AiSeams};
use zh_logic::arena::{FacetMask, ObjectSlot};
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::modules::module::SpecialPowerFacet;
use zh_logic::modules::update::ai_update::{AiCommandParms, AiCommandType};
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::TeamFactory;
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::spatial::sides_list::SidesList;
use zh_logic::terrain::TerrainLogic;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SCRIPT_NAMED_ORDERS.json");
const PLAYERS: [&str; 3] = ["Neutral", "Alpha", "Bravo"];
const TEAMS: [&str; 3] = ["TeamN", "TeamA", "TeamB"];

#[derive(Default)]
struct Log {
    ids: Vec<ObjectId>,
    orders: Vec<String>,
}

type SharedLog = Arc<Mutex<Log>>; // determinism-ok: the harness log

struct Recorder(SharedLog);

fn hex(value: Real) -> String {
    format!("{:08x}", value.to_bits())
}

fn command_name(cmd: AiCommandType) -> String {
    match cmd {
        AiCommandType::Idle => "idle",
        AiCommandType::Enter => "enter",
        AiCommandType::HackInternet => "hack",
        AiCommandType::AttackPosition => "attackpos",
        AiCommandType::AttackObject => "attackobj",
        AiCommandType::AttackMoveToPosition => "attackmove",
        AiCommandType::CombatDrop => "combatdrop",
        _ => "?",
    }
    .to_owned()
}

impl AiSeams for Recorder {
    fn group_order(&mut self, owner: ObjectId, p: &AiCommandParms) -> Bool {
        let mut log = self.0.lock().expect("log");
        let who = |id: Option<ObjectId>| match id.filter(|&id| id != ObjectId::INVALID) {
            None => "-".to_owned(),
            Some(id) => log
                .ids
                .iter()
                .position(|&o| o == id)
                .map_or_else(|| "?".to_owned(), |i| i.to_string()),
        };
        let entry = format!(
            "{},{},{},{},{},{},{},{},{}",
            who(Some(owner)),
            command_name(p.cmd),
            p.source as i32,
            hex(p.pos.x),
            hex(p.pos.y),
            hex(p.pos.z),
            who(p.obj),
            p.int_value,
            p.coords.len()
        );
        log.orders.push(entry);
        TRUE
    }
}

fn text(key: &str) -> String {
    get_str(GOLDEN, key).expect("text").replace("\\n", "\n")
}

fn float(word: &str) -> Real {
    Real::from_bits(u32::from_str_radix(word, 16).expect("bits"))
}

fn number(word: &str) -> usize {
    word.parse().expect("number")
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
}

fn game(waypoints: &[(String, Coord3D)], labels: &[String]) -> Game {
    let mut loader = GameDataLoader::new();
    let ini = text("objects") + &text("commands");
    loader.load_bytes("no.ini", ini.as_bytes(), IniLoadType::Overwrite);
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
    // `waypoints` is in list order and the terrain lists the last pushed first.
    for (i, ((name, at), label)) in waypoints.iter().zip(labels).enumerate().rev() {
        let id = (waypoints.len() - i) as u32;
        let paths = [label.clone(), String::new(), String::new()];
        terrain.push_waypoint_for_test(id, name, *at, paths);
    }
    let extent = terrain.extent();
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
        d.set_bool(k("playerIsHuman"), zh_common::types::FALSE);
        sides.add_side(Some(&d));
    }
    for (i, team) in TEAMS.iter().enumerate() {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut td = Dict::default();
        td.set_ascii_string(k("teamName"), team);
        td.set_ascii_string(k("teamOwner"), if i == 0 { "" } else { PLAYERS[i] });
        td.set_bool(k("teamIsSingleton"), TRUE);
        sides.add_team(Some(&td));
    }
    let mut teams = TeamFactory::new();
    let mut players = {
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
    // Own side allies, Alpha and Bravo enemies, the rest neutral, as the harness sets.
    use Relationship::{Allies, Enemies, Neutral};
    let relations = [
        [Allies, Neutral, Neutral],
        [Neutral, Allies, Enemies],
        [Neutral, Enemies, Allies],
    ];
    for (from, row) in relations.into_iter().enumerate() {
        let player = players.player_mut(from as Int).expect("player");
        for (to, relation) in row.into_iter().enumerate() {
            player.set_player_relationship(to as Int, relation);
        }
    }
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
        teams.team_mut(team).expect("team").set_active();
    }
    let group_base = ai_group::create_group(&mut sim);
    ai_group::destroy_group(&mut sim, group_base);
    Game {
        sim,
        stores,
        teams,
        scripts: GameScripts::default(),
        waypoints: waypoints.to_vec(),
        named: Vec::new(),
        team_ids,
        objects: Vec::new(),
        log,
        group_base,
    }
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
        self.named.insert(0, (words[5].to_owned(), id));
    }

    fn ready_frames(&mut self, slot: ObjectSlot) -> String {
        let modules: Vec<_> = self
            .sim
            .object(slot)
            .expect("object")
            .behaviors
            .iter()
            .filter(|(_, mask)| mask.contains(FacetMask::SPECIAL_POWER))
            .map(|&(module, _)| module)
            .collect();
        let mut out = String::new();
        for module in modules {
            let mut frame = 0;
            self.sim.with_special_power_module(
                module,
                &mut |sp: &mut dyn SpecialPowerFacet, sim, ctx| {
                    frame = sp.get_ready_frame(sim, ctx);
                },
            );
            out += &format!(",{frame}");
        }
        out
    }

    fn act(&mut self, line: &str) {
        let (head, answer) = line.split_once(" = ").expect("answer");
        let words: Vec<&str> = head.split(' ').collect();
        self.run(words[1], &words[2..]);
        self.check(head, answer);
    }

    fn run(&mut self, action_type: &str, words: &[&str]) {
        let parms = words
            .iter()
            .map(|&word| {
                let mut p = Parameter::new(ParameterType::Int, 0);
                if word != "-" {
                    p.string_val = word.to_owned();
                    p.int_val = word.parse().unwrap_or(0);
                    p.real_val = word.parse().unwrap_or(0.0);
                }
                p
            })
            .collect();
        let mut action = ScriptAction {
            action_type: action_type.parse().expect("type"),
            parms,
            has_warnings: 0,
        };
        let Game {
            sim,
            stores,
            teams,
            scripts,
            waypoints,
            named,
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
                engine.execute_action(world, &mut action);
            },
        );
    }

    fn check(&mut self, head: &str, answer: &str) {
        let orders = std::mem::take(&mut self.log.lock().expect("log").orders);
        let mut got = if orders.is_empty() {
            "-".to_owned()
        } else {
            orders.join(";")
        };
        got += " /";
        for slot in self.objects.clone() {
            let o = self.sim.object(slot).expect("object");
            let group = o.ai_group.map_or(0, |g| g - self.group_base);
            got += &format!(
                " {group},{},{}",
                o.weapon_set.get_cur_weapon_slot() as i32,
                o.weapon_set.is_cur_weapon_locked()
            );
            got += &self.ready_frames(slot);
        }
        assert_eq!(got, answer, "{head}");
    }
}

#[test]
fn named_orders_match_the_reference() {
    let lines = GOLDEN
        .lines()
        .skip_while(|l| !l.starts_with("\"vectors\""))
        .skip(1)
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\",")); // the end marker has no comma
    let mut waypoints: Vec<(String, Coord3D)> = Vec::new();
    let mut labels: Vec<String> = Vec::new();
    let mut current: Option<Game> = None;
    let (mut actions, mut orders) = (0, 0);
    let mut last_frame = SimContext::new().world.frame;
    for line in lines {
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            // The reference's list is built at its head.
            "way" => {
                let at = Coord3D::new(float(words[3]), float(words[4]), 0.0);
                waypoints.insert(0, (words[2].to_owned(), at));
                labels.insert(0, words[5].trim_start_matches('-').to_owned());
            }
            // The object type list, which the script engine itself fills.
            "list" => current
                .as_mut()
                .expect("scene")
                .run(words[1], &words[2..]),
            "scene" => {
                let mut g = game(&waypoints, &labels);
                // The reference keeps its frame from scene to scene.
                g.sim.world.frame = last_frame;
                current = Some(g);
            }
            "obj" => current.as_mut().expect("scene").spawn(&words),
            "disable" => {
                let g = current.as_mut().expect("scene");
                let slot = g.objects[number(words[1])];
                g.sim.set_disabled(slot, DisabledType::Hacked);
            }
            "frame" => {
                let g = current.as_mut().expect("scene");
                last_frame = number(words[1]) as u32;
                g.sim.world.frame = last_frame;
            }
            "act" => {
                current.as_mut().expect("scene").act(line);
                actions += 1;
                orders += usize::from(!line.contains("= - /"));
            }
            "probe" => {
                let g = current.as_mut().expect("scene");
                let next = ai_group::create_group(&mut g.sim);
                assert_eq!((next - g.group_base) as usize, number(words[1]), "{line}");
                ai_group::destroy_group(&mut g.sim, next);
            }
            _ => panic!("unknown line {line}"),
        }
    }
    assert_eq!(actions, 8640);
    assert_eq!(orders, 270);
}
