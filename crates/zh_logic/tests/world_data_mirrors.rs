//! Guard against a `SimWorld` field that stands for rules data, INI values or game
//! options and that nothing fills. Three such fields were found: group movement's
//! `AIData` members, the superweapon restriction, and `EnableRepulsors`.
//!
//! A value of the data is read from `SimContext::rules`; do not copy it into the
//! world. Where the world must hold it (it is saved, or it sizes a structure), list
//! the field in [`MIRRORS`] and check it in
//! `a_started_game_fills_every_mirrored_field` with a value that differs from what
//! `SimWorld::new` leaves.
//!
//! The classification test always runs. The test of a started game needs the
//! installed game and is skipped without it. A save is loaded into a started game
//! (`golden_load_game`), so what starting fills is also there after loading.
//! Only the fields of `SimWorld` itself are listed; the checks reach into the
//! partition grid, the pathfind map, the players and the computer players.

use std::collections::BTreeSet;
use std::path::PathBuf;

use zh_common::io::file::OsDiskFileHost;
use zh_common::types::{FALSE, TRUE};
use zh_logic::gamelogic::game_engine::{mount_game_archives, GameDataLoader};
use zh_logic::gamelogic::game_logic::start_new_game;
use zh_logic::sim::{prelude::*, SimContext, SimWorld};

#[allow(dead_code)]
#[path = "game_start_support/mod.rs"]
mod support;

use support::{replay_parms, retail_dirs};

/// Fields that hold a value of the rules data, the map or the game options. Each is
/// checked against its source in a started game.
const MIRRORS: &str = "superweapon_restriction global_difficulty single_player_game local_player_index neutral_team_id \
    pathfinder partition map_extent_hi players ai_players player_default_teams \
    team_players team_is_neutral team_attitudes";

/// Members of the reference's engine objects that no INI key or game option sets: the
/// port keeps the constructor's value.
const CONSTANTS: &str = "special_power_uses_delay slow_death_scale";

/// What the running game makes: state, event records, caches filled on first use and
/// answers only tests give. None of it is loaded data.
const STATE: &str = "frame rng radar_feedback detached_team_members beacon_events drawable_captions hidden_beacons dispatch_stack refused_dispatches rank_level_limit team_sightings objects_should_receive_difficulty_bonus ai_groups objects modules sleepy_updates objects_to_destroy \
    next_object_id counter_after_loaded_object team_members team_waypoints player_team_prototypes kills_scored \
    upgrades_recorded spawned_ocls delivered_payloads transferred_object_names damage_watch \
    triggered_fx_lists scorches triggered_damage_fx team_attack_priorities attack_priorities \
    script_topple_directions bone_fx_stops floating_money_texts auto_deposit_boost_upgrade \
    car_bombed_objects hijacked_objects dam_break_events rebuild_hole_events \
    special_power_triggered_events special_power_completed_events public_timer_events \
    weapon_fires crate_spawns special_ability_events cleanup_area_events \
    baikonur_launch_events stealth_granted player_inactive demoralized_events \
    supply_dropzone_resets tunnel_trackers cave_system bridge_passable mine_detonations \
    projectile_launches countermeasure_reports parking_reservations passenger_orders \
    hulk_max_lifetime_override deselected_objects player_squads stealth_detected_events \
    pathfind_walls projectile_detonations weapon_templates_stubbed weapon_store_state \
    slaved_die_notifications ai_exit_orders ai_commands draw_icon_ui selected_objects \
    attack_abilities exit_path_orders pending_jet_exit pristine_bones attach_bone_offsets \
    pathfind_map_objects pathfind_goals blocked_pathfind_cells valid_movement_terrain_override \
    radar victory_conditions team_common_targets team_guard_targets action_permissions control_bar_overrides \
    skill_points_awarded buildable_overrides scoring_enabled completed_upgrades \
    object_count_changed_frame trigger_areas_changed_frame exact_load units_produced \
    pending_team_member_moves pending_team_activations teams_entered_exited pending_structures_produced \
    pending_team_actions team_overrides sell_list pending_retaliation_mode";
// `team_overrides` repeats the relationship overrides the team factory holds and
// saves. Scripts set them in play, so none exist in the loaded data. Every writer
// must call `sync_team_overrides` (game start, `sync_team_to_sim_world`, which
// loading a save runs for each team, and the override changes).

#[test]
fn every_world_field_is_classified() {
    let source = include_str!("../src/sim/mod.rs");
    let body = source
        .split_once("\npub struct SimWorld {\n")
        .and_then(|(_, rest)| rest.split_once("\n}\n"))
        .expect("the declaration of SimWorld")
        .0;
    let declared: BTreeSet<&str> = body
        .lines()
        .filter_map(|line| line.strip_prefix("    "))
        .filter(|line| line.starts_with(|c: char| c.is_ascii_lowercase()))
        .filter_map(|line| line.split_once(':'))
        .filter_map(|(head, _)| head.split_whitespace().last())
        .collect();
    let mut listed = BTreeSet::new();
    for name in [MIRRORS, CONSTANTS, STATE]
        .iter()
        .flat_map(|list| list.split_whitespace())
    {
        assert!(listed.insert(name), "{name} is listed twice");
    }
    let new: Vec<_> = declared.difference(&listed).collect();
    let gone: Vec<_> = listed.difference(&declared).collect();
    assert!(
        new.is_empty() && gone.is_empty(),
        "not classified: {new:?}; no longer in SimWorld: {gone:?}. A copy of loaded data \
         or of a game option belongs in MIRRORS, with a check (see the file's comment)."
    );
}

#[test]
fn repulsors_follow_the_ai_data() {
    let mut sim = SimContext::new();
    for value in [FALSE, TRUE] {
        sim.rules.ai_data.enable_repulsors = value;
        assert_eq!(AiOrderView::ai_enable_repulsors(&sim), value);
    }
}

#[test]
fn a_started_game_fills_every_mirrored_field() {
    let Some((game_dir, user_dir)) = retail_dirs() else {
        zh_common::retail_skip!("the game is not installed");
        return;
    };
    let fs = mount_game_archives(&OsDiskFileHost, &game_dir);
    let mut loader = GameDataLoader::new();
    loader.load_startup(&fs);
    let replay = PathBuf::from(&user_dir).join("Replays/macos_2p_vanilla_map.rep");
    let Some(mut parms) = replay_parms(&fs, &loader, &replay, &game_dir, &user_dir) else {
        zh_common::retail_skip!("the replay is not there");
        return;
    };

    // Values that neither `SimWorld::new` nor the installed data has.
    const WALL_HEIGHT: f32 = 77.5;
    const CELL_SIZE: f32 = 45.0;
    const TEAM_SECONDS: f32 = 7.0;
    const CASH: u32 = 12_345;
    const BRUTAL_SLOT: i32 = 4;
    loader.rules.ai_data.wall_height = WALL_HEIGHT;
    loader.rules.ai_data.team_seconds = TEAM_SECONDS;
    loader.rules.global_data.partition_cell_size = CELL_SIZE;
    let options = parms.game.as_mut().expect("game options");
    options.superweapon_restriction = 1;
    options.starting_cash = CASH;
    let local_slot = usize::try_from(options.local_slot).expect("a local slot");
    let other = (0..options.slots.len())
        .find(|&i| i != local_slot && (2..=5).contains(&options.slots[i].state))
        .expect("a second player");
    options.slots[other].state = BRUTAL_SLOT;
    // A single player game's difficulty (`ScriptEngine::setGlobalDifficulty`); 2 is hard.
    const HARD: i32 = 2;
    parms.difficulty = HARD;
    parms.single_player = true;

    let start = start_new_game(loader, parms).expect("start");
    let sim = &start.sim;
    let world = &sim.world;
    let new = SimWorld::new();
    let mut checked = BTreeSet::new();
    let mut check = |name: &'static str| {
        checked.insert(name);
    };
    let slot_player = |slot: usize| {
        let key = sim
            .rules
            .name_keys
            .lookup_key(&format!("player{slot}"))
            .expect("the name of the slot's player");
        world
            .players
            .find_player_with_name_key(key)
            .expect("the slot's player")
    };

    check("superweapon_restriction");
    assert_ne!(new.superweapon_restriction, 1);
    assert_eq!(world.superweapon_restriction, 1);

    check("global_difficulty");
    assert_ne!(new.global_difficulty, HARD);
    assert_eq!(world.global_difficulty, HARD);

    check("single_player_game");
    assert_eq!(new.single_player_game, FALSE);
    assert_eq!(world.single_player_game, TRUE);

    check("local_player_index");
    assert_ne!(slot_player(local_slot), new.local_player_index);
    assert_eq!(world.local_player_index, slot_player(local_slot));

    check("neutral_team_id");
    let neutral = world.players.player(0).and_then(|p| p.default_team);
    assert_ne!(neutral, Some(new.neutral_team_id));
    assert_eq!(neutral, Some(world.neutral_team_id));

    check("pathfinder");
    let pathfinder = world.pathfinder.as_ref().expect("a pathfind map");
    assert_eq!(pathfinder.wall_height(), WALL_HEIGHT);

    check("partition");
    assert_eq!(world.partition.cell_size(), CELL_SIZE);

    check("map_extent_hi");
    let extent = sim.terrain.terrain_logic().expect("terrain").extent();
    assert_ne!(new.map_extent_hi.x, extent.hi.x);
    assert_eq!(
        (world.map_extent_hi.x, world.map_extent_hi.y),
        (extent.hi.x, extent.hi.y)
    );

    check("players");
    for slot in [local_slot, other] {
        assert_eq!(sim.money_of(slot_player(slot)), CASH, "slot {slot}");
    }

    check("ai_players");
    let ai = world
        .ai_players
        .get(&slot_player(other))
        .expect("the computer player");
    assert_eq!(ai.difficulty, 2);
    assert_eq!(ai.team_seconds, TEAM_SECONDS as i32);

    check("player_default_teams");
    check("team_players");
    check("team_is_neutral");
    check("team_attitudes");
    for player in world.players.active() {
        assert_eq!(
            world.player_default_teams.get(&player.index).copied(),
            player.default_team
        );
        for &prototype in &player.team_prototypes {
            for team in start.teams.instance_ids(prototype) {
                assert_eq!(world.team_players.get(&team), Some(&player.index));
                assert_eq!(
                    world.team_is_neutral.get(&team).map(|&n| n != FALSE),
                    Some(player.index == 0)
                );
                assert_eq!(
                    world.team_attitudes.get(&team).copied(),
                    start
                        .teams
                        .prototype(prototype)
                        .map(|p| p.template.initial_attitude())
                );
            }
        }
    }
    assert!(!world.team_players.is_empty());

    assert_eq!(world.special_power_uses_delay, new.special_power_uses_delay);
    assert_eq!(world.slow_death_scale, new.slow_death_scale);
    let mirrors: BTreeSet<&str> = MIRRORS.split_whitespace().collect();
    assert_eq!(checked, mirrors, "every mirrored field has a check");
}
