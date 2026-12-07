//! `CREATE_REINFORCEMENT_TEAM` against the reference (`PKT-431`): what is made,
//! where it stands, what it holds, the orders it is left carrying out and the
//! team lists, from `tests/cpp_harness/gen_script_reinforce.cpp`.

use crate::script_host;

use script_host::Making;
use zh_common::core::dict::Dict;
use zh_common::golden_json::get_str;
use zh_common::ini::IniLoadType;
use zh_common::math::Coord3D;
use zh_common::types::{Int, ObjectId, TeamId, FALSE, TRUE};
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::modules::update::ai_update::{AiUpdate, DerivedAi};
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::TeamFactory;
use zh_logic::rules::disabled_types::DisabledType;
use zh_logic::scripts::script_types::action_type as at;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::spatial::sides_list::SidesList;
use zh_logic::terrain::TerrainLogic;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SCRIPT_REINFORCE.json");

struct Game {
    sim: SimContext,
    stores: StartupStores,
    teams: TeamFactory,
    scripts: GameScripts,
    waypoints: Vec<(String, Coord3D)>,
    named: Vec<(String, ObjectId)>,
    objects: Vec<ObjectId>,
}

fn text(key: &str) -> String {
    get_str(GOLDEN, key).expect("text").replace("\\n", "\n")
}

/// The rows; the end marker has no comma.
fn lines() -> impl Iterator<Item = &'static str> {
    GOLDEN
        .lines()
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\","))
}

fn float(word: &str) -> f32 {
    f32::from_bits(u32::from_str_radix(word, 16).expect("bits"))
}

fn or_empty(word: &str) -> &str {
    if word == "-" {
        ""
    } else {
        word
    }
}

/// `teamUnitType<n>` and its counts, the transport and the reinforcement keys.
fn team_dict(sim: &mut SimContext, words: &[&str]) -> Dict {
    let mut d = Dict::default();
    let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
    d.set_ascii_string(k("teamName"), words[0]);
    d.set_ascii_string(k("teamOwner"), words[1]);
    d.set_bool(
        k("teamIsSingleton"),
        if words[2] == "1" { TRUE } else { FALSE },
    );
    d.set_ascii_string(k("teamTransport"), or_empty(words[3]));
    d.set_bool(
        k("teamTransportsExit"),
        if words[4] == "1" { TRUE } else { FALSE },
    );
    d.set_bool(
        k("teamStartsFull"),
        if words[5] == "1" { TRUE } else { FALSE },
    );
    d.set_ascii_string(k("teamReinforcementOrigin"), or_empty(words[6]));
    for (n, unit) in words[7..].chunks(2).enumerate() {
        d.set_ascii_string(k(&format!("teamUnitType{}", n + 1)), unit[0]);
        d.set_int(k(&format!("teamUnitMinCount{}", n + 1)), 0);
        let max: Int = unit[1].parse().expect("count");
        d.set_int(k(&format!("teamUnitMaxCount{}", n + 1)), max);
    }
    d
}

fn game() -> Game {
    let mut loader = GameDataLoader::new();
    let ini = text("locomotors") + &text("objects");
    loader.load_bytes("rf.ini", ini.as_bytes(), IniLoadType::Overwrite);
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
    let mut waypoints = Vec::new();
    for line in lines().filter(|l| l.starts_with("way ")) {
        let w: Vec<&str> = line.split(' ').collect();
        let at = Coord3D::new(float(w[3]), float(w[4]), float(w[5]));
        terrain.push_waypoint_for_test(
            w[1].parse().expect("id"),
            w[2],
            at,
            [String::new(), String::new(), String::new()],
        );
        waypoints.insert(0, (w[2].to_owned(), at));
    }
    let mut sim = SimContext {
        rules: loader.rules,
        ..SimContext::new()
    };
    sim.terrain = Box::new(terrain);
    sim.init_partition(20.0, extent);
    let stores = loader.stores;

    let mut sides = SidesList::default();
    for (name, faction, human) in [
        ("", "FactionCivilian", FALSE),
        ("Alpha", "FactionAmerica", TRUE),
    ] {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut d = Dict::default();
        d.set_ascii_string(k("playerName"), name);
        d.set_ascii_string(k("playerFaction"), faction);
        d.set_bool(k("playerIsHuman"), human);
        sides.add_side(Some(&d));
    }
    for line in lines().filter(|l| l.starts_with("team ")) {
        let words: Vec<&str> = line.split(' ').collect();
        let d = team_dict(&mut sim, &words[1..]);
        sides.add_team(Some(&d));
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
    for line in lines().filter(|l| l.starts_with("team ")) {
        let name = line.split(' ').nth(1).expect("name");
        let proto = teams
            .find_team_prototype(name, &mut sim.rules.name_keys)
            .expect("prototype");
        for id in teams.instance_ids(proto) {
            sim.world.team_players.insert(id, 1);
        }
    }
    Game {
        sim,
        stores,
        teams,
        scripts: GameScripts::default(),
        waypoints,
        named: Vec::new(),
        objects: Vec::new(),
    }
}

fn c3(p: &Coord3D) -> String {
    format!(
        "{:08x}/{:08x}/{:08x}",
        p.x.to_bits(),
        p.y.to_bits(),
        p.z.to_bits()
    )
}

impl Game {
    fn run(&mut self, words: &[&str]) {
        let mut action = ScriptAction {
            action_type: at::CREATE_REINFORCEMENT_TEAM,
            parms: words
                .iter()
                .map(|w| {
                    let mut p = Parameter::new(ParameterType::Int, 0);
                    p.string_val = (*w).to_owned();
                    p
                })
                .collect(),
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
            |engine, world| engine.execute_action(world, &mut action),
        );
    }

    fn index(&self, id: ObjectId) -> String {
        self.objects
            .iter()
            .position(|&o| o == id)
            .map_or_else(|| "-2".to_owned(), |i| i.to_string())
    }

    fn team_name(&self, team: TeamId) -> String {
        self.teams
            .prototype_of(team)
            .map_or_else(|| "?".to_owned(), |p| p.name.clone())
    }

    fn describe(&mut self, at: usize) -> String {
        let Some(slot) = self.sim.find_object(self.objects[at]) else {
            return format!("{at}:gone");
        };
        let items = self.sim.contain_items(slot);
        let o = self.sim.object(slot).expect("object");
        let template = self
            .sim
            .object_template_id(slot)
            .and_then(|id| {
                let factory = &self.sim.rules.thing_factory;
                factory.find_by_template_id_final(id.0 as u16)
            })
            .map_or("?", |t| t.get_name());
        let inside = o.contained_by.map_or_else(
            || "-1".to_owned(),
            |c| self.index(self.sim.object(c).expect("container").id),
        );
        let contents = if o.contain_slot.is_none() {
            "-".to_owned()
        } else {
            let list: String = items.iter().map(|&i| self.index(i) + ".").collect();
            format!("[{list}]")
        };
        let mut out = format!(
            "{at}:{template},{},{},{:08x},{inside},{},{contents}",
            self.team_name(o.team_id),
            c3(o.thing.get_position()),
            o.thing.get_orientation().to_bits(),
            i32::from(o.is_disabled_by_type(DisabledType::Held) != FALSE),
        );
        let Some(module) = o.ai_slot else {
            return out + ",-";
        };
        let ai = self
            .sim
            .resident_state_mut(module)
            .and_then(|a| a.downcast_mut::<AiUpdate>())
            .expect("AI module");
        out += &format!(
            ",{},{},{},{}",
            ai.machine.current_state_id(),
            c3(&ai.machine.goal_position),
            ai.last_command_source as i32,
            ai.cur_locomotor_set as i32,
        );
        if let DerivedAi::DeliverPayload(d) = &ai.derived {
            out += &format!(",{},{}", c3(&d.move_to_pos), c3(&d.target_pos));
        }
        out
    }

    /// Per instance of the prototype, its activity and members; a singleton's
    /// earlier members follow their instance.
    fn team_lists(&mut self, name: &str, before: usize) -> String {
        let Some(proto) = self
            .teams
            .find_team_prototype(name, &mut self.sim.rules.name_keys)
        else {
            return String::new();
        };
        let singleton = self.teams.prototype(proto).expect("prototype").singleton;
        let mut out = String::new();
        for team in self.teams.instance_ids(proto) {
            let active = self.teams.team(team).expect("team").active;
            let members: Vec<ObjectId> = self
                .sim
                .world
                .team_members
                .get(&team)
                .into_iter()
                .flatten()
                .map(|&slot| self.sim.object(slot).expect("member").id)
                .collect();
            let list: String = members.iter().map(|&i| self.index(i) + ".").collect();
            out += &format!(" [{}:{list}]", i32::from(active));
            if singleton {
                for id in members {
                    let at = self.objects.iter().position(|&o| o == id).expect("object");
                    if at < before {
                        out += " ";
                        out += &self.describe(at);
                    }
                }
            }
        }
        out
    }
}

#[test]
fn reinforcements_match_the_reference() {
    let mut g = game();
    let mut actions = 0;
    let mut objects = 0;
    for (number, line) in lines().enumerate() {
        if !line.starts_with("act ") {
            continue;
        }
        let (head, want) = line.split_once(" =").expect("answer");
        let head: Vec<&str> = head.split(' ').collect();
        let before = g.objects.len();
        let first = g.sim.world.next_object_id;
        g.run(&head[1..]);
        for id in first..g.sim.world.next_object_id {
            g.objects.push(ObjectId(id as _));
        }
        let mut got = String::new();
        for at in before..g.objects.len() {
            got += " ";
            got += &g.describe(at);
        }
        got += " |";
        got += &g.team_lists(head[1], before);
        // Token for token, naming the first that differs.
        let (a, b): (Vec<&str>, Vec<&str>) = (
            got.split_whitespace().collect(),
            want.split_whitespace().collect(),
        );
        let differs = (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i));
        if let Some(i) = differs {
            panic!(
                "line {number} {head:?}, token {i}:\n ours {:?}\n want {:?}",
                a.get(i),
                b.get(i)
            );
        }
        actions += 1;
        objects += g.objects.len() - before;
    }
    assert_eq!((actions, objects), (90, 728));
    assert!(
        g.scripts.unported.is_empty(),
        "unported: {:?}",
        g.scripts.unported
    );
}
