//! `VictoryConditions` (PKT-435) against vectors of the unmodified reference
//! (`tests/cpp_harness/gen_pkt435_victory.cpp`): each case is replayed with the
//! same sides, teams, alliances, money and objects, and every observed row is
//! compared.

use crate::script_host;

use zh_common::core::dict::Dict;
use zh_common::golden_json::get_str;
use zh_common::ini::IniLoadType;
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Int, ObjectId, Real, Relationship, TeamId, UnsignedInt, FALSE, TRUE};

use zh_logic::arena::ObjectSlot;
use zh_logic::combat::damage::DamageInfo;
use zh_logic::economy::money::NoopMoneyCallbacks;
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::gamelogic::game_logic::sync_teams;
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::TeamFactory;
use zh_logic::rules::combat_types::{DamageType, DeathType};
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::spatial::sides_list::SidesList;

const VECTORS: &str = include_str!("../../../../docs/golden_vectors/PKT-435.json");

struct Case<'a> {
    number: usize,
    rows: Vec<&'a str>,
}

fn cases() -> Vec<Case<'static>> {
    let mut out: Vec<Case<'static>> = Vec::new();
    for line in VECTORS.lines().skip(1) {
        if line.starts_with("{\"case\"") {
            out.push(Case {
                number: out.len(),
                rows: Vec::new(),
            });
        } else if let Some(rest) = line.strip_prefix('"') {
            let end = rest.find('"').expect("closed row");
            out.last_mut().expect("case").rows.push(&rest[..end]);
        }
    }
    out
}

struct Fixture {
    sim: SimContext,
    stores: StartupStores,
}

fn fixture() -> Fixture {
    let header = VECTORS.lines().next().expect("header");
    let ini = get_str(header, "ini").expect("ini").replace("\\n", "\n");
    let mut loader = GameDataLoader::new();
    loader.load_bytes("victory.ini", ini.as_bytes(), IniLoadType::Overwrite);
    assert!(
        loader.report.failures.is_empty(),
        "{:?}",
        loader.report.failures
    );
    loader.rules.thing_factory.post_process_load();
    let mut sim = SimContext {
        rules: loader.rules,
        ..SimContext::new()
    };
    let extent = Region3D {
        lo: Coord3D::new(0.0, 0.0, 0.0),
        hi: Coord3D::new(1000.0, 1000.0, 100.0),
    };
    sim.init_partition(20.0, extent);
    Fixture {
        sim,
        stores: loader.stores,
    }
}

/// Runs `f` with the player environment of the fixture.
fn with_env<R>(f: &mut Fixture, run: impl FnOnce(&mut PlayerEnv<'_>) -> R) -> R {
    let mut scratch = SimContext::new();
    let mut world = script_host::Making(&mut scratch);
    let mut env = PlayerEnv {
        templates: &f.stores.player_templates,
        ranks: &f.stores.ranks,
        sciences: &f.sim.rules.science_store,
        name_keys: &mut f.sim.rules.name_keys,
        world: &mut world,
    };
    run(&mut env)
}

struct Game {
    f: Fixture,
    sides: SidesList,
    teams: TeamFactory,
    /// Team names in the order of the case.
    names: Vec<(String, TeamId)>,
    objects: Vec<ObjectId>,
    multiplayer: bool,
}

impl Game {
    fn new() -> Self {
        Self {
            f: fixture(),
            sides: SidesList::default(),
            teams: TeamFactory::new(),
            names: Vec::new(),
            objects: Vec::new(),
            multiplayer: false,
        }
    }

    fn key(&mut self, name: &str) -> zh_common::types::NameKeyType {
        self.f.sim.rules.name_keys.name_to_key(name)
    }

    fn team_id(&mut self, name: &str) -> TeamId {
        if let Some((_, id)) = self.names.iter().find(|(n, _)| n == name) {
            return *id;
        }
        let teams = &mut self.teams;
        let mut players = std::mem::take(&mut self.f.sim.world.players);
        let id = with_env(&mut self.f, |env| teams.find_team(name, &mut players, env));
        self.f.sim.world.players = players;
        let id = id.unwrap_or_else(|| panic!("no team {name}"));
        self.names.push((name.to_owned(), id));
        id
    }

    fn new_game(&mut self, team_names: &[String]) {
        let (sides, teams) = (&mut self.sides, &mut self.teams);
        let players = with_env(&mut self.f, |env| {
            let mut players = PlayerList::new(env);
            players.new_game(sides, teams, env);
            players
        });
        self.f.sim.world.players = players;
        sync_teams(&mut self.f.sim, &self.teams);
        for name in team_names {
            self.team_id(name);
        }
    }

    fn spawn(&mut self, template: &str, team: &str, pos: Coord3D) {
        let team = self.team_id(team);
        let sim = &mut self.f.sim;
        let tmpl = sim
            .rules
            .thing_factory
            .find_template_id(template)
            .expect(template);
        let slot = sim.spawn_object(tmpl, team, pos, 0.0);
        let id = sim.world.objects.id_of(slot).expect("id");
        self.objects.push(id);
        if let Some(t) = self.teams.team_mut(team) {
            t.add_member(id);
        }
    }

    fn slot(&self, n: usize) -> Option<ObjectSlot> {
        self.f.sim.world.objects.slot_by_id(self.objects[n])
    }

    fn kill(&mut self, n: usize) {
        let slot = self.slot(n).expect("object");
        let mut damage = DamageInfo::default();
        damage.input.damage_type = DamageType::Unresistable;
        damage.input.death_type = DeathType::Normal;
        damage.input.source_id = ObjectId::INVALID;
        damage.input.amount = self.f.sim.object_max_health(slot);
        damage.input.kill = TRUE;
        self.f.sim.attempt_damage(slot, &mut damage);
    }

    fn observe(&mut self) -> [String; 3] {
        let sim = &self.f.sim;
        let victory = &sim.world.victory_conditions;
        let mut first = String::from("= p");
        for i in 0..sim.world.players.player_count() {
            let player = sim.world.players.player(i).expect("player");
            let at = Coord3D::new(50.0, 50.0, 0.0);
            first.push_str(&format!(
                " {}{}{}{}:{}:{}",
                u8::from(victory.has_single_player_been_defeated(sim, &self.teams, i)),
                u8::from(victory.has_achieved_victory(i) != FALSE),
                u8::from(victory.has_been_defeated(i) != FALSE),
                u8::from(player.is_dead),
                player.money.count_money(),
                sim.world.partition.shroud_status_at(i, &at) as Int,
            ));
        }
        let (av, ad) = if self.multiplayer {
            (
                victory.is_local_allied_victory(),
                victory.is_local_allied_defeat(),
            )
        } else {
            (false, false)
        };
        let local = format!(
            "= local av={} ad={} ld={} obs={} end={}",
            u8::from(av),
            u8::from(ad),
            u8::from(victory.is_local_defeat()),
            u8::from(victory.am_i_observer()),
            victory.end_frame()
        );
        let mut objects = String::from("= o");
        for n in 0..self.objects.len() {
            let Some(object) = self.slot(n).and_then(|s| sim.world.objects.get(s)) else {
                objects.push_str(" -");
                continue;
            };
            let team = self
                .names
                .iter()
                .find(|(_, id)| *id == object.team_id)
                .map_or("-", |(name, _)| name.as_str());
            objects.push_str(&format!(
                " {}{}{}:{}",
                u8::from(object.is_effectively_dead() != FALSE),
                u8::from(object.is_destroyed()),
                u8::from(object.contained_by.is_some()),
                team
            ));
        }
        [first, local, objects]
    }
}

fn int(word: &str) -> i64 {
    word.parse().unwrap_or_else(|_| panic!("number {word}"))
}

fn real(word: &str) -> Real {
    Real::from_bits(u32::from_str_radix(word, 16).expect("bits"))
}

fn relationship(word: &str) -> Relationship {
    match int(word) {
        0 => Relationship::Enemies,
        1 => Relationship::Neutral,
        _ => Relationship::Allies,
    }
}

fn dashless(word: &str) -> &str {
    if word == "-" {
        ""
    } else {
        word
    }
}

/// Replays one case and returns how many observed rows it compared.
fn run_case(case: &Case<'_>) -> usize {
    let mut game = Game::new();
    let mut team_names = Vec::new();
    let mut observed: std::collections::VecDeque<String> = Default::default();
    let mut checked = 0;
    for (at, row) in case.rows.iter().enumerate() {
        let words: Vec<&str> = row.split(' ').collect();
        match words[0] {
            "mp" => game.multiplayer = words[1] == "1",
            "side" => {
                let mut d = Dict::default();
                d.set_ascii_string(game.key("playerName"), dashless(words[1]));
                d.set_ascii_string(game.key("playerFaction"), dashless(words[2]));
                d.set_bool(
                    game.key("playerIsHuman"),
                    if words[3] == "1" { TRUE } else { FALSE },
                );
                d.set_bool(
                    game.key("multiplayerIsLocal"),
                    if words[4] == "1" { TRUE } else { FALSE },
                );
                game.sides.add_side(Some(&d));
            }
            "team" => {
                let mut d = Dict::default();
                d.set_ascii_string(game.key("teamName"), words[1]);
                d.set_ascii_string(game.key("teamOwner"), dashless(words[2]));
                d.set_bool(game.key("teamIsSingleton"), TRUE);
                game.sides.add_team(Some(&d));
                team_names.push(words[1].to_owned());
            }
            "newgame" => game.new_game(&team_names),
            "rel" => {
                let (a, b) = (int(words[1]) as Int, int(words[2]) as Int);
                let players = &mut game.f.sim.world.players;
                players
                    .player_mut(a)
                    .expect("player")
                    .set_player_relationship(b, relationship(words[3]));
            }
            "trel" => {
                let team = game.team_id(words[2]);
                game.f
                    .sim
                    .world
                    .players
                    .player_mut(int(words[1]) as Int)
                    .expect("player")
                    .set_team_relationship(team, relationship(words[3]));
            }
            "money" => {
                game.f
                    .sim
                    .world
                    .players
                    .player_mut(int(words[1]) as Int)
                    .expect("player")
                    .money
                    .deposit(
                        int(words[2]) as UnsignedInt,
                        FALSE,
                        FALSE,
                        &mut NoopMoneyCallbacks,
                    );
            }
            "obj" => {
                let pos = Coord3D::new(real(words[3]), real(words[4]), 0.0);
                game.spawn(words[1], words[2], pos);
            }
            "cache" => {
                let sim = &mut game.f.sim;
                let mut victory = std::mem::take(&mut sim.world.victory_conditions);
                victory.cache_player_ptrs(sim, game.multiplayer);
                victory.conditions = int(words[1]) as Int;
                sim.world.victory_conditions = victory;
                sim.world.players.change_local_player(0);
                observed.extend(game.observe());
            }
            "kill" => game.kill(int(words[1]) as usize),
            "destroy" => {
                let slot = game.slot(int(words[1]) as usize).expect("object");
                game.f.sim.destroy_object(slot);
            }
            "update" => {
                let sim = &mut game.f.sim;
                sim.world.frame = int(words[1]) as UnsignedInt;
                let mut victory = std::mem::take(&mut sim.world.victory_conditions);
                victory.update(sim, &game.teams, &game.f.stores.player_templates);
                sim.world.victory_conditions = victory;
                observed.extend(game.observe());
            }
            "=" => {
                let got = observed.pop_front().expect("an observation");
                assert_eq!(&got, row, "case {} row {at}", case.number);
                checked += 1;
            }
            other => panic!("unknown row {other}"),
        }
    }
    assert!(observed.is_empty(), "case {}: rows left over", case.number);
    checked
}

#[test]
fn matches_reference_vectors() {
    let cases = cases();
    assert_eq!(cases.len(), 600);
    let observed: usize = cases.iter().map(run_case).sum();
    let expected = VECTORS.lines().filter(|l| l.starts_with("\"= ")).count();
    assert_eq!(observed, expected);
    assert!(observed > 600 * 9);
}
