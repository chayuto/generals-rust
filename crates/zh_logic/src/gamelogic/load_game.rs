//! Loading a saved game into a started one (`GameState::loadGame` and
//! `xferSaveData` in `XFER_LOAD`, packet `PKT-007`; golden test
//! `crates/zh_logic/tests/golden_load_game.rs`).
//!
//! The client blocks are not loaded (the port keeps no client state in the
//! simulation; [`load_game`] goes on without them) and `CHUNK_GameLogic` only in
//! versions 10 (a retail transfer build) and 11 (`load_logic`). [`load_blocks`]
//! lists what is missing, and [`load_game`] fails while anything but client state
//! is. `tests/save_round_trip.rs` plays a loaded game beside the saved one.
//!
//! The reference resets the engine and starts the saved map without its objects.
//! Here the caller starts a game on the same map; its objects are removed, and what
//! the blocks append to is emptied first.

use std::collections::{BTreeMap, BTreeSet};

use zh_common::types::{Bool, ObjectId, TeamId};
use zh_common::xfer::game_state::{read_blocks, CampaignState, SaveFileType, SaveGameInfo};
use zh_common::xfer::game_state_map::GameStateMapLoad;
use zh_common::xfer::{Snapshot, Xfer, XferError, XferLoad};

use crate::gamelogic::load_logic::{
    load_logic, post_process_ai_as, verify_objects, LoadedLogic, ModuleFailure,
};
use crate::gamelogic::save_extra::{load_extra, EXTRA_BLOCK};
use crate::gamelogic::save_game::{with_player_world, xfer_sides, SaveParts};
use crate::gamelogic::save_object::ObjectSaveEnv;
use crate::player::team::{sync_team_to_sim_world, TeamFactory};
use crate::scripts::ScriptGame;
use crate::sim::SimContext;

/// Why a file was not loaded. The game is then partly overwritten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// A block that could not be read; `""` is the file's own framing.
    Block { block: String, error: XferError },
    /// A block with bytes left over after its snapshot.
    Trailing { block: String, left: usize },
    /// The file was saved on another map than the game was started on.
    OtherMap,
    /// Part of the file has no loader.
    Incomplete {
        not_loaded: Vec<NotLoaded>,
        /// Teams whose members only the objects restore.
        teams_without_members: usize,
        /// Module classes that did not load, by class.
        failed_modules: BTreeMap<String, ModuleFailure>,
    },
}

/// Why the blocks of the client (`TacticalView`, `GameClient`, `InGameUI`) are not
/// loaded: the port has no such state in the simulation, and [`load_game`] goes on
/// without them.
pub const CLIENT_STATE: &str = "client state, not ported";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotLoaded {
    pub block: String,
    pub reason: &'static str,
}

/// What was read, and what was not.
#[derive(Debug, Clone)]
pub struct LoadedGame {
    pub info: SaveGameInfo,
    pub campaign: CampaignState,
    pub map: GameStateMapLoad,
    /// The blocks loaded, in file order.
    pub loaded: Vec<String>,
    pub not_loaded: Vec<NotLoaded>,
    /// `Team::m_xferMemberIDList` of every team that had members: the objects join
    /// their teams as they load, and `Team::loadPostProcess` checks the result.
    pub team_members: Vec<(TeamId, Vec<ObjectId>)>,
    /// What `CHUNK_GameLogic` left, when its objects were loaded.
    pub logic: Option<LoadedLogic>,
}

/// The ids of the objects of a `CHUNK_GameLogic` payload: past the version, the
/// frame and the table of template names, each object is a table id, a block size
/// and a snapshot that starts with its version and id.
fn saved_object_ids(payload: &[u8]) -> Result<BTreeSet<ObjectId>, XferError> {
    let mut x = XferLoad::new(payload);
    let mut version = 0;
    x.xfer_version(&mut version, 11)?;
    let mut frame = 0;
    x.xfer_unsigned_int(&mut frame)?;
    let mut toc_version = 0;
    x.xfer_version(&mut toc_version, 1)?;
    let mut count = 0;
    x.xfer_unsigned_int(&mut count)?;
    for _ in 0..count {
        let mut name = String::new();
        x.xfer_ascii_string(&mut name)?;
        let mut id = 0;
        x.xfer_unsigned_short(&mut id)?;
    }
    let mut objects = 0;
    x.xfer_unsigned_int(&mut objects)?;
    let mut ids = BTreeSet::new();
    for _ in 0..objects {
        let mut toc = 0;
        x.xfer_unsigned_short(&mut toc)?;
        let size = x.begin_block()?;
        let end = x.position() + usize::try_from(size).map_err(|_| XferError::InvalidData)?;
        let mut object_version = 0;
        x.xfer_version(&mut object_version, u8::MAX)?;
        let mut id = ObjectId::INVALID;
        x.xfer_object_id(&mut id)?;
        ids.insert(id);
        let left = end
            .checked_sub(x.position())
            .ok_or(XferError::InvalidData)?;
        x.skip(i32::try_from(left).map_err(|_| XferError::InvalidData)?)?;
    }
    Ok(ids)
}

/// Empties what the loaded snapshots append to or require to be empty.
fn clear_for_load(sim: &mut SimContext, parts: &mut SaveParts<'_>) {
    let world = &mut sim.world;
    for index in 0..world.players.player_count() {
        if let Some(player) = world.players.player_mut(index) {
            player.production_changes.clear();
            player.special_power_timers.clear();
            player.supply_warehouses.clear();
            player.supply_centers.clear();
            player.squads = Default::default();
        }
    }
    for ai in world.ai_players.values_mut() {
        ai.team_build_queue.clear();
        ai.team_ready_queue.clear();
    }
    world.tunnel_trackers.clear();
    world.attack_priorities.clear();
    world.partition.clear_pending_unlooks();
    for team in team_ids(parts.teams) {
        if let Some(team) = parts.teams.team_mut(team) {
            team.xfer_member_ids.clear();
        }
    }
    parts.scripts.engine.clear_for_load();
}

fn team_ids(teams: &TeamFactory) -> Vec<TeamId> {
    teams
        .listed_prototypes()
        .flat_map(|p| teams.instance_ids(p))
        .collect()
}

/// The parts of the world that the port keeps beside what the file holds.
fn refill_mirrors(sim: &mut SimContext, parts: &mut SaveParts<'_>) {
    let world = &mut sim.world;
    for index in 0..world.players.player_count() {
        if let Some(player) = world.players.player(index) {
            world.player_squads.insert(index, player.squads.clone());
        }
    }
    world.team_attack_priorities.clear();
    world.team_guard_targets.clear();
    let players = world.players.clone();
    for team in team_ids(parts.teams) {
        sync_team_to_sim_world(world, &players, parts.teams, team);
        if let Some(loaded) = parts.teams.team(team) {
            let stored = loaded.common_attack_target;
            if let Some(target) = world.team_common_targets.get_mut(&team) {
                *target = stored;
            } else if stored != ObjectId::INVALID {
                world.team_guard_targets.insert(team, stored);
            }
        }
    }
    let named = &parts.scripts.engine.named_objects;
    *parts.named_objects = named
        .iter()
        .filter_map(|(name, id)| id.map(|id| (name.clone(), id)))
        .collect();
}

/// `GameState::xferSaveData` loading, over the blocks that have a loader.
/// `map` is the file the game in `sim` was started on, and `wide_chars_32` the
/// width of `WideChar` of the engine that saved.
pub fn load_blocks(
    sim: &mut SimContext,
    mut parts: SaveParts<'_>,
    data: &[u8],
    map: &[u8],
    wide_chars_32: bool,
) -> Result<LoadedGame, LoadError> {
    let framing = |error| LoadError::Block {
        block: String::new(),
        error,
    };
    let blocks = read_blocks(data).map_err(framing)?;
    let objects = match blocks.iter().find(|b| b.0 == "CHUNK_GameLogic") {
        Some((token, payload)) => saved_object_ids(payload).map_err(|error| LoadError::Block {
            block: token.clone(),
            error,
        })?,
        None => BTreeSet::new(),
    };
    // Refuse another map's save before the game is touched.
    if let Some((token, payload)) = blocks.iter().find(|b| b.0 == "CHUNK_GameStateMap") {
        let read = GameStateMapLoad::load(&mut XferLoad::new(payload));
        let read = read.map_err(|error| LoadError::Block {
            block: token.clone(),
            error,
        })?;
        if read.map != map {
            return Err(LoadError::OtherMap);
        }
    }
    // Objects load from the versions 10 (a retail transfer build) and 11.
    let load_objects = blocks
        .iter()
        .any(|b| b.0 == "CHUNK_GameLogic" && matches!(b.1.first(), Some(&(10 | 11))));
    // The map start of a load makes some objects, which take the first ids.
    let map_made = if load_objects {
        sim.remove_all_objects_for_load()
    } else {
        0
    };
    clear_for_load(sim, &mut parts);

    let mut logic = None;
    let mut logic_campaign = CampaignState::default();
    let mut info = SaveGameInfo::default();
    let mut campaign = CampaignState::default();
    let mut loaded_map = None;
    let mut loaded = Vec::new();
    let mut not_loaded = Vec::new();
    let mut extra = None;
    for (token, payload) in blocks {
        let mut x = if wide_chars_32 {
            XferLoad::with_wide_chars_32(payload)
        } else {
            XferLoad::new(payload)
        };
        let result = match token.as_str() {
            "CHUNK_GameState" => info.xfer(&mut x).and_then(|()| {
                // A mission save starts its map anew instead.
                match info.save_file_type {
                    SaveFileType::Normal => Ok(()),
                    SaveFileType::Mission => Err(XferError::InvalidData),
                }
            }),
            "CHUNK_Campaign" => campaign.xfer(&mut x).and_then(|()| {
                // The mission number has no port.
                if campaign.campaign.is_empty() {
                    Ok(())
                } else {
                    Err(XferError::InvalidData)
                }
            }),
            "CHUNK_GameStateMap" => GameStateMapLoad::load(&mut x).map(|read| {
                sim.world.next_object_id = read.object_id_counter.0.wrapping_add(map_made);
                loaded_map = Some(read);
            }),
            "CHUNK_TerrainLogic" => match sim.terrain.terrain_logic_mut() {
                Some(terrain) => terrain.xfer(&mut x),
                None => Err(XferError::InvalidData),
            },
            "CHUNK_TeamFactory" => {
                with_player_world(sim, parts.waypoints, parts.stores, None, |_, env| {
                    parts.teams.xfer(&mut x, env.world)
                })
                .map(|()| parts.teams.load_post_process())
            }
            "CHUNK_Players" => {
                let teams = &*parts.teams;
                with_player_world(
                    sim,
                    parts.waypoints,
                    parts.stores,
                    Some(teams),
                    |players, env| {
                        players.xfer(&mut x, teams, env)?;
                        players.load_post_process();
                        Ok(())
                    },
                )
            }
            "CHUNK_Radar" => {
                let local = sim.world.local_player_index;
                sim.world.radar.set_local_player_index(local);
                sim.world.radar.xfer(&mut x)
            }
            "CHUNK_ScriptEngine" => {
                let game = ScriptGame {
                    teams: parts.teams,
                    stores: parts.stores,
                    waypoints: parts.waypoints,
                    named_objects: parts.named_objects,
                };
                parts
                    .scripts
                    .with_loading_world(sim, game, &objects, |engine, world| {
                        engine.xfer(&mut x, &*world)?;
                        engine.restore_attack_priorities(world);
                        Ok(())
                    })
            }
            "CHUNK_SidesList" => xfer_sides(
                &mut x,
                parts.sides.num_sides(),
                &mut parts.scripts.engine.sides,
            ),
            "CHUNK_Partition" => sim.world.partition.xfer(&mut x),
            "CHUNK_GameLogic" if load_objects => {
                // An object joins its team as it loads and brings its power to that
                // team's player, so the teams the file made must name theirs by now.
                let players = sim.world.players.clone();
                for team in team_ids(parts.teams) {
                    sync_team_to_sim_world(&mut sim.world, &players, parts.teams, team);
                }
                load_logic(sim, parts.teams, &mut logic_campaign, &mut x, wide_chars_32).map(
                    |read| {
                        logic = Some(read);
                    },
                )
            }
            EXTRA_BLOCK => {
                extra = Some(payload);
                loaded.push(token);
                continue;
            }
            _ => {
                let reason = match token.as_str() {
                    "CHUNK_GameLogic" => "only version 10 and 11 objects load",
                    _ => CLIENT_STATE,
                };
                not_loaded.push(NotLoaded {
                    block: token,
                    reason,
                });
                continue;
            }
        };
        if let Err(error) = result {
            return Err(LoadError::Block {
                block: token,
                error,
            });
        }
        let left = payload.len() - x.position();
        if left != 0 {
            return Err(LoadError::Trailing { block: token, left });
        }
        loaded.push(token);
    }
    refill_mirrors(sim, &mut parts);

    let team_members: Vec<(TeamId, Vec<ObjectId>)> = team_ids(parts.teams)
        .into_iter()
        .filter_map(|id| {
            let team = parts.teams.team(id)?;
            (!team.xfer_member_ids.is_empty()).then(|| (id, team.xfer_member_ids.clone()))
        })
        .collect();
    if let Some(logic) = &mut logic {
        finish_objects(sim, &mut parts, logic, extra.is_some())?;
    }
    if let (Some(payload), true) = (extra, logic.is_some()) {
        let mut x = if wide_chars_32 {
            XferLoad::with_wide_chars_32(payload)
        } else {
            XferLoad::new(payload)
        };
        load_extra(sim, parts.scripts, parts.teams, &mut x).map_err(|error| LoadError::Block {
            block: EXTRA_BLOCK.to_owned(),
            error,
        })?;
    }
    let map = loaded_map.ok_or_else(|| LoadError::Block {
        block: "CHUNK_GameStateMap".to_owned(),
        error: XferError::InvalidData,
    })?;
    Ok(LoadedGame {
        info,
        campaign,
        map,
        loaded,
        not_loaded,
        team_members,
        logic,
    })
}

/// What waits for every block: `Team::loadPostProcess`, and the check of each
/// object by saving it again.
fn finish_objects(
    sim: &mut SimContext,
    parts: &mut SaveParts<'_>,
    logic: &mut LoadedLogic,
    exact: bool,
) -> Result<(), LoadError> {
    // The objects joined their teams in the world as they loaded.
    for id in team_ids(parts.teams) {
        let members = sim.world.team_members.get(&id).map_or_else(Vec::new, |m| {
            m.iter()
                .filter_map(|&s| sim.world.objects.id_of(s))
                .collect()
        });
        if let Some(team) = parts.teams.team_mut(id) {
            team.members = members;
        }
    }
    parts
        .teams
        .load_post_process_teams()
        .map_err(|error| LoadError::Block {
            block: "CHUNK_TeamFactory".to_owned(),
            error,
        })?;
    let drawable_ids = logic.drawable_ids.clone();
    let env = ObjectSaveEnv {
        teams: parts.teams,
        named_objects: &parts.named_objects[..],
        drawable_ids: &drawable_ids,
        difficulty_bonus: Bool::from(parts.scripts.engine.objects_receive_difficulty_bonus),
    };
    verify_objects(sim, &env, logic);
    post_process_ai_as(sim, exact);
    Ok(())
}

/// Loads a whole saved game, or says what it could not.
pub fn load_game(
    sim: &mut SimContext,
    parts: SaveParts<'_>,
    data: &[u8],
    map: &[u8],
    wide_chars_32: bool,
) -> Result<LoadedGame, LoadError> {
    let mut loaded = load_blocks(sim, parts, data, map, wide_chars_32)?;
    loaded.not_loaded.retain(|n| n.reason != CLIENT_STATE);
    let teams_without_members = match loaded.logic {
        Some(_) => 0,
        None => loaded.team_members.len(),
    };
    let failed_modules = loaded.logic.map(|logic| logic.failed).unwrap_or_default();
    if loaded.not_loaded.is_empty() && teams_without_members == 0 && failed_modules.is_empty() {
        Ok(LoadedGame {
            logic: None,
            ..loaded
        })
    } else {
        Err(LoadError::Incomplete {
            teams_without_members,
            not_loaded: loaded.not_loaded,
            failed_modules,
        })
    }
}
