//! The script action that gives a team to another player, against the reference
//! (`tests/cpp_harness/gen_script_team_transfer.cpp`): each object's player, health,
//! unsellable status, idleness and dozer repair target, and each player's radars,
//! captured buildings, power and team prototype order, after TEAM_TRANSFER_TO_PLAYER;
//! and what a skirmish computer player's sale of a faction structure it takes leaves
//! (status, construction percent, the sell list).
//! Not exercised: the sale of one that produces, contains or parks (`sell_list.rs` is the
//! sale itself), and shroud (`golden_partition_object_shroud`).

mod script_host;

use script_host::Making;
use zh_common::core::dict::Dict;
use zh_common::ini::IniLoadType;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, ObjectId, Relationship, TeamId, FALSE};
use zh_logic::arena::ObjectSlot;
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::modules::module::CommandSourceType;
use zh_logic::modules::update::ai_update::{AiUpdate, DerivedAi};
use zh_logic::modules::update::dozer_ai_update::{new_task, DOZER_TASK_REPAIR};
use zh_logic::object::object_script_status_bits::OBJECT_STATUS_SCRIPT_UNSELLABLE;
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::{AiKind, PlayerEnv};
use zh_logic::player::team::{sync_team_to_sim_world, TeamFactory, TeamPrototypeId};
use zh_logic::rules::object_status_types::ObjectStatusType;
use zh_logic::scripts::script_types::action_type as at;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::{SimApi, SimContext, SimView};
use zh_logic::spatial::sides_list::SidesList;
use zh_logic::terrain::TerrainLogic;

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/SCRIPT_TEAM_TRANSFER.json");
const PLAYERS: [&str; 3] = ["Neutral", "Alpha", "Bravo"];
/// Name in this world, name in the vectors, owner.
const TEAMS: [(&str, &str, usize); 6] = [
    ("team", "teamNeutral", 0),
    ("teamAlpha", "teamAlpha", 1),
    ("teamBravo", "teamBravo", 2),
    ("TtA", "TtA", 1),
    ("Multi1", "Multi1", 1),
    ("TtB", "TtB", 2),
];

const INI: &str = "PlayerTemplate FactionCivilian\n  Side = Civilian\nEnd\n\
PlayerTemplate FactionAmerica\n  Side = America\nEnd\n\
Locomotor TtWheels\n  Surfaces = GROUND\n  Appearance = FOUR_WHEELS\n  Speed = 30\n  \
TurnRate = 180\n  Acceleration = 100\n  Braking = 100\nEnd\n\
Upgrade Upgrade_TtRadar\n  Type = PLAYER\nEnd\n\
Upgrade Upgrade_TtHealth\n  Type = PLAYER\nEnd\n";

fn unit(name: &str, kind_of: &str, rest: &str) -> String {
    format!(
        "Object {name}\n  KindOf = {kind_of}\n  Geometry = CYLINDER\n  GeometryMajorRadius = 6\n  \
         GeometryHeight = 8\n  GeometryIsSmall = No\n  Body = ActiveBody ModuleTag_Body\n    \
         MaxHealth = 100\n    InitialHealth = 100\n  End\n{rest}End\n"
    )
}

fn objects_ini() -> String {
    unit(
        "TtDozer",
        "SELECTABLE VEHICLE DOZER",
        "  Behavior = DozerAIUpdate ModuleTag_AI\n    RepairHealthPercentPerSecond = 10%\n    \
         BoredTime = 600\n    BoredRange = 60\n  End\n  Locomotor = SET_NORMAL TtWheels\n",
    ) + &unit(
        "TtUnit",
        "SELECTABLE VEHICLE",
        "  Behavior = AIUpdateInterface ModuleTag_AI\n  End\n  Locomotor = SET_NORMAL TtWheels\n  \
         Behavior = MaxHealthUpgrade ModuleTag_Health\n    TriggeredBy = Upgrade_TtHealth\n    \
         AddMaxHealth = 50\n    ChangeType = ADD_CURRENT_HEALTH_TOO\n  End\n",
    ) + &unit(
        "TtRadar",
        "STRUCTURE FS_POWER",
        "  EnergyProduction = 10\n  Behavior = RadarUpgrade ModuleTag_Radar\n    \
         TriggeredBy = Upgrade_TtRadar\n  End\n",
    ) + &unit("TtDrain", "STRUCTURE", "  EnergyProduction = -4\n")
        + &unit("TtTech", "STRUCTURE TECH_BUILDING", "")
        + &unit("TtFactory", "STRUCTURE FS_FACTORY", "")
        + &unit("TtHome", "STRUCTURE COMMANDCENTER", "")
        + &unit("TtTruck", "VEHICLE FS_FACTORY", "")
}

struct Game {
    sim: SimContext,
    stores: StartupStores,
    teams: TeamFactory,
    scripts: GameScripts,
    waypoints: Vec<(String, Coord3D)>,
    named: Vec<(String, ObjectId)>,
    objects: Vec<ObjectId>,
}

fn game() -> Game {
    let mut loader = GameDataLoader::new();
    let ini = INI.to_owned() + &objects_ini();
    loader.load_bytes("sc.ini", ini.as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    loader.rules.thing_factory.post_process_load();
    let mut terrain = TerrainLogic::new();
    terrain.set_synthetic_bounds(100, 100, 100.0);
    let extent = terrain.extent();
    let mut sim = SimContext {
        rules: loader.rules,
        ..SimContext::new()
    };
    sim.terrain = Box::new(terrain);
    sim.init_partition(20.0, extent);
    let stores = loader.stores;

    let mut sides = SidesList::default();
    for (i, name) in PLAYERS.iter().enumerate() {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut d = Dict::default();
        d.set_ascii_string(k("playerName"), if i == 0 { "" } else { name });
        let faction = if i == 0 {
            "FactionCivilian"
        } else {
            "FactionAmerica"
        };
        d.set_ascii_string(k("playerFaction"), faction);
        d.set_bool(k("playerIsHuman"), FALSE);
        sides.add_side(Some(&d));
    }
    for (name, _, owner) in TEAMS {
        let mut k = |s: &str| sim.rules.name_keys.name_to_key(s);
        let mut d = Dict::default();
        let owner = if owner == 0 { "" } else { PLAYERS[owner] };
        d.set_ascii_string(k("teamName"), name);
        d.set_ascii_string(k("teamOwner"), owner);
        d.set_bool(k("teamIsSingleton"), Bool::from(name != "Multi1"));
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
    let mut game = Game {
        sim,
        stores,
        teams,
        scripts: GameScripts::default(),
        waypoints: vec![("WP1".to_owned(), Coord3D::new(300.0, 300.0, 0.0))],
        named: Vec::new(),
        objects: Vec::new(),
    };
    for index in 0..PLAYERS.len() as Int {
        let player = game.sim.world.players.player(index).expect("player");
        let default = player.default_team.expect("default team");
        game.sim.world.player_default_teams.insert(index, default);
    }
    for i in 0..TEAMS.len() {
        if i == 4 {
            continue;
        }
        let team = game.instances(i)[0];
        let players = game.sim.world.players.clone();
        sync_team_to_sim_world(&mut game.sim.world, &players, &game.teams, team);
        game.teams.team_mut(team).expect("team").set_active();
    }
    // Alpha owns the radar upgrade and Bravo the health upgrade, from the start.
    for (player, upgrade) in [(1, "Upgrade_TtRadar"), (2, "Upgrade_TtHealth")] {
        let team = game.sim.world.player_default_teams[&player];
        game.sim.grant_player_upgrade(team, upgrade);
    }
    game
}

impl Game {
    fn instances(&mut self, index: usize) -> Vec<TeamId> {
        let id = self
            .teams
            .find_team_prototype(TEAMS[index].0, &mut self.sim.rules.name_keys)
            .expect("prototype");
        self.teams.instance_ids(id)
    }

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

    fn make(&mut self, words: &[&str]) {
        let before = self.sim.world.next_object_id;
        // The vectors call the neutral default team by the reference harness's name.
        let team = TEAMS.iter().find(|t| t.1 == words[2]).expect("team").0;
        self.run(
            at::CREATE_NAMED_ON_TEAM_AT_WAYPOINT,
            &[words[0], words[1], team, "WP1"],
        );
        for id in before..self.sim.world.next_object_id {
            self.objects.push(ObjectId(id as _));
        }
    }

    fn slot(&self, at: &str) -> ObjectSlot {
        let id = self.objects[at.parse::<usize>().expect("object")];
        self.sim.find_object(id).expect("object")
    }

    fn repair_target(&mut self, slot: ObjectSlot) -> Option<ObjectId> {
        let module = self.sim.object(slot)?.ai_slot?;
        let ai = self.sim.resident_state_mut(module)?;
        match &ai.downcast_mut::<AiUpdate>()?.derived {
            DerivedAi::Dozer(d) => Some(d.brain.tasks[DOZER_TASK_REPAIR as usize].target),
            _ => None,
        }
    }

    fn states(&mut self) -> String {
        let mut out = String::new();
        for at in 0..self.objects.len() {
            let Some(slot) = self.sim.find_object(self.objects[at]) else {
                out += " -";
                continue;
            };
            let o = self.sim.object(slot).expect("object");
            let (team, has_ai) = (o.team_id, o.ai_slot.is_some());
            let locked = o.script_status & OBJECT_STATUS_SCRIPT_UNSELLABLE != 0;
            let player = self.sim.world.team_players[&team];
            let idle = match has_ai {
                true => i32::from(self.sim.ai_is_idle(slot) != FALSE).to_string(),
                false => "-".to_owned(),
            };
            let task = match self.repair_target(slot) {
                None => "-".to_owned(),
                Some(id) if id == ObjectId::INVALID => "none".to_owned(),
                Some(id) => self
                    .objects
                    .iter()
                    .position(|&o| o == id)
                    .map_or("x".to_owned(), |i| i.to_string()),
            };
            out += &format!(
                " {player},{:08x},{},{idle},{task}",
                self.sim.object_health(slot).to_bits(),
                i32::from(locked),
            );
        }
        out
    }

    fn player_lists(&mut self) -> String {
        let mut ids: Vec<(TeamPrototypeId, &str)> = Vec::new();
        for (name, shown, _) in TEAMS {
            let id = self
                .teams
                .find_team_prototype(name, &mut self.sim.rules.name_keys);
            ids.push((id.expect("prototype"), shown));
        }
        let mut out = String::new();
        let frame = self.sim.world.frame;
        for index in 0..PLAYERS.len() as Int {
            let p = self.sim.world.players.player(index).expect("player");
            out += &format!(
                " {},{},{},{},{}[",
                p.radar_count,
                p.score_keeper.total_tech_buildings_captured,
                p.score_keeper.total_faction_buildings_captured,
                p.energy.get_production(frame),
                p.energy.get_consumption(),
            );
            for proto in &p.team_prototypes {
                let shown = ids.iter().find(|i| i.0 == *proto).expect("known").1;
                out += &format!("{shown},");
            }
            out += "]";
            // The simulation's own copy lists the prototypes that have instances.
            let own: Vec<Vec<TeamId>> = p
                .team_prototypes
                .iter()
                .map(|&proto| self.teams.instance_ids(proto))
                .filter(|instances| !instances.is_empty())
                .collect();
            let copy = &self.sim.world.player_team_prototypes[&index];
            assert_eq!(copy, &own, "player {index}");
        }
        out
    }

    fn sales(&self) -> String {
        let mut out = String::new();
        for &id in &self.objects {
            let Some(slot) = self.sim.find_object(id) else {
                out += " -";
                continue;
            };
            let o = self.sim.object(slot).expect("object");
            let has = |s: ObjectStatusType| i32::from(o.status.test(s.as_i32()) != FALSE);
            out += &format!(
                " {},{},{:08x}",
                has(ObjectStatusType::Sold),
                has(ObjectStatusType::Unselectable),
                o.construction_percent.to_bits(),
            );
        }
        out += " $";
        for info in &self.sim.world.sell_list {
            let at = self.objects.iter().position(|&o| o == info.id);
            let at = at.map_or("x".to_owned(), |i| i.to_string());
            out += &format!(" {at}:{}", info.sell_frame);
        }
        out
    }

    /// The end of a frame: the destroyed go, and their names with them.
    fn sweep(&mut self) {
        self.sim.process_destroy_list();
        let gone: Vec<(String, ObjectId)> = self
            .named
            .iter()
            .filter(|(_, id)| self.sim.find_object(*id).is_none())
            .cloned()
            .collect();
        for (name, id) in gone {
            self.named.retain(|(_, n)| *n != id);
            self.scripts.engine.notify_of_object_destruction(&name, id);
        }
    }
}

#[test]
fn transfers_between_players_match_the_reference() {
    let mut g = game();
    let (mut given, mut cancelled, mut sold) = (0, 0, 0);
    let lines = GOLDEN
        .lines()
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\",")); // the end marker has no comma
    for (number, line) in lines.enumerate() {
        let words: Vec<&str> = line.split(' ').collect();
        match words[0] {
            "make" => g.make(&words[1..]),
            "busy" => {
                let slot = g.slot(words[1]);
                g.sim.ai_busy(slot, CommandSourceType::FromScript);
            }
            "repair" => {
                let (dozer, target) = (g.slot(words[1]), g.slot(words[2]));
                let module = g.sim.object(dozer).expect("dozer").ai_slot.expect("AI");
                let ctx = g.sim.world.modules.meta(module).context(module);
                new_task(&mut g.sim, ctx, DOZER_TASK_REPAIR, target);
            }
            "lock" => {
                let slot = g.slot(words[1]);
                g.sim.object_mut(slot).expect("object").script_status |=
                    OBJECT_STATUS_SCRIPT_UNSELLABLE;
            }
            "ally" => {
                let n: Vec<Int> = words[1..]
                    .iter()
                    .map(|w| w.parse().expect("number"))
                    .collect();
                let relation = [
                    Relationship::Enemies,
                    Relationship::Neutral,
                    Relationship::Allies,
                ][n[2] as usize];
                g.sim
                    .world
                    .players
                    .player_mut(n[0])
                    .expect("player")
                    .set_player_relationship(n[1], relation);
            }
            "ai" => {
                let player: Int = words[1].parse().expect("player");
                let ai = (words[2] == "1").then_some(AiKind::Skirmish);
                g.sim.world.players.player_mut(player).expect("player").ai = ai;
            }
            "give" => {
                let (head, want) = line.split_once(" =").expect("answer");
                let head: Vec<&str> = head.split(' ').collect();
                // The reference harness names the neutral player and its team.
                let team = TEAMS
                    .iter()
                    .find(|t| t.1 == head[1])
                    .map_or(head[1], |t| t.0);
                let player = if head[2] == "Neutral" { "" } else { head[2] };
                g.run(at::TEAM_TRANSFER_TO_PLAYER, &[team, player]);
                let got = format!("{} |{} ${}", g.states(), g.player_lists(), g.sales());
                assert_eq!(got, want, "line {number}: {head:?}");
                sold += g.sim.world.sell_list.len();
                cancelled += got.matches(",none").count();
                g.sweep();
                given += 1;
            }
            other => panic!("unknown line {other}"),
        }
    }
    assert!(
        given > 200 && cancelled > 100 && sold > 1000,
        "{given} {cancelled} {sold}"
    );
    assert!(
        g.scripts
            .unported
            .keys()
            .all(|&call| call == "Object::setCustomIndicatorColor"),
        "unported: {:?}",
        g.scripts.unported
    );
}
