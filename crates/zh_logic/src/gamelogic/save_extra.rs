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

use zh_common::math::Coord3D;
use zh_common::types::{Bool, FALSE, TRUE};
use zh_common::types::{Int, ObjectId, UnsignedInt, UnsignedShort, XferVersion};
use zh_common::xfer::{Xfer, XferError, XferLoad, XferMode, XferSave};

use crate::ai::ai_group::{AiGroup, AiGroups};
use crate::arena::{ModuleSlot, ObjectSlot};
use crate::modules::body::inactive_body::InactiveBody;
use crate::modules::update::ai_update::AiUpdate;
use crate::rules::model_state::{ModelConditionFlags, MODEL_CONDITION_NAMES};
use crate::player::team::TeamFactory;
use crate::scripts::script_world::GameScripts;
use crate::sim::{SimApi, SimContext, SimView};

/// The token of the block.
pub const EXTRA_BLOCK: &str = "CHUNK_ZhExtra";

const VERSION: XferVersion = 9;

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
        sim.dispatch_module(ms, |module, _, _| {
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
pub fn save_extra(
    sim: &mut SimContext,
    scripts: &GameScripts,
    team_counters: (UnsignedInt, UnsignedInt),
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
    let (mut team, mut prototype) = team_counters;
    x.xfer_unsigned_int(&mut team)?;
    x.xfer_unsigned_int(&mut prototype)?;

    // Which players the victory conditions have found defeated.
    sim.world.victory_conditions.xfer_state(x)?;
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
    Ok(())
}
