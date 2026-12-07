//! Object spawn, destroy, capture, status and transform methods of `SimContext`.
//!
//! Declares and implements `LifecycleView` / `LifecycleApi`, this topic's part of `SimView` / `SimApi`.

use super::{
    weapon_set_model_condition, ObjectRecord, SimApi, SimContext, CONSTRUCTION_COMPLETE,
    TRANSFORM_THRESHOLD,
};
use crate::arena::{
    DeferredSelfOp, FacetMask, ModuleContext, ModuleSlot, ObjectSlot, ThingTemplateId,
};
use crate::combat::damage::DamageInfo;
use crate::modules::update::ai_update::AiCall;
use crate::modules::update::battle_plan_update::{self};
use crate::modules::{CommandSourceType, ModuleType};
use crate::object::object_script_status_bits::OBJECT_STATUS_SCRIPT_UNSELLABLE;
use crate::pathfinder::pathfind_constants::PathfindLayerEnum;
use crate::player::seams::AiKind;
use crate::rules::combat_types::WeaponSetType;
use crate::rules::disabled_types::{DisabledType, DISABLED_COUNT};
use crate::rules::kind_of::{KindOfMaskType, KindOfType};
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::rules::object_status_types::{ObjectStatusMaskType, ObjectStatusType};
use crate::scheduler::{should_process_disabled_update, ScheduleStore};
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::math::geometry::GeometryInfo;
use zh_common::math::{Coord3D, Matrix3D};
use zh_common::types::{
    Bool, Int, ObjectId, Real, Relationship, TeamId, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use crate::sim::prelude::*;

impl SimContext {
    /// The bit change of `Object::setStatus`. A change of `UnderConstruction`
    /// clears the mines under the object and re-files it (it changes what the
    /// object can see).
    pub(super) fn change_status(
        &mut self,
        owner: ObjectSlot,
        status: ObjectStatusType,
        value: Int,
    ) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let was_set = obj.status.test(status.as_i32()) != FALSE;
        obj.status.set(status.as_i32(), value);
        let id = obj.id;
        let changed = was_set != (value != 0);
        if changed
            && matches!(
                status,
                ObjectStatusType::Stealthed
                    | ObjectStatusType::Detected
                    | ObjectStatusType::Disguised
            )
        {
            let reveal_all = obj
                .thing
                .template_override()
                .get_final(&self.rules.thing_factory)
                .map_or(0.0, |t| t.get_shroud_reveal_to_all_range());
            if reveal_all > 0.0 {
                self.handle_partition_cell_maintenance(owner);
            }
        }
        if status == ObjectStatusType::UnderConstruction && changed {
            self.clear_mines_under(owner);
            self.world.partition.make_dirty(id);
        }
    }

    /// The `aiIdle` at the top of `Object::onCapture`. Retail always idles on a change of owner;
    /// later builds let a unit carry on when the new owner is an ally.
    pub(super) fn idle_on_capture(
        &mut self,
        owner: ObjectSlot,
        old_team: TeamId,
        new_team: TeamId,
    ) {
        let old_player = self.player_index_for_team(old_team);
        let new_player = self.player_index_for_team(new_team);
        if old_player == new_player {
            return;
        }
        #[cfg(not(feature = "retail-crc"))]
        if self.world.player_relation(old_player, new_player) == Some(Relationship::Allies) {
            return;
        }
        self.ai_idle(owner, CommandSourceType::FromAi);
        #[cfg(not(feature = "retail-crc"))]
        self.call_ai(owner, &AiCall::CancelAllDozerTasks);
    }

    pub(super) fn clear_unsellable(&mut self, owner: ObjectSlot) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.script_status &= !OBJECT_STATUS_SCRIPT_UNSELLABLE;
        }
    }

    /// The end of `Object::onCapture`: a skirmish computer player does not know what to
    /// do with a faction building it takes, except sell it.
    pub(super) fn sell_captured_building(
        &mut self,
        owner: ObjectSlot,
        old_player: Int,
        new_player: Int,
    ) {
        let skirmish = self
            .world
            .players
            .player(new_player)
            .is_some_and(|p| p.ai == Some(AiKind::Skirmish));
        if old_player == new_player
            || !skirmish
            || !crate::ai::ai_player::FACTION_STRUCTURE_KINDS
                .iter()
                .any(|&kind| self.object_is_kind_of(owner, kind) != FALSE)
        {
            return;
        }
        if let Some(id) = self.world.objects.id_of(owner) {
            crate::player::build_assistant::sell_object(self, id);
        }
    }

    pub fn destroy_object_now(&mut self, slot: ObjectSlot) {
        self.destroy_object_now_leaving(slot, None);
    }

    /// `GameLogic::destroyObject`. `leave`, if given, takes the object out of its container
    /// in place of the sim's own `removeFromContain`.
    pub fn destroy_object_now_leaving(
        &mut self,
        slot: ObjectSlot,
        leave: Option<&mut dyn FnMut(&mut dyn SimApi)>,
    ) {
        let Some(obj) = self.world.objects.get(slot) else {
            return;
        };
        if obj.is_destroyed() {
            return;
        }
        let obj_id = obj.id;
        let destroy_slots: Vec<ModuleSlot> = obj
            .behaviors
            .iter()
            .filter(|(_, mask)| mask.contains(FacetMask::DESTROY))
            .map(|&(ms, _)| ms)
            .collect();
        let ai_slot = obj.ai_slot;

        for ms in destroy_slots {
            let _ = self.dispatch_hook(Some("onDestroy"), ms, |m, sim, ctx| {
                if let Some(d) = m.as_destroy_mut() {
                    d.on_destroy(sim, ctx);
                }
            });
        }

        if let Some(obj_mut) = self.world.objects.get_mut(slot) {
            obj_mut.status.set(ObjectStatusType::Destroyed.as_i32(), 1);
        }

        if let Some(ai_ms) = ai_slot {
            let _ = self.dispatch_hook(Some("setLocomotorGoalNone"), ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_goal_none(sim, ctx);
                    ai.destroy_path();
                }
            });
        }

        self.world.enqueue_destroy(slot);
        // `Object::onDestroy`: say goodbye to whoever contains us, notify modules (`on_delete`), then unlook/unshroud.
        if let Some(container) = self.world.objects.get(slot).and_then(|o| o.contained_by) {
            match leave {
                Some(leave) => leave(self),
                None => self.contain_remove(container, slot, FALSE),
            }
        }
        let beh_slots: Vec<ModuleSlot> = self.world.objects.get(slot).map_or_else(Vec::new, |o| {
            o.behaviors.iter().map(|&(ms, _)| ms).collect()
        });
        for &ms in &beh_slots {
            if !self.world.modules.is_alive(ms) {
                continue;
            }
            let resident = self.world.objects.get(slot).and_then(|o| o.ai_slot) == Some(ms);
            if resident && self.call_ai(slot, &AiCall::Delete) {
                continue;
            }
            if self.world.modules.is_executing(ms) {
                self.world
                    .modules
                    .push_deferred_op(ms, DeferredSelfOp::Delete);
            } else {
                let child_ids = self
                    .world
                    .modules
                    .payload(ms)
                    .map_or_else(Vec::new, |m| m.delete_child_objects());
                for id in child_ids {
                    if let Some(child_slot) = self.world.objects.slot_by_id(id) {
                        self.destroy_object_now(child_slot);
                    }
                }
                if self.world.modules.is_alive(ms) {
                    let _ = self.dispatch_hook(Some("onDelete"), ms, |m, sim, ctx| {
                        m.on_delete(sim, ctx);
                    });
                }
            }
        }
        self.handle_partition_cell_maintenance(slot);
        self.client.on_object_destroyed(obj_id);
    }

    /// Destroys all queued objects (`GameLogic::processDestroyList`), running two-pass heap removal
    /// and arena despawn (`on_delete` already ran inside `destroy_object_now` / `Object::onDestroy`).
    pub fn process_destroy_list(&mut self) {
        let mut i = 0;
        while i < self.world.objects_to_destroy.len() {
            let (slot, gen_id) = self.world.objects_to_destroy[i];
            i += 1;

            if !self.world.objects.is_slot_current(slot, gen_id) {
                continue;
            }
            let beh_slots: Vec<ModuleSlot> =
                self.world.objects.get(slot).map_or_else(Vec::new, |o| {
                    o.behaviors.iter().map(|&(ms, _)| ms).collect()
                });

            let modules = &mut self.world.modules;
            self.world
                .sleepy_updates
                .erase_for_owner(modules, |m, ms| m.meta(ms).owner_slot == slot);

            // `Object::~Object` takes the object off the pathfind map first.
            self.remove_object_from_pathfind_map(slot);
            self.note_object_count_for_trigger_areas(slot);

            // `Object::~Object` leaves its team before it deletes the modules.
            if let Some(team) = self.world.objects.get(slot).map(|o| o.team_id) {
                self.world.team_member_remove(team, slot);
                self.adjust_team_power(slot, team, FALSE);
            }

            for &ms in &beh_slots {
                if self.world.modules.is_alive(ms) {
                    let _ = self.dispatch_hook(Some("onDestruct"), ms, |m, sim, ctx| {
                        m.on_destruct(sim, ctx);
                    });
                }
            }

            for ms in beh_slots {
                let _ = self.world.modules.free(ms);
            }
            // `Object::~Object`.
            if let Some(id) = self.world.objects.id_of(slot) {
                self.world.partition.unregister(id);
                crate::ai::ai_group::leave_group(self, id);
            }
            let _ = self.world.objects.despawn(slot);
        }
        self.world.objects_to_destroy.clear();
    }

    /// Executes all due sleepy updates for `self.world.frame` (`GameLogic.cpp:4062-4113`).
    pub fn step_sleepy_updates(&mut self) {
        let now = self.world.frame;
        while let Some(u) = self.world.sleepy_updates.peek_due(&self.world.modules, now) {
            let owner_slot = self.world.modules.meta(u).owner_slot;
            let disabled_bits = self
                .world
                .objects
                .get(owner_slot)
                .map_or(0, |o| o.disabled_mask.to_unsigned_int() as u64);
            let resident = self.world.modules.payload(u).and_then(|m| m.resident());
            let proc_bits = match &resident {
                Some(entries) => entries.disabled_types_to_process.to_unsigned_int() as u64,
                None => self
                    .world
                    .modules
                    .payload(u)
                    .and_then(|m| m.as_update())
                    .map_or(0, |upd| {
                        upd.disabled_types_to_process().to_unsigned_int() as u64
                    }),
            };

            let mut sleep_len = UpdateSleepTime::NONE;
            if should_process_disabled_update(disabled_bits, proc_bits) {
                self.world.sleepy_updates.set_cur_update_module(Some(u));
                if let Some(entries) = resident {
                    let ctx = self.world.modules.meta(u).context(u);
                    sleep_len = (entries.update)(self, ctx);
                } else if let Ok(ret) = self.dispatch_hook(Some("update"), u, |m, sim, ctx| {
                    m.as_update_mut()
                        .map_or(UpdateSleepTime::FOREVER, |upd| upd.update(sim, ctx))
                }) {
                    sleep_len = ret;
                }
            }

            if self.world.modules.is_alive(u)
                && self.world.modules.schedule(u).index_in_logic() >= 0
            {
                self.world.sleepy_updates.finish_due_update(
                    &mut self.world.modules,
                    u,
                    now,
                    sleep_len,
                );
            } else {
                self.world.sleepy_updates.set_cur_update_module(None);
            }
        }
    }

    /// Spawns an object from `tmpl` with explicit `initial_status` flags matching
    /// `ThingFactory::newObject(tmpl, team, statusBits)`.

    pub fn spawn_object_with_status(
        &mut self,
        tmpl: ThingTemplateId,
        team: TeamId,
        pos: Coord3D,
        angle: Real,
        initial_status: ObjectStatusMaskType,
    ) -> ObjectSlot {
        let tmpl = self.pick_build_variation(tmpl);
        // `Object::setTeam`: a dead player or an observer gets nothing new.
        let team = if team != TeamId::INVALID && self.player_is_active(team) == FALSE {
            self.player_default_team(self.world.neutral_team_id)
        } else {
            team
        };
        let id = self.world.allocate_object_id();
        let tmpl_data = self
            .rules
            .thing_factory
            .find_by_template_id_final(tmpl.0 as u16)
            .map(|t| {
                let vision_range = t.friend_calc_vision_range();
                let mut shroud_clearing_range = t.friend_calc_shroud_clearing_range();
                if shroud_clearing_range == -1.0 {
                    shroud_clearing_range = vision_range;
                }
                (
                    t.get_template_geometry_info().clone(),
                    t.is_trainable(),
                    t.get_behavior_module_info().nuggets().to_vec(),
                    vision_range,
                    shroud_clearing_range,
                    t.get_occlusion_delay(),
                )
            });
        let (geom, trainable, nuggets, vision_range, shroud_clearing_range, occlusion) =
            match tmpl_data {
                Some(data) => data,
                None => (GeometryInfo::default(), FALSE, Vec::new(), 0.0, 0.0, 0),
            };

        let mut record = ObjectRecord::new(id, tmpl, team, geom);
        record.status = initial_status;
        record.experience_tracker.set_trainable(trainable);
        record.vision_range = vision_range;
        record.shroud_clearing_range = shroud_clearing_range;
        record.shroud_range = 0.0;
        record.safe_occlusion_frame = self.world.frame.wrapping_add(occlusion);
        let mut dummy_reactor = crate::object::thing::NoopTransformReactor;
        let has_template = self
            .rules
            .thing_factory
            .find_by_template_id_final(tmpl.0 as u16)
            .is_some();
        if has_template {
            // `setPosition` then `setOrientation`, so that the angle is stored as
            // given (normalized) rather than read back from the matrix.
            let factory = &self.rules.thing_factory;
            let terrain = self.terrain.as_ref();
            record
                .thing
                .set_position(factory, &pos, terrain, &mut dummy_reactor);
            record
                .thing
                .set_orientation(factory, angle, terrain, &mut dummy_reactor);
        } else {
            // A thing without a template has no kind-of bits to consult.
            let mut mtx = zh_common::math::Matrix3D::identity();
            self.terrain.align_on_terrain(angle, &pos, FALSE, &mut mtx);
            record.thing.set_transform_matrix(&mtx, &mut dummy_reactor);
        }
        if !has_template {
            let slot = self.world.objects.spawn(id, record, true);
            self.world.team_member_prepend(team, slot);
            self.world.partition.register(id);
            self.client.on_object_created(id, tmpl);
            return slot;
        }

        // Attach helpers + INI behavior modules while unlinked so constructor initial
        // sleep frames are preserved when pushing UPDATE facets into SleepyUpdateHeap.
        let slot = self.world.objects.spawn(id, record, false);
        self.world.team_member_prepend(team, slot);
        self.adjust_team_power(slot, team, TRUE);
        crate::modules::helper::attach_object_helpers(self, slot);

        let mut unported_ai = false;
        for nug in &nuggets {
            let Some(desc) = self
                .rules
                .module_registry
                .find_descriptor(&nug.name, ModuleType::Behavior)
                .cloned()
            else {
                continue;
            };
            let Some(create_fn) = desc.create_module else {
                if desc.is_ai_module {
                    self.ai_construct(slot);
                    unported_ai = true;
                }
                continue;
            };
            let Some(mod_data) = self.rules.module_data_store.get(nug.data_id) else {
                continue;
            };
            let ctx = ModuleContext {
                mod_slot: ModuleSlot::INVALID,
                owner_slot: slot,
                owner_id: id,
                tag_key: nug.tag_key,
                template_data_id: nug.data_id,
            };
            let module = create_fn(mod_data, ctx);
            let mod_slot = self.world.attach_module(
                slot,
                nug.tag_key,
                nug.data_id,
                desc.facet_mask,
                desc.update_phase,
                module,
            );
            let _ = self.dispatch_hook(Some("onConstruct"), mod_slot, |m, sim, ctx| {
                m.on_construct(sim, ctx);
            });
        }

        // The end of `Object::Object`'s module loop.
        self.adopt_team_orders(slot);

        let behaviors: Vec<(ModuleSlot, FacetMask)> = self
            .world
            .objects
            .get(slot)
            .map_or_else(Vec::new, |o| o.behaviors.clone());
        // Run `on_object_created` while unlinked (matching C++ `Object::Object`) so
        // constructor-equivalent `set_wake_frame` calls set `next_call_frame` prior to
        // `register_update_module`.
        for &(ms, _) in &behaviors {
            if self.world.modules.is_alive(ms) {
                let entry = self
                    .world
                    .modules
                    .payload(ms)
                    .and_then(|m| m.ai_call_entry());
                if let Some(entry) = entry {
                    let ctx = self.world.modules.meta(ms).context(ms);
                    entry(self, ctx, &AiCall::ObjectCreated);
                    continue;
                }
                let _ = self.dispatch_hook(Some("onObjectCreated"), ms, |m, sim, ctx| {
                    m.on_object_created(sim, ctx);
                });
            }
        }
        if unported_ai {
            self.ai_init_state_machine(slot);
        }
        self.world.objects.link_into_world(slot);
        // `sendObjectCreated` binds the drawable after the modules' `onObjectCreated`:
        // `friend_bindToDrawable` gives it the weapon set flags held by then.
        if let Some(obj) = self.world.objects.get_mut(slot) {
            for i in 0..WeaponSetType::Count as Int {
                let Some(flag) = WeaponSetType::from_i32(i) else {
                    continue;
                };
                if let Some(condition) = weapon_set_model_condition(flag) {
                    if obj.weapon_set_flags.test(i) != FALSE {
                        obj.set_model_condition_state(condition);
                    } else {
                        obj.clear_model_condition_state(condition);
                    }
                }
            }
        }
        for &(ms, mask) in &behaviors {
            if mask.contains(FacetMask::UPDATE) {
                self.world.sleepy_updates.register_update_module(
                    &mut self.world.modules,
                    ms,
                    self.world.frame,
                );
            }
        }
        for &(ms, mask) in &behaviors {
            if mask.contains(FacetMask::CREATE) && self.world.modules.is_alive(ms) {
                let _ = self.dispatch_hook(Some("onCreate"), ms, |m, sim, ctx| {
                    if let Some(c) = m.as_create_mut() {
                        c.on_create(sim, ctx);
                    }
                });
            }
        }

        // `ThingFactory::newObject` registers with the partition after the create
        // modules and before `initObject`.
        self.world.partition.register(id);

        // `initObject`: a new object takes its player's upgrades, then its active
        // battle plan bonuses.
        self.update_upgrade_modules(slot);
        if self
            .world
            .objects
            .get(slot)
            .is_some_and(|o| o.is_receiving_difficulty_bonus == FALSE)
            && self.world.objects_should_receive_difficulty_bonus != FALSE
        {
            self.set_receiving_difficulty_bonus(slot, TRUE);
        }
        battle_plan_update::battle_plan_team_member(self, team, slot, TRUE);

        self.note_object_count_for_trigger_areas(slot);

        // C++ builds the weapon set last (`updateWeaponSet` closes `initObject`), so module
        // constructors neither see its weapons nor share a reload with them.
        self.update_weapon_set(slot);

        // The original creates the object at the origin and positions it afterwards, so
        // `OFF_MAP` is only evaluated for a position that differs from the origin.
        let placed = self.world.objects.get(slot).is_some_and(|o| {
            let p = o.thing.get_position();
            [p.x, p.y, p.z]
                .iter()
                .any(|&v| zh_common::math::gm_fabsf(v) > TRANSFORM_THRESHOLD)
        });
        if placed {
            self.update_off_map(slot);
        }

        self.client.on_object_created(id, tmpl);
        self.radar_add(slot);
        slot
    }

    /// `Object::onDisabledEdge`: every behaviour, then the power adjustment.
    pub(super) fn on_disabled_edge(&mut self, owner: ObjectSlot, becoming_disabled: Bool) {
        let behaviors: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors.iter().map(|&(ms, _)| ms).collect()
        });
        let ai = self.world.objects.get(owner).and_then(|o| o.ai_slot);
        for ms in behaviors {
            if self.world.modules.is_alive(ms) {
                if Some(ms) == ai && self.call_ai(owner, &AiCall::DisabledEdge(becoming_disabled)) {
                    continue;
                }
                let _ = self.dispatch_hook(Some("onDisabledEdge"), ms, |m, sim, ctx| {
                    m.on_disabled_edge(sim, ctx, becoming_disabled);
                });
            }
        }
        self.adjust_power_on_disabled_edge(owner, becoming_disabled);
    }

    /// The end of `Object::onDie` (C++ `Object.cpp` ~4817): a building a rebuild hole
    /// was reconstructing has died, so the hole (its producer) starts over, and every
    /// unit attacking the building attacks the hole instead.
    pub(super) fn reconstruction_lost(&mut self, owner: ObjectSlot) {
        let Some((id, producer_id, reconstructing)) = self.world.objects.get(owner).map(|o| {
            let bit = o.status.test(ObjectStatusType::Reconstructing.as_i32()) != FALSE;
            (o.id, o.producer_id, bit)
        }) else {
            return;
        };
        if !reconstructing {
            return;
        }
        let Some(hole) = self.find_object(producer_id) else {
            return;
        };
        let Some(hole_id) = self.world.objects.id_of(hole) else {
            return;
        };
        if let Some(tmpl) = self.object_template_id(owner) {
            self.start_rebuild_hole(hole, tmpl, id);
        }
        for slot in self.world_object_slots() {
            if self.object_has_ai(slot) != FALSE {
                self.ai_transfer_attack(slot, id, hole_id);
            }
        }
    }
}

/// The `SimView` queries about object spawn, destruction, capture, status and transform.
pub trait LifecycleView {
    /// Whether `iterateObjectsInRange(owner, radius, FROM_BOUNDINGSPHERE_2D)` yields `target`.
    fn is_in_range_bounding_2d(&self, owner: ObjectSlot, target: ObjectSlot, radius: Real) -> Bool;
    fn is_neutral_controlled(&self, owner: ObjectSlot) -> Bool;
    fn object_is_kind_of(&self, owner: ObjectSlot, kindof: KindOfType) -> Bool;
    fn object_is_kind_of_multi(
        &self,
        owner: ObjectSlot,
        must_be_set: &KindOfMaskType,
        must_be_clear: &KindOfMaskType,
    ) -> Bool;
    fn object_is_trainable(&self, owner: ObjectSlot) -> Bool;
    /// Value reads of one object field, which an engine adapter can answer
    /// (`object()` returns a Rust record). `None` when there is no such object.
    fn object_transform(&self, owner: ObjectSlot) -> Option<Matrix3D>;
    fn object_orientation(&self, owner: ObjectSlot) -> Option<Real>;
    fn object_layer(&self, owner: ObjectSlot) -> Option<PathfindLayerEnum>;
    /// `ParkingPlaceBehaviorInterface::hasReservedSpace` on any module of `airfield`.
    fn object_has_reserved_space(&self, airfield: ObjectSlot, id: ObjectId) -> Bool;
    /// `Object::getConstructionPercent`.
    fn object_construction_percent(&self, owner: ObjectSlot) -> Real;
}

/// The `SimApi` calls about object spawn, destruction, capture, status and transform.
pub trait LifecycleApi {
    fn spawn_object(
        &mut self,
        tmpl: ThingTemplateId,
        team: TeamId,
        pos: Coord3D,
        angle: Real,
    ) -> ObjectSlot;
    fn destroy_object(&mut self, slot: ObjectSlot);
    /// `GameLogic::destroyObject` for an object whose container is the module running
    /// now, which cannot be reached through the sim: `leave` takes the object out of that
    /// container where `Object::onDestroy` would, after it is marked destroyed and
    /// before its modules are deleted.
    fn destroy_object_leaving(
        &mut self,
        slot: ObjectSlot,
        leave: &mut dyn FnMut(&mut dyn SimApi),
    );
    fn notify_object_killed(&mut self, victim: ObjectSlot, killer: ObjectId, dmg: &DamageInfo);
    fn set_disabled(&mut self, owner: ObjectSlot, disabled_type: DisabledType);
    fn set_disabled_until(
        &mut self,
        owner: ObjectSlot,
        disabled_type: DisabledType,
        till_frame: UnsignedInt,
    );
    fn clear_disabled(&mut self, owner: ObjectSlot, disabled_type: DisabledType) -> Bool;
    /// `ScriptEngine::notifyOfObjectCreationOrDestruction` for a change the sim
    /// does not see as one: the unit-count conditions re-evaluate after it.
    fn notify_object_count_changed(&mut self);
    fn set_model_condition_state(&mut self, owner: ObjectSlot, flag: ModelConditionFlagType);
    fn clear_model_condition_state(&mut self, owner: ObjectSlot, flag: ModelConditionFlagType);
    fn clear_and_set_model_condition_flags(
        &mut self,
        owner: ObjectSlot,
        clear: &ModelConditionFlags,
        set: &ModelConditionFlags,
    );
    fn clear_special_model_condition_states(&mut self, owner: ObjectSlot);
    fn set_status(&mut self, owner: ObjectSlot, status: ObjectStatusType);
    fn clear_status(&mut self, owner: ObjectSlot, status: ObjectStatusType);
    fn defect_object(
        &mut self,
        owner: ObjectSlot,
        new_team: TeamId,
        detection_frames: UnsignedInt,
        with_fx: Bool,
    );
    fn set_command_set(&mut self, owner: ObjectSlot, command_set: &str);
    fn create_crate_at(
        &mut self,
        crate_tmpl_name: &str,
        killer: Option<ObjectSlot>,
        victim: ObjectSlot,
    );
    fn replace_object(&mut self, owner: ObjectSlot, new_tmpl_name: &str) -> Option<ObjectSlot>;
    fn convert_to_car_bomb(&mut self, target: ObjectSlot, crate_owner: ObjectSlot);
    fn hijack_vehicle(&mut self, target: ObjectSlot, hijacker: ObjectSlot);
    fn notify_rebuild_hole_exposed(
        &mut self,
        dead_obj: ObjectSlot,
        hole_obj: ObjectSlot,
        hole_max_health: Real,
    );
    fn update_sub_objects(&mut self, owner: ObjectSlot, shown: &[String], hidden: &[String]);
    fn capture_object(&mut self, owner: ObjectSlot, new_team: TeamId);
    fn set_geometry_info(&mut self, owner: ObjectSlot, geom: &GeometryInfo);
    fn set_object_position(&mut self, owner: ObjectSlot, pos: &Coord3D);
    fn set_object_orientation(&mut self, owner: ObjectSlot, angle: Real);
    /// `Object::setTransformMatrix`.
    fn set_object_transform_matrix(&mut self, owner: ObjectSlot, mtx: &Matrix3D);
    fn set_object_layer(&mut self, owner: ObjectSlot, layer: PathfindLayerEnum);
    fn start_rebuild_hole(
        &mut self,
        hole: ObjectSlot,
        rebuild_tmpl: ThingTemplateId,
        spawner_id: ObjectId,
    );
    /// `DozerAIInterface::construct` with `isRebuild` set.
    fn rebuild_hole_construct(
        &mut self,
        worker: ObjectSlot,
        what: ThingTemplateId,
        pos: &Coord3D,
        angle: Real,
        team: TeamId,
    ) -> Option<ObjectSlot>;
    fn set_object_construction_percent(&mut self, owner: ObjectSlot, percent: Real);
    /// `Object::getTemplate`.
    fn object_template_id(&self, owner: ObjectSlot) -> Option<ThingTemplateId>;
    /// `BoneFXUpdate::stopAllBoneFX`; the call is also recorded.
    fn stop_all_bone_fx(&mut self, owner: ObjectSlot);
}

impl LifecycleView for SimContext {
    fn is_in_range_bounding_2d(
        &self,
        owner: ObjectSlot,
        target: ObjectSlot,
        radius: Real,
    ) -> Bool {
        Bool::from(
            self.search_partition_from_object(
                owner,
                radius,
                DistanceCalculationType::FromBoundingSphere2d,
            )
            .contains(&target),
        )
    }
    fn is_neutral_controlled(&self, owner: ObjectSlot) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return TRUE;
        };
        if let Some(&neutral) = self.world.team_is_neutral.get(&obj.team_id) {
            return neutral;
        }
        Bool::from(obj.team_id.0 <= 0)
    }
    fn object_is_kind_of(&self, owner: ObjectSlot, kindof: KindOfType) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        obj.thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .map_or(FALSE, |t| t.is_kind_of(kindof))
    }
    fn object_is_kind_of_multi(
        &self,
        owner: ObjectSlot,
        must_be_set: &KindOfMaskType,
        must_be_clear: &KindOfMaskType,
    ) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        obj.thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .map_or(FALSE, |t| t.is_kind_of_multi(must_be_set, must_be_clear))
    }
    fn object_is_trainable(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .map_or(FALSE, |o| o.experience_tracker.is_trainable())
    }
    fn object_transform(&self, owner: ObjectSlot) -> Option<Matrix3D> {
        self.world.objects.get(owner).map(|o| *o.thing.get_transform_matrix())
    }
    fn object_orientation(&self, owner: ObjectSlot) -> Option<Real> {
        self.world.objects.get(owner).map(|o| o.thing.get_orientation())
    }
    fn object_layer(&self, owner: ObjectSlot) -> Option<PathfindLayerEnum> {
        self.world.objects.get(owner).map(|o| o.layer)
    }
    fn object_has_reserved_space(&self, airfield: ObjectSlot, id: ObjectId) -> Bool {
        let found = self.world.objects.get(airfield).is_some_and(|o| {
            o.behaviors.iter().any(|&(ms, _)| {
                self.world
                    .modules
                    .payload(ms)
                    .and_then(|p| p.as_parking_place())
                    .is_some_and(|p| p.has_reserved_space(id) != FALSE)
            })
        });
        Bool::from(found)
    }
    fn object_construction_percent(&self, owner: ObjectSlot) -> Real {
        self.world
            .objects
            .get(owner)
            .map_or(CONSTRUCTION_COMPLETE, |o| o.construction_percent)
    }
}

impl LifecycleApi for SimContext {
    fn spawn_object(
        &mut self,
        tmpl: ThingTemplateId,
        team: TeamId,
        pos: Coord3D,
        angle: Real,
    ) -> ObjectSlot {
        self.spawn_object_with_status(tmpl, team, pos, angle, ObjectStatusMaskType::new())
    }
    fn destroy_object(&mut self, slot: ObjectSlot) {
        self.destroy_object_now(slot);
    }
    fn destroy_object_leaving(
        &mut self,
        slot: ObjectSlot,
        leave: &mut dyn FnMut(&mut dyn SimApi),
    ) {
        self.destroy_object_now_leaving(slot, Some(leave));
    }
    fn notify_object_killed(
        &mut self,
        victim: ObjectSlot,
        killer: ObjectId,
        _dmg: &DamageInfo,
    ) {
        if killer == ObjectId::INVALID {
            return;
        }
        if let Some(victim_id) = self.world.objects.id_of(victim) {
            self.world.kills_scored.push((killer, victim_id));
        }
        if let Some(killer_slot) = self.world.objects.slot_by_id(killer) {
            self.score_the_kill(killer_slot, victim);
        }
    }
    fn set_disabled(&mut self, owner: ObjectSlot, disabled_type: DisabledType) {
        // `FOREVER` (`GameCommon.h`).
        self.set_disabled_until(owner, disabled_type, 0x3fff_ffff);
    }
    fn set_disabled_until(
        &mut self,
        owner: ObjectSlot,
        disabled_type: DisabledType,
        till_frame: UnsignedInt,
    ) {
        let now = self.world.frame;
        let idx = disabled_type.as_i32();
        if !(0..DISABLED_COUNT as Int).contains(&idx) {
            return;
        }
        let Some(obj) = self.world.objects.get(owner) else {
            return;
        };
        let was_disabled = obj.is_disabled() != FALSE;
        let slot_idx = idx as usize;
        let changed = obj.disabled_till_frame[slot_idx] != till_frame;
        // Each newly set type pauses once more; `HELD` never pauses special powers.
        if changed
            && disabled_type != DisabledType::Held
            && obj.is_disabled_by_type(disabled_type) == FALSE
        {
            self.pause_all_special_powers(owner, TRUE);
        }
        if changed {
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.disabled_till_frame[slot_idx] = till_frame;
                obj.disabled_mask.set(idx, i32::from(till_frame > now));
            }
            // `contain->friend_getRider()` is disabled for the same time.
            let mut rider = None;
            self.with_contain(owner, &mut |m, sim, _| {
                if let Some(contain) = m.as_contain() {
                    rider = contain.get_rider_slot(sim);
                }
            });
            if let Some(rider) = rider {
                self.set_disabled_until(rider, disabled_type, till_frame);
            }
            self.with_weapon_slaves(owner, |spawn, sim| {
                spawn.order_slaves_disabled_until(sim, disabled_type, till_frame);
            });
        }
        if disabled_type == DisabledType::Unmanned
            && self.object_is_kind_of(owner, KindOfType::Drone) == FALSE
        {
            self.unmanned_vehicle_fate(owner);
        }
        // The edge runs whenever the object was not disabled on entry, even if this call
        // leaves it enabled (`till_frame` not in the future).
        if !was_disabled {
            self.on_disabled_edge(owner, TRUE);
        }
    }
    fn clear_disabled(
        &mut self,
        owner: ObjectSlot,
        disabled_type: DisabledType,
    ) -> Bool {
        let idx = disabled_type.as_i32();
        if !(0..DISABLED_COUNT as Int).contains(&idx) {
            return FALSE;
        }
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        if obj.is_disabled_by_type(disabled_type) == FALSE {
            return FALSE;
        }
        if disabled_type != DisabledType::Held {
            self.pause_all_special_powers(owner, FALSE);
        }
        // `contain->friend_getRider()` was given the type in `setDisabledUntil`; a type set
        // `FOREVER` is taken off it here (`Object.cpp:2368`).
        if self
            .world
            .objects
            .get(owner)
            .is_some_and(|o| o.disabled_till_frame[idx as usize] == 0x3fff_ffff)
        {
            let mut rider = None;
            self.with_contain(owner, &mut |m, sim, _| {
                if let Some(contain) = m.as_contain() {
                    rider = contain.get_rider_slot(sim);
                }
            });
            if let Some(rider) = rider {
                self.clear_disabled(rider, disabled_type);
            }
        }
        self.with_weapon_slaves(owner, |spawn, sim| {
            spawn.order_slaves_to_clear_disabled(sim, disabled_type);
        });
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return FALSE;
        };
        obj.disabled_till_frame[idx as usize] = 0;
        obj.disabled_mask.set(idx, 0);
        // "In case we just edged": an expired type is cleared here, which can run the edge
        // below a second time.
        crate::gamelogic::frame::check_disabled_status(self, owner);
        if self
            .world
            .objects
            .get(owner)
            .is_some_and(|o| o.is_disabled() == FALSE)
        {
            self.on_disabled_edge(owner, FALSE);
        }
        TRUE
    }
    fn notify_object_count_changed(&mut self) {
        self.world.object_count_changed_frame = self.world.frame;
    }
    fn set_model_condition_state(
        &mut self,
        owner: ObjectSlot,
        flag: ModelConditionFlagType,
    ) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.set_model_condition_state(flag);
        }
    }
    fn clear_model_condition_state(
        &mut self,
        owner: ObjectSlot,
        flag: ModelConditionFlagType,
    ) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.clear_model_condition_state(flag);
        }
    }
    fn clear_and_set_model_condition_flags(
        &mut self,
        owner: ObjectSlot,
        clear: &ModelConditionFlags,
        set: &ModelConditionFlags,
    ) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.clear_and_set_model_condition_flags(clear, set);
        }
    }
    fn clear_special_model_condition_states(&mut self, owner: ObjectSlot) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.clear_special_model_condition_states();
        }
    }
    fn set_status(&mut self, owner: ObjectSlot, status: ObjectStatusType) {
        self.change_status(owner, status, 1);
        if status == ObjectStatusType::Repulsor {
            let until = self.world.frame.saturating_add(2 * 30);
            self.trigger_repulsor(owner, until);
        }
    }
    fn clear_status(&mut self, owner: ObjectSlot, status: ObjectStatusType) {
        self.change_status(owner, status, 0);
    }
    fn defect_object(
        &mut self,
        owner: ObjectSlot,
        new_team: TeamId,
        detection_frames: UnsignedInt,
        with_fx: Bool,
    ) {
        let Some((old_team, contained, under_const, sold, contain_slot)) =
            self.world.objects.get(owner).map(|obj| {
                (
                    obj.team_id,
                    obj.contained_by.is_some(),
                    obj.status
                        .test(ObjectStatusType::UnderConstruction.as_i32())
                        != FALSE,
                    obj.status.test(ObjectStatusType::Sold.as_i32()) != FALSE,
                    obj.contain_slot,
                )
            })
        else {
            return;
        };
        // An object without a team has no controlling player.
        if contained || under_const || sold || old_team == TeamId::INVALID {
            return;
        }
        if !self.world.player_default_teams.is_empty()
            && self.controlling_player_index(old_team).is_none()
        {
            return;
        }
        let my_team = self.player_default_team(old_team);
        if my_team == new_team {
            return;
        }
        let _ = self.with_production(owner, |p, sim, ctx| {
            p.cancel_and_refund_all_production(sim, ctx);
        });
        self.radar_object_defecting(owner, old_team, new_team);
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.set_undetected_defector(Bool::from(detection_frames > 0));
        }
        self.trigger_defection(owner, detection_frames, with_fx);
        self.set_object_team(owner, new_team);
        self.handle_partition_cell_maintenance(owner);
        // `aiIdle` only: the locomotor keeps its goal (a hunt given before the idle
        // state's first update still moves towards the old path's end).
        self.ai_idle(owner, CommandSourceType::FromAi);
        let kick_out = contain_slot.is_some_and(|cs| {
            self.world
                .modules
                .payload(cs)
                .and_then(|p| p.as_contain())
                .is_some_and(|c| {
                    let ctx = self.world.modules.meta(cs).context(cs);
                    c.is_kick_out_on_capture(self, ctx) != FALSE
                })
        });
        if kick_out {
            self.contain_remove_all(owner, TRUE);
        }
        // `Object::defect`: the new recruit flashes (the first of the flashes the helper cues).
        if let Some(id) = self.world.objects.id_of(owner) {
            self.client.on_drawable_flash(id, None);
        }
        self.defect_parked_and_mines(owner, new_team, detection_frames);
    }
    fn set_command_set(&mut self, owner: ObjectSlot, command_set: &str) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.command_set_override = command_set.to_owned();
        }
    }
    fn create_crate_at(
        &mut self,
        crate_tmpl_name: &str,
        killer: Option<ObjectSlot>,
        victim: ObjectSlot,
    ) {
        let victim_id = self
            .world
            .objects
            .id_of(victim)
            .unwrap_or(ObjectId::INVALID);
        let killer_id = killer.and_then(|s| self.world.objects.id_of(s));
        self.world
            .crate_spawns
            .push((crate_tmpl_name.to_owned(), victim_id, killer_id));
    }
    fn replace_object(
        &mut self,
        owner: ObjectSlot,
        new_tmpl_name: &str,
    ) -> Option<ObjectSlot> {
        let new_tmpl_id = self.rules.thing_factory.find_template_id(new_tmpl_name)?;
        let (team_id, mtx, pos, angle) = self.world.objects.get(owner).map(|o| {
            (
                o.team_id,
                *o.thing.get_transform_matrix(),
                *o.thing.get_position(),
                o.thing.get_orientation(),
            )
        })?;
        self.destroy_object_now(owner);
        let new_slot = self.spawn_object(new_tmpl_id, team_id, pos, angle);
        if let Some(new_obj) = self.world.objects.get_mut(new_slot) {
            let mut dummy = crate::object::thing::NoopTransformReactor;
            new_obj.thing.set_transform_matrix(&mtx, &mut dummy);
        }
        self.dispatch_on_build_complete(new_slot);
        Some(new_slot)
    }
    fn convert_to_car_bomb(&mut self, target: ObjectSlot, crate_owner: ObjectSlot) {
        let Some((new_team, owner_id)) = self
            .world
            .objects
            .get(crate_owner)
            .map(|o| (o.team_id, o.id))
        else {
            return;
        };
        let target_id = self
            .world
            .objects
            .id_of(target)
            .unwrap_or(ObjectId::INVALID);
        self.set_weapon_set_flag(target, WeaponSetType::Carbomb, TRUE);
        self.set_status(target, ObjectStatusType::IsCarbomb);
        self.defect_object(target, new_team, 0, FALSE);
        self.world.car_bombed_objects.push((target_id, owner_id));
    }
    fn hijack_vehicle(&mut self, target: ObjectSlot, hijacker: ObjectSlot) {
        let Some((new_team, hijacker_id)) =
            self.world.objects.get(hijacker).map(|o| (o.team_id, o.id))
        else {
            return;
        };
        let target_id = self
            .world
            .objects
            .id_of(target)
            .unwrap_or(ObjectId::INVALID);
        self.set_weapon_set_flag(target, WeaponSetType::VehicleHijack, TRUE);
        // `other->setTeam(obj->getControllingPlayer()->getDefaultTeam())`, not
        // `Object::defect`: the capture idles the vehicle once, and the explicit
        // `aiMoveToPosition` / `aiIdle` that follow in `executeCrateBehavior` are the
        // caller's (`ConvertToHijackedVehicleCrateCollide.cpp:167-168`).
        let new_team = self.player_default_team(new_team);
        self.set_object_team(target, new_team);
        self.set_status(target, ObjectStatusType::Hijacked);
        self.world.hijacked_objects.push((target_id, hijacker_id));
    }
    fn notify_rebuild_hole_exposed(
        &mut self,
        dead_obj: ObjectSlot,
        hole_obj: ObjectSlot,
        hole_max_health: Real,
    ) {
        let dead_id = self
            .world
            .objects
            .id_of(dead_obj)
            .unwrap_or(ObjectId::INVALID);
        let hole_id = self
            .world
            .objects
            .id_of(hole_obj)
            .unwrap_or(ObjectId::INVALID);
        self.world
            .rebuild_hole_events
            .push((dead_id, hole_id, hole_max_health));
        if let Some(dead_tmpl) = self
            .world
            .objects
            .get(dead_obj)
            .and_then(|o| o.thing.template_override().get_non_overloaded_key())
        {
            self.start_rebuild_hole(hole_obj, dead_tmpl, dead_id);
        }
    }
    fn update_sub_objects(
        &mut self,
        owner: ObjectSlot,
        shown: &[String],
        hidden: &[String],
    ) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            for s in shown {
                obj.sub_objects_hidden.remove(s);
                obj.sub_objects_shown.insert(s.clone());
            }
            for h in hidden {
                obj.sub_objects_shown.remove(h);
                obj.sub_objects_hidden.insert(h.clone());
            }
        }
    }
    fn capture_object(&mut self, owner: ObjectSlot, new_team: TeamId) {
        // `Object::setTeam` names the new team as the original one.
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.original_team_name = None;
        }
        // The object leaves its old team's list, then
        // `Player::becomingTeamMember(obj, false)` while that team still controls it:
        // a brown-out change from the lost power no longer reaches the object.
        if let Some(old) = self.world.objects.get(owner).map(|o| o.team_id) {
            if old != new_team {
                self.world.team_member_remove(old, owner);
                self.adjust_team_power(owner, old, FALSE);
            }
        }
        let Some((old_team, beh_slots)) = self.world.objects.get_mut(owner).and_then(|obj| {
            if obj.team_id == new_team {
                return None;
            }
            let old = obj.team_id;
            obj.team_id = new_team;
            let slots: Vec<ModuleSlot> = obj.behaviors.iter().map(|&(ms, _)| ms).collect();
            Some((old, slots))
        }) else {
            return;
        };
        // `Player::becomingTeamMember(obj, false)`.
        if old_team != TeamId::INVALID {
            battle_plan_update::battle_plan_team_member(self, old_team, owner, FALSE);
        }
        // `TeamId::INVALID` is a null `Team*`: `setTeam` runs `onCapture` only between two
        // teams.
        if new_team == TeamId::INVALID {
            return;
        }
        self.world.team_member_prepend(new_team, owner);
        // `setOrRestoreTeam` takes the object off the radar and puts it back.
        self.radar_readd(owner);
        // `Player::becomingTeamMember(obj, true)`, before `onCapture`.
        self.adjust_team_power(owner, new_team, TRUE);
        self.award_capture_bonus(owner);
        battle_plan_update::battle_plan_team_member(self, new_team, owner, TRUE);
        // `setOrRestoreTeam`, before `onCapture`.
        self.adopt_team_orders(owner);
        if old_team == TeamId::INVALID {
            return;
        }
        self.idle_on_capture(owner, old_team, new_team);
        self.record_object_captured(owner, new_team);
        for ms in beh_slots {
            if self.world.modules.is_alive(ms) {
                let _ = self.dispatch_hook(Some("onCapture"), ms, |m, sim, ctx| {
                    m.on_capture(sim, ctx, old_team, new_team);
                });
            }
        }
        self.handle_partition_cell_maintenance(owner);
        self.clear_unsellable(owner);
        let old_player = self.player_index_for_team(old_team);
        let new_player = self.player_index_for_team(new_team);
        self.sell_captured_building(owner, old_player, new_player);
    }
    fn set_geometry_info(&mut self, owner: ObjectSlot, geom: &GeometryInfo) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.geometry = geom.clone();
        let id = obj.id;
        // The number of cells an object may occupy is fixed per registration.
        if self.world.partition.is_registered(id) {
            self.world.partition.unregister(id);
            self.world.partition.register(id);
        }
    }
    fn set_object_position(&mut self, owner: ObjectSlot, pos: &Coord3D) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let old_pos = *obj.thing.get_position();
        let old_angle = obj.thing.get_orientation();
        let mut dummy = crate::object::thing::NoopTransformReactor;
        obj.thing.set_position(
            &self.rules.thing_factory,
            pos,
            self.terrain.as_ref(),
            &mut dummy,
        );
        self.react_to_transform_change(owner, &old_pos, old_angle);
    }
    fn set_object_orientation(&mut self, owner: ObjectSlot, angle: Real) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let old_pos = *obj.thing.get_position();
        let old_angle = obj.thing.get_orientation();
        let mut dummy = crate::object::thing::NoopTransformReactor;
        obj.thing.set_orientation(
            &self.rules.thing_factory,
            angle,
            self.terrain.as_ref(),
            &mut dummy,
        );
        self.react_to_transform_change(owner, &old_pos, old_angle);
    }
    fn set_object_transform_matrix(&mut self, owner: ObjectSlot, mtx: &Matrix3D) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let old_pos = *obj.thing.get_position();
        let old_angle = obj.thing.get_orientation();
        let mut dummy = crate::object::thing::NoopTransformReactor;
        obj.thing.set_transform_matrix(mtx, &mut dummy);
        let pos = *obj.thing.get_position();
        // `Object::reactToTransformChange` deletes an object at a NaN position.
        if pos.x.is_nan() || pos.y.is_nan() || pos.z.is_nan() {
            self.destroy_object_now(owner);
        }
        self.react_to_transform_change(owner, &old_pos, old_angle);
    }
    fn set_object_layer(&mut self, owner: ObjectSlot, layer: PathfindLayerEnum) {
        if self
            .world
            .objects
            .get(owner)
            .map_or(true, |o| o.layer == layer)
        {
            return;
        }
        self.remove_pathfind_position(owner);
        if let Some(obj) = self.world.objects.get_mut(owner) {
            // In the reference an AI unit's height was already read, from the old
            // layer, when it was positioned (`Pathfinder::updatePos`). The
            // cached value outlives the layer change.
            if obj.ai_slot.is_some() {
                obj.thing.get_height_above_terrain(self.terrain.as_ref());
            }
            obj.layer = layer;
            obj.thing.set_height_layer(layer);
        }
        if self
            .world
            .objects
            .get(owner)
            .is_some_and(|o| o.ai_slot.is_some())
        {
            self.update_pathfind_position(owner);
        }
    }
    fn start_rebuild_hole(
        &mut self,
        hole: ObjectSlot,
        rebuild_tmpl: ThingTemplateId,
        spawner_id: ObjectId,
    ) {
        let Some(rs) = self
            .world
            .objects
            .get(hole)
            .and_then(|o| o.rebuild_hole_slot)
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("startRebuildProcess"), rs, |m, sim, ctx| {
            if let Some(rh) = m.as_rebuild_hole_mut() {
                rh.start_rebuild_process(sim, ctx, rebuild_tmpl, spawner_id);
            }
        });
    }
    fn rebuild_hole_construct(
        &mut self,
        worker: ObjectSlot,
        what: ThingTemplateId,
        pos: &Coord3D,
        angle: Real,
        team: TeamId,
    ) -> Option<ObjectSlot> {
        crate::player::build_assistant::dozer_construct(self, worker, what, pos, angle, team, true)
    }
    fn set_object_construction_percent(&mut self, owner: ObjectSlot, percent: Real) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.construction_percent = percent;
        }
    }
    fn object_template_id(&self, owner: ObjectSlot) -> Option<ThingTemplateId> {
        self.world
            .objects
            .get(owner)?
            .thing
            .template_override()
            .get_non_overloaded_key()
    }
    fn stop_all_bone_fx(&mut self, owner: ObjectSlot) {
        let key = self.rules.name_keys.name_to_key("BoneFXUpdate");
        let has_module = self.has_module_by_name_key(owner, key);
        if let (true, Some(id)) = (has_module, self.world.objects.id_of(owner)) {
            self.world.bone_fx_stops.push(id);
        }
        let slots: Vec<ModuleSlot> = self
            .world
            .objects
            .get(owner)
            .map_or_else(Vec::new, |o| o.behaviors.iter().map(|&(s, _)| s).collect());
        for ms in slots {
            let payload = self.world.modules.payload(ms);
            if payload.is_some_and(|p| p.module_name_key() == key) {
                let _ = self.dispatch_hook(Some("stopAllBoneFx"), ms, |m, _, _| {
                    if let Some(update) = m.as_update_mut() {
                        update.stop_all_bone_fx();
                    }
                });
            }
        }
    }
}
