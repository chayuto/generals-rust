//! Saving a running game: which snapshot of the world each block of the file is
//! written from (`GameState::init`, packet `PKT-007`; golden test
//! `crates/zh_logic/tests/world/golden_save_game.rs`). The file framing and the blocks of
//! `GameState`, `CampaignManager` and `GameStateMap` are in `zh_common::xfer`.
//!
//! The file this writes lacks the `UNWRITTEN_BLOCKS` (they have no port), some
//! module blocks in `GameLogic` differ, and it ends with the port's own block
//! (`save_extra`), so a reference engine would refuse it. Loading is `load_game`.

use std::collections::BTreeMap;

use zh_common::types::{Bool, DrawableId, Int, ObjectId};
use zh_common::xfer::game_state::{CampaignState, SaveDate, SaveGameInfo, SaveWriter};
use zh_common::xfer::game_state_map::{GameStateMapSave, MapDirs};
use zh_common::xfer::skirmish_game_info::SkirmishGameInfo;
use zh_common::xfer::{Snapshot, Xfer, XferError};

use crate::gamelogic::save_extra::{xfer_extra, TeamExtra, EXTRA_BLOCK};
use crate::gamelogic::save_logic::save_logic;
use crate::gamelogic::save_object::ObjectSaveEnv;
use crate::gamelogic::session::GameSession;
use crate::player::seams::PlayerEnv;
use crate::player::team::TeamFactory;
use crate::scripts::script_world::{FramePlayers, SaveSources};
use crate::scripts::scripts::ScriptList;
use crate::scripts::{GameScripts, ScriptGame};
use crate::sim::SimContext;
use crate::spatial::sides_list::SidesList;

/// The blocks a headless reference save has and this one lacks: they need the
/// client.
pub const UNWRITTEN_BLOCKS: [&str; 3] = [
    "CHUNK_TacticalView",
    "CHUNK_GameClient",
    "CHUNK_InGameUI",
];

/// The block that could not be written, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveError {
    pub block: &'static str,
    pub error: XferError,
}

fn within(block: &'static str) -> impl FnOnce(XferError) -> SaveError {
    move |error| SaveError { block, error }
}

/// What a save reads from outside the simulation.
#[derive(Debug, Clone)]
pub struct SaveInputs<'a> {
    pub date: SaveDate,
    /// The name the player gave the save.
    pub description: Vec<u16>,
    pub campaign: CampaignState,
    /// `TheGlobalData->m_mapName` and the bytes of that file.
    pub map_path: &'a str,
    pub map: &'a [u8],
    pub dirs: MapDirs<'a>,
    /// `TheGameLogic->getGameMode()`.
    pub game_mode: Int,
    /// `TheSkirmishGameInfo`, which a skirmish game (`GAME_SKIRMISH`) needs.
    pub skirmish: Option<&'a SkirmishGameInfo>,
    /// `TheGameClient->getDrawableIDCounter()`.
    pub drawable_id_counter: DrawableId,
    /// `getDrawable()->getID()` by object; an object without an entry has none.
    pub drawable_ids: &'a BTreeMap<ObjectId, DrawableId>,
    /// The platform's `WideChar`: four bytes (macOS, Linux) or two (retail).
    pub wide_chars_32: bool,
}

/// The parts of a [`GameSession`] beside the sim that the blocks are written from.
pub struct SaveParts<'a> {
    pub sides: &'a mut SidesList,
    pub teams: &'a mut TeamFactory,
    pub stores: &'a crate::gamelogic::game_engine::StartupStores,
    pub scripts: &'a mut GameScripts,
    pub waypoints: &'a [(String, zh_common::math::Coord3D)],
    pub named_objects: &'a mut Vec<(String, ObjectId)>,
}

/// `getFileName`: what follows the last separator.
fn leaf_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// `GameState::xfer`'s choice of `mapLabel`.
fn map_label(sim: &mut SimContext, map_path: &str) -> String {
    let key = sim.rules.name_keys.name_to_key("mapName");
    let named = sim
        .terrain
        .terrain_logic()
        .map(|t| t.world_dict().get_ascii_string(key, None))
        .unwrap_or_default();
    if named.is_empty() {
        leaf_name(map_path).to_owned()
    } else {
        named
    }
}

/// Runs `f` with the player world the team and player snapshots ask.
pub(super) fn with_player_world<R>(
    sim: &mut SimContext,
    waypoints: &[(String, zh_common::math::Coord3D)],
    stores: &crate::gamelogic::game_engine::StartupStores,
    teams: Option<&TeamFactory>,
    f: impl FnOnce(&mut crate::player::player_list::PlayerList, &mut PlayerEnv<'_>) -> R,
) -> R {
    let SimContext {
        rules,
        world,
        terrain,
        ..
    } = sim;
    let mut players = std::mem::take(&mut world.players);
    let mut ai_players = std::mem::take(&mut world.ai_players);
    // Saving only asks questions: nothing here is called that could be missed.
    let mut unported = BTreeMap::new();
    let mut destroyed_teams = Vec::new();
    let mut host = FramePlayers {
        world,
        ai_players: &mut ai_players,
        waypoints,
        unported: &mut unported,
        destroyed_teams: &mut destroyed_teams,
        team_scripts: None,
        team_seconds: rules.ai_data.team_seconds as Int,
        save_sources: Some(SaveSources {
            things: &rules.thing_factory,
            teams,
            upgrades: &rules.upgrade_center,
            terrain: terrain.terrain_logic(),
        }),
    };
    let mut env = PlayerEnv {
        templates: &stores.player_templates,
        ranks: &stores.ranks,
        sciences: &rules.science_store,
        name_keys: &mut rules.name_keys,
        world: &mut host,
    };
    let result = f(&mut players, &mut env);
    sim.world.players = players;
    sim.world.ai_players = ai_players;
    result
}

/// `SidesList::xfer`, saving or loading. The reference's sides own their script
/// lists; here the script engine holds them, with their running state. A load
/// needs the lists of the started map.
pub(super) fn xfer_sides(
    xfer: &mut dyn Xfer,
    side_count: Int,
    lists: &mut [Option<ScriptList>],
) -> Result<(), XferError> {
    let mut version = 1;
    xfer.xfer_version(&mut version, 1)?;
    let mut count = side_count;
    xfer.xfer_int(&mut count)?;
    if count != side_count {
        return Err(XferError::InvalidData);
    }
    for index in 0..usize::try_from(side_count).unwrap_or(0) {
        let list = lists.get_mut(index).and_then(Option::as_mut);
        let mut present = Bool::from(list.is_some());
        xfer.xfer_bool(&mut present)?;
        match (present != 0, list) {
            (true, Some(list)) => list.xfer(xfer)?,
            (false, None) => {}
            _ => return Err(XferError::InvalidData),
        }
    }
    Ok(())
}

/// `GameState::xferSaveData` over the blocks that have a port, in file order.
pub fn save_game(
    sim: &mut SimContext,
    parts: SaveParts<'_>,
    inputs: &SaveInputs<'_>,
) -> Result<Vec<u8>, SaveError> {
    sim.world.port_save = true;
    let saved = save_game_of(sim, parts, inputs);
    sim.world.port_save = false;
    saved
}

fn save_game_of(
    sim: &mut SimContext,
    parts: SaveParts<'_>,
    inputs: &SaveInputs<'_>,
) -> Result<Vec<u8>, SaveError> {
    let SaveParts {
        sides,
        teams,
        stores,
        scripts,
        waypoints,
        named_objects,
    } = parts;
    let mut file = if inputs.wide_chars_32 {
        SaveWriter::with_wide_chars_32()
    } else {
        SaveWriter::new()
    };

    let mut info = SaveGameInfo {
        date: inputs.date,
        description: inputs.description.clone(),
        map_label: map_label(sim, inputs.map_path),
        campaign_side: inputs.campaign.campaign.clone(),
        ..SaveGameInfo::default()
    };
    // A campaign's mission number is not part of `CampaignState`.
    if !inputs.campaign.campaign.is_empty() {
        return Err(within("CHUNK_GameState")(XferError::InvalidData));
    }
    file.block("CHUNK_GameState", |x| info.xfer(x))
        .map_err(within("CHUNK_GameState"))?;
    let mut campaign = inputs.campaign.clone();
    file.block("CHUNK_Campaign", |x| campaign.xfer(x))
        .map_err(within("CHUNK_Campaign"))?;
    let map = GameStateMapSave {
        map_path: inputs.map_path,
        dirs: inputs.dirs,
        game_mode: inputs.game_mode,
        map: inputs.map,
        object_id_counter: ObjectId(sim.world.next_object_id),
        drawable_id_counter: inputs.drawable_id_counter,
        skirmish: inputs.skirmish,
    };
    file.block("CHUNK_GameStateMap", |x| map.save(x))
        .map_err(within("CHUNK_GameStateMap"))?;

    let terrain = sim
        .terrain
        .terrain_logic_mut()
        .ok_or_else(|| within("CHUNK_TerrainLogic")(XferError::InvalidData))?;
    file.block("CHUNK_TerrainLogic", |x| terrain.xfer(x))
        .map_err(within("CHUNK_TerrainLogic"))?;
    // So is the member list (`m_dlinkhead_TeamMemberList`): the factory's copy is
    // only brought up to date where the frame reads it.
    let listed: Vec<_> = teams
        .listed_prototypes()
        .flat_map(|p| teams.instance_ids(p))
        .collect();
    // A load without the objects leaves the file's ids pending, and the world then
    // has no members to read: the factory's lists stand.
    let pending = listed
        .iter()
        .any(|&id| teams.team(id).is_some_and(|t| !t.xfer_member_ids.is_empty()));
    for id in listed.into_iter().filter(|_| !pending) {
        let members = sim.world.team_member_list(&id).map_or_else(Vec::new, |m| {
            m.iter()
                .filter_map(|&slot| sim.world.objects.id_of(slot))
                .collect()
        });
        if let Some(team) = teams.team_mut(id) {
            team.members = members;
        }
    }
    // The common attack target is a `Team` member that the world keeps current.
    let targets = sim.world.team_common_targets.iter();
    for (&id, &target) in targets.chain(&sim.world.team_guard_targets) {
        if let Some(team) = teams.team_mut(id) {
            team.common_attack_target = target;
        }
    }
    // So is `m_currentWaypoint`, the waypoint a team on a path heads for.
    for id in teams.listed_prototypes().flat_map(|p| teams.instance_ids(p)).collect::<Vec<_>>() {
        if let Some(team) = teams.team_mut(id) {
            team.current_waypoint = sim.world.team_waypoints.get(&id).copied().unwrap_or(0);
        }
    }
    with_player_world(sim, waypoints, stores, None, |_, env| {
        file.block("CHUNK_TeamFactory", |x| teams.xfer(x, env.world))
    })
    .map_err(within("CHUNK_TeamFactory"))?;
    // The squads are `Player` members that the world holds beside the players.
    let world = &mut sim.world;
    for index in 0..world.players.player_count() {
        if let Some(player) = world.players.player_mut(index) {
            player.squads = world.player_squads.get(&index).cloned().unwrap_or_default();
        }
    }
    let teams_now = &*teams;
    with_player_world(sim, waypoints, stores, Some(teams_now), |players, env| {
        file.block("CHUNK_Players", |x| players.xfer(x, teams, env))
    })
    .map_err(within("CHUNK_Players"))?;

    let env = ObjectSaveEnv {
        teams: teams_now,
        named_objects: &named_objects[..],
        drawable_ids: inputs.drawable_ids,
        difficulty_bonus: Bool::from(scripts.engine.objects_receive_difficulty_bonus),
    };
    file.block("CHUNK_GameLogic", |x| {
        save_logic(sim, &env, &inputs.campaign, x)
    })
    .map_err(within("CHUNK_GameLogic"))?;

    sim.radar_refresh();
    let local = sim.world.local_player_index;
    sim.world.radar.set_local_player_index(local);
    file.block("CHUNK_Radar", |x| sim.world.radar.xfer(x))
        .map_err(within("CHUNK_Radar"))?;

    let team_extra = TeamExtra::of(teams);
    let game = ScriptGame {
        teams: &mut *teams,
        stores,
        waypoints,
        named_objects,
    };
    scripts
        .with_world(sim, game, |engine, world| {
            file.block("CHUNK_ScriptEngine", |x| engine.xfer(x, &*world))
        })
        .map_err(within("CHUNK_ScriptEngine"))?;
    let count = sides.num_sides();
    let lists = &mut scripts.engine.sides;
    file.block("CHUNK_SidesList", |x| xfer_sides(x, count, lists))
        .map_err(within("CHUNK_SidesList"))?;
    file.block("CHUNK_Partition", |x| sim.world.partition.xfer(x))
        .map_err(within("CHUNK_Partition"))?;
    file.block(EXTRA_BLOCK, |x| {
        xfer_extra(sim, scripts, teams, team_extra, x)
    })
        .map_err(within(EXTRA_BLOCK))?;
    file.finish().map_err(within("SG_EOF"))
}

impl GameSession<'_> {
    /// Saves between frames.
    pub fn save(&mut self, inputs: &SaveInputs<'_>) -> Result<Vec<u8>, SaveError> {
        let (sim, parts) = self.save_parts();
        save_game(sim, parts, inputs)
    }
}
