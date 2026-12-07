//! `PKT-431`: `ScriptActions`, the actions that need only the engine's state and
//! single calls of [`ScriptWorld`]. Reference:
//! `GameLogic/ScriptEngine/ScriptActions.cpp`. Golden test:
//! `tests/scripts/golden_script_engine.rs`.
//!
//! The actions `ScriptEngine::executeActions` carries out itself are in
//! `script_engine.rs`. [`PORTED_ACTIONS`] lists both; any other type goes to
//! the host as unported. A ported action that changes players, teams or objects
//! does so through the host.

use super::script_engine::AttackOrder;
use crate::sim::relations::OverrideChange;
use zh_common::types::Int;

use super::script_engine::{
    parm, MapChange, NamedReveal, PlayerStateChange, ScriptEngine, ScriptStateChange, ScriptUiCommand,
    ScriptWorld, SequentialScript,
};
use super::script_types::action_type as at;
use super::scripts::ScriptAction;

/// Actions of the client's camera and input lock: the host's client carries them out, so they
/// go to it as [`ScriptUiCommand::Action`] with their parameters (`TheTacticalView`,
/// `TheInGameUI` in the reference).
pub const CLIENT_CAMERA_ACTIONS: &[Int] = &[
    at::MOVE_CAMERA_TO,
    at::SETUP_CAMERA,
    at::ZOOM_CAMERA,
    at::PITCH_CAMERA,
    at::CAMERA_MOD_LOOK_TOWARD,
    at::CAMERA_MOD_FINAL_LOOK_TOWARD,
    at::MOVE_CAMERA_ALONG_WAYPOINT_PATH,
    at::ROTATE_CAMERA,
    at::CAMERA_LOOK_TOWARD_OBJECT,
    at::CAMERA_LOOK_TOWARD_WAYPOINT,
    at::RESET_CAMERA,
    at::CAMERA_MOD_SET_FINAL_ZOOM,
    at::CAMERA_MOD_SET_FINAL_PITCH,
    at::CAMERA_FOLLOW_NAMED,
    at::CAMERA_STOP_FOLLOW,
    at::CAMERA_TETHER_NAMED,
    at::CAMERA_STOP_TETHER_NAMED,
    at::CAMERA_MOD_FREEZE_ANGLE,
    at::DISABLE_INPUT,
    at::ENABLE_INPUT,
];

/// Actions that change only what the client shows or plays and nothing a later frame of the
/// simulation reads (effects, sound, options, panels): they go to the client the same way, and a
/// client that draws or plays nothing of them ignores them.
pub const CLIENT_VISUAL_ACTIONS: &[Int] = &[
    at::SCREEN_SHAKE,
    at::CAMERA_ADD_SHAKER_AT,
    at::CAMERA_BW_MODE_BEGIN,
    at::CAMERA_BW_MODE_END,
    at::CAMERA_MOTION_BLUR_JUMP,
    at::DRAW_SKYBOX_BEGIN,
    at::DRAW_SKYBOX_END,
    at::OVERSIZE_TERRAIN,
    at::RESIZE_VIEW_GUARDBAND,
    at::SET_FPS_LIMIT,
    at::OPTIONS_SET_OCCLUSION_MODE,
    at::OPTIONS_SET_DRAWICON_UI_MODE,
    at::OPTIONS_SET_PARTICLE_CAP_MODE,
    at::EVA_SET_ENABLED_DISABLED,
    at::SOUND_SET_VOLUME,
    at::MUSIC_SET_VOLUME,
    at::SPEECH_SET_VOLUME,
    at::SOUND_DISABLE_TYPE,
    at::SOUND_ENABLE_TYPE,
    at::SOUND_ENABLE_ALL,
    at::SOUND_REMOVE_ALL_DISABLED,
    at::SOUND_REMOVE_TYPE,
    at::AUDIO_RESTORE_VOLUME_ALL_TYPE,
    at::DISABLE_OBJECT_SOUND,
    at::ENABLE_OBJECT_SOUND,
    at::COMMANDBAR_REMOVE_BUTTON_OBJECTTYPE,
    at::DISABLE_COUNTDOWN_TIMER_DISPLAY,
    at::NAMED_HIDE_SPECIAL_POWER_DISPLAY,
    at::NAMED_SHOW_SPECIAL_POWER_DISPLAY,
    at::DISABLE_SPECIAL_POWER_DISPLAY,
    at::ENABLE_SPECIAL_POWER_DISPLAY,
    at::DISABLE_BORDER_SHROUD,
    at::ENABLE_BORDER_SHROUD,
    at::MAP_SWITCH_BORDER,
    at::NAMED_FLASH_WHITE,
    at::TEAM_FLASH,
    at::INGAME_POPUP_MESSAGE,
    at::NAMED_FLASH,
    at::SOUND_PLAY_NAMED,
    at::RADAR_ENABLE,
    at::DISPLAY_COUNTDOWN_TIMER,
    at::DISPLAY_COUNTER,
    at::HIDE_COUNTDOWN_TIMER,
    at::HIDE_COUNTER,
    at::ENABLE_COUNTDOWN_TIMER_DISPLAY,
    at::COMMANDBAR_ADD_BUTTON_OBJECTTYPE_SLOT,
];

/// Every action type carried out by the engine or this module.
pub const PORTED_ACTIONS: &[Int] = &[
    // `golden_script_orders.rs`.
    at::TEAM_LOAD_TRANSPORTS,
    // `ScriptEngine::executeActions`.
    at::SET_COUNTER,
    at::SET_TREE_SWAY,
    at::INCREMENT_COUNTER,
    at::DECREMENT_COUNTER,
    at::SET_FLAG,
    at::STOP_TIMER,
    at::RESTART_TIMER,
    at::SET_TIMER,
    at::SET_MILLISECOND_TIMER,
    at::SET_RANDOM_TIMER,
    at::SET_RANDOM_MSEC_TIMER,
    at::ADD_TO_MSEC_TIMER,
    at::SUB_FROM_MSEC_TIMER,
    at::ENABLE_SCRIPT,
    at::DISABLE_SCRIPT,
    at::CALL_SUBROUTINE,
    at::CAMERA_FADE_ADD,
    at::CAMERA_FADE_SUBTRACT,
    at::CAMERA_FADE_SATURATE,
    at::CAMERA_FADE_MULTIPLY,
    at::SET_ATTACK_PRIORITY_THING,
    at::SET_ATTACK_PRIORITY_KIND_OF,
    at::SET_DEFAULT_ATTACK_PRIORITY,
    at::NO_OP,
    at::NAMED_APPLY_ATTACK_PRIORITY_SET,
    at::TEAM_APPLY_ATTACK_PRIORITY_SET,
    at::MUSIC_SET_TRACK,
    at::PLAY_SOUND_EFFECT,
    at::PLAY_SOUND_EFFECT_AT,
    at::SPEECH_PLAY,
    at::SHOW_MILITARY_CAPTION,
    at::WAREHOUSE_SET_VALUE,
    at::AUDIO_OVERRIDE_VOLUME_TYPE,
    at::SHOW_WEATHER,
    at::MOVIE_PLAY_FULLSCREEN,
    at::MOVIE_PLAY_RADAR,
    // `ScriptActions::executeAction`.
    at::OBJECTLIST_ADDOBJECTTYPE,
    at::OBJECTLIST_REMOVEOBJECTTYPE,
    at::TEAM_EXECUTE_SEQUENTIAL_SCRIPT,
    at::TEAM_EXECUTE_SEQUENTIAL_SCRIPT_LOOPING,
    at::UNIT_EXECUTE_SEQUENTIAL_SCRIPT,
    at::UNIT_EXECUTE_SEQUENTIAL_SCRIPT_LOOPING,
    at::TEAM_STOP_AND_DISBAND,
    at::TEAM_STOP_SEQUENTIAL_SCRIPT,
    at::UNIT_STOP_SEQUENTIAL_SCRIPT,
    at::TEAM_GUARD_FOR_FRAMECOUNT,
    at::TEAM_IDLE_FOR_FRAMECOUNT,
    at::UNIT_GUARD_FOR_FRAMECOUNT,
    at::UNIT_IDLE_FOR_FRAMECOUNT,
    at::PLAYER_SET_MONEY,
    at::PLAYER_GIVE_MONEY,
    at::PLAYER_GRANT_SCIENCE,
    // `golden_script_shroud.rs`.
    at::MAP_REVEAL_AT_WAYPOINT,
    at::MAP_SHROUD_AT_WAYPOINT,
    at::MAP_REVEAL_ALL,
    at::MAP_SHROUD_ALL,
    at::MAP_REVEAL_ALL_PERM,
    at::MAP_REVEAL_ALL_UNDO_PERM,
    // `golden_script_science.rs`.
    at::PLAYER_PURCHASE_SCIENCE,
    at::PLAYER_SCIENCE_AVAILABILITY,
    at::PLAYER_ENABLE_UNIT_CONSTRUCTION,
    at::PLAYER_DISABLE_UNIT_CONSTRUCTION,
    at::PLAYER_ENABLE_BASE_CONSTRUCTION,
    at::PLAYER_DISABLE_BASE_CONSTRUCTION,
    at::PLAYER_RELATES_PLAYER,
    // `golden_script_relations.rs`.
    at::TEAM_SET_OVERRIDE_RELATION_TO_TEAM,
    at::TEAM_REMOVE_OVERRIDE_RELATION_TO_TEAM,
    at::TEAM_REMOVE_ALL_OVERRIDE_RELATIONS,
    at::TEAM_SET_OVERRIDE_RELATION_TO_PLAYER,
    at::TEAM_REMOVE_OVERRIDE_RELATION_TO_PLAYER,
    at::PLAYER_SET_OVERRIDE_RELATION_TO_TEAM,
    at::PLAYER_REMOVE_OVERRIDE_RELATION_TO_TEAM,
    at::PLAYER_KILL,
    at::PLAYER_SELL_EVERYTHING,
    at::SKIRMISH_FIRE_SPECIAL_POWER_AT_MOST_COST,
    at::TEAM_SET_STATE,
    at::TEAM_DELETE,
    at::TEAM_DELETE_LIVING,
    at::TEAM_KILL,
    at::NAMED_DELETE,
    at::NAMED_KILL,
    at::NAMED_DAMAGE,
    at::NAMED_SET_HELD,
    at::NAMED_SET_TOPPLE_DIRECTION,
    at::MAP_REVEAL_PERMANENTLY_AT_WAYPOINT,
    at::MAP_UNDO_REVEAL_PERMANENTLY_AT_WAYPOINT,
    at::OBJECT_ALLOW_BONUSES,
    at::CHOOSE_VICTIM_ALWAYS_USES_NORMAL,
    at::FREEZE_TIME,
    at::UNFREEZE_TIME,
    at::CAMERA_LETTERBOX_BEGIN,
    at::CAMERA_LETTERBOX_END,
    at::VICTORY,
    at::QUICKVICTORY,
    at::DEFEAT,
    at::LOCALDEFEAT,
    at::SET_BASE_CONSTRUCTION_SPEED,
    at::SKIRMISH_BUILD_BUILDING,
    at::SKIRMISH_BUILD_BASE_DEFENSE_FRONT,
    at::PLAYER_REPAIR_NAMED_STRUCTURE,
    at::SKIRMISH_BUILD_BASE_DEFENSE_FLANK,
    at::SKIRMISH_BUILD_STRUCTURE_FRONT,
    at::SKIRMISH_BUILD_STRUCTURE_FLANK,
    at::AI_PLAYER_BUILD_SUPPLY_CENTER,
    at::AI_PLAYER_BUILD_UPGRADE,
    at::PLAYER_SELECT_SKILLSET,
    at::TEAM_GUARD_SUPPLY_CENTER,
    at::AI_PLAYER_BUILD_TYPE_NEAREST_TEAM,
    at::BUILD_TEAM,
    at::RECRUIT_TEAM,
    at::TEAM_HUNT,
    at::TEAM_HUNT_WITH_COMMAND_BUTTON,
    at::NAMED_HUNT,
    at::PLAYER_HUNT,
    at::TEAM_ATTACK_AREA,
    at::NAMED_ATTACK_AREA,
    at::TEAM_ATTACK_TEAM,
    at::NAMED_ATTACK_TEAM,
    at::TEAM_ATTACK_NAMED,
    at::NAMED_ATTACK_NAMED,
    // `script_action_orders.rs`.
    at::MOVE_TEAM_TO,
    at::MOVE_NAMED_UNIT_TO,
    at::TEAM_FOLLOW_WAYPOINTS,
    at::TEAM_FOLLOW_WAYPOINTS_EXACT,
    at::TEAM_WANDER,
    at::NAMED_FOLLOW_WAYPOINTS,
    at::NAMED_FOLLOW_WAYPOINTS_EXACT,
    at::SKIRMISH_FOLLOW_APPROACH_PATH,
    at::SKIRMISH_MOVE_TO_APPROACH_PATH,
    at::NAMED_GUARD,
    at::TEAM_GUARD,
    at::TEAM_GUARD_POSITION,
    at::TEAM_GUARD_OBJECT,
    at::TEAM_GUARD_AREA,
    at::TEAM_GUARD_IN_TUNNEL_NETWORK,
    at::NAMED_STOP,
    at::TEAM_STOP,
    at::TEAM_USE_COMMANDBUTTON_ABILITY,
    at::TEAM_USE_COMMANDBUTTON_ABILITY_ON_NAMED,
    at::TEAM_USE_COMMANDBUTTON_ABILITY_AT_WAYPOINT,
    at::NAMED_USE_COMMANDBUTTON_ABILITY,
    at::NAMED_USE_COMMANDBUTTON_ABILITY_ON_NAMED,
    at::NAMED_USE_COMMANDBUTTON_ABILITY_AT_WAYPOINT,
    at::NAMED_USE_COMMANDBUTTON_ABILITY_USING_WAYPOINT_PATH,
    at::TEAM_PARTIAL_USE_COMMANDBUTTON,
    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NAMED,
    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_ENEMY_UNIT,
    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_GARRISONED_BUILDING,
    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_KINDOF,
    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_ENEMY_BUILDING,
    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_ENEMY_BUILDING_CLASS,
    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_OBJECTTYPE,
    at::SKIRMISH_PERFORM_COMMANDBUTTON_ON_MOST_VALUABLE_OBJECT,
    at::NAMED_FIRE_SPECIAL_POWER_AT_WAYPOINT,
    at::NAMED_FIRE_SPECIAL_POWER_AT_NAMED,
    at::TEAM_MOVE_TOWARDS_NEAREST_OBJECT_TYPE,
    at::UNIT_MOVE_TOWARDS_NEAREST_OBJECT_TYPE,
    at::TEAM_FACE_NAMED,
    at::NAMED_ENTER_NAMED,
    at::TEAM_ENTER_NAMED,
    at::NAMED_EXIT_ALL,
    at::TEAM_EXIT_ALL,
    at::TEAM_GARRISON_SPECIFIC_BUILDING,
    at::TEAM_GARRISON_NEAREST_BUILDING,
    at::TEAM_CAPTURE_NEAREST_UNOWNED_FACTION_UNIT,
    at::TEAM_INCREASE_PRIORITY,
    at::TEAM_DECREASE_PRIORITY,
    at::TEAM_EXIT_ALL_BUILDINGS,
    at::NAMED_SET_ATTITUDE,
    at::TEAM_SET_ATTITUDE,
    at::TEAM_WANDER_IN_PLACE,
    at::TEAM_PANIC,
    at::TEAM_FACE_WAYPOINT,
    at::NAMED_GARRISON_SPECIFIC_BUILDING,
    at::EXIT_SPECIFIC_BUILDING,
    at::IDLE_ALL_UNITS,
    at::RESUME_SUPPLY_TRUCKING,
    // `ScriptStateChange`.
    at::NAMED_SET_REPULSOR,
    at::NAMED_SET_UNMANNED_STATUS,
    at::NAMED_SET_BOOBYTRAPPED,
    at::TEAM_SET_BOOBYTRAPPED,
    at::NAMED_SET_EVAC_LEFT_OR_RIGHT,
    at::SET_TRAIN_HELD,
    at::SCRIPTING_OVERRIDE_HULK_LIFETIME,
    at::NAMED_SET_STOPPING_DISTANCE,
    at::UNIT_AFFECT_OBJECT_PANEL_FLAGS,
    at::TEAM_AFFECT_OBJECT_PANEL_FLAGS,
    at::DELETE_ALL_UNMANNED,
    at::SET_CAVE_INDEX,
    at::NAMED_STOP_SPECIAL_POWER_COUNTDOWN,
    at::NAMED_SET_SPECIAL_POWER_COUNTDOWN,
    at::PLAYER_SET_RANKLEVEL,
    at::PLAYER_SET_RANKLEVELLIMIT,
    at::PLAYER_ADD_RANKLEVEL,
    at::TEAM_AVAILABLE_FOR_RECRUITMENT,
    at::TEAM_SET_UNMANNED_STATUS,
    at::NAMED_START_SPECIAL_POWER_COUNTDOWN,
    at::NAMED_SET_STEALTH_ENABLED,
    at::TECHTREE_MODIFY_BUILDABILITY_OBJECT,
    at::NAMED_EXIT_BUILDING,
    at::NAMED_FACE_WAYPOINT,
    // `script_action_create.rs`.
    at::CREATE_OBJECT,
    at::CREATE_NAMED_ON_TEAM_AT_WAYPOINT,
    at::CREATE_UNNAMED_ON_TEAM_AT_WAYPOINT,
    at::UNIT_SPAWN_NAMED_LOCATION_ORIENTATION,
    // `golden_script_reinforce.rs`.
    at::CREATE_REINFORCEMENT_TEAM,
    // `golden_script_team_move.rs`.
    at::TEAM_MERGE_INTO_TEAM,
    at::PLAYER_TRANSFER_OWNERSHIP_PLAYER,
    at::NAMED_TRANSFER_OWNERSHIP_PLAYER,
    at::DEBUG_MESSAGE_BOX,
    at::DEBUG_STRING,
    // `golden_script_team_transfer.rs`.
    at::TEAM_TRANSFER_TO_PLAYER,
    // The client's camera, input lock and visuals (`ScriptUiCommand::Action`) and the actions
    // that set a field (`PlayerStateChange`).
    at::MOVE_CAMERA_TO,
    at::SETUP_CAMERA,
    at::ZOOM_CAMERA,
    at::PITCH_CAMERA,
    at::CAMERA_MOD_LOOK_TOWARD,
    at::CAMERA_MOD_FINAL_LOOK_TOWARD,
    at::MOVE_CAMERA_ALONG_WAYPOINT_PATH,
    at::ROTATE_CAMERA,
    at::CAMERA_LOOK_TOWARD_OBJECT,
    at::CAMERA_LOOK_TOWARD_WAYPOINT,
    at::RESET_CAMERA,
    at::CAMERA_MOD_SET_FINAL_ZOOM,
    at::CAMERA_MOD_SET_FINAL_PITCH,
    at::CAMERA_FOLLOW_NAMED,
    at::CAMERA_STOP_FOLLOW,
    at::DISABLE_INPUT,
    at::ENABLE_INPUT,
    at::SCREEN_SHAKE,
    at::CAMERA_ADD_SHAKER_AT,
    at::CAMERA_BW_MODE_BEGIN,
    at::CAMERA_BW_MODE_END,
    at::CAMERA_MOTION_BLUR_JUMP,
    at::DRAW_SKYBOX_BEGIN,
    at::DRAW_SKYBOX_END,
    at::OVERSIZE_TERRAIN,
    at::RESIZE_VIEW_GUARDBAND,
    at::SET_FPS_LIMIT,
    at::OPTIONS_SET_OCCLUSION_MODE,
    at::OPTIONS_SET_DRAWICON_UI_MODE,
    at::OPTIONS_SET_PARTICLE_CAP_MODE,
    at::EVA_SET_ENABLED_DISABLED,
    at::SOUND_SET_VOLUME,
    at::MUSIC_SET_VOLUME,
    at::SPEECH_SET_VOLUME,
    at::SOUND_DISABLE_TYPE,
    at::SOUND_ENABLE_TYPE,
    at::SOUND_ENABLE_ALL,
    at::SOUND_REMOVE_ALL_DISABLED,
    at::SOUND_REMOVE_TYPE,
    at::AUDIO_RESTORE_VOLUME_ALL_TYPE,
    at::DISABLE_OBJECT_SOUND,
    at::ENABLE_OBJECT_SOUND,
    at::COMMANDBAR_REMOVE_BUTTON_OBJECTTYPE,
    at::DISABLE_COUNTDOWN_TIMER_DISPLAY,
    at::NAMED_HIDE_SPECIAL_POWER_DISPLAY,
    at::NAMED_SHOW_SPECIAL_POWER_DISPLAY,
    at::DISABLE_SPECIAL_POWER_DISPLAY,
    at::DISABLE_BORDER_SHROUD,
    at::ENABLE_BORDER_SHROUD,
    at::MAP_SWITCH_BORDER,
    at::NAMED_FLASH_WHITE,
    at::TEAM_FLASH,
    at::OBJECT_CREATE_RADAR_EVENT,
    at::NAMED_CUSTOM_COLOR,
    at::INGAME_POPUP_MESSAGE,
    at::CAMERA_TETHER_NAMED,
    at::CAMERA_STOP_TETHER_NAMED,
    at::CAMERA_MOD_FREEZE_ANGLE,
    at::ENABLE_SPECIAL_POWER_DISPLAY,
    at::NAMED_FLASH,
    at::SOUND_PLAY_NAMED,
    at::RADAR_CREATE_EVENT,
    at::TEAM_CREATE_RADAR_EVENT,
    at::RADAR_ENABLE,
    at::DISPLAY_COUNTDOWN_TIMER,
    at::DISPLAY_COUNTER,
    at::HIDE_COUNTDOWN_TIMER,
    at::HIDE_COUNTER,
    at::ENABLE_COUNTDOWN_TIMER_DISPLAY,
    at::COMMANDBAR_ADD_BUTTON_OBJECTTYPE_SLOT,
    at::ENABLE_SCORING,
    at::DISABLE_SCORING,
    at::PLAYER_EXCLUDE_FROM_SCORE_SCREEN,
    at::PLAYER_AFFECT_RECEIVING_EXPERIENCE,
    at::RADAR_FORCE_ENABLE,
];

impl ScriptEngine {
    /// `ScriptActions::doMergeTeamIntoTeam`. The destination is looked up, and made,
    /// whether or not the source exists.
    fn merge_team_into(&mut self, world: &mut dyn ScriptWorld, source: &str, dest: &str) {
        let from = self.team_named(world, source);
        let to = self
            .team_named(world, dest)
            .or_else(|| world.find_team(dest));
        let (Some(from), Some(to)) = (from, to) else {
            return;
        };
        for member in world.team_members(from) {
            world.set_object_team(member, to);
        }
        // A team merged into itself still has its members, and loses them here.
        world.delete_team(from, false);
        world.set_team_active(to);
    }

    /// `ScriptActions::executeAction`; `false` if the type is not ported.
    pub(crate) fn execute_world_action(
        &mut self,
        world: &mut dyn ScriptWorld,
        a: &mut ScriptAction,
    ) -> bool {
        let first = parm(&a.parms, 0).string_val;
        let second = parm(&a.parms, 1);
        let third = parm(&a.parms, 2);
        match a.action_type {
            at::OBJECTLIST_ADDOBJECTTYPE => {
                self.maintain_object_type_list(&first, &second.string_val, true)
            }
            at::OBJECTLIST_REMOVEOBJECTTYPE => {
                self.maintain_object_type_list(&first, &second.string_val, false)
            }
            at::SKIRMISH_FIRE_SPECIAL_POWER_AT_MOST_COST => {
                if let Some(enemy) = self.skirmish_enemy(world) {
                    if let Some(p) = self.player_from_name(world, &first) {
                        world.fire_special_power_at_most_cost(p, &second.string_val, enemy);
                    }
                }
            }
            at::CREATE_REINFORCEMENT_TEAM => {
                world.create_reinforcement_team(&first, &second.string_val);
            }
            // `doDebugMessage`: the reference reaches a debug library that a retail build does
            // not load.
            at::DEBUG_MESSAGE_BOX | at::DEBUG_STRING => {}
            // `doTeamIncreasePriority` and `doTeamDecreasePriority`; the debug
            // message they append changes nothing in the simulation.
            at::TEAM_INCREASE_PRIORITY | at::TEAM_DECREASE_PRIORITY => {
                if let Some(team) = self.team_named(world, &first) {
                    world.adjust_team_ai_priority(team, a.action_type == at::TEAM_INCREASE_PRIORITY);
                }
            }
            at::TEAM_MERGE_INTO_TEAM => self.merge_team_into(world, &first, &second.string_val),
            at::PLAYER_TRANSFER_OWNERSHIP_PLAYER => {
                let from = self.player_from_name(world, &first);
                let to = self.player_from_name(world, &second.string_val);
                if let (Some(from), Some(to)) = (from, to) {
                    world.transfer_player_assets(to, from);
                }
            }
            at::NAMED_TRANSFER_OWNERSHIP_PLAYER => {
                let unit = self.unit_named(&first).filter(|&id| world.object_exists(id));
                let team = self
                    .player_from_name(world, &second.string_val)
                    .and_then(|p| world.player_default_team(p));
                if let (Some(unit), Some(team)) = (unit, team) {
                    world.set_object_team(unit, team);
                }
            }
            at::TEAM_TRANSFER_TO_PLAYER => {
                let team = self.team_named(world, &first);
                let player = self.player_from_name(world, &second.string_val);
                if let (Some(team), Some(player)) = (team, player) {
                    world.transfer_team_to_player(team, player);
                }
            }
            at::TEAM_HUNT => {
                if let Some(team) = self.team_named(world, &first) {
                    world.attack_order(AttackOrder::TeamHunt(team));
                }
            }
            at::TEAM_HUNT_WITH_COMMAND_BUTTON => {
                if let Some(team) = self.team_named(world, &first) {
                    world.attack_order(AttackOrder::TeamHuntWithButton(team, &second.string_val));
                }
            }
            at::NAMED_HUNT => {
                if let Some(unit) = self.unit_named(&first) {
                    world.attack_order(AttackOrder::UnitHunt(unit));
                }
            }
            at::PLAYER_HUNT => {
                if let Some(p) = self.player_from_name(world, &first) {
                    world.attack_order(AttackOrder::PlayerHunt(p));
                }
            }
            at::TEAM_ATTACK_AREA => {
                if let Some(team) = self.team_named(world, &first) {
                    // An unknown area is passed on empty: the world still
                    // forms the group.
                    let area = self.qualified_area(world, &second.string_val);
                    world.attack_order(AttackOrder::TeamArea(
                        team,
                        area.as_deref().unwrap_or_default(),
                    ));
                }
            }
            at::NAMED_ATTACK_AREA => {
                if let Some(unit) = self.unit_named(&first) {
                    if let Some(area) = self.qualified_area(world, &second.string_val) {
                        world.attack_order(AttackOrder::UnitArea(unit, &area));
                    }
                }
            }
            at::TEAM_ATTACK_TEAM => {
                let victim = self.team_named(world, &second.string_val);
                if let (Some(team), Some(victim)) = (self.team_named(world, &first), victim) {
                    world.attack_order(AttackOrder::TeamTeam(team, victim));
                }
            }
            at::NAMED_ATTACK_TEAM => {
                let victim = self.team_named(world, &second.string_val);
                if let (Some(unit), Some(victim)) = (self.unit_named(&first), victim) {
                    world.attack_order(AttackOrder::UnitTeam(unit, victim));
                }
            }
            at::TEAM_ATTACK_NAMED => {
                let victim = self.unit_named(&second.string_val);
                if let (Some(team), Some(victim)) = (self.team_named(world, &first), victim) {
                    world.attack_order(AttackOrder::TeamUnit(team, victim));
                }
            }
            at::NAMED_ATTACK_NAMED => {
                let victim = self.unit_named(&second.string_val);
                if let (Some(unit), Some(victim)) = (self.unit_named(&first), victim) {
                    world.attack_order(AttackOrder::UnitUnit(unit, victim));
                }
            }
            at::TEAM_EXECUTE_SEQUENTIAL_SCRIPT => {
                self.team_start_sequential(world, &first, &second.string_val, 0)
            }
            at::TEAM_EXECUTE_SEQUENTIAL_SCRIPT_LOOPING => self.team_start_sequential(
                world,
                &first,
                &second.string_val,
                third.int_val.wrapping_sub(1),
            ),
            at::UNIT_EXECUTE_SEQUENTIAL_SCRIPT => {
                self.unit_start_sequential(&first, &second.string_val, 0)
            }
            at::UNIT_EXECUTE_SEQUENTIAL_SCRIPT_LOOPING => self.unit_start_sequential(
                &first,
                &second.string_val,
                third.int_val.wrapping_sub(1),
            ),
            // The current player's.
            at::SKIRMISH_BUILD_BUILDING => {
                if let Some(p) = self.current_player {
                    world.ai_build_building(p, &first);
                }
            }
            at::SKIRMISH_BUILD_BASE_DEFENSE_FRONT => {
                if let Some(p) = self.current_player {
                    world.ai_build_base_defense(p, false);
                }
            }
            at::SKIRMISH_BUILD_BASE_DEFENSE_FLANK => {
                if let Some(p) = self.current_player {
                    world.ai_build_base_defense(p, true);
                }
            }
            at::SKIRMISH_BUILD_STRUCTURE_FRONT => {
                if let Some(p) = self.current_player {
                    world.ai_build_base_defense_structure(p, &first, false);
                }
            }
            at::SKIRMISH_BUILD_STRUCTURE_FLANK => {
                if let Some(p) = self.current_player {
                    world.ai_build_base_defense_structure(p, &first, true);
                }
            }
            at::AI_PLAYER_BUILD_SUPPLY_CENTER => {
                if let Some(p) = self.player_from_name(world, &first) {
                    world.ai_build_by_supplies(
                        p,
                        self.current_player,
                        third.int_val,
                        &second.string_val,
                    );
                }
            }
            at::AI_PLAYER_BUILD_UPGRADE => {
                if let Some(p) = self.player_from_name(world, &first) {
                    world.ai_build_upgrade(p, &second.string_val);
                }
            }
            at::PLAYER_REPAIR_NAMED_STRUCTURE => {
                if let (Some(p), Some(unit)) = (
                    self.player_from_name(world, &first),
                    self.unit_named(&second.string_val),
                ) {
                    world.ai_repair_structure(p, unit);
                }
            }
            at::PLAYER_SELECT_SKILLSET => {
                if let Some(p) = self.player_from_name(world, &first) {
                    world.ai_select_skillset(p, second.int_val.wrapping_sub(1));
                }
            }
            at::SET_BASE_CONSTRUCTION_SPEED => {
                if let Some(p) = self.player_from_name(world, &first) {
                    world.ai_set_team_delay_seconds(p, second.int_val);
                }
            }
            at::TEAM_GUARD_SUPPLY_CENTER => {
                if let Some(team) = self.team_named(world, &first) {
                    if let Some(p) = world.team_controlling_player(team) {
                        world.ai_guard_supply_center(p, self.current_player, team, second.int_val);
                    }
                }
            }
            at::AI_PLAYER_BUILD_TYPE_NEAREST_TEAM => {
                if let (Some(p), Some(team)) = (
                    self.player_from_name(world, &first),
                    self.team_named(world, &third.string_val),
                ) {
                    world.ai_build_building_nearest_team(p, &second.string_val, team);
                }
            }
            at::BUILD_TEAM => {
                world.ai_build_team(&first);
                for (name, team) in world.take_pending_team_actions() {
                    if let Some(r) = self.find_script(&name) {
                        self.execute_actions_for_team(world, r, team);
                    }
                }
            }
            at::RECRUIT_TEAM => {
                world.ai_recruit_team(&first, second.real_val);
                for (name, team) in world.take_pending_team_actions() {
                    if let Some(r) = self.find_script(&name) {
                        self.execute_actions_for_team(world, r, team);
                    }
                }
            }
            at::TEAM_STOP_SEQUENTIAL_SCRIPT => {
                if let Some(team) = self.team_named(world, &first) {
                    // The same as the team being destroyed.
                    self.notify_of_team_destruction(team);
                }
            }
            at::UNIT_STOP_SEQUENTIAL_SCRIPT => {
                if let Some(unit) = self.unit_named(&first) {
                    self.remove_sequential_scripts_of_object(unit);
                }
            }
            // The guard action idles the team too.
            at::TEAM_GUARD_FOR_FRAMECOUNT | at::TEAM_IDLE_FOR_FRAMECOUNT => {
                if let Some(team) = self.team_named(world, &first) {
                    world.team_group_idle(team);
                    self.set_sequential_timer_team(team, second.int_val);
                }
            }
            at::UNIT_IDLE_FOR_FRAMECOUNT | at::UNIT_GUARD_FOR_FRAMECOUNT => {
                if let Some(unit) = self.unit_named(&first) {
                    if world.object_ai_is_idle(unit).is_some() {
                        if a.action_type == at::UNIT_IDLE_FOR_FRAMECOUNT {
                            world.object_ai_idle(unit);
                        } else {
                            world.object_ai_guard_here(unit, true);
                        }
                        self.set_sequential_timer_object(unit, second.int_val);
                    }
                }
            }
            at::NAMED_APPLY_ATTACK_PRIORITY_SET => {
                if let Some(unit) = self.unit_named(&first) {
                    let name = self.attack_info(&second.string_val).name.clone();
                    world.set_unit_attack_priority(unit, &name);
                }
            }
            at::TEAM_APPLY_ATTACK_PRIORITY_SET => {
                if let Some(team) = self.team_named(world, &first) {
                    // An unknown set is the default one, which has no name.
                    let name = self.attack_info(&second.string_val).name.clone();
                    let named = (!name.is_empty()).then_some(name.as_str());
                    world.set_team_attack_priority(team, named, &name);
                }
            }
            at::WAREHOUSE_SET_VALUE => {
                if let Some(unit) = self.unit_named(&first) {
                    world.set_warehouse_cash(unit, second.int_val);
                }
            }
            at::MUSIC_SET_TRACK => {
                self.current_track_name = first.clone();
                world.ui(ScriptUiCommand::Client(a.action_type));
            }
            // The sound effects queue audio and nothing else: the file name comes
            // from `GameLogicRandomValueUnchanged`.
            at::PLAY_SOUND_EFFECT
            | at::PLAY_SOUND_EFFECT_AT
            | at::SPEECH_PLAY
            | at::SHOW_MILITARY_CAPTION
            | at::AUDIO_OVERRIDE_VOLUME_TYPE
            | at::SHOW_WEATHER => {
                world.ui(ScriptUiCommand::Client(a.action_type));
            }
            at::MOVIE_PLAY_FULLSCREEN | at::MOVIE_PLAY_RADAR => {
                world.ui(ScriptUiCommand::PlayMovie {
                    name: first.clone(),
                    radar: a.action_type == at::MOVIE_PLAY_RADAR,
                });
            }
            at::PLAYER_SET_MONEY => {
                if let Some(p) = self.player_from_name(world, &first) {
                    let held = world.player_money(p);
                    world.money_withdraw(p, held);
                    world.money_deposit(p, second.int_val as u32, false, false);
                }
            }
            at::PLAYER_GIVE_MONEY => {
                if let Some(p) = self.player_from_name(world, &first) {
                    let money = second.int_val;
                    if money < 0 {
                        world.money_withdraw(p, money.wrapping_neg() as u32);
                    } else {
                        world.money_deposit(p, money as u32, true, true);
                    }
                }
            }
            at::PLAYER_GRANT_SCIENCE => {
                if let Some(p) = self.player_from_name(world, &first) {
                    if let Some(science) = world.science_from_name(&second.string_val) {
                        if world.grant_science(p, science) {
                            self.notify_of_acquired_science(p, science);
                        }
                    }
                }
            }
            at::MAP_REVEAL_AT_WAYPOINT | at::MAP_SHROUD_AT_WAYPOINT => {
                if let Some(at_point) = world.waypoint_location(&first) {
                    let name = &third.string_val;
                    let player = self
                        .player_from_name(world, name)
                        .filter(|_| !name.is_empty());
                    let radius = second.real_val;
                    let change = if a.action_type == at::MAP_REVEAL_AT_WAYPOINT {
                        MapChange::Look(at_point, radius)
                    } else {
                        MapChange::Cover(at_point, radius)
                    };
                    world.change_map(change, player);
                }
            }
            at::MAP_REVEAL_ALL
            | at::MAP_SHROUD_ALL
            | at::MAP_REVEAL_ALL_PERM
            | at::MAP_REVEAL_ALL_UNDO_PERM => {
                let player = self
                    .player_from_name(world, &first)
                    .filter(|_| !first.is_empty());
                let change = match a.action_type {
                    at::MAP_REVEAL_ALL => MapChange::RevealAll,
                    at::MAP_SHROUD_ALL => MapChange::ShroudAll,
                    at::MAP_REVEAL_ALL_PERM => MapChange::RevealAllPermanently,
                    _ => MapChange::UndoRevealAllPermanently,
                };
                world.change_map(change, player);
            }
            at::PLAYER_PURCHASE_SCIENCE => {
                if let Some(p) = self.player_from_name(world, &first) {
                    if let Some(science) = world.science_from_name(&second.string_val) {
                        if world.purchase_science(p, science) {
                            self.notify_of_acquired_science(p, science);
                        }
                    }
                }
            }
            at::PLAYER_SCIENCE_AVAILABILITY => {
                // `getScienceAvailabilityTypeFromString`, which ignores case.
                if let Some(p) = self.player_from_name(world, &first) {
                    let availability = ["Available", "Disabled", "Hidden"]
                        .iter()
                        .position(|n| n.eq_ignore_ascii_case(&third.string_val));
                    if let Some(availability) = availability {
                        if let Some(science) = world.science_from_name(&second.string_val) {
                            world.set_science_availability(p, science, availability as Int);
                        }
                    }
                }
            }
            at::PLAYER_ENABLE_UNIT_CONSTRUCTION | at::PLAYER_DISABLE_UNIT_CONSTRUCTION => {
                if let Some(p) = self.player_from_name(world, &first) {
                    world.set_can_build_units(
                        p,
                        a.action_type == at::PLAYER_ENABLE_UNIT_CONSTRUCTION,
                    );
                }
            }
            at::PLAYER_ENABLE_BASE_CONSTRUCTION | at::PLAYER_DISABLE_BASE_CONSTRUCTION => {
                if let Some(p) = self.player_from_name(world, &first) {
                    world.set_can_build_base(
                        p,
                        a.action_type == at::PLAYER_ENABLE_BASE_CONSTRUCTION,
                    );
                }
            }
            at::PLAYER_RELATES_PLAYER => {
                // The second player is looked up first.
                let to = self.player_from_name(world, &second.string_val);
                let from = self.player_from_name(world, &first);
                if let (Some(from), Some(to)) = (from, to) {
                    world.set_player_relationship(from, to, third.int_val);
                }
            }
            at::TEAM_SET_OVERRIDE_RELATION_TO_TEAM | at::TEAM_REMOVE_OVERRIDE_RELATION_TO_TEAM => {
                let team = self.team_named(world, &first);
                let other = self.team_named(world, &second.string_val);
                if let (Some(team), Some(other)) = (team, other) {
                    let set = a.action_type == at::TEAM_SET_OVERRIDE_RELATION_TO_TEAM;
                    let value = set.then_some(third.int_val);
                    world.change_override(OverrideChange::TeamToTeam(team, other, value));
                }
            }
            at::TEAM_SET_OVERRIDE_RELATION_TO_PLAYER
            | at::TEAM_REMOVE_OVERRIDE_RELATION_TO_PLAYER => {
                let team = self.team_named(world, &first);
                let other = world.find_player(&second.string_val);
                if let (Some(team), Some(other)) = (team, other) {
                    let set = a.action_type == at::TEAM_SET_OVERRIDE_RELATION_TO_PLAYER;
                    let value = set.then_some(third.int_val);
                    world.change_override(OverrideChange::TeamToPlayer(team, other, value));
                }
            }
            at::TEAM_REMOVE_ALL_OVERRIDE_RELATIONS => {
                if let Some(team) = self.team_named(world, &first) {
                    world.change_override(OverrideChange::TeamRemoveAll(team));
                }
            }
            at::PLAYER_SET_OVERRIDE_RELATION_TO_TEAM
            | at::PLAYER_REMOVE_OVERRIDE_RELATION_TO_TEAM => {
                // `findPlayerWithNameKey`: none of the special player names.
                let player = world.find_player(&first);
                let team = self.team_named(world, &second.string_val);
                if let (Some(player), Some(team)) = (player, team) {
                    let set = a.action_type == at::PLAYER_SET_OVERRIDE_RELATION_TO_TEAM;
                    let value = set.then_some(third.int_val);
                    world.change_override(OverrideChange::PlayerToTeam(player, team, value));
                }
            }
            at::PLAYER_SELL_EVERYTHING => {
                if let Some(p) = self.player_from_name(world, &first) {
                    world.sell_everything(p);
                }
            }
            at::PLAYER_KILL => {
                if let Some(p) = self.player_from_name(world, &first) {
                    world.kill_player(p);
                }
            }
            at::TEAM_SET_STATE => {
                if let Some(team) = self.team_named(world, &first) {
                    world.set_team_state(team, &second.string_val);
                }
            }
            at::TEAM_DELETE | at::TEAM_DELETE_LIVING => {
                if let Some(team) = self.team_named(world, &first) {
                    world.delete_team(team, a.action_type == at::TEAM_DELETE_LIVING);
                }
            }
            at::TEAM_KILL => {
                if let Some(team) = self.team_named(world, &first) {
                    world.kill_team(team);
                }
            }
            // `TEAM_STOP` is in `script_action_orders.rs`.
            at::TEAM_STOP_AND_DISBAND => {
                if let Some(team) = self.team_named(world, &first) {
                    world.team_group_idle(team);
                    world.disband_team(team);
                }
            }
            at::NAMED_DELETE => {
                if let Some(unit) = self.unit_named(&first) {
                    world.destroy_object(unit);
                }
            }
            at::NAMED_KILL => {
                if let Some(unit) = self.unit_named(&first) {
                    world.kill_object(unit);
                }
            }
            at::NAMED_SET_HELD => {
                if let Some(unit) = self.unit_named(&first) {
                    world.set_object_held(unit, second.int_val != 0);
                }
            }
            at::NAMED_DAMAGE => {
                if let Some(unit) = self.unit_named(&first) {
                    world.damage_object(unit, second.int_val);
                }
            }
            at::NAMED_SET_TOPPLE_DIRECTION => {
                self.set_topple_direction(&first, second.get_coord3d())
            }
            at::MAP_REVEAL_PERMANENTLY_AT_WAYPOINT => {
                let name = parm(&a.parms, 3).string_val;
                self.create_named_map_reveal(NamedReveal {
                    reveal_name: name.clone(),
                    waypoint_name: first,
                    radius: second.real_val,
                    player_name: third.string_val,
                });
                self.apply_named_map_reveal(world, &name, false);
            }
            at::MAP_UNDO_REVEAL_PERMANENTLY_AT_WAYPOINT => {
                self.apply_named_map_reveal(world, &first, true);
                self.remove_named_map_reveal(&first);
            }
            at::OBJECT_ALLOW_BONUSES => {
                let enable = parm(&a.parms, 0).int_val != 0;
                world.set_all_difficulty_bonuses(enable);
                self.objects_receive_difficulty_bonus = enable;
            }
            at::CHOOSE_VICTIM_ALWAYS_USES_NORMAL => {
                self.choose_victim_always_uses_normal = parm(&a.parms, 0).int_val != 0;
            }
            at::ENABLE_SCORING | at::DISABLE_SCORING => {
                let on = a.action_type == at::ENABLE_SCORING;
                return world.set_player_state(PlayerStateChange::Scoring(on));
            }
            at::PLAYER_EXCLUDE_FROM_SCORE_SCREEN => {
                if let Some(p) = self.player_from_name(world, &first) {
                    return world.set_player_state(PlayerStateChange::ListInScoreScreen(p, false));
                }
            }
            at::PLAYER_AFFECT_RECEIVING_EXPERIENCE => {
                if let Some(p) = self.player_from_name(world, &first) {
                    let modifier = second.real_val;
                    return world.set_player_state(PlayerStateChange::SkillPointsModifier(
                        p, modifier,
                    ));
                }
            }
            // `Radar::createEvent`: the event list is saved, so it is the simulation's.
            at::RADAR_CREATE_EVENT => {
                return world.change_state(ScriptStateChange::RadarEventAt(
                    parm(&a.parms, 0).get_coord3d(),
                    second.int_val,
                ));
            }
            at::OBJECT_CREATE_RADAR_EVENT => {
                if let Some(unit) = self.unit_named(&first) {
                    return world
                        .change_state(ScriptStateChange::RadarEventAtUnit(unit, second.int_val));
                }
            }
            at::TEAM_CREATE_RADAR_EVENT => {
                if let Some(team) = self.team_named(world, &first) {
                    return world
                        .change_state(ScriptStateChange::RadarEventAtTeam(team, second.int_val));
                }
            }
            at::RADAR_FORCE_ENABLE => {
                return world.set_player_state(PlayerStateChange::RadarForceOnLocal);
            }
            at::DELETE_ALL_UNMANNED => {
                return world.change_state(ScriptStateChange::DeleteAllUnmanned);
            }
            at::SET_CAVE_INDEX => {
                if let Some(cave) = self.unit_named(&first) {
                    return world.change_state(ScriptStateChange::CaveIndex(cave, second.int_val));
                }
            }
            at::TEAM_AFFECT_OBJECT_PANEL_FLAGS => {
                if let Some(team) = self.team_named(world, &first) {
                    for member in world.team_members(team) {
                        world.change_state(ScriptStateChange::PanelFlag(
                            member,
                            &second.string_val,
                            third.int_val != 0,
                        ));
                    }
                }
            }
            at::NAMED_CUSTOM_COLOR => {
                if let Some(unit) = self.unit_named(&first) {
                    return world
                        .change_state(ScriptStateChange::IndicatorColor(unit, second.int_val));
                }
            }
            at::NAMED_SET_REPULSOR => {
                if let Some(unit) = self.unit_named(&first) {
                    return world.change_state(ScriptStateChange::Repulsor(unit, second.int_val != 0));
                }
            }
            at::NAMED_SET_UNMANNED_STATUS => {
                if let Some(unit) = self.unit_named(&first) {
                    return world.change_state(ScriptStateChange::Unmanned(unit));
                }
            }
            at::NAMED_SET_BOOBYTRAPPED => {
                if let Some(unit) = self.unit_named(&second.string_val) {
                    return world.change_state(ScriptStateChange::BoobyTrap(&first, unit));
                }
            }
            at::TEAM_SET_BOOBYTRAPPED => {
                if let Some(team) = self.team_named(world, &second.string_val) {
                    for unit in world.team_members(team) {
                        world.change_state(ScriptStateChange::BoobyTrap(&first, unit));
                    }
                }
            }
            at::NAMED_SET_EVAC_LEFT_OR_RIGHT => {
                if let Some(unit) = self.unit_named(&first) {
                    return world
                        .change_state(ScriptStateChange::EvacDisposition(unit, second.int_val));
                }
            }
            at::SET_TRAIN_HELD => {
                if let Some(unit) = self.unit_named(&first) {
                    return world
                        .change_state(ScriptStateChange::TrainHeld(unit, second.int_val != 0));
                }
            }
            // `doOverrideHulkLifetime`: seconds to frames, truncated; negative turns it off.
            at::SCRIPTING_OVERRIDE_HULK_LIFETIME => {
                let seconds = parm(&a.parms, 0).real_val;
                let frames = if seconds < 0.0 {
                    -1
                } else {
                    (seconds * 30.0) as Int
                };
                return world.change_state(ScriptStateChange::HulkLifetimeOverride(frames));
            }
            at::NAMED_SET_STOPPING_DISTANCE => {
                if let Some(unit) = self.unit_named(&first) {
                    return world.change_state(ScriptStateChange::StoppingDistance(
                        unit,
                        second.real_val,
                    ));
                }
            }
            at::UNIT_AFFECT_OBJECT_PANEL_FLAGS => {
                if let Some(unit) = self.unit_named(&first) {
                    return world.change_state(ScriptStateChange::PanelFlag(
                        unit,
                        &second.string_val,
                        third.int_val != 0,
                    ));
                }
            }
            at::NAMED_START_SPECIAL_POWER_COUNTDOWN => {
                if let Some(unit) = self.unit_named(&first) {
                    return world.change_state(ScriptStateChange::SpecialPowerPause(
                        unit,
                        &second.string_val,
                        false,
                    ));
                }
            }
            at::NAMED_SET_STEALTH_ENABLED => {
                if let Some(unit) = self.unit_named(&first) {
                    return world
                        .change_state(ScriptStateChange::StealthEnabled(unit, second.int_val != 0));
                }
            }
            at::TECHTREE_MODIFY_BUILDABILITY_OBJECT => {
                return world.change_state(ScriptStateChange::BuildableOverride(
                    &first,
                    second.int_val,
                ));
            }
            at::NAMED_STOP_SPECIAL_POWER_COUNTDOWN => {
                if let Some(unit) = self.unit_named(&first) {
                    return world.change_state(ScriptStateChange::SpecialPowerPause(
                        unit,
                        &second.string_val,
                        true,
                    ));
                }
            }
            at::NAMED_SET_SPECIAL_POWER_COUNTDOWN => {
                if let Some(unit) = self.unit_named(&first) {
                    return world.change_state(ScriptStateChange::SpecialPowerReadyIn(
                        unit,
                        &second.string_val,
                        third.int_val,
                    ));
                }
            }
            at::PLAYER_SET_RANKLEVEL => {
                if let Some(p) = self.player_from_name(world, &first) {
                    return world.change_state(ScriptStateChange::RankLevel(p, second.int_val));
                }
            }
            at::TEAM_SET_UNMANNED_STATUS => {
                if let Some(team) = self.team_named(world, &first) {
                    for unit in world.team_members(team) {
                        world.change_state(ScriptStateChange::Unmanned(unit));
                    }
                }
            }
            at::PLAYER_ADD_RANKLEVEL => {
                if let Some(p) = self.player_from_name(world, &first) {
                    return world.change_state(ScriptStateChange::AddRankLevel(p, second.int_val));
                }
            }
            at::TEAM_AVAILABLE_FOR_RECRUITMENT => {
                if let Some(team) = self.team_named(world, &first) {
                    return world.change_state(ScriptStateChange::TeamRecruitable(
                        team,
                        second.int_val != 0,
                    ));
                }
            }
            at::PLAYER_SET_RANKLEVELLIMIT => {
                return world.change_state(ScriptStateChange::RankLevelLimit(
                    parm(&a.parms, 0).int_val,
                ));
            }
            at::FREEZE_TIME => self.freeze_by_script = true,
            at::UNFREEZE_TIME => self.freeze_by_script = false,
            at::CAMERA_LETTERBOX_BEGIN | at::CAMERA_LETTERBOX_END => {
                let begin = a.action_type == at::CAMERA_LETTERBOX_BEGIN;
                self.letter_box_active = begin;
                world.ui(ScriptUiCommand::LetterBox(begin));
            }
            at::VICTORY | at::DEFEAT => {
                let won = a.action_type == at::VICTORY;
                world.ui(ScriptUiCommand::CloseWindows);
                world.ui(ScriptUiCommand::DisableInput);
                world.ui(if won {
                    ScriptUiCommand::ShowVictory
                } else {
                    ScriptUiCommand::ShowDefeat
                });
                world.ui(ScriptUiCommand::SetVictorious(won));
                self.start_end_game_timer();
            }
            at::QUICKVICTORY => {
                world.ui(ScriptUiCommand::CloseWindows);
                world.ui(ScriptUiCommand::DisableInput);
                world.ui(ScriptUiCommand::SetVictorious(true));
                self.start_quick_end_game_timer();
            }
            at::LOCALDEFEAT => {
                self.shown_mp_local_defeat_window = true;
                world.ui(ScriptUiCommand::CloseWindows);
                world.ui(ScriptUiCommand::ShowLocalDefeat);
                world.ui(ScriptUiCommand::SetVictorious(false));
                self.start_close_window_timer();
            }
            _ if CLIENT_CAMERA_ACTIONS.contains(&a.action_type)
                || CLIENT_VISUAL_ACTIONS.contains(&a.action_type) =>
            {
                world.ui(ScriptUiCommand::Action(a.action_type, a.parms.clone()));
            }
            _ => {
                return self.execute_move_action(world, a) || self.execute_create_action(world, a)
            }
        }
        true
    }

    /// `doTeamStartSequentialScript`: the team is idled first.
    fn team_start_sequential(
        &mut self,
        world: &mut dyn ScriptWorld,
        team: &str,
        script: &str,
        loops: Int,
    ) {
        let Some(team) = self.team_named(world, team) else {
            return;
        };
        let Some(script) = self.find_script(script) else {
            return;
        };
        world.team_group_idle(team);
        self.append_sequential_script(SequentialScript {
            team: Some(team),
            script: Some(script),
            times_to_loop: loops,
            ..SequentialScript::default()
        });
    }

    /// `doUnitStartSequentialScript`.
    fn unit_start_sequential(&mut self, unit: &str, script: &str, loops: Int) {
        let Some(object_id) = self.unit_named(unit) else {
            return;
        };
        let Some(script) = self.find_script(script) else {
            return;
        };
        self.append_sequential_script(SequentialScript {
            object_id,
            script: Some(script),
            times_to_loop: loops,
            ..SequentialScript::default()
        });
    }

    /// Whether the player of the local machine has been shown its defeat.
    pub fn has_shown_mp_local_defeat_window(&self) -> bool {
        self.shown_mp_local_defeat_window
    }
}
