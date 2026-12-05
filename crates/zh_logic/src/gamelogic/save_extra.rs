//! `CHUNK_ZhExtra`: what the port's saved games hold that the reference's do not.
//!
//! The reference's save leaves out some state that a game goes on to use (the logic
//! random seed, the order of the update heap, the pathfinder's cell count, an object's
//! last partition cell, and more), so a game it loads plays on differently from the one
//! it saved. A game saved here must play on exactly as it was. This block, the last
//! before the end of the file, holds that state. The reference's reader would meet an
//! unknown token and a retail file has no such block, so loading a file without it
//! gives the reference's behaviour.
//!
//! Test: `crates/zh_logic/tests/save_round_trip.rs`.

use std::collections::BTreeMap;

use zh_common::math::{Coord2D, Coord3D};
use zh_common::types::{Bool, FALSE, TRUE};
use zh_common::types::{Int, ObjectId, UnsignedInt, UnsignedShort, XferVersion};
use zh_common::xfer::{Xfer, XferError, XferLoad, XferMode, XferSave};

use crate::ai::ai_group::{AiGroup, AiGroups};
use crate::arena::{ModuleSlot, ObjectSlot};
use crate::modules::behavior::dumb_projectile_behavior::DumbProjectileBehavior;
use crate::gamelogic::global_data::WeaponBonus;
use crate::object::weapon::HistoricWeaponDamageInfo;
use crate::object::weapon_effects::{DelayedDamage, WeaponHistory};
use crate::modules::body::inactive_body::InactiveBody;
use crate::modules::update::ai_update::AiUpdate;
use crate::modules::update::animation_steering_update::AnimationSteeringUpdate;
use crate::modules::update::horde_update::HordeUpdate;
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags, MODEL_CONDITION_NAMES};
use crate::player::team::TeamFactory;
use crate::scripts::script_engine::script_template_registry;
use crate::scripts::script_world::GameScripts;
use crate::sim::{SimApi, SimContext, SimView};

/// The token of the block.
pub const EXTRA_BLOCK: &str = "CHUNK_ZhExtra";

/// The fields follow in the order `save_extra` writes them; each version appends.
/// Version 10 added the player and computer player members no `xfer` writes and the
/// frame an object was last made or destroyed, and the copies of the production conditions;
/// version 11 each object's cached heights; version 12 the queued sequential scripts;
/// version 13 each horde member's refresh frame and true membership; version 14 the
/// integers of the script conditions' parameters; version 15 each dumb projectile's bonus
/// conditions and detonated flag, and the frame objects last changed trigger areas;
/// version 16 each steering animation's turn and next transition frame; version 17 each
/// player's power production and consumption; version 18 the weapon store's delayed
/// shots and damage history.
const VERSION: XferVersion = 18;

/// Runs `act` on the module of class `T` of the object in `slot`, if it has one
/// (a body module is the object's body slot).
fn with_module<T: 'static, R>(
    sim: &mut SimContext,
    slot: ObjectSlot,
    act: impl FnOnce(&mut T) -> R,
) -> Option<R> {
    let object = sim.world.objects.get(slot)?;
    let mut modules: Vec<ModuleSlot> = object.behaviors.iter().map(|&(ms, _)| ms).collect();
    modules.extend(object.body_slot);
    let mut act = Some(act);
    modules.iter().find_map(|&ms| {
        sim.dispatch_hook(Some("withModule"), ms, |module, _, _| {
            let found = module.as_any_mut()?.downcast_mut::<T>()?;
            act.take().map(|act| act(found))
        })
        .ok()
        .flatten()
    })
}

fn with_ai<R>(
    sim: &mut SimContext,
    slot: ObjectSlot,
    act: impl FnOnce(&mut AiUpdate) -> R,
) -> Option<R> {
    with_module::<AiUpdate, R>(sim, slot, act)
}

/// The update modules in heap order, as object id and index in its module list.
fn update_order(sim: &SimContext) -> Vec<(ObjectId, UnsignedShort)> {
    let mut owners: BTreeMap<ModuleSlot, (ObjectId, UnsignedShort)> = BTreeMap::new();
    for slot in sim.world.objects.world_iter() {
        let Some(id) = sim.world.objects.id_of(slot) else {
            continue;
        };
        let Some(object) = sim.world.objects.get(slot) else {
            continue;
        };
        for (at, &(ms, _)) in object.behaviors.iter().enumerate() {
            owners.insert(ms, (id, at as UnsignedShort));
        }
    }
    sim.world
        .sleepy_updates
        .as_slice()
        .iter()
        .filter_map(|ms| owners.get(ms).copied())
        .collect()
}

fn xfer_seeds(x: &mut dyn Xfer, seeds: &mut [UnsignedInt; 6]) -> Result<(), XferError> {
    for word in seeds {
        x.xfer_unsigned_int(word)?;
    }
    Ok(())
}

/// The AI groups, which `AI::xfer` leaves out (it writes a version only), in either
/// direction.
fn xfer_groups(x: &mut dyn Xfer, groups: &mut AiGroups) -> Result<(), XferError> {
    let loading = x.mode() == XferMode::Load;
    x.xfer_unsigned_int(&mut groups.next_group_id)?;
    x.xfer_unsigned_int(&mut groups.next_formation_id)?;
    let mut count = groups.list.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    if loading {
        groups.list = (0..count)
            .map(|_| AiGroup {
                id: 0,
                members: Vec::new(),
                member_list_size: 0,
                speed: 0.0,
                dirty: 0,
                ground_path: None,
            })
            .collect();
    }
    for group in &mut groups.list {
        x.xfer_unsigned_int(&mut group.id)?;
        let mut members = group.members.len() as UnsignedInt;
        x.xfer_unsigned_int(&mut members)?;
        if loading {
            group.members = vec![ObjectId::INVALID; members as usize];
        }
        for member in &mut group.members {
            x.xfer_object_id(member)?;
        }
        x.xfer_unsigned_int(&mut group.member_list_size)?;
        x.xfer_real(&mut group.speed)?;
        x.xfer_bool(&mut group.dirty)?;
        let mut path: Bool = Bool::from(group.ground_path.is_some());
        x.xfer_bool(&mut path)?;
        if path != 0 {
            let nodes = group.ground_path.get_or_insert_with(Vec::new);
            let mut n = nodes.len() as UnsignedInt;
            x.xfer_unsigned_int(&mut n)?;
            if loading {
                nodes.resize(n as usize, Coord3D::default());
            }
            for node in nodes.iter_mut() {
                x.xfer_coord3d(node)?;
            }
        }
    }
    Ok(())
}

/// Writes the block.
/// What the block keeps of the team factory, taken before the script engine borrows it.
pub struct TeamExtra {
    /// The next team and team prototype ids.
    pub counters: (UnsignedInt, UnsignedInt),
    /// Per prototype that holds a copy of its production condition
    /// (`TeamPrototype::m_productionConditionScript`, which `TeamPrototype::xfer` leaves
    /// out): its id, the copy's `m_frameToEvaluateAt`, and each condition's
    /// `m_customData` and `m_customFrame`.
    production: Vec<(UnsignedInt, UnsignedInt, Vec<(Int, UnsignedInt)>)>,
}

impl TeamExtra {
    pub fn of(teams: &TeamFactory) -> Self {
        let production = teams
            .listed_prototypes()
            .filter_map(|id| {
                let script = teams.prototype(id)?.production_condition_script.as_ref()?;
                let conditions = script
                    .or_conditions
                    .iter()
                    .flat_map(|o| o.conditions.iter())
                    .map(|c| (c.custom_data, c.custom_frame))
                    .collect();
                Some((id, script.frame_to_evaluate_at, conditions))
            })
            .collect();
        Self {
            counters: (teams.unique_team_id, teams.unique_prototype_id),
            production,
        }
    }
}

/// Puts back each prototype's copy of its production condition: the copy is made as
/// `TeamPrototype::evaluateProductionCondition` makes it, then given the saved state.
fn restore_production_conditions(
    sim: &mut SimContext,
    scripts: &GameScripts,
    teams: &mut TeamFactory,
    saved: Vec<(UnsignedInt, UnsignedInt, Vec<(Int, UnsignedInt)>)>,
) -> Result<(), XferError> {
    let registry = script_template_registry(&mut sim.rules.name_keys);
    for (id, frame, conditions) in saved {
        let proto = teams.prototype_mut(id).ok_or(XferError::InvalidData)?;
        let original = scripts
            .engine
            .find_script(&proto.template.production_condition)
            .and_then(|r| scripts.engine.script(r))
            .ok_or(XferError::InvalidData)?;
        let mut copy = original.duplicate(&registry);
        copy.frame_to_evaluate_at = frame;
        let mut held = copy.or_conditions.iter_mut().flat_map(|o| o.conditions.iter_mut());
        let mut saved = conditions.into_iter();
        for (c, (data, at)) in held.by_ref().zip(saved.by_ref()) {
            (c.custom_data, c.custom_frame) = (data, at);
        }
        if held.next().is_some() || saved.next().is_some() {
            return Err(XferError::InvalidData);
        }
        proto.production_condition_script = Some(copy);
    }
    Ok(())
}

pub fn save_extra(
    sim: &mut SimContext,
    scripts: &GameScripts,
    team_extra: TeamExtra,
    x: &mut dyn Xfer,
) -> Result<(), XferError> {
    let mut version = VERSION;
    x.xfer_version(&mut version, VERSION)?;

    // The random streams.
    let mut rng = sim.world.rng.clone();
    xfer_seeds(x, &mut rng.audio_seed)?;
    xfer_seeds(x, &mut rng.client_seed)?;
    xfer_seeds(x, &mut rng.logic_seed)?;
    x.xfer_unsigned_int(&mut rng.logic_base_seed)?;

    // The pathfinder's count of cells made, which `getCRC` takes.
    let mut cells = sim
        .world
        .pathfinder
        .as_ref()
        .map_or(0, |p| p.cumulative_cells_allocated);
    x.xfer_int(&mut cells)?;

    let mut groups = sim.world.ai_groups.clone();
    xfer_groups(x, &mut groups)?;

    // The path request ring.
    let (mut ring, mut head, mut tail) = sim
        .world
        .pathfinder
        .as_ref()
        .map_or((Vec::new(), 0, 0), |p| p.queue_state());
    let mut count = ring.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    for id in &mut ring {
        x.xfer_object_id(id)?;
    }
    x.xfer_int(&mut head)?;
    x.xfer_int(&mut tail)?;

    // The cell each object was last filed in.
    let slots: Vec<_> = sim.world.objects.world_iter().collect();
    let mut count = slots.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    for slot in slots {
        let Some(mut id) = sim.world.objects.id_of(slot) else {
            return Err(XferError::InvalidData);
        };
        x.xfer_object_id(&mut id)?;
        let mut cell: Int = sim
            .world
            .partition
            .object_center_cell(id)
            .map_or(-1, |c| c as Int);
        x.xfer_int(&mut cell)?;
    }

    // The drawable's model condition, which the objects here keep for themselves.
    let slots: Vec<_> = sim.world.objects.world_iter().collect();
    let mut count = slots.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    for slot in slots {
        let Some(mut id) = sim.world.objects.id_of(slot) else {
            return Err(XferError::InvalidData);
        };
        x.xfer_object_id(&mut id)?;
        let mut flags = sim
            .world
            .objects
            .get(slot)
            .map(|o| o.model_condition.clone())
            .ok_or(XferError::InvalidData)?;
        flags.xfer_named(x, &MODEL_CONDITION_NAMES)?;
    }

    // Debris that has died already (`InactiveBody::m_dieCalled` has no `xfer`).
    let slots: Vec<_> = sim.world.objects.world_iter().collect();
    let mut died = Vec::new();
    for slot in slots {
        let id = sim.world.objects.id_of(slot);
        if with_module::<InactiveBody, _>(sim, slot, |b| b.die_called != FALSE) == Some(true) {
            died.extend(id);
        }
    }
    let mut count = died.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    for mut id in died {
        x.xfer_object_id(&mut id)?;
    }

    // The hidden members of each AI module.
    let slots: Vec<_> = sim.world.objects.world_iter().collect();
    let mut ais = Vec::new();
    for slot in slots {
        let Some(id) = sim.world.objects.id_of(slot) else {
            continue;
        };
        let mut bytes = XferSave::new();
        if with_ai(sim, slot, |ai| ai.xfer_hidden(&mut bytes))
            .transpose()?
            .is_some()
        {
            ais.push((id, bytes.into_bytes()));
        }
    }
    let mut count = ais.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    for (mut id, mut bytes) in ais {
        x.xfer_object_id(&mut id)?;
        let mut size = bytes.len() as UnsignedInt;
        x.xfer_unsigned_int(&mut size)?;
        x.xfer_user(&mut bytes)?;
    }

    // The update heap's array.
    let order = update_order(sim);
    let mut count = order.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    for (mut id, mut at) in order {
        x.xfer_object_id(&mut id)?;
        x.xfer_unsigned_short(&mut at)?;
    }

    // The pathfinder's cells, zones and layers.
    let mut state = sim
        .world
        .pathfinder
        .as_ref()
        .map_or_else(Vec::new, |p| p.save_state());
    let mut size = state.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut size)?;
    x.xfer_user(&mut state)?;

    // The ground, which buildings have lowered.
    let mut ground = sim
        .terrain
        .terrain_logic()
        .map_or_else(Vec::new, |t| t.height_samples().to_vec());
    let mut size = ground.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut size)?;
    x.xfer_user(&mut ground)?;

    // The partition's cell lists and filing state.
    let mut lists = sim.world.partition.save_lists();
    let mut size = lists.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut size)?;
    x.xfer_user(&mut lists)?;

    // The copies of the generic team scripts.
    let generic = scripts.generic_state();
    let mut count = generic.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    for (mut prototype, copies) in generic {
        x.xfer_unsigned_int(&mut prototype)?;
        let mut n = copies.len() as UnsignedInt;
        x.xfer_unsigned_int(&mut n)?;
        for copy in copies {
            let (mut present, mut active, mut frame) = (Bool::from(copy.is_some()), 0, 0);
            if let Some((a, f)) = copy {
                (active, frame) = (a, f);
            }
            x.xfer_bool(&mut present)?;
            x.xfer_bool(&mut active)?;
            x.xfer_unsigned_int(&mut frame)?;
        }
    }

    // What each script keeps that `Script::xfer` leaves out.
    let mut state = scripts.engine.script_state();
    let mut count = state.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    for v in &mut state {
        x.xfer_unsigned_int(v)?;
    }

    // Each object's angle, which its matrix gives only to the last bit.
    let slots: Vec<_> = sim.world.objects.world_iter().collect();
    let mut count = slots.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    for slot in slots {
        let Some(mut id) = sim.world.objects.id_of(slot) else {
            return Err(XferError::InvalidData);
        };
        x.xfer_object_id(&mut id)?;
        let mut angle = sim
            .world
            .objects
            .get(slot)
            .map_or(0.0, |o| o.thing.get_orientation());
        x.xfer_real(&mut angle)?;
    }

    // The next team and team prototype ids. `TeamFactory::loadPostProcess` sets them one
    // past the highest in use, which is lower than they were when the newest were gone.
    let (mut team, mut prototype) = team_extra.counters;
    x.xfer_unsigned_int(&mut team)?;
    x.xfer_unsigned_int(&mut prototype)?;

    // Which players the victory conditions have found defeated.
    sim.world.victory_conditions.xfer_state(x)?;

    // Version 10: what `Player::xfer`, `AIPlayer::xfer` and `AISkirmishPlayer::xfer`
    // leave out, then the frame an object was last made or destroyed, as the logic and
    // the script engine (`m_frameObjectCountChanged`) hold it. The load makes every
    // object anew, which would make each counting condition count again.
    xfer_player_state(sim, x)?;
    let mut counted = sim.world.object_count_changed_frame;
    x.xfer_unsigned_int(&mut counted)?;
    let mut heard = scripts.engine.frame_object_count_changed;
    x.xfer_unsigned_int(&mut heard)?;
    // Then each prototype's copy of its production condition (`TeamExtra::production`):
    // the count, and per copy the prototype id, the frame, the condition count and each
    // condition's data and frame.
    let mut production = team_extra.production;
    xfer_production(x, &mut production)?;

    // Version 11: each object's cached heights above the terrain and above the terrain
    // or water and which are valid (`Thing::m_cacheFlags`); a valid one outlives a
    // change of the ground.
    xfer_altitude_caches(sim, x)?;

    // Version 12: the sequential scripts queued behind each chain's head, which
    // `ScriptEngine::xfer` leaves out (a team's looping script queues itself again
    // there, and a load without it ends the loop).
    let mut chains = scripts.engine.sequential.clone();
    scripts.engine.xfer_sequential_tails(&mut chains, x)?;

    // Version 13: what `HordeUpdate::xfer` leaves out.
    xfer_horde_state(sim, x)?;

    // Version 14: the integer of each script condition's parameter, where conditions
    // keep the next frame worth asking (a loaded AI fired its superweapon late).
    let ints = scripts.engine.condition_parameter_ints();
    let mut count = ints.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    for mut v in ints {
        x.xfer_int(&mut v)?;
    }

    // Version 15: what `DumbProjectileBehavior::xfer` leaves out, then
    // `GameLogic::m_frameObjectsChangedTriggerAreas`, which `GameLogic::xfer` leaves out
    // (a guard in an area scans for enemies only while objects have changed areas
    // lately, so a loaded guard scanned where the saved one did not).
    xfer_dumb_projectiles(sim, x)?;
    let mut changed = sim.world.trigger_areas_changed_frame;
    x.xfer_unsigned_int(&mut changed)?;

    // Version 16: what `AnimationSteeringUpdate::xfer` leaves out.
    xfer_steering(sim, x)?;

    // Version 17: each player's power, which `Energy::xfer` leaves out.
    xfer_energy(sim, x)?;

    // Version 18: what `WeaponStore` holds, which has no `xfer`.
    xfer_weapon_store(sim, x)?;
    Ok(())
}

/// `WeaponStore::m_weaponDDI` and each weapon template's `m_historicDamage` and
/// `m_historicDamageTriggerId`, which nothing saves: a shot in flight when the game was
/// saved (a weapon whose damage lands frames after it fires) never hit after a load.
/// The count of delayed shots, then per shot its weapon, place, frame, source, victim
/// and bonus; the count of weapons with a history, then per weapon its name, trigger
/// id and the count, frame, place and trigger id of each record.
fn xfer_weapon_store(sim: &mut SimContext, x: &mut dyn Xfer) -> Result<(), XferError> {
    let mut store = sim.world.weapon_store_state.clone();
    let mut count = store.delayed.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    if x.mode() == XferMode::Load {
        store.delayed = (0..count)
            .map(|_| DelayedDamage {
                weapon_name: String::new(),
                pos: Coord3D::default(),
                frame: 0,
                source_id: ObjectId::INVALID,
                victim_id: ObjectId::INVALID,
                bonus: WeaponBonus::new(),
            })
            .collect();
    }
    for shot in &mut store.delayed {
        x.xfer_ascii_string(&mut shot.weapon_name)?;
        x.xfer_coord3d(&mut shot.pos)?;
        x.xfer_unsigned_int(&mut shot.frame)?;
        x.xfer_object_id(&mut shot.source_id)?;
        x.xfer_object_id(&mut shot.victim_id)?;
        for field in &mut shot.bonus.fields {
            x.xfer_real(field)?;
        }
    }
    let mut count = store.history.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    let mut history: Vec<(String, WeaponHistory)> = std::mem::take(&mut store.history).into_iter().collect();
    if x.mode() == XferMode::Load {
        history = (0..count).map(|_| (String::new(), WeaponHistory::default())).collect();
    }
    for (name, record) in &mut history {
        x.xfer_ascii_string(name)?;
        x.xfer_unsigned_int(&mut record.trigger_id)?;
        let mut count = record.damage.len() as UnsignedInt;
        x.xfer_unsigned_int(&mut count)?;
        if x.mode() == XferMode::Load {
            record.damage = (0..count)
                .map(|_| HistoricWeaponDamageInfo {
                    frame: 0,
                    location: Coord2D::default(),
                    trigger_id: 0,
                })
                .collect();
        }
        for damage in &mut record.damage {
            x.xfer_unsigned_int(&mut damage.frame)?;
            x.xfer_real(&mut damage.location.x)?;
            x.xfer_real(&mut damage.location.y)?;
            x.xfer_unsigned_int(&mut damage.trigger_id)?;
        }
    }
    if x.mode() == XferMode::Load {
        store.history = history.into_iter().collect();
        sim.world.weapon_store_state.delayed = store.delayed;
        sim.world.weapon_store_state.history = store.history;
    }
    Ok(())
}

/// Each player's power production and consumption, which `Energy::xfer` leaves out. The
/// objects bring them back as they load, but not always to the saved sums (a new
/// object counts on the neutral player first; a power plant's upgrade is counted only
/// in `loadPostProcess`), and a player whose power differs is browned out when the
/// saved one was not. The count of players, then per player the two sums.
fn xfer_energy(sim: &mut SimContext, x: &mut dyn Xfer) -> Result<(), XferError> {
    let players = &mut sim.world.players;
    let mut count = players.player_count() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    if count != players.player_count() as UnsignedInt {
        return Err(XferError::InvalidData);
    }
    for index in 0..count as Int {
        let Some(player) = players.player_mut(index) else {
            return Err(XferError::InvalidData);
        };
        let mut production = player.energy.raw_production();
        let mut consumption = player.energy.get_consumption();
        x.xfer_int(&mut production)?;
        x.xfer_int(&mut consumption)?;
        player.energy.set_totals(production, consumption);
    }
    Ok(())
}

/// `AnimationSteeringUpdate::m_currentTurnAnim` and `m_nextTransitionFrame`, which its
/// `xfer` leaves out: a vehicle loaded in a turn started the turn's animation again and
/// held two turn states in its model condition. The count, then per module its object's
/// id, the turn (-1 for none) and the frame.
fn xfer_steering(sim: &mut SimContext, x: &mut dyn Xfer) -> Result<(), XferError> {
    let mut steering: Vec<(ObjectId, Int, UnsignedInt)> = Vec::new();
    if x.mode() != XferMode::Load {
        let slots: Vec<_> = sim.world.objects.world_iter().collect();
        for slot in slots {
            let id = sim.world.objects.id_of(slot).ok_or(XferError::InvalidData)?;
            let found = with_module::<AnimationSteeringUpdate, _>(sim, slot, |s| {
                (s.current_turn_anim.as_i32(), s.next_transition_frame)
            });
            if let Some((turn, frame)) = found {
                steering.push((id, turn, frame));
            }
        }
    }
    let mut count = steering.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    steering.resize(count as usize, (ObjectId::INVALID, -1, 0));
    for (id, turn, frame) in &mut steering {
        x.xfer_object_id(id)?;
        x.xfer_int(turn)?;
        x.xfer_unsigned_int(frame)?;
    }
    if x.mode() == XferMode::Load {
        for (id, turn, frame) in steering {
            if let Some(slot) = sim.world.objects.slot_by_id(id) {
                with_module::<AnimationSteeringUpdate, _>(sim, slot, |s| {
                    s.current_turn_anim = ModelConditionFlagType::from_i32(turn);
                    s.next_transition_frame = frame;
                });
            }
        }
    }
    Ok(())
}

/// `DumbProjectileBehavior::m_extraBonusFlags` and `m_hasDetonated`, which its `xfer`
/// leaves out: a shell in flight when the game was saved hit with its launcher's
/// bonuses lost (a horde's or a veteran's shell did plain damage). The count, then per
/// projectile its id, the flags and the detonated flag.
fn xfer_dumb_projectiles(sim: &mut SimContext, x: &mut dyn Xfer) -> Result<(), XferError> {
    let mut shells: Vec<(ObjectId, UnsignedInt, Bool)> = Vec::new();
    if x.mode() != XferMode::Load {
        let slots: Vec<_> = sim.world.objects.world_iter().collect();
        for slot in slots {
            let id = sim.world.objects.id_of(slot).ok_or(XferError::InvalidData)?;
            let found = with_module::<DumbProjectileBehavior, _>(sim, slot, |p| {
                (p.extra_bonus_flags, p.has_detonated)
            });
            if let Some((flags, detonated)) = found {
                shells.push((id, flags, detonated));
            }
        }
    }
    let mut count = shells.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    shells.resize(count as usize, (ObjectId::INVALID, 0, FALSE));
    for (id, flags, detonated) in &mut shells {
        x.xfer_object_id(id)?;
        x.xfer_unsigned_int(flags)?;
        x.xfer_bool(detonated)?;
    }
    if x.mode() == XferMode::Load {
        for (id, flags, detonated) in shells {
            if let Some(slot) = sim.world.objects.slot_by_id(id) {
                with_module::<DumbProjectileBehavior, _>(sim, slot, |p| {
                    p.extra_bonus_flags = flags;
                    p.has_detonated = detonated;
                });
            }
        }
    }
    Ok(())
}

/// `HordeUpdate::m_lastHordeRefreshFrame` and `m_trueHordeMember`, which its `xfer`
/// leaves out: a loaded unit counted its horde again on its next update, and a true
/// member's neighbours lost the rub-off. The count, then per member its id, the
/// frame and the flag.
fn xfer_horde_state(sim: &mut SimContext, x: &mut dyn Xfer) -> Result<(), XferError> {
    let mut members: Vec<(ObjectId, UnsignedInt, Bool)> = Vec::new();
    if x.mode() != XferMode::Load {
        let slots: Vec<_> = sim.world.objects.world_iter().collect();
        for slot in slots {
            let id = sim.world.objects.id_of(slot).ok_or(XferError::InvalidData)?;
            let found = with_module::<HordeUpdate, _>(sim, slot, |h| {
                (h.last_horde_refresh_frame, h.true_horde_member)
            });
            if let Some((frame, member)) = found {
                members.push((id, frame, member));
            }
        }
    }
    let mut count = members.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    members.resize(count as usize, (ObjectId::INVALID, 0, FALSE));
    for (id, frame, member) in &mut members {
        x.xfer_object_id(id)?;
        x.xfer_unsigned_int(frame)?;
        x.xfer_bool(member)?;
    }
    if x.mode() == XferMode::Load {
        for (id, frame, member) in members {
            if let Some(slot) = sim.world.objects.slot_by_id(id) {
                with_module::<HordeUpdate, _>(sim, slot, |h| {
                    h.last_horde_refresh_frame = frame;
                    h.true_horde_member = member;
                });
            }
        }
    }
    Ok(())
}

/// The count, then per object its id, flags, height above the terrain and height
/// above the terrain or water.
fn xfer_altitude_caches(sim: &mut SimContext, x: &mut dyn Xfer) -> Result<(), XferError> {
    let objects = &mut sim.world.objects;
    let slots: Vec<_> = objects.world_iter().collect();
    let mut count = slots.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    for at in 0..count as usize {
        let saving = slots.get(at).copied().filter(|_| x.mode() != XferMode::Load);
        let mut id = saving.and_then(|s| objects.id_of(s)).unwrap_or(ObjectId::INVALID);
        x.xfer_object_id(&mut id)?;
        let (mut flags, mut terrain, mut water) = saving
            .and_then(|s| objects.get(s))
            .map_or((0, 0.0, 0.0), |o| o.thing.altitude_cache());
        x.xfer_int(&mut flags)?;
        x.xfer_real(&mut terrain)?;
        x.xfer_real(&mut water)?;
        if x.mode() == XferMode::Load {
            let slot = objects.slot_by_id(id);
            if let Some(object) = slot.and_then(|s| objects.get_mut(s)) {
                object.thing.restore_altitude_cache((flags, terrain, water));
            }
        }
    }
    Ok(())
}

fn xfer_production(
    x: &mut dyn Xfer,
    production: &mut Vec<(UnsignedInt, UnsignedInt, Vec<(Int, UnsignedInt)>)>,
) -> Result<(), XferError> {
    let mut count = production.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    if x.mode() == XferMode::Load {
        production.resize_with(count as usize, Default::default);
    }
    for (id, frame, conditions) in production.iter_mut() {
        x.xfer_unsigned_int(id)?;
        x.xfer_unsigned_int(frame)?;
        let mut n = conditions.len() as UnsignedInt;
        x.xfer_unsigned_int(&mut n)?;
        if x.mode() == XferMode::Load {
            conditions.resize(n as usize, (0, 0));
        }
        for (data, at) in conditions.iter_mut() {
            x.xfer_int(data)?;
            x.xfer_unsigned_int(at)?;
        }
    }
    Ok(())
}

/// The player members no `xfer` writes: per player `m_attackedFrame` and
/// `m_logicalRetaliationModeEnabled`, then per computer player `m_repairDozerOrigin`,
/// `m_supplySourceAttackCheckFrame`, `m_attackedSupplyCenter` and, for a skirmish one,
/// `m_frameToCheckEnemy` and the index of `m_currentEnemy` (-1 for none). Each list
/// starts with its count and each entry with its player index.
fn xfer_player_state(sim: &mut SimContext, x: &mut dyn Xfer) -> Result<(), XferError> {
    let loading = x.mode() == XferMode::Load;
    let players = &mut sim.world.players;
    let mut count = players.player_count() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    for at in 0..count as Int {
        let mut index = at;
        x.xfer_int(&mut index)?;
        let mut frame = players.player(index).map_or(0, |p| p.attacked_frame);
        let mut retaliate = players.player(index).map_or(FALSE, |p| p.logical_retaliation_mode);
        x.xfer_unsigned_int(&mut frame)?;
        x.xfer_bool(&mut retaliate)?;
        if loading {
            let player = players.player_mut(index).ok_or(XferError::InvalidData)?;
            player.attacked_frame = frame;
            player.logical_retaliation_mode = retaliate;
        }
    }
    let ais = &mut sim.world.ai_players;
    let mut count = ais.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    let indices: Vec<Int> = ais.keys().copied().collect();
    for at in 0..count as usize {
        let mut index = indices.get(at).copied().unwrap_or(-1);
        x.xfer_int(&mut index)?;
        let ai = ais.get_mut(&index).ok_or(XferError::InvalidData)?;
        x.xfer_coord3d(&mut ai.repair_dozer_origin)?;
        x.xfer_unsigned_int(&mut ai.supply_source_attack_check_frame)?;
        x.xfer_object_id(&mut ai.attacked_supply_center)?;
        let mut skirmish = Bool::from(ai.skirmish.is_some());
        x.xfer_bool(&mut skirmish)?;
        if (skirmish != FALSE) != ai.skirmish.is_some() {
            return Err(XferError::InvalidData);
        }
        if let Some(s) = &mut ai.skirmish {
            x.xfer_unsigned_int(&mut s.frame_to_check_enemy)?;
            let mut enemy = s.current_enemy.unwrap_or(-1);
            x.xfer_int(&mut enemy)?;
            s.current_enemy = (enemy >= 0).then_some(enemy);
        }
    }
    Ok(())
}

/// Reads the block into the loaded game; call it once every other block is loaded
/// and the objects are post processed.
pub fn load_extra(
    sim: &mut SimContext,
    scripts: &mut GameScripts,
    teams: &mut TeamFactory,
    x: &mut XferLoad<'_>,
) -> Result<(), XferError> {
    let mut version = VERSION;
    x.xfer_version(&mut version, VERSION)?;
    if version == 0 || version > VERSION {
        return Err(XferError::InvalidData);
    }
    let mut rng = sim.world.rng.clone();
    xfer_seeds(x, &mut rng.audio_seed)?;
    xfer_seeds(x, &mut rng.client_seed)?;
    xfer_seeds(x, &mut rng.logic_seed)?;
    x.xfer_unsigned_int(&mut rng.logic_base_seed)?;
    sim.world.rng = rng;

    let mut cells: Int = 0;
    x.xfer_int(&mut cells)?;
    let mut groups = AiGroups::default();
    xfer_groups(x, &mut groups)?;
    let members: Vec<_> = groups
        .list
        .iter()
        .flat_map(|g| g.members.iter().map(|&m| (m, g.id)))
        .collect();
    sim.world.ai_groups = groups;
    for (member, group) in members {
        if let Some(slot) = sim.find_object(member) {
            if let Some(object) = sim.object_mut(slot) {
                object.ai_group = Some(group);
            }
        }
    }
    if let Some(pathfinder) = sim.world.pathfinder.as_mut() {
        pathfinder.cumulative_cells_allocated = cells;
    }

    let mut count: UnsignedInt = 0;
    x.xfer_unsigned_int(&mut count)?;
    let mut ring = Vec::new();
    for _ in 0..count {
        let mut id = ObjectId::INVALID;
        x.xfer_object_id(&mut id)?;
        ring.push(id);
    }
    let (mut head, mut tail): (Int, Int) = (0, 0);
    x.xfer_int(&mut head)?;
    x.xfer_int(&mut tail)?;
    if let Some(pathfinder) = sim.world.pathfinder.as_mut() {
        if !ring.is_empty() && !pathfinder.set_queue_state(&ring, head, tail) {
            return Err(XferError::InvalidData);
        }
    }

    let mut count: UnsignedInt = 0;
    x.xfer_unsigned_int(&mut count)?;
    for _ in 0..count {
        let mut id = ObjectId::INVALID;
        x.xfer_object_id(&mut id)?;
        let mut cell: Int = 0;
        x.xfer_int(&mut cell)?;
        let cell = usize::try_from(cell).ok();
        sim.world.partition.set_object_center_cell(id, cell);
    }

    let mut count: UnsignedInt = 0;
    x.xfer_unsigned_int(&mut count)?;
    for _ in 0..count {
        let mut id = ObjectId::INVALID;
        x.xfer_object_id(&mut id)?;
        let mut flags = ModelConditionFlags::new();
        flags.xfer_named(x, &MODEL_CONDITION_NAMES)?;
        if let Some(slot) = sim.world.objects.slot_by_id(id) {
            if let Some(object) = sim.world.objects.get_mut(slot) {
                object.model_condition = flags;
            }
        }
    }

    let mut count: UnsignedInt = 0;
    x.xfer_unsigned_int(&mut count)?;
    for _ in 0..count {
        let mut id = ObjectId::INVALID;
        x.xfer_object_id(&mut id)?;
        if let Some(slot) = sim.world.objects.slot_by_id(id) {
            with_module::<InactiveBody, _>(sim, slot, |b| b.die_called = TRUE);
        }
    }

    let mut count: UnsignedInt = 0;
    x.xfer_unsigned_int(&mut count)?;
    for _ in 0..count {
        let mut id = ObjectId::INVALID;
        x.xfer_object_id(&mut id)?;
        let mut size: UnsignedInt = 0;
        x.xfer_unsigned_int(&mut size)?;
        let mut bytes = vec![0; size as usize];
        x.xfer_user(&mut bytes)?;
        if let Some(slot) = sim.world.objects.slot_by_id(id) {
            let mut inner = XferLoad::new(&bytes);
            with_ai(sim, slot, |ai| ai.xfer_hidden(&mut inner)).transpose()?;
        }
    }

    let mut count: UnsignedInt = 0;
    x.xfer_unsigned_int(&mut count)?;
    let mut slots = Vec::new();
    for _ in 0..count {
        let mut id = ObjectId::INVALID;
        x.xfer_object_id(&mut id)?;
        let mut at: UnsignedShort = 0;
        x.xfer_unsigned_short(&mut at)?;
        let found = sim
            .world
            .objects
            .slot_by_id(id)
            .and_then(|slot| sim.world.objects.get(slot))
            .and_then(|object| object.behaviors.get(usize::from(at)))
            .map(|&(ms, _)| ms);
        slots.push(found.ok_or(XferError::InvalidData)?);
    }
    // Every module of the heap must be in the saved array, or the heap stands.
    let mut have: Vec<_> = sim.world.sleepy_updates.as_slice().to_vec();
    let mut saved = slots.clone();
    have.sort_unstable();
    saved.sort_unstable();
    if have == saved {
        let world = &mut sim.world;
        world.sleepy_updates.clear(&mut world.modules);
        for ms in slots {
            world
                .sleepy_updates
                .push_raw_for_load(&mut world.modules, ms);
        }
    }

    if version >= 2 {
        let mut size: UnsignedInt = 0;
        x.xfer_unsigned_int(&mut size)?;
        let mut state = vec![0; size as usize];
        x.xfer_user(&mut state)?;
        if let Some(pathfinder) = sim.world.pathfinder.as_mut().filter(|_| size > 0) {
            if !pathfinder.load_state(&state) {
                return Err(XferError::InvalidData);
            }
        }
    }
    if version >= 3 {
        let mut size: UnsignedInt = 0;
        x.xfer_unsigned_int(&mut size)?;
        let mut ground = vec![0; size as usize];
        x.xfer_user(&mut ground)?;
        if size > 0 {
            let fits = sim
                .terrain
                .terrain_logic_mut()
                .is_some_and(|t| t.restore_height_samples(&ground));
            if !fits {
                return Err(XferError::InvalidData);
            }
        }
    }
    if version >= 4 {
        let mut size: UnsignedInt = 0;
        x.xfer_unsigned_int(&mut size)?;
        let mut lists = vec![0; size as usize];
        x.xfer_user(&mut lists)?;
        // Left as the load made it when the objects do not match.
        let _ = sim.world.partition.load_lists(&lists);
    }
    if version >= 5 {
        let mut count: UnsignedInt = 0;
        x.xfer_unsigned_int(&mut count)?;
        let mut generic = Vec::new();
        for _ in 0..count {
            let mut prototype: UnsignedInt = 0;
            x.xfer_unsigned_int(&mut prototype)?;
            let mut n: UnsignedInt = 0;
            x.xfer_unsigned_int(&mut n)?;
            let mut copies = Vec::new();
            for _ in 0..n {
                let (mut present, mut active, mut frame): (Bool, Bool, UnsignedInt) = (0, 0, 0);
                x.xfer_bool(&mut present)?;
                x.xfer_bool(&mut active)?;
                x.xfer_unsigned_int(&mut frame)?;
                copies.push((present != FALSE).then_some((active, frame)));
            }
            generic.push((prototype, copies));
        }
        scripts.restore_generic_state(generic);
    }
    if version >= 6 {
        let mut count: UnsignedInt = 0;
        x.xfer_unsigned_int(&mut count)?;
        let mut state = vec![0; count as usize];
        for v in &mut state {
            x.xfer_unsigned_int(v)?;
        }
        if !scripts.engine.restore_script_state(&state) {
            return Err(XferError::InvalidData);
        }
    }
    if version >= 7 {
        let mut count: UnsignedInt = 0;
        x.xfer_unsigned_int(&mut count)?;
        for _ in 0..count {
            let mut id = ObjectId::INVALID;
            x.xfer_object_id(&mut id)?;
            let mut angle = 0.0;
            x.xfer_real(&mut angle)?;
            if let Some(slot) = sim.world.objects.slot_by_id(id) {
                if let Some(object) = sim.world.objects.get_mut(slot) {
                    object.thing.restore_cached_angle(angle);
                }
            }
        }
    }
    if version >= 8 {
        x.xfer_unsigned_int(&mut teams.unique_team_id)?;
        x.xfer_unsigned_int(&mut teams.unique_prototype_id)?;
    }
    if version >= 9 {
        sim.world.victory_conditions.xfer_state(x)?;
    }
    if version >= 10 {
        xfer_player_state(sim, x)?;
        x.xfer_unsigned_int(&mut sim.world.object_count_changed_frame)?;
        x.xfer_unsigned_int(&mut scripts.engine.frame_object_count_changed)?;
        let mut production = Vec::new();
        xfer_production(x, &mut production)?;
        restore_production_conditions(sim, scripts, teams, production)?;
    }
    if version >= 11 {
        xfer_altitude_caches(sim, x)?;
    }
    if version >= 12 {
        let mut chains = std::mem::take(&mut scripts.engine.sequential);
        let read = scripts.engine.xfer_sequential_tails(&mut chains, x);
        scripts.engine.sequential = chains;
        read?;
    }
    if version >= 13 {
        xfer_horde_state(sim, x)?;
    }
    if version >= 14 {
        let mut count: UnsignedInt = 0;
        x.xfer_unsigned_int(&mut count)?;
        let mut ints = vec![0; count as usize];
        for v in &mut ints {
            x.xfer_int(v)?;
        }
        if !scripts.engine.restore_condition_parameter_ints(&ints) {
            return Err(XferError::InvalidData);
        }
    }
    if version >= 15 {
        xfer_dumb_projectiles(sim, x)?;
        x.xfer_unsigned_int(&mut sim.world.trigger_areas_changed_frame)?;
    }
    if version >= 16 {
        xfer_steering(sim, x)?;
    }
    if version >= 17 {
        xfer_energy(sim, x)?;
    }
    if version >= 18 {
        xfer_weapon_store(sim, x)?;
    }
    // A loaded locomotive couples its cars again on its first update, which makes each
    // car the producer of the next; the saved game's cars keep the locomotive.
    let slots: Vec<ObjectSlot> = sim.world.objects.world_iter().collect();
    for slot in slots {
        let object = sim.world.objects.get_mut(slot);
        if let Some(state) = object.and_then(|o| o.railroad.as_deref_mut()) {
            state.keeps_producers = TRUE;
        }
    }
    Ok(())
}
