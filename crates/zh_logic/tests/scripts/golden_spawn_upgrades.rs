//! The upgrades a new object takes from its player, against the reference
//! (`tests/cpp_harness/gen_spawn_upgrades.cpp`): `spawn_object` is
//! `ThingFactory::newObject`, whose `initObject` runs the upgrade modules.

use crate::script_host;

use script_host::Making;
use zh_common::core::dict::Dict;
use zh_common::ini::IniLoadType;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, TeamId, FALSE};
use zh_logic::arena::{FacetMask, ModuleSlot};
use zh_logic::gamelogic::game_engine::GameDataLoader;
use zh_logic::gamelogic::global_data::WeaponBonusConditionType;
use zh_logic::rules::combat_types::{ArmorSetType, WeaponSetType};
use zh_logic::rules::object_status_types::{ObjectStatusMaskType, ObjectStatusType};
use zh_logic::player::player_list::PlayerList;
use zh_logic::player::seams::PlayerEnv;
use zh_logic::player::team::{sync_team_to_sim_world, TeamFactory};
use zh_logic::rules::upgrade::UpgradeMaskType;
use zh_logic::sim::{prelude::*, SimContext};
use zh_logic::spatial::sides_list::SidesList;

const GOLDEN: &str = include_str!("../../../../docs/golden_vectors/SPAWN_UPGRADES.json");
const PLAYERS: [&str; 3] = ["", "Alpha", "Bravo"];

fn game(ini: &str) -> (SimContext, [TeamId; 2]) {
    let ini = format!(
        "{ini}PlayerTemplate FactionCivilian\n  Side = Civilian\nEnd\n\
         PlayerTemplate FactionAmerica\n  Side = America\nEnd\n"
    );
    let mut loader = GameDataLoader::new();
    loader.load_bytes("su.ini", ini.as_bytes(), IniLoadType::Overwrite);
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
    let defaults: Vec<TeamId> = (0..PLAYERS.len() as Int)
        .map(|index| {
            let player = sim.world.players.player(index).expect("player");
            let default = player.default_team.expect("default team");
            sim.world.player_default_teams.insert(index, default);
            let players = sim.world.players.clone();
            sync_team_to_sim_world(&mut sim.world, &players, &teams, default);
            default
        })
        .collect();
    (sim, [defaults[1], defaults[2]])
}

#[test]
fn a_new_object_takes_its_players_upgrades() {
    let mut lines = GOLDEN
        .lines()
        .filter_map(|l| l.strip_prefix('"')?.strip_suffix("\",")); // the end marker has no comma
    let ini = lines.next().and_then(|l| l.strip_prefix("ini ")).expect("ini");
    let (mut sim, teams) = game(&ini.replace("\\n", "\n"));
    let thing = sim
        .rules
        .thing_factory
        .find_template_id("SuThing")
        .expect("thing");
    let masks: Vec<UpgradeMaskType> = ["UpgA", "UpgB", "UpgC"]
        .iter()
        .map(|name| {
            sim.rules
                .upgrade_center
                .find_upgrade(name, &mut sim.rules.name_keys)
                .expect("upgrade")
                .upgrade_mask()
                .clone()
        })
        .collect();
    let (mut asked, mut upgraded) = (0, 0);
    for (number, line) in lines.enumerate() {
        let (call, want) = line.split_once(" = ").expect("answer");
        let words: Vec<&str> = call.split(' ').collect();
        let team = teams[usize::from(words[1] == "b")];
        for p in 0..2 {
            let held: u32 = words[2 + p].parse().expect("upgrades");
            let mut mask = UpgradeMaskType::new();
            for (u, bit) in masks.iter().enumerate() {
                if held & (1 << u) != 0 {
                    mask.clear_and_set(&UpgradeMaskType::new(), bit);
                }
            }
            sim.world
                .players
                .player_mut(p as Int + 1)
                .expect("player")
                .upgrades_completed = mask;
        }
        let mut status = ObjectStatusMaskType::new();
        if words[4] == "1" {
            status.set(ObjectStatusType::UnderConstruction.as_i32(), 1);
        }
        let slot = if words[4] == "1" {
            sim.spawn_object_with_status(thing, team, Coord3D::default(), 0.0, status)
        } else {
            sim.spawn_object(thing, team, Coord3D::default(), 0.0)
        };
        let object = sim.object(slot).expect("object");
        let body = object.body_slot.expect("body");
        let flags = [
            object.status.test(ObjectStatusType::Immobile.as_i32()) != FALSE,
            object.status.test(ObjectStatusType::NoAttack.as_i32()) != FALSE,
            object
                .weapon_set_flags
                .test(WeaponSetType::PlayerUpgrade.as_i32())
                != FALSE,
        ];
        let bonus = object.weapon_bonus_condition
            & (1u32 << WeaponBonusConditionType::PlayerUpgrade.as_i32())
            != 0;
        let upgrades: Vec<ModuleSlot> = object
            .behaviors
            .iter()
            .filter(|(_, m)| m.contains(FacetMask::UPGRADE))
            .map(|&(s, _)| s)
            .collect();
        let (health, max_health, armor) = sim
            .dispatch_module(body, |m, _, _| {
                let b = m.as_body().expect("body");
                (
                    b.get_health().to_bits(),
                    b.get_max_health().to_bits(),
                    b.test_armor_set_flag(ArmorSetType::PlayerUpgrade) != FALSE,
                )
            })
            .expect("body");
        let executed: String = upgrades
            .into_iter()
            .map(|module| {
                sim.dispatch_module(module, |m, _, _| {
                    let done = m.as_upgrade().expect("upgrade").is_already_upgraded();
                    if done != FALSE {
                        '1'
                    } else {
                        '0'
                    }
                })
                .expect("upgrade module")
            })
            .collect();
        let got = format!(
            "{health} {max_health} {} {} {} {} {} {executed}",
            u8::from(flags[0]),
            u8::from(flags[1]),
            u8::from(flags[2]),
            u8::from(armor),
            u8::from(bonus),
        );
        assert_eq!(got, want, "line {number}: {line}");
        asked += 1;
        upgraded += usize::from(executed.contains('1'));
        sim.destroy_object(slot);
        sim.process_destroy_list();
    }
    assert!(asked == 160 && upgraded > 60, "{asked} {upgraded}");
}
