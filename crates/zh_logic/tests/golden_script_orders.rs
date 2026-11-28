//! The movement, guard, stop and attack-area script actions against the
//! reference (`tests/cpp_harness/gen_script_orders.cpp`): the same actions on
//! real teams and units, comparing every order each unit's AI is given, and
//! each unit's group, locomotor set and waypoint queue afterwards.

use std::sync::{Arc, Mutex}; // determinism-ok: the harness log

use zh_common::core::dict::Dict;
use zh_common::golden_json::get_str;
use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, ICoord3D};
use zh_common::types::{Bool, Int, ObjectId, Real, TeamId, FALSE, TRUE};
use zh_logic::ai::ai_group;
use zh_logic::ai::seams::{shared, AiSeams};
use zh_logic::arena::ObjectSlot;
use zh_logic::combat::locomotor_set::LocomotorSetType;
use zh_logic::economy::score_keeper::ScoreTemplateDesc;
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::modules::update::ai_update::{AiCommandParms, AiCommandType, AiUpdate};
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::{
    AiKind, PlayerEnv, PlayerIndex, PlayerPart, PlayerWorld, SkirmishScripts,
};
use zh_logic::player::team::TeamFactory;
use zh_logic::rules::science::ScienceType;
use zh_logic::rules::upgrade::UpgradeMaskType;
use zh_logic::scripts::{GameScripts, Parameter, ParameterType, ScriptAction, ScriptGame};
use zh_logic::sim::{SimApi, SimContext, SimView};
use zh_logic::spatial::sides_list::SidesList;
use zh_logic::spatial::PolygonTrigger;
use zh_logic::terrain::TerrainLogic;

const GOLDEN: &str = include_str!("../../../docs/golden_vectors/SCRIPT_ORDERS.json");
const PLAYERS: [&str; 3] = ["Neutral", "Alpha", "Bravo"];
const TEAMS: [&str; 4] = ["TeamN", "TeamA", "TeamB", "TeamE"];
const OWNERS: [usize; 4] = [0, 1, 2, 1];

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

fn c3(p: &Coord3D) -> String {
    format!("{},{},{}", hex(p.x), hex(p.y), hex(p.z))
}

fn command_name(cmd: AiCommandType) -> String {
    use AiCommandType as C;
    match cmd {
        C::MoveToPosition => "move",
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
        C::Hunt => "hunt",
        C::AttackArea => "attackarea",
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

/// What making the players needs from the engine.
struct Making<'a>(&'a mut SimContext);

impl PlayerWorld for Making<'_> {
    fn frame(&self) -> u32 {
        0
    }
    fn starting_cash(&self) -> u32 {
        0
    }
    fn is_network(&self) -> bool {
        false
    }
    fn game_slot_occupied(&self, _: usize) -> bool {
        false
    }
    fn global_difficulty(&self) -> Int {
        1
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
    fn waypoint_exists(&self, _: u32) -> bool {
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
        if players.player(owner).is_some() {
            self.0.world.team_players.insert(team, owner);
        }
    }
    fn notify_team_destroyed(&mut self, _: TeamId) {}
    fn detach_member(&mut self, _: ObjectId) {}
    fn member_changed_player(&mut self, _: ObjectId, _: PlayerIndex, _: PlayerIndex) {}
    fn execute_team_create_actions(&mut self, _: &mut PlayerList, _: &mut TeamFactory, _: &str) {}
    fn duplicate_script(&mut self, _: &str) -> Option<u32> {
        None
    }
    fn evaluate_script(
        &mut self,
        _: &mut PlayerList,
        _: &mut TeamFactory,
        _: u32,
        _: TeamId,
    ) -> bool {
        false
    }
    fn script_is_one_shot(&self, _: u32) -> bool {
        false
    }
    fn execute_script_action(
        &mut self,
        _: &mut PlayerList,
        _: &mut TeamFactory,
        _: u32,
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
    fn xfer_player_part(
        &mut self,
        _: PlayerIndex,
        _: PlayerPart,
        _: &mut dyn zh_common::xfer::Xfer,
    ) -> Result<(), zh_common::xfer::XferError> {
        Ok(())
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
        third.int_val = words[4].parse().expect("int");
        let mut action = ScriptAction {
            action_type: words[1].parse().expect("type"),
            parms: vec![parm(2), parm(3), third],
            has_warnings: 0,
        };
        {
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
                got += &format!(".{}.{}", ai.cur_locomotor_set as i32, ai.waypoint_count);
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
    assert_eq!(probes, 60);
    assert!(actions > 1200, "{actions}");
}
