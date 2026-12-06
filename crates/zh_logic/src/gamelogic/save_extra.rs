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
use crate::sim::{ObjectRecord, SimApi, SimContext, SimView};

/// The token of the block.
pub const EXTRA_BLOCK: &str = "CHUNK_ZhExtra";

/// The version of the block. It went back to 1 when the port's own save chunks were reset
/// (owner decision 13 in `docs/OPEN_DECISIONS.md`); no saves are released, so a file of
/// another version is refused. Bump it, and keep a branch for the old layout, only once
/// saves are released.
const VERSION: XferVersion = 1;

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

/// What the block keeps of the team factory, taken before the script engine borrows it.
#[derive(Default)]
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

/// Writes or reads the block, as the mode of `x` says. Saving, `team_extra` is what
/// [`TeamExtra::of`] took of `teams`. Loading, it is `TeamExtra::default()`, and the
/// call comes once every other block is loaded and the objects are post processed.
pub fn xfer_extra(
    sim: &mut SimContext,
    scripts: &mut GameScripts,
    teams: &mut TeamFactory,
    team_extra: TeamExtra,
    x: &mut dyn Xfer,
) -> Result<(), XferError> {
    let loading = x.mode() == XferMode::Load;
    let mut version = VERSION;
    x.xfer_version(&mut version, VERSION)?;
    if version != VERSION {
        return Err(XferError::InvalidData);
    }

    // The random streams.
    let rng = &mut sim.world.rng;
    xfer_seeds(x, &mut rng.audio_seed)?;
    xfer_seeds(x, &mut rng.client_seed)?;
    xfer_seeds(x, &mut rng.logic_seed)?;
    x.xfer_unsigned_int(&mut rng.logic_base_seed)?;

    // The pathfinder's count of cells made, which `getCRC` takes.
    let mut cells = (sim.world.pathfinder.as_ref()).map_or(0, |p| p.cumulative_cells_allocated);
    x.xfer_int(&mut cells)?;

    // The AI groups, and the group of each member.
    if loading {
        sim.world.ai_groups = AiGroups::default();
    }
    xfer_groups(x, &mut sim.world.ai_groups)?;
    if loading {
        let members: Vec<_> = (sim.world.ai_groups.list.iter())
            .flat_map(|g| g.members.iter().map(|&m| (m, g.id)))
            .collect();
        for (member, group) in members {
            if let Some(object) = sim.find_object(member).and_then(|s| sim.object_mut(s)) {
                object.ai_group = Some(group);
            }
        }
    }
    if let Some(pathfinder) = sim.world.pathfinder.as_mut() {
        pathfinder.cumulative_cells_allocated = cells;
    }

    // The path request ring.
    let (mut ring, mut head, mut tail) = (sim.world.pathfinder.as_ref())
        .map_or((Vec::new(), 0, 0), |p| p.queue_state());
    xfer_list(x, &mut ring, |x, id| x.xfer_object_id(id))?;
    x.xfer_int(&mut head)?;
    x.xfer_int(&mut tail)?;
    let pathfinder = sim.world.pathfinder.as_mut();
    if let Some(pathfinder) = pathfinder.filter(|_| loading && !ring.is_empty()) {
        if !pathfinder.set_queue_state(&ring, head, tail) {
            return Err(XferError::InvalidData);
        }
    }

    // The cell each object was last filed in.
    xfer_objects(
        sim,
        x,
        |sim, _, id| Ok(Some(sim.world.partition.object_center_cell(id).map_or(-1, |c| c as Int))),
        |x, cell| x.xfer_int(cell),
        |sim, id, cell| {
            sim.world.partition.set_object_center_cell(id, usize::try_from(cell).ok());
            Ok(())
        },
    )?;

    // The drawable's model condition, which the objects here keep for themselves.
    xfer_objects(
        sim,
        x,
        |sim, slot, _| {
            let object = sim.world.objects.get(slot).ok_or(XferError::InvalidData)?;
            Ok(Some(object.model_condition.clone()))
        },
        |x, flags: &mut ModelConditionFlags| flags.xfer_named(x, &MODEL_CONDITION_NAMES),
        |sim, id, flags| {
            if let Some(object) = object_mut(sim, id) {
                object.model_condition = flags;
            }
            Ok(())
        },
    )?;

    // Debris that has died already (`InactiveBody::m_dieCalled` has no `xfer`).
    xfer_objects(
        sim,
        x,
        |sim, slot, _| {
            let died = with_module::<InactiveBody, _>(sim, slot, |b| b.die_called != FALSE);
            Ok((died == Some(true)).then_some(()))
        },
        |_, ()| Ok(()),
        |sim, id, ()| {
            with_module_of::<InactiveBody, _>(sim, id, |b| b.die_called = TRUE);
            Ok(())
        },
    )?;

    // The hidden members of each AI module (`AiUpdate::xfer_hidden`): the size, then the
    // bytes.
    xfer_objects(
        sim,
        x,
        |sim, slot, _| {
            let mut bytes = XferSave::new();
            let found = with_module::<AiUpdate, _>(sim, slot, |ai| ai.xfer_hidden(&mut bytes));
            found.transpose().map(|found| found.map(|()| bytes.into_bytes()))
        },
        xfer_blob,
        |sim, id, bytes| {
            let mut inner = XferLoad::new(&bytes);
            let found = with_module_of::<AiUpdate, _>(sim, id, |ai| ai.xfer_hidden(&mut inner));
            found.transpose().map(|_| ())
        },
    )?;

    // The update heap's array: per module its object and its place in the object's list.
    let mut order = if loading { Vec::new() } else { update_order(sim) };
    xfer_list(x, &mut order, |x, (id, at)| {
        x.xfer_object_id(id)?;
        x.xfer_unsigned_short(at)
    })?;
    if loading {
        restore_update_order(sim, &order)?;
    }

    // The pathfinder's cells, zones and layers.
    let mut state = match &sim.world.pathfinder {
        Some(pathfinder) if !loading => pathfinder.save_state(),
        _ => Vec::new(),
    };
    xfer_blob(x, &mut state)?;
    let pathfinder = sim.world.pathfinder.as_mut();
    if let Some(pathfinder) = pathfinder.filter(|_| loading && !state.is_empty()) {
        if !pathfinder.load_state(&state) {
            return Err(XferError::InvalidData);
        }
    }

    // The ground, which buildings have lowered.
    let mut ground = match sim.terrain.terrain_logic() {
        Some(terrain) if !loading => terrain.height_samples().to_vec(),
        _ => Vec::new(),
    };
    xfer_blob(x, &mut ground)?;
    if loading && !ground.is_empty() {
        let terrain = sim.terrain.terrain_logic_mut();
        if !terrain.is_some_and(|t| t.restore_height_samples(&ground)) {
            return Err(XferError::InvalidData);
        }
    }

    // The partition's cell lists and filing state; left as the load made them when the
    // objects do not match.
    let mut lists = if loading { Vec::new() } else { sim.world.partition.save_lists() };
    xfer_blob(x, &mut lists)?;
    if loading {
        let _ = sim.world.partition.load_lists(&lists);
    }

    // The copies of the generic team scripts: per prototype, per copy whether it is
    // there, whether it is active and its frame.
    let mut generic = if loading { Vec::new() } else { scripts.generic_state() };
    xfer_list(x, &mut generic, |x, (prototype, copies)| {
        x.xfer_unsigned_int(prototype)?;
        xfer_list(x, copies, |x, copy| {
            let mut present = Bool::from(copy.is_some());
            let (mut active, mut frame) = copy.unwrap_or((0, 0));
            x.xfer_bool(&mut present)?;
            x.xfer_bool(&mut active)?;
            x.xfer_unsigned_int(&mut frame)?;
            *copy = (present != FALSE).then_some((active, frame));
            Ok(())
        })
    })?;
    if loading {
        scripts.restore_generic_state(generic);
    }

    // What each script keeps that `Script::xfer` leaves out.
    let mut state = if loading { Vec::new() } else { scripts.engine.script_state() };
    xfer_list(x, &mut state, |x, v| x.xfer_unsigned_int(v))?;
    if loading && !scripts.engine.restore_script_state(&state) {
        return Err(XferError::InvalidData);
    }

    // Each object's angle, which its matrix gives only to the last bit.
    xfer_objects(
        sim,
        x,
        |sim, slot, _| {
            let object = sim.world.objects.get(slot);
            Ok(Some(object.map_or(0.0, |o| o.thing.get_orientation())))
        },
        |x, angle| x.xfer_real(angle),
        |sim, id, angle| {
            if let Some(object) = object_mut(sim, id) {
                object.thing.restore_cached_angle(angle);
            }
            Ok(())
        },
    )?;

    // The next team and team prototype ids. `TeamFactory::loadPostProcess` sets them one
    // past the highest in use, which is lower than they were when the newest were gone.
    let TeamExtra { counters: (mut team, mut prototype), mut production } = team_extra;
    x.xfer_unsigned_int(&mut team)?;
    x.xfer_unsigned_int(&mut prototype)?;
    if loading {
        (teams.unique_team_id, teams.unique_prototype_id) = (team, prototype);
    }

    // Which players the victory conditions have found defeated.
    sim.world.victory_conditions.xfer_state(x)?;

    // What `Player::xfer`, `AIPlayer::xfer` and `AISkirmishPlayer::xfer` leave out, then
    // the frame an object was last made or destroyed, as the logic and the script engine
    // (`m_frameObjectCountChanged`) hold it. The load makes every object anew, which
    // would make each counting condition count again.
    xfer_player_state(sim, x)?;
    x.xfer_unsigned_int(&mut sim.world.object_count_changed_frame)?;
    x.xfer_unsigned_int(&mut scripts.engine.frame_object_count_changed)?;

    // Each prototype's copy of its production condition (`TeamExtra::production`): per
    // copy the prototype id, the frame, and each condition's data and frame.
    xfer_list(x, &mut production, |x, (id, frame, conditions)| {
        x.xfer_unsigned_int(id)?;
        x.xfer_unsigned_int(frame)?;
        xfer_list(x, conditions, |x, (data, at)| {
            x.xfer_int(data)?;
            x.xfer_unsigned_int(at)
        })
    })?;
    if loading {
        restore_production_conditions(sim, scripts, teams, production)?;
    }

    // Each object's cached heights above the terrain and above the terrain or water and
    // which are valid (`Thing::m_cacheFlags`); a valid one outlives a change of the
    // ground.
    xfer_objects(
        sim,
        x,
        |sim, slot, _| {
            let object = sim.world.objects.get(slot);
            Ok(Some(object.map_or((0, 0.0, 0.0), |o| o.thing.altitude_cache())))
        },
        |x, (flags, terrain, water)| {
            x.xfer_int(flags)?;
            x.xfer_real(terrain)?;
            x.xfer_real(water)
        },
        |sim, id, cache| {
            if let Some(object) = object_mut(sim, id) {
                object.thing.restore_altitude_cache(cache);
            }
            Ok(())
        },
    )?;

    // The sequential scripts queued behind each chain's head, which
    // `ScriptEngine::xfer` leaves out (a team's looping script queues itself again
    // there, and a load without it ends the loop).
    let mut chains = std::mem::take(&mut scripts.engine.sequential);
    let done = scripts.engine.xfer_sequential_tails(&mut chains, x);
    scripts.engine.sequential = chains;
    done?;

    // `HordeUpdate::m_lastHordeRefreshFrame` and `m_trueHordeMember`, which its `xfer`
    // leaves out: a loaded unit counted its horde again on its next update, and a true
    // member's neighbours lost the rub-off.
    xfer_objects(
        sim,
        x,
        |sim, slot, _| {
            Ok(with_module::<HordeUpdate, _>(sim, slot, |h| {
                (h.last_horde_refresh_frame, h.true_horde_member)
            }))
        },
        |x, (frame, member)| {
            x.xfer_unsigned_int(frame)?;
            x.xfer_bool(member)
        },
        |sim, id, (frame, member)| {
            with_module_of::<HordeUpdate, _>(sim, id, |h| {
                (h.last_horde_refresh_frame, h.true_horde_member) = (frame, member);
            });
            Ok(())
        },
    )?;

    // The integer of each script condition's parameter, where conditions keep the next
    // frame worth asking (a loaded AI fired its superweapon late).
    let mut ints = if loading { Vec::new() } else { scripts.engine.condition_parameter_ints() };
    xfer_list(x, &mut ints, |x, v| x.xfer_int(v))?;
    if loading && !scripts.engine.restore_condition_parameter_ints(&ints) {
        return Err(XferError::InvalidData);
    }

    // `DumbProjectileBehavior::m_extraBonusFlags` and `m_hasDetonated`, which its `xfer`
    // leaves out: a shell in flight when the game was saved hit with its launcher's
    // bonuses lost (a horde's or a veteran's shell did plain damage).
    xfer_objects(
        sim,
        x,
        |sim, slot, _| {
            Ok(with_module::<DumbProjectileBehavior, _>(sim, slot, |p| {
                (p.extra_bonus_flags, p.has_detonated)
            }))
        },
        |x, (flags, detonated)| {
            x.xfer_unsigned_int(flags)?;
            x.xfer_bool(detonated)
        },
        |sim, id, (flags, detonated)| {
            with_module_of::<DumbProjectileBehavior, _>(sim, id, |p| {
                (p.extra_bonus_flags, p.has_detonated) = (flags, detonated);
            });
            Ok(())
        },
    )?;
    // `GameLogic::m_frameObjectsChangedTriggerAreas`, which `GameLogic::xfer` leaves out
    // (a guard in an area scans for enemies only while objects have changed areas
    // lately, so a loaded guard scanned where the saved one did not).
    x.xfer_unsigned_int(&mut sim.world.trigger_areas_changed_frame)?;

    // `AnimationSteeringUpdate::m_currentTurnAnim` (-1 for none) and
    // `m_nextTransitionFrame`, which its `xfer` leaves out: a vehicle loaded in a turn
    // started the turn's animation again and held two turn states in its model
    // condition.
    xfer_objects(
        sim,
        x,
        |sim, slot, _| {
            Ok(with_module::<AnimationSteeringUpdate, _>(sim, slot, |s| {
                (s.current_turn_anim.as_i32(), s.next_transition_frame)
            }))
        },
        |x, (turn, frame)| {
            x.xfer_int(turn)?;
            x.xfer_unsigned_int(frame)
        },
        |sim, id, (turn, frame)| {
            with_module_of::<AnimationSteeringUpdate, _>(sim, id, |s| {
                s.current_turn_anim = ModelConditionFlagType::from_i32(turn);
                s.next_transition_frame = frame;
            });
            Ok(())
        },
    )?;

    // Each player's power, which `Energy::xfer` leaves out.
    xfer_energy(sim, x)?;

    // What `WeaponStore` holds, which has no `xfer`.
    xfer_weapon_store(sim, x)?;

    if loading {
        // A loaded locomotive couples its cars again on its first update, which makes
        // each car the producer of the next; the saved game's cars keep the locomotive.
        let slots: Vec<ObjectSlot> = sim.world.objects.world_iter().collect();
        for slot in slots {
            let object = sim.world.objects.get_mut(slot);
            if let Some(state) = object.and_then(|o| o.railroad.as_deref_mut()) {
                state.keeps_producers = TRUE;
            }
        }
    }
    Ok(())
}

/// A count, then each item as `each` transfers it; a load fills `items` with that many.
fn xfer_list<T: Default>(
    x: &mut dyn Xfer,
    items: &mut Vec<T>,
    mut each: impl FnMut(&mut dyn Xfer, &mut T) -> Result<(), XferError>,
) -> Result<(), XferError> {
    let mut count = items.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut count)?;
    if x.mode() == XferMode::Load {
        items.clear();
        items.resize_with(count as usize, T::default);
    }
    for item in items.iter_mut() {
        each(x, item)?;
    }
    Ok(())
}

/// The size, then the bytes.
fn xfer_blob(x: &mut dyn Xfer, bytes: &mut Vec<u8>) -> Result<(), XferError> {
    let mut size = bytes.len() as UnsignedInt;
    x.xfer_unsigned_int(&mut size)?;
    if x.mode() == XferMode::Load {
        *bytes = vec![0; size as usize];
    }
    x.xfer_user(bytes)
}

/// A list of objects: the count, then per object its id and what `each` transfers.
/// Saving, it holds each object of the world for which `read` gives something; loading,
/// `apply` gets each entry once all are read.
fn xfer_objects<T: Default>(
    sim: &mut SimContext,
    x: &mut dyn Xfer,
    mut read: impl FnMut(&mut SimContext, ObjectSlot, ObjectId) -> Result<Option<T>, XferError>,
    mut each: impl FnMut(&mut dyn Xfer, &mut T) -> Result<(), XferError>,
    mut apply: impl FnMut(&mut SimContext, ObjectId, T) -> Result<(), XferError>,
) -> Result<(), XferError> {
    let loading = x.mode() == XferMode::Load;
    let mut entries = Vec::new();
    if !loading {
        let slots: Vec<_> = sim.world.objects.world_iter().collect();
        for slot in slots {
            let id = sim.world.objects.id_of(slot).ok_or(XferError::InvalidData)?;
            if let Some(value) = read(sim, slot, id)? {
                entries.push((id, value));
            }
        }
    }
    xfer_list(x, &mut entries, |x, (id, value)| {
        x.xfer_object_id(id)?;
        each(x, value)
    })?;
    if loading {
        for (id, value) in entries {
            apply(sim, id, value)?;
        }
    }
    Ok(())
}

/// The object `id` names, if it is there.
fn object_mut(sim: &mut SimContext, id: ObjectId) -> Option<&mut ObjectRecord> {
    let slot = sim.world.objects.slot_by_id(id)?;
    sim.world.objects.get_mut(slot)
}

/// [`with_module`] on the object `id` names, if it is there.
fn with_module_of<T: 'static, R>(
    sim: &mut SimContext,
    id: ObjectId,
    act: impl FnOnce(&mut T) -> R,
) -> Option<R> {
    let slot = sim.world.objects.slot_by_id(id)?;
    with_module(sim, slot, act)
}

/// Puts back the update heap's array that [`update_order`] gave. The heap stands when
/// the saved array does not hold every module in it.
fn restore_update_order(
    sim: &mut SimContext,
    order: &[(ObjectId, UnsignedShort)],
) -> Result<(), XferError> {
    let objects = &sim.world.objects;
    let slots = (order.iter())
        .map(|&(id, at)| {
            let object = objects.slot_by_id(id).and_then(|slot| objects.get(slot));
            let module = object.and_then(|o| o.behaviors.get(usize::from(at)));
            module.map(|&(ms, _)| ms).ok_or(XferError::InvalidData)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut have = sim.world.sleepy_updates.as_slice().to_vec();
    let mut saved = slots.clone();
    have.sort_unstable();
    saved.sort_unstable();
    if have == saved {
        let world = &mut sim.world;
        world.sleepy_updates.clear(&mut world.modules);
        for ms in slots {
            world.sleepy_updates.push_raw_for_load(&mut world.modules, ms);
        }
    }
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
