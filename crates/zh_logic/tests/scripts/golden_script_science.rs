//! The script science actions against the reference
//! (`tests/cpp_harness/gen_script_science.cpp`): buying, granting and the
//! availability of a science, and each player's points, lists and academy count
//! after every action.

use crate::script_host;

use script_host::Making;
use zh_common::core::dict::Dict;
use zh_common::ini::IniLoadType;
use zh_common::types::{Bool, Int, FALSE};
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::TeamFactory;
use zh_logic::rules::science::ScienceType;
use zh_logic::scripts::script_types::action_type as at;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::SimContext;
use zh_logic::spatial::sides_list::SidesList;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SCRIPT_SCIENCE.json");
/// The neutral player is named `Neutral` in the vectors and `""` here.
const PLAYERS: [&str; 3] = ["", "Alpha", "Bravo"];
const SCIENCES: [&str; 6] = [
    "SCI_A",
    "SCI_B",
    "SCI_C",
    "SCI_Free",
    "SCI_Locked",
    "SCI_Dear",
];

struct Game {
    sim: SimContext,
    stores: StartupStores,
    teams: TeamFactory,
    scripts: GameScripts,
}

fn game(ini: &str) -> Game {
    let ini = format!(
        "{ini}PlayerTemplate FactionCivilian\n  Side = Civilian\nEnd\n\
         PlayerTemplate FactionAmerica\n  Side = America\nEnd\n"
    );
    let mut loader = GameDataLoader::new();
    loader.load_bytes("sc.ini", ini.as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    let mut sim = SimContext {
        rules: loader.rules,
        ..SimContext::new()
    };
    let stores = loader.stores;

    let mut sides = SidesList::default();
    for (i, name) in PLAYERS.iter().enumerate() {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut d = Dict::default();
        d.set_ascii_string(k("playerName"), name);
        let faction = if i == 0 {
            "FactionCivilian"
        } else {
            "FactionAmerica"
        };
        d.set_ascii_string(k("playerFaction"), faction);
        d.set_bool(k("playerIsHuman"), FALSE);
        sides.add_side(Some(&d));
    }
    for name in PLAYERS {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut d = Dict::default();
        d.set_ascii_string(k("teamName"), &format!("team{name}"));
        d.set_ascii_string(k("teamOwner"), name);
        d.set_bool(k("teamIsSingleton"), Bool::from(true));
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
    Game {
        sim,
        stores,
        teams,
        scripts: GameScripts::default(),
    }
}

impl Game {
    fn run(&mut self, kind: Int, words: &[&str]) {
        let mut action = ScriptAction {
            action_type: kind,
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
        } = self;
        let mut named = Vec::new();
        scripts.with_world(
            sim,
            ScriptGame {
                teams,
                stores,
                waypoints: &[],
                named_objects: &mut named,
            },
            |engine, world| engine.execute_action(world, &mut action),
        );
    }

    fn list(&self, sciences: &[ScienceType]) -> String {
        let mut out = String::new();
        for &science in sciences {
            for (i, name) in SCIENCES.iter().enumerate() {
                if self.sim.rules.name_keys.lookup_key(name).map(|k| k.0) == Some(science) {
                    out.push_str(&i.to_string());
                }
            }
        }
        if out.is_empty() {
            out.push('-');
        }
        out
    }

    fn state(&self) -> String {
        let mut out = String::new();
        for index in 1..PLAYERS.len() {
            let p = self.sim.world.players.player(index as Int).expect("player");
            out.push_str(&format!(
                " {}/{}/{}/{}/{}/{}",
                p.science_purchase_points,
                p.academy.generals_points_spent,
                self.list(&p.sciences),
                self.list(&p.sciences_disabled),
                self.list(&p.sciences_hidden),
                self.list(&self.scripts.engine.acquired_sciences[index]),
            ));
        }
        out
    }
}

#[test]
fn script_science_actions_match_the_reference() {
    let mut lines = GOLDEN
        .lines()
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\",")); // the end marker has no comma
    let ini = lines
        .next()
        .and_then(|l| l.strip_prefix("ini "))
        .expect("ini");
    // The JSON holds the text's newlines as `\n`.
    let mut g = game(&ini.replace("\\n", "\n"));
    let (mut bought, mut blocked, mut asked) = (0, 0, 0);
    for (number, line) in lines.enumerate() {
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            "clear" => {
                for index in 1..PLAYERS.len() {
                    let p = g
                        .sim
                        .world
                        .players
                        .player_mut(index as Int)
                        .expect("player");
                    p.sciences.clear();
                    p.sciences_disabled.clear();
                    p.sciences_hidden.clear();
                    if number == 0 {
                        p.science_purchase_points = 0;
                        p.academy.generals_points_spent = 0;
                    }
                    g.scripts.engine.acquired_sciences[index].clear();
                }
                continue;
            }
            "points" => {
                let index: Int = words[1].parse().expect("player");
                let p = g.sim.world.players.player_mut(index).expect("player");
                p.science_purchase_points = words[2].parse().expect("points");
                continue;
            }
            _ => {}
        }
        let who = if words[1] == "-" { "" } else { words[1] };
        let spent = |g: &Game| -> u32 {
            (1..3)
                .map(|i| {
                    g.sim
                        .world
                        .players
                        .player(i)
                        .expect("player")
                        .academy
                        .generals_points_spent
                })
                .sum()
        };
        let before = spent(&g);
        match words[0] {
            "purchase" => g.run(at::PLAYER_PURCHASE_SCIENCE, &[who, words[2]]),
            "grant" => g.run(at::PLAYER_GRANT_SCIENCE, &[who, words[2]]),
            "avail" => g.run(at::PLAYER_SCIENCE_AVAILABILITY, &[who, words[2], words[3]]),
            other => panic!("unknown line {other}"),
        }
        let want = &line[line.find(" =").expect("answer") + 2..];
        assert_eq!(g.state(), want, "line {number}: {line}");
        if words[0] == "purchase" {
            if spent(&g) > before {
                bought += 1;
            } else {
                blocked += 1;
            }
        }
        asked += 1;
    }
    assert!(
        asked > 650 && bought > 30 && blocked > 100,
        "{asked} {bought} {blocked}"
    );
    assert!(g.scripts.unported.is_empty(), "{:?}", g.scripts.unported);
}
