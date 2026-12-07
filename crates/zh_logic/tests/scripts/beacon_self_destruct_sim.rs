//! `MSG_SET_BEACON_TEXT`, `MSG_REMOVE_BEACON` and `MSG_SELF_DESTRUCT`
//! (`GameLogic::onSetBeaconText`, `onRemoveBeacon` and `onSelfDestruct`,
//! vendor/GeneralsX `GameLogicDispatch.cpp`) over a synthetic world of three sides.

use crate::script_host;

use zh_common::core::dict::Dict;
use zh_common::ini::IniLoadType;
use zh_common::io::recorder::{ReplayArg, ReplayCommand};
use zh_common::math::{Coord3D, Region3D};
use zh_common::types::{Int, ObjectId, Relationship, TeamId, UnsignedInt, FALSE, TRUE};

use zh_logic::arena::ObjectSlot;
use zh_logic::economy::money::NoopMoneyCallbacks;
use zh_logic::gamelogic::command_target::{
    dispatch_command, dispatch_game_command, CommandGame, CommandPlayers, CommandState,
    MSG_PLACE_BEACON, MSG_REMOVE_BEACON, MSG_SELF_DESTRUCT, MSG_SET_BEACON_TEXT,
};
use zh_logic::gamelogic::game_engine::{GameDataLoader, StartupStores};
use zh_logic::gamelogic::game_logic::sync_teams;
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::TeamFactory;
use zh_logic::scripts::ScriptEngine;
use zh_logic::sim::{prelude::*, BeaconEvent, SimContext};
use zh_logic::spatial::sides_list::SidesList;

const INI: &str = "\
PlayerTemplate FactionCivilian
  Side = Civilian
End
PlayerTemplate FactionAmerica
  Side = America
  BeaconName = TestBeacon
End
PlayerTemplate FactionChina
  Side = China
  BeaconName = TestBeacon
End
Object TestBeacon
  KindOf = STRUCTURE SELECTABLE
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
End
Object Grunt
  KindOf = INFANTRY SELECTABLE
  Body = ActiveBody ModuleTag_Body
    MaxHealth = 100
    InitialHealth = 100
  End
  Behavior = DestroyDie ModuleTag_Die
  End
End
";

fn with_env<R>(
    sim: &mut SimContext,
    stores: &StartupStores,
    run: impl FnOnce(&mut PlayerEnv<'_>) -> R,
) -> R {
    let mut scratch = SimContext::new();
    let mut world = script_host::Making(&mut scratch);
    let mut env = PlayerEnv {
        templates: &stores.player_templates,
        ranks: &stores.ranks,
        sciences: &sim.rules.science_store,
        name_keys: &mut sim.rules.name_keys,
        world: &mut world,
    };
    run(&mut env)
}

struct Game {
    sim: SimContext,
    stores: StartupStores,
    teams: TeamFactory,
    state: CommandState,
    objects: Vec<ObjectId>,
}

impl Game {
    /// Players 1, 2 and 3 on top of the neutral player 0; 1 and 2 are allied, 3 is
    /// everyone's enemy. Player 1 is the local player.
    fn new() -> Self {
        let mut loader = GameDataLoader::new();
        loader.load_bytes("beacons.ini", INI.as_bytes(), IniLoadType::Overwrite);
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
        sim.init_partition(
            20.0,
            Region3D {
                lo: Coord3D::new(0.0, 0.0, 0.0),
                hi: Coord3D::new(1000.0, 1000.0, 100.0),
            },
        );
        let mut game = Self {
            sim,
            stores: loader.stores,
            teams: TeamFactory::new(),
            state: CommandState::default(),
            objects: Vec::new(),
        };
        let mut sides = SidesList::default();
        for (name, faction, local) in [
            ("-", "FactionCivilian", false),
            ("p1", "FactionAmerica", true),
            ("p2", "FactionChina", false),
            ("p3", "FactionChina", false),
        ] {
            let mut d = Dict::default();
            let key = |game: &mut Game, k: &str| game.sim.rules.name_keys.name_to_key(k);
            let k = key(&mut game, "playerName");
            d.set_ascii_string(k, if name == "-" { "" } else { name });
            let k = key(&mut game, "playerFaction");
            d.set_ascii_string(k, faction);
            let k = key(&mut game, "playerIsHuman");
            d.set_bool(k, TRUE);
            let k = key(&mut game, "multiplayerIsLocal");
            d.set_bool(k, if local { TRUE } else { FALSE });
            sides.add_side(Some(&d));
            if name != "-" {
                let mut t = Dict::default();
                let k = key(&mut game, "teamName");
                t.set_ascii_string(k, &format!("team{name}"));
                let k = key(&mut game, "teamOwner");
                t.set_ascii_string(k, name);
                let k = key(&mut game, "teamIsSingleton");
                t.set_bool(k, TRUE);
                sides.add_team(Some(&t));
            }
        }
        let teams = &mut game.teams;
        let players = with_env(&mut game.sim, &game.stores, |env| {
            let mut players = PlayerList::new(env);
            players.new_game(&mut sides, teams, env);
            players
        });
        game.sim.world.players = players;
        sync_teams(&mut game.sim, &game.teams);
        for (a, b) in [(1, 2), (2, 1), (1, 1), (2, 2), (3, 3)] {
            game.sim
                .world
                .players
                .player_mut(a)
                .expect("player")
                .set_player_relationship(b, Relationship::Allies);
        }
        game.sim.world.players.change_local_player(1);
        game
    }

    fn team(&mut self, player: Int) -> TeamId {
        let name = format!("teamp{player}");
        let teams = &mut self.teams;
        let mut players = std::mem::take(&mut self.sim.world.players);
        let id = with_env(&mut self.sim, &self.stores, |env| {
            teams.find_team(&name, &mut players, env)
        });
        self.sim.world.players = players;
        id.expect("team")
    }

    fn spawn(&mut self, template: &str, player: Int) -> ObjectId {
        let team = self.team(player);
        let tmpl = self
            .sim
            .rules
            .thing_factory
            .find_template_id(template)
            .expect(template);
        let slot = self
            .sim
            .spawn_object(tmpl, team, Coord3D::new(50.0, 50.0, 0.0), 0.0);
        let id = self.sim.world.objects.id_of(slot).expect("id");
        if let Some(t) = self.teams.team_mut(team) {
            t.add_member(id);
        }
        self.objects.push(id);
        id
    }

    fn select(&mut self, player: Int, ids: &[ObjectId]) {
        let squads = self.sim.world.player_squads.entry(player).or_default();
        squads.selection.ids = ids.iter().map(|i| i.0 as u32).collect();
    }

    fn slot(&self, id: ObjectId) -> Option<ObjectSlot> {
        self.sim.world.objects.slot_by_id(id)
    }

    fn gone(&self, id: ObjectId) -> bool {
        self.slot(id)
            .and_then(|s| self.sim.world.objects.get(s))
            .is_none_or(|o| o.is_destroyed() || o.is_effectively_dead() != FALSE)
    }

    fn owner(&self, id: ObjectId) -> Option<Int> {
        let o = self.sim.world.objects.get(self.slot(id)?)?;
        self.sim.world.team_players.get(&o.team_id).copied()
    }

    fn send(&mut self, message: &ReplayCommand) {
        let mut scripts = ScriptEngine::new();
        let game = CommandGame {
            scripts: &mut scripts,
            players: Some(CommandPlayers {
                teams: &mut self.teams,
                templates: &self.stores.player_templates,
                max_beacons_per_player: 3,
            }),
        };
        dispatch_game_command(&mut self.sim, game, &mut self.state, message);
    }

    fn money(&mut self, player: Int, amount: UnsignedInt) {
        self.sim
            .world
            .players
            .player_mut(player)
            .expect("player")
            .money
            .deposit(amount, FALSE, FALSE, &mut NoopMoneyCallbacks);
    }

    fn cash(&self, player: Int) -> UnsignedInt {
        self.sim.money_of(player)
    }
}

fn text(player: Int, s: &str) -> ReplayCommand {
    let mut m = ReplayCommand::new(MSG_SET_BEACON_TEXT, player);
    for c in s.encode_utf16() {
        m = m.with(wide(c));
    }
    m.with(wide(0))
}

fn wide(c: u16) -> ReplayArg {
    ReplayArg::new(
        zh_common::io::recorder::arg_type::WIDE_CHAR,
        &u32::from(c).to_le_bytes(),
    )
}

fn self_destruct(player: Int, give_to_ally: bool) -> ReplayCommand {
    ReplayCommand::new(MSG_SELF_DESTRUCT, player).with(ReplayArg::boolean(give_to_ally))
}

#[test]
fn beacon_text_is_the_caption_of_the_selected_objects_and_no_text_clears_it() {
    let mut g = Game::new();
    let beacon = g.spawn("TestBeacon", 1);
    let second = g.spawn("TestBeacon", 1);
    let enemy = g.spawn("TestBeacon", 3);
    g.select(1, &[beacon, second, enemy]);
    g.send(&text(1, "Meet here"));
    let captions = &g.sim.world.drawable_captions;
    assert_eq!(captions.get(&beacon).map(String::as_str), Some("Meet here"));
    assert_eq!(captions.get(&second).map(String::as_str), Some("Meet here"));
    // A selected object of another player is not in the command's group.
    assert!(!captions.contains_key(&enemy));
    // Only the terminating null: the caption goes.
    g.send(&text(1, ""));
    assert!(g.sim.world.drawable_captions.is_empty());
}

#[test]
fn beacon_text_of_an_empty_selection_changes_nothing() {
    let mut g = Game::new();
    let beacon = g.spawn("TestBeacon", 1);
    g.select(1, &[]);
    g.send(&text(1, "x"));
    assert!(!g.sim.world.drawable_captions.contains_key(&beacon));
}

#[test]
fn remove_beacon_destroys_the_players_own_beacons_and_hides_a_teammates() {
    let mut g = Game::new();
    let own = g.spawn("TestBeacon", 1);
    let mate = g.spawn("TestBeacon", 2);
    let grunt = g.spawn("Grunt", 1);
    g.select(1, &[own, mate, grunt]);
    g.send(&ReplayCommand::new(MSG_REMOVE_BEACON, 1));
    assert!(g.gone(own));
    assert!(
        !g.gone(mate),
        "a teammate's beacon is not the player's to destroy"
    );
    assert!(!g.gone(grunt));
    // The local player sees the teammate's beacon hidden.
    assert!(g.sim.world.hidden_beacons.contains(&mate));
    assert_eq!(g.owner(mate), Some(2));
}

#[test]
fn remove_beacon_of_a_player_who_is_not_local_hides_nothing() {
    let mut g = Game::new();
    let mate = g.spawn("TestBeacon", 1);
    let own = g.spawn("TestBeacon", 2);
    g.select(2, &[mate, own]);
    g.send(&ReplayCommand::new(MSG_REMOVE_BEACON, 2));
    assert!(g.gone(own));
    assert!(!g.gone(mate));
    assert!(g.sim.world.hidden_beacons.is_empty());
}

#[test]
fn self_destruct_kills_the_player() {
    let mut g = Game::new();
    let grunt = g.spawn("Grunt", 1);
    let beacon = g.spawn("TestBeacon", 1);
    let other = g.spawn("Grunt", 2);
    g.money(1, 700);
    g.send(&self_destruct(1, false));
    assert!(g.sim.world.players.player(1).expect("player").is_dead);
    assert!(g.gone(grunt));
    assert!(g.gone(beacon));
    assert!(!g.gone(other));
    assert!(!g.sim.world.players.player(2).expect("player").is_dead);
    assert_eq!(g.cash(1), 0);
}

#[test]
fn self_destruct_with_the_flag_hands_the_assets_to_a_living_ally() {
    let mut g = Game::new();
    let grunt = g.spawn("Grunt", 1);
    let beacon = g.spawn("TestBeacon", 1);
    // Someone must be alive on the ally's side to take over.
    g.spawn("Grunt", 2);
    g.money(1, 700);
    g.money(2, 100);
    g.send(&self_destruct(1, true));
    assert!(g.sim.world.players.player(1).expect("player").is_dead);
    assert!(!g.gone(grunt), "the ally has the unit now");
    assert_eq!(g.owner(grunt), Some(2));
    // The beacon does not transfer; it dies with the player.
    assert!(g.gone(beacon));
    assert_eq!(g.cash(2), 800);
    assert_eq!(g.cash(1), 0);
}

#[test]
fn self_destruct_with_the_flag_and_no_living_ally_just_dies() {
    let mut g = Game::new();
    let grunt = g.spawn("Grunt", 1);
    // Player 2 is allied but has nothing left: defeated.
    g.send(&self_destruct(1, true));
    assert!(g.sim.world.players.player(1).expect("player").is_dead);
    assert!(g.gone(grunt));
}

#[test]
fn without_the_game_these_orders_are_listed_as_not_carried_out() {
    let mut g = Game::new();
    let grunt = g.spawn("Grunt", 1);
    let mut state = CommandState::default();
    dispatch_command(&mut g.sim, &mut state, &self_destruct(1, false));
    assert!(!g.sim.world.players.player(1).expect("player").is_dead);
    assert!(!g.gone(grunt));
    assert_eq!(state.not_carried_out, vec![MSG_SELF_DESTRUCT]);
}

/// A unit for each player: without one the game's victory conditions call it defeated.
fn alive(g: &mut Game) {
    for p in 1..=3 {
        g.spawn("Grunt", p);
    }
}

fn place(player: Int, x: f32, y: f32) -> ReplayCommand {
    ReplayCommand::new(MSG_PLACE_BEACON, player).with(ReplayArg::location(x, y, 0.0))
}

fn position(g: &Game, id: ObjectId) -> Coord3D {
    let slot = g.slot(id).expect("beacon");
    *g.sim.world.objects.get(slot).expect("object").thing.get_position()
}

#[test]
fn place_beacon_makes_the_players_beacon_and_the_client_hears_of_it() {
    let mut g = Game::new();
    alive(&mut g);
    g.send(&place(1, 300.0, 400.0));
    let events = std::mem::take(&mut g.sim.world.beacon_events);
    let [BeaconEvent::Placed { player: 1, beacon, pos, eva: true }] = events[..] else {
        panic!("{events:?}");
    };
    assert_eq!((pos.x, pos.y), (300.0, 400.0));
    let at = position(&g, beacon);
    assert_eq!((at.x, at.y), (300.0, 400.0));
    assert!(g.sim.world.hidden_beacons.is_empty());
    // A teammate's beacon is announced to the local player too, with the EVA line.
    g.send(&place(2, 10.0, 10.0));
    let events = std::mem::take(&mut g.sim.world.beacon_events);
    assert!(matches!(events[..], [BeaconEvent::Placed { player: 2, eva: true, .. }]), "{events:?}");
    // An enemy's is made and hidden from the local player, and says nothing.
    g.send(&place(3, 20.0, 20.0));
    assert!(g.sim.world.beacon_events.is_empty());
    assert_eq!(g.sim.world.hidden_beacons.len(), 1);
}

#[test]
fn place_beacon_off_the_map_goes_to_the_nearest_edge() {
    let mut g = Game::new();
    alive(&mut g);
    g.send(&place(1, 1100.0, 400.0));
    let events = std::mem::take(&mut g.sim.world.beacon_events);
    let [BeaconEvent::Placed { beacon, pos, .. }] = events[..] else {
        panic!("{events:?}");
    };
    assert_eq!((pos.x, pos.y), (1000.0, 400.0));
    assert_eq!(position(&g, beacon).x, 1000.0);
}

#[test]
fn place_beacon_stops_at_the_most_a_player_may_have() {
    let mut g = Game::new();
    alive(&mut g);
    for i in 0..3 {
        g.send(&place(1, 100.0 + i as f32, 100.0));
    }
    assert_eq!(g.sim.world.beacon_events.len(), 3);
    g.sim.world.beacon_events.clear();
    g.send(&place(1, 500.0, 500.0));
    let events = std::mem::take(&mut g.sim.world.beacon_events);
    assert!(matches!(events[..], [BeaconEvent::TooMany { player: 1, .. }]), "{events:?}");
    // Another player has its own count, and a player who is not the local one is told nothing.
    for i in 0..3 {
        g.send(&place(2, 610.0 + i as f32, 600.0));
    }
    assert_eq!(g.sim.world.beacon_events.len(), 3);
    g.sim.world.beacon_events.clear();
    g.send(&place(2, 700.0, 700.0));
    assert!(g.sim.world.beacon_events.is_empty());
}

#[test]
fn a_defeated_player_cannot_place_a_beacon() {
    let mut g = Game::new();
    // No units or buildings: the default conditions have the player out.
    g.send(&place(1, 300.0, 400.0));
    let events = std::mem::take(&mut g.sim.world.beacon_events);
    assert!(matches!(events[..], [BeaconEvent::PlacementFailed { player: 1, .. }]), "{events:?}");
}
