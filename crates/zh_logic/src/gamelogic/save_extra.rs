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
//! One function, [`xfer_extra`], writes and reads the block as the mode of its `Xfer`
//! says, so each field has one line for both. The block is at version 1 (see `VERSION`).
//!
//! Test: `crates/zh_logic/tests/save_round_trip.rs`.

use std::collections::BTreeMap;

use zh_common::math::{Coord2D, Coord3D};
use zh_common::types::{Bool, FALSE, TRUE};
use zh_common::types::{Int, ObjectId, Real, Relationship, TeamId, UnsignedInt, UnsignedShort, XferVersion};
use zh_common::xfer::{Xfer, XferError, XferLoad, XferMode, XferSave};

use crate::ai::ai_group::{AiGroup, AiGroups};
use crate::arena::{ModuleSlot, ObjectSlot};
use crate::scheduler::ScheduleStore;
use crate::modules::behavior::dumb_projectile_behavior::DumbProjectileBehavior;
use crate::modules::behavior::parking_place_behavior::ParkingPlaceBehavior;
use crate::modules::behavior::spawn_behavior::SpawnBehavior;
use crate::gamelogic::global_data::WeaponBonus;
use crate::object::weapon::HistoricWeaponDamageInfo;
use crate::object::weapon_effects::{DelayedDamage, WeaponHistory};
use crate::modules::body::inactive_body::InactiveBody;
use crate::modules::update::ai_update::AiUpdate;
use crate::modules::update::animation_steering_update::AnimationSteeringUpdate;
use crate::modules::update::emp_update::EMPUpdate;
use crate::modules::update::horde_update::HordeUpdate;
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags, MODEL_CONDITION_NAMES};
use crate::player::team::{RelationMap, TeamFactory};
use crate::scripts::script_engine::script_template_registry;
use crate::scripts::script_world::GameScripts;
use crate::sim::SimContext;
use crate::sim::prelude::*;

/// The token of the block.
pub const EXTRA_BLOCK: &str = "CHUNK_ZhExtra";

/// The version of the block. It went back to 1 when the port's own save chunks were reset
/// (owner decision 13 in `docs/OPEN_DECISIONS.md`); no saves are released, so a file of
/// another version is refused. Bump it, and keep a branch for the old layout, only once
/// saves are released.
const VERSION: XferVersion = 1;

/// The modules of the object in `slot`, its body module last.
fn modules_of(sim: &SimContext, slot: ObjectSlot) -> Vec<ModuleSlot> {
    let Some(object) = sim.world.objects.get(slot) else {
        return Vec::new();
    };
    let behaviors = object.behaviors.iter().map(|&(ms, _)| ms);
    behaviors.chain(object.body_slot).collect()
}

/// The module of class `T` of the object in `slot`, if it has one, as the arena holds
/// it. The save reads modules this way: it must leave the game as it is, and a dispatch
/// would also run the module's deferred operations and sync its sidecar.
fn module_in<T: 'static>(sim: &mut SimContext, slot: ObjectSlot) -> Option<&mut T> {
    let modules = modules_of(sim, slot);
    let arena = &mut sim.world.modules;
    let found = modules.into_iter().find(|&ms| {
        let module = arena.payload_mut(ms).and_then(|m| (**m).as_any_mut());
        module.is_some_and(|m| m.is::<T>())
    })?;
    (**arena.payload_mut(found)?).as_any_mut()?.downcast_mut::<T>()
}

/// Runs `act` on the module of class `T` of the object in `slot`, if it has one, through
/// a dispatch, as the load sets modules.
fn with_module<T: 'static, R>(
    sim: &mut SimContext,
    slot: ObjectSlot,
    act: impl FnOnce(&mut T) -> R,
) -> Option<R> {
    let mut act = Some(act);
    modules_of(sim, slot).into_iter().find_map(|ms| {
        sim.dispatch_hook(Some("withModule"), ms, |module, _, _| {
            let found = module.as_any_mut()?.downcast_mut::<T>()?;
            act.take().map(|act| act(found))
        })
        .ok()
        .flatten()
    })
}

/// The update modules in heap order, as object id and index in its module list.
fn update_order(sim: &SimContext) -> Vec<(ObjectId, UnsignedShort, UnsignedInt)> {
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
        .filter_map(|&ms| {
            let (id, at) = owners.get(&ms).copied()?;
            Some((id, at, sim.world.modules.schedule(ms).priority()))
        })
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

/// What the block keeps of each object. Per object its id, then: the partition cell it was
/// last filed in; the drawable's model condition, which the objects here keep for
/// themselves; its angle, which its matrix gives only to the last bit; its cached heights
/// above the terrain and above the terrain or water and which are valid
/// (`Thing::m_cacheFlags`; a valid one outlives a change of the ground); and whether it is
/// debris that has died already. Then, each after a flag that says whether the object has
/// that module, what these modules' `xfer` leaves out:
/// - `AiUpdate`: the hidden members (`AiUpdate::xfer_hidden`), as the size and the bytes.
/// - `HordeUpdate`: `m_lastHordeRefreshFrame` and `m_trueHordeMember` (a loaded unit
///   counted its horde again on its next update, and a true member's neighbours lost the
///   rub-off).
/// - `DumbProjectileBehavior`: `m_extraBonusFlags` and `m_hasDetonated` (a shell in
///   flight when the game was saved hit with its launcher's bonuses lost).
/// - `AnimationSteeringUpdate`: `m_currentTurnAnim` (-1 for none) and
///   `m_nextTransitionFrame` (a vehicle loaded in a turn started the turn's animation
///   again and held two turn states in its model condition).
/// - `EMPUpdate`: `m_dieFrame`, `m_tintEnvPlayFrame`, `m_targetScale` and
///   `m_currentScale`, which its `xfer` leaves out and its constructor sets from the frame
///   it is made on (a loaded pulse outlived the saved one and its unit kept a member).
/// - `SpawnBehavior`: the place of `m_templateNameIterator` in the template list, which
///   its `xfer` leaves out and a load puts at the start (a loaded Angry Mob spawned
///   another member than the saved one).
/// - `ParkingPlaceBehavior`: each space's `m_postponedRunwayReservationForTakeoff`, which
///   its `xfer` leaves out (a loaded jet got its runway a frame late).
/// - A dock's `m_numberApproachPositionBones`, which no `xfer` holds and
///   `DockUpdate::loadPostProcess` counts again from the model's bones; a supply center
///   in g1_132 whose bones had changed since it counted them gave dockers other places.
///
/// Last, `PhysicsBehavior::m_lastCollidee`, which its `xfer` leaves out and a crashing
/// aircraft asks for the tree it hit.
#[derive(Default)]
struct ObjectExtra {
    cell: Int,
    model_condition: ModelConditionFlags,
    angle: Real,
    altitude: (Int, Real, Real),
    /// `InactiveBody::m_dieCalled`, which has no `xfer`.
    died: Bool,
    ai: Option<Vec<u8>>,
    horde: Option<(UnsignedInt, Bool)>,
    shell: Option<(UnsignedInt, Bool)>,
    steering: Option<(Int, UnsignedInt)>,
    emp: Option<(UnsignedInt, UnsignedInt, Real, Real)>,
    spawn: Option<UnsignedInt>,
    parking: Option<Vec<Bool>>,
    dock: Option<Int>,
    collidee: ObjectId,
}

impl ObjectExtra {
    fn read(sim: &mut SimContext, slot: ObjectSlot, id: ObjectId) -> Result<Self, XferError> {
        let object = sim.world.objects.get(slot).ok_or(XferError::InvalidData)?;
        let cell = sim.world.partition.object_center_cell(id);
        let mut extra = Self {
            cell: cell.map_or(-1, |c| c as Int),
            model_condition: object.model_condition.clone(),
            angle: object.thing.get_orientation(),
            altitude: object.thing.altitude_cache(),
            ..Self::default()
        };
        let died = module_in::<InactiveBody>(sim, slot).is_some_and(|b| b.die_called != FALSE);
        extra.died = Bool::from(died);
        if let Some(ai) = module_in::<AiUpdate>(sim, slot) {
            let mut bytes = XferSave::new();
            ai.xfer_hidden(&mut bytes)?;
            extra.ai = Some(bytes.into_bytes());
        }
        let horde = module_in::<HordeUpdate>(sim, slot);
        extra.horde = horde.map(|h| (h.last_horde_refresh_frame, h.true_horde_member));
        let shell = module_in::<DumbProjectileBehavior>(sim, slot);
        extra.shell = shell.map(|p| (p.extra_bonus_flags, p.has_detonated));
        let steering = module_in::<AnimationSteeringUpdate>(sim, slot);
        extra.steering = steering.map(|s| (s.current_turn_anim.as_i32(), s.next_transition_frame));
        let emp = module_in::<EMPUpdate>(sim, slot);
        extra.emp = emp.map(|e| (e.die_frame, e.tint_env_play_frame, e.target_scale, e.current_scale));
        let spawn = module_in::<SpawnBehavior>(sim, slot);
        extra.spawn = spawn.map(|b| b.template_name_index as UnsignedInt);
        let object = sim.world.objects.get(slot).ok_or(XferError::InvalidData)?;
        extra.collidee = object.physics.as_ref().map_or(ObjectId::INVALID, |p| p.last_collidee);
        extra.dock = modules_of(sim, slot).into_iter().find_map(|ms| {
            let dock = sim.world.modules.payload(ms)?.as_dock()?;
            Some(dock.dock_state().number_approach_position_bones)
        });
        let parking = module_in::<ParkingPlaceBehavior>(sim, slot);
        extra.parking = parking.map(|p| {
            p.spaces.iter().map(|s| s.postponed_runway_reservation_for_takeoff).collect()
        });
        Ok(extra)
    }

    fn xfer(&mut self, x: &mut dyn Xfer) -> Result<(), XferError> {
        x.xfer_int(&mut self.cell)?;
        self.model_condition.xfer_named(x, &MODEL_CONDITION_NAMES)?;
        x.xfer_real(&mut self.angle)?;
        let (flags, terrain, water) = &mut self.altitude;
        x.xfer_int(flags)?;
        x.xfer_real(terrain)?;
        x.xfer_real(water)?;
        x.xfer_bool(&mut self.died)?;
        xfer_option(x, &mut self.ai, xfer_blob)?;
        xfer_option(x, &mut self.horde, |x, (frame, member)| {
            x.xfer_unsigned_int(frame)?;
            x.xfer_bool(member)
        })?;
        xfer_option(x, &mut self.shell, |x, (flags, detonated)| {
            x.xfer_unsigned_int(flags)?;
            x.xfer_bool(detonated)
        })?;
        xfer_option(x, &mut self.steering, |x, (turn, frame)| {
            x.xfer_int(turn)?;
            x.xfer_unsigned_int(frame)
        })?;
        xfer_option(x, &mut self.emp, |x, (die, tint, target, current)| {
            x.xfer_unsigned_int(die)?;
            x.xfer_unsigned_int(tint)?;
            x.xfer_real(target)?;
            x.xfer_real(current)
        })?;
        xfer_option(x, &mut self.spawn, |x, index| x.xfer_unsigned_int(index))?;
        xfer_option(x, &mut self.parking, |x, spaces| {
            xfer_list(x, spaces, |x, postponed| x.xfer_bool(postponed))
        })?;
        xfer_option(x, &mut self.dock, |x, bones| x.xfer_int(bones))?;
        x.xfer_object_id(&mut self.collidee)
    }

    fn apply(self, sim: &mut SimContext, id: ObjectId) -> Result<(), XferError> {
        let cell = usize::try_from(self.cell).ok();
        sim.world.partition.set_object_center_cell(id, cell);
        let Some(slot) = sim.world.objects.slot_by_id(id) else {
            return Ok(());
        };
        if let Some(object) = sim.world.objects.get_mut(slot) {
            if let Some(physics) = object.physics.as_deref_mut() {
                physics.last_collidee = self.collidee;
            }
            object.model_condition = self.model_condition;
            object.thing.restore_cached_angle(self.angle);
            object.thing.restore_altitude_cache(self.altitude);
        }
        if self.died != FALSE {
            with_module::<InactiveBody, _>(sim, slot, |b| b.die_called = TRUE);
        }
        if let Some(bytes) = self.ai {
            let mut inner = XferLoad::new(&bytes);
            with_module::<AiUpdate, _>(sim, slot, |ai| ai.xfer_hidden(&mut inner)).transpose()?;
        }
        if let Some(state) = self.horde {
            with_module::<HordeUpdate, _>(sim, slot, |h| {
                (h.last_horde_refresh_frame, h.true_horde_member) = state;
            });
        }
        if let Some(state) = self.shell {
            with_module::<DumbProjectileBehavior, _>(sim, slot, |p| {
                (p.extra_bonus_flags, p.has_detonated) = state;
            });
        }
        if let Some((turn, frame)) = self.steering {
            with_module::<AnimationSteeringUpdate, _>(sim, slot, |s| {
                s.current_turn_anim = ModelConditionFlagType::from_i32(turn);
                s.next_transition_frame = frame;
            });
        }
        if let Some(state) = self.emp {
            with_module::<EMPUpdate, _>(sim, slot, |e| {
                (e.die_frame, e.tint_env_play_frame, e.target_scale, e.current_scale) = state;
            });
        }
        if let Some(index) = self.spawn {
            with_module::<SpawnBehavior, _>(sim, slot, |b| b.template_name_index = index as usize);
        }
        if let Some(bones) = self.dock {
            let set = modules_of(sim, slot).into_iter().find_map(|ms| {
                sim.dispatch_hook(Some("withModule"), ms, |module, _, _| {
                    let dock = module.as_dock_mut()?;
                    dock.dock_state_mut().number_approach_position_bones = bones;
                    Some(())
                })
                .ok()
                .flatten()
            });
            if set.is_none() {
                return Err(XferError::InvalidData);
            }
        }
        if let Some(postponed) = self.parking {
            let restored = with_module::<ParkingPlaceBehavior, _>(sim, slot, |p| {
                if p.spaces.len() != postponed.len() {
                    return false;
                }
                for (space, flag) in p.spaces.iter_mut().zip(postponed) {
                    space.postponed_runway_reservation_for_takeoff = flag;
                }
                true
            });
            if restored == Some(false) {
                return Err(XferError::InvalidData);
            }
        }
        Ok(())
    }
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

    // What the block keeps of each object (`ObjectExtra`).
    let mut objects = Vec::new();
    if !loading {
        let slots: Vec<_> = sim.world.objects.world_iter().collect();
        for slot in slots {
            let id = sim.world.objects.id_of(slot).ok_or(XferError::InvalidData)?;
            objects.push((id, ObjectExtra::read(sim, slot, id)?));
        }
    }
    xfer_list(x, &mut objects, |x, (id, object)| {
        x.xfer_object_id(id)?;
        object.xfer(x)
    })?;
    if loading {
        for (id, object) in objects {
            object.apply(sim, id)?;
        }
    }

    // The update heap's array: per module its object, its place in the object's list and
    // its wake frame and phase. Some modules' `xfer` leave out the `UpdateModule` part that
    // holds the wake frame (`GenerateMinefieldBehavior`, `EMPUpdate`), so a load woke
    // modules asleep for good, and the heap then sorted its ties another way.
    let mut order = if loading { Vec::new() } else { update_order(sim) };
    xfer_list(x, &mut order, |x, (id, at, wake)| {
        x.xfer_object_id(id)?;
        x.xfer_unsigned_short(at)?;
        x.xfer_unsigned_int(wake)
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

    // The sequential scripts queued behind each chain's head, which
    // `ScriptEngine::xfer` leaves out (a team's looping script queues itself again
    // there, and a load without it ends the loop).
    let mut chains = std::mem::take(&mut scripts.engine.sequential);
    let done = scripts.engine.xfer_sequential_tails(&mut chains, x);
    scripts.engine.sequential = chains;
    done?;

    // The integer of each script condition's parameter, where conditions keep the next
    // frame worth asking (a loaded AI fired its superweapon late).
    let mut ints = if loading { Vec::new() } else { scripts.engine.condition_parameter_ints() };
    xfer_list(x, &mut ints, |x, v| x.xfer_int(v))?;
    if loading && !scripts.engine.restore_condition_parameter_ints(&ints) {
        return Err(XferError::InvalidData);
    }

    // The script engine's calling and condition team and object, which `ScriptEngine::xfer`
    // leaves out. A sequential script leaves its team and object as the condition ones
    // (`ScriptEngine.cpp:7984-7985`) until the next one runs, and an action that names
    // `<This Team>` without a calling team takes them: a built team's production actions
    // garrisoned the units of an older team in the saved game and nothing in the loaded one.
    let engine = &mut scripts.engine;
    xfer_option(x, &mut engine.calling_team, |x, t| x.xfer_unsigned_int(t))?;
    xfer_option(x, &mut engine.calling_object, |x, o| x.xfer_object_id(o))?;
    xfer_option(x, &mut engine.condition_team, |x, t| x.xfer_unsigned_int(t))?;
    xfer_option(x, &mut engine.condition_object, |x, o| x.xfer_object_id(o))?;

    // `GameLogic::m_frameObjectsChangedTriggerAreas`, which `GameLogic::xfer` leaves out
    // (a guard in an area scans for enemies only while objects have changed areas
    // lately, so a loaded guard scanned where the saved one did not).
    x.xfer_unsigned_int(&mut sim.world.trigger_areas_changed_frame)?;

    // Each player's power, which `Energy::xfer` leaves out.
    xfer_energy(sim, x)?;

    // What `WeaponStore` holds, which has no `xfer`.
    xfer_weapon_store(sim, x)?;

    // Each team's and player's relation maps as they iterate, with their bucket counts.
    // The maps are hash maps that `TeamRelationMap::xfer` and `PlayerRelationMap::xfer`
    // write in iteration order, and a load inserts into maps that already hold the
    // map's starting relations, so a loaded team wrote its relations in another order.
    xfer_relations(sim, teams, x)?;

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

/// The relation maps of every listed team, then of every player: per team its id, and per
/// map its bucket count and entries. A load puts them back as they were.
fn xfer_relations(
    sim: &mut SimContext,
    teams: &mut TeamFactory,
    x: &mut dyn Xfer,
) -> Result<(), XferError> {
    let loading = x.mode() == XferMode::Load;
    let mut ids: Vec<Int> = if loading {
        Vec::new()
    } else {
        teams.listed_team_ids().iter().map(|t| t.0).collect()
    };
    xfer_list(x, &mut ids, |x, id| x.xfer_int(id))?;
    for id in ids {
        let team = teams.team_mut(TeamId(id)).ok_or(XferError::InvalidData)?;
        xfer_relation_map(x, &mut team.team_relations)?;
        xfer_relation_map(x, &mut team.player_relations)?;
    }
    let mut count = sim.world.players.player_count();
    x.xfer_int(&mut count)?;
    for i in 0..count {
        let player = sim.world.players.player_mut(i).ok_or(XferError::InvalidData)?;
        xfer_relation_map(x, &mut player.player_relations)?;
        xfer_relation_map(x, &mut player.team_relations)?;
    }
    Ok(())
}

fn xfer_relation_map(x: &mut dyn Xfer, map: &mut RelationMap) -> Result<(), XferError> {
    let mut buckets = map.buckets() as UnsignedInt;
    x.xfer_unsigned_int(&mut buckets)?;
    let mut entries = map.entries().to_vec();
    xfer_list(x, &mut entries, |x, (key, r)| {
        x.xfer_unsigned_int(key)?;
        let mut raw = *r as Int;
        x.xfer_int(&mut raw)?;
        *r = Relationship::from_i32(raw);
        Ok(())
    })?;
    if x.mode() == XferMode::Load {
        map.restore(entries, buckets as usize);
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

/// A flag that says whether `value` is there, then what `each` transfers of it.
fn xfer_option<T: Default>(
    x: &mut dyn Xfer,
    value: &mut Option<T>,
    each: impl FnOnce(&mut dyn Xfer, &mut T) -> Result<(), XferError>,
) -> Result<(), XferError> {
    let mut present = Bool::from(value.is_some());
    x.xfer_bool(&mut present)?;
    if present == FALSE {
        *value = None;
        return Ok(());
    }
    each(x, value.get_or_insert_with(T::default))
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

/// Puts back the update heap's array and wake frames that [`update_order`] gave. The heap
/// stands when the saved array does not hold every module in it.
fn restore_update_order(
    sim: &mut SimContext,
    order: &[(ObjectId, UnsignedShort, UnsignedInt)],
) -> Result<(), XferError> {
    let objects = &sim.world.objects;
    let slots = (order.iter())
        .map(|&(id, at, wake)| {
            let object = objects.slot_by_id(id).and_then(|slot| objects.get(slot));
            let module = object.and_then(|o| o.behaviors.get(usize::from(at)));
            module.map(|&(ms, _)| (ms, wake)).ok_or(XferError::InvalidData)
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut have = sim.world.sleepy_updates.as_slice().to_vec();
    let mut saved: Vec<_> = slots.iter().map(|&(ms, _)| ms).collect();
    have.sort_unstable();
    saved.sort_unstable();
    if have == saved {
        let world = &mut sim.world;
        world.sleepy_updates.clear(&mut world.modules);
        for (ms, wake) in slots {
            world.modules.schedule_mut(ms).set_raw_priority(wake);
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
