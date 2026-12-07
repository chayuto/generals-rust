//! Module dispatch, dock, parking, supply and bridge methods of `SimContext`.
//!
//! Declares and implements `ModuleDispatchView` / `ModuleDispatchApi`, this topic's part of `SimView` / `SimApi`.

use super::Observation;
use super::{SimApi, SimContext, TRANSFORM_THRESHOLD};
use crate::arena::{DeferredSelfOp, FacetMask, ModuleContext, ModuleSlot, ObjectSlot};
use crate::combat::damage::DamageInfo;
use crate::modules::module::BridgeScaffoldFacet;
use crate::modules::module::{DockFacet, SupplyTruckAiFacet};
use crate::modules::update::deletion_update::DeletionUpdate;
use crate::modules::update::ocl_update::OclUpdate;
use crate::modules::update::physics_update::{self};
use crate::modules::{BehaviorModule, BridgeTowerType, ParkingPlaceFacet, ParkingPlaceInfo};
use crate::rules::object_status_types::ObjectStatusType;
use crate::scheduler::ScheduleStore;
use zh_common::math::{Coord3D, Matrix3D};
use zh_common::types::{
    Bool, Int, NameKeyType, ObjectId, Real, TeamId, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use crate::arena::{ModuleDataId, ModuleSidecar};
use crate::modules::ModuleData;
use crate::sim::prelude::*;

impl SimContext {
    /// `Object::findModule` by module name.
    pub(crate) fn module_by_name(&mut self, owner: ObjectSlot, name: &str) -> Option<ModuleSlot> {
        let key = self.rules.name_keys.name_to_key(name);
        self.behavior_slots(owner).into_iter().find(|&ms| {
            self.world
                .modules
                .payload(ms)
                .is_some_and(|p| p.module_name_key() == key)
        })
    }

    pub(super) fn behavior_slots(&self, owner: ObjectSlot) -> Vec<ModuleSlot> {
        self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors.iter().map(|&(ms, _)| ms).collect()
        })
    }

    /// `Object::getDockUpdateInterface`: the first behavior with a dock facet. A dock
    /// whose module is executing is not found.
    pub fn dock_slot(&self, owner: ObjectSlot) -> Option<ModuleSlot> {
        self.world
            .objects
            .get(owner)?
            .behaviors
            .iter()
            .find_map(|&(ms, mask)| {
                (mask.contains(FacetMask::DOCK_UPDATE)
                    && self.world.modules.payload(ms)?.as_dock().is_some())
                .then_some(ms)
            })
    }

    /// Counts a refused re-entrant dispatch (diagnostics, outside the game state).
    pub(super) fn note_refused_dispatch(
        &mut self,
        hook: Option<&'static str>,
        mod_slot: ModuleSlot,
        site: &'static std::panic::Location<'static>,
    ) {
        let names = &self.rules.name_keys;
        let stack = &self.world.dispatch_stack;
        let module = stack
            .iter()
            .rev()
            .find(|(slot, _)| *slot == mod_slot)
            .map_or("?", |&(_, key)| names.key_to_name(key))
            .to_owned();
        let caller = stack
            .last()
            .map_or("?", |&(_, key)| names.key_to_name(key))
            .to_owned();
        let site = match hook {
            Some(hook) => hook.to_owned(),
            None => format!("{}:{}", site.file(), site.line()),
        };
        *self
            .world
            .refused_dispatches
            .entry((site, module, caller))
            .or_insert(0) += 1;
    }

    /// The context of `mod_slot` if it is a flight deck, which is a resident AI and
    /// so is not moved out of the arena to be called.
    pub(super) fn flight_deck_context(&self, mod_slot: ModuleSlot) -> Option<ModuleContext> {
        let ai = self.world.modules.payload(mod_slot)?.as_any()?;
        let ai = ai.downcast_ref::<crate::modules::update::ai_update::AiUpdate>()?;
        matches!(
            ai.derived,
            crate::modules::update::ai_update::DerivedAi::FlightDeck(_)
        )
        .then(|| self.world.modules.meta(mod_slot).context(mod_slot))
    }

    /// `Object::reactToTransformChange`: re-file the owner in the partition, tell its
    /// contain module that it moved, and on a change of position update `OFF_MAP`.
    pub(super) fn react_to_transform_change(
        &mut self,
        owner: ObjectSlot,
        old_pos: &Coord3D,
        old_angle: Real,
    ) {
        const THRESH: Real = TRANSFORM_THRESHOLD;
        let Some(obj) = self.world.objects.get(owner) else {
            return;
        };
        let pos = obj.thing.get_position();
        let moved = zh_common::math::gm_fabsf(pos.x - old_pos.x) > THRESH
            || zh_common::math::gm_fabsf(pos.y - old_pos.y) > THRESH
            || zh_common::math::gm_fabsf(pos.z - old_pos.z) > THRESH;
        let turned = zh_common::math::gm_fabsf(obj.thing.get_orientation() - old_angle) > THRESH;
        if !moved && !turned {
            return;
        }
        let contain_slot = obj.contain_slot;
        let id = obj.id;
        self.world.partition.make_dirty(id);
        if let Some(cs) = contain_slot {
            let _ = self.dispatch_hook(Some("containReactToTransformChange"), cs, |m, sim, ctx| {
                if let Some(c) = m.as_contain_mut() {
                    c.contain_react_to_transform_change(sim, ctx);
                }
            });
        }
        if moved {
            self.update_trigger_areas(owner);
            self.update_off_map(owner);
            self.update_pathfind_position_after_move(owner);
        }
    }
}

/// The `SimView` queries about module dispatch, docks, parking and supply.
pub trait ModuleDispatchView {
    /// `Drawable::findClientUpdateModule` on the object's drawable.
    fn object_has_client_update(&self, owner: ObjectSlot, name: &str) -> Bool;
    /// Whether the owner's template lists a behavior or client update module called `name`.
    fn object_has_template_module(&self, owner: ObjectSlot, name: &str) -> Bool;
    /// `getDieFrame` of the owner's `LifetimeUpdate`, if it has one.
    fn lifetime_die_frame(&self, owner: ObjectSlot) -> Option<UnsignedInt>;
    fn module_data(&self, id: ModuleDataId) -> Option<&dyn ModuleData>;
    fn module_sidecar(&self, slot: ModuleSlot) -> ModuleSidecar;
    fn get_wake_frame(&self, slot: ModuleSlot) -> UpdateSleepTime;
    fn module_schedule(&self, slot: ModuleSlot) -> Option<crate::scheduler::UpdateModuleScheduleState>;
    fn has_module_by_name_key(&self, owner: ObjectSlot, mod_name_key: NameKeyType) -> bool;
    /// `DockUpdateInterface::isDockOpen`; `TRUE` for an object without a dock.
    fn dock_is_open(&self, owner: ObjectSlot) -> Bool;
    fn bridge_is_passable(&self, bridge_id: ObjectId) -> Bool;
    /// `BridgeBehaviorInterface::getTowerID`; `None` if the object has no such interface.
    fn bridge_tower_id(&self, owner: ObjectSlot, tower_type: BridgeTowerType) -> Option<ObjectId>;
    /// `Object::getCarrierDeckHeight`.
    fn carrier_deck_height(&self, owner: ObjectSlot) -> Real;
    /// `Drawable::getPristineBonePositions` of the bone named `bone_prefix`.
    fn pristine_bone_transforms(&self, owner: ObjectSlot, bone_prefix: &str) -> Vec<Matrix3D>;
    /// `Drawable::getPristineBonePositions`: `bone_prefix` itself (`start_index` 0) or
    /// `prefix01`.. up to `max_bones`, in model space. An entry of
    /// `SimWorld::pristine_bones` answers in place of the models.
    fn pristine_bone_transforms_indexed(
        &self,
        owner: ObjectSlot,
        bone_prefix: &str,
        start_index: Int,
        max_bones: usize,
    ) -> Vec<Matrix3D>;
    /// The id of the object a module belongs to.
    fn module_owner_id(&self, module: ModuleSlot) -> Option<ObjectId>;
    /// The state of a resident module for a reader that does not change it
    /// (`resident_state_mut` of `SimApi`).
    fn resident_state(&self, module: ModuleSlot) -> Option<&dyn std::any::Any>;
    /// `DockUpdateInterface::getSupplyRole`-style answer of the owner's dock;
    /// `SupplyRole::None` without one.
    fn dock_supply_role(&self, owner: ObjectSlot) -> crate::modules::module::SupplyRole;
}

/// The `SimApi` calls about module dispatch, docks, parking and supply.
pub trait ModuleDispatchApi {
    fn set_module_sidecar(&mut self, slot: ModuleSlot, sidecar: ModuleSidecar);
    fn awaken_module(&mut self, slot: ModuleSlot, when: UnsignedInt) -> bool;
    fn set_wake_frame(&mut self, slot: ModuleSlot, sleep: UpdateSleepTime);
    fn set_module_schedule(
        &mut self,
        slot: ModuleSlot,
        schedule: crate::scheduler::UpdateModuleScheduleState,
    );
    /// Files `module` back at `slot`, which is executing, while `f` runs, so that callbacks
    /// reach it as they reach a C++ module further up the stack. Returns it with what they
    /// changed, or `None` if the slot was freed. See `behavior_module::lend_self`.
    fn lend_module(
        &mut self,
        slot: ModuleSlot,
        module: Box<dyn BehaviorModule>,
        f: &mut dyn FnMut(&mut dyn SimApi),
    ) -> Option<Box<dyn BehaviorModule>>;
    fn dispatch_on_die(&mut self, owner: ObjectSlot, dmg: &DamageInfo);
    fn dispatch_on_build_complete(&mut self, owner: ObjectSlot);
    /// Runs `f` on the owner's `ParkingPlaceBehavior`; `FALSE` without one, or
    /// while it is itself running.
    fn with_parking_place(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn ParkingPlaceFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool;
    fn set_deletion_lifetime(
        &mut self,
        owner: ObjectSlot,
        min_frames: UnsignedInt,
        max_frames: UnsignedInt,
    );
    /// `DockUpdateInterface::setDockOpen`.
    fn set_dock_open(&mut self, owner: ObjectSlot, open: Bool);
    /// `DockUpdateInterface::setDockCrippled`.
    fn set_dock_crippled(&mut self, owner: ObjectSlot, crippled: Bool);
    /// Runs `f` on the `DockUpdateInterface` of `owner`. `FALSE` without one.
    fn with_dock(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn DockFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool;
    /// The warehouses or centers of the `ResourceGatheringManager` of the player
    /// of `team_id`, after dropping those that no longer exist.
    fn live_supply_docks(&mut self, team_id: TeamId, warehouses: Bool) -> Vec<ObjectId>;
    /// Runs `f` on the `SupplyTruckAIInterface` of the owner's AI module. `FALSE`
    /// when there is none.
    fn with_supply_truck(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn SupplyTruckAiFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool;
    fn dispatch_on_collide(
        &mut self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
        loc: Option<&Coord3D>,
        normal: Option<&Coord3D>,
    );
    fn reset_supply_dropzone_timer(&mut self, owner: ObjectSlot);
    /// Runs `f` on the owner's `BridgeScaffoldBehaviorInterface`, if it has one.
    fn with_bridge_scaffold(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn BridgeScaffoldFacet),
    );
    fn reserve_parking_space(
        &mut self,
        airfield: ObjectSlot,
        aircraft_id: ObjectId,
        offset: Real,
    ) -> Option<ParkingPlaceInfo>;
    fn release_parking_space(&mut self, airfield: ObjectSlot, aircraft_id: ObjectId);
    /// `findUpdateModule(NAMEKEY(name))`: runs `f` on the owner's first behavior of that
    /// module name; `FALSE` without one, or while it runs.
    fn with_behavior_named(
        &mut self,
        owner: ObjectSlot,
        name: &str,
        f: &mut dyn FnMut(&mut dyn BehaviorModule, &mut dyn SimApi, ModuleContext),
    ) -> Bool;
    /// The calls queued for a module while it ran, for it to answer now.
    fn take_deferred_ops(&mut self, module: ModuleSlot) -> Vec<crate::arena::DeferredSelfOp>;
    /// The state of a resident module, for its own entry points and its callers.
    /// `None` while a `&mut self` method of it is running.
    fn resident_state_mut(&mut self, module: ModuleSlot) -> Option<&mut dyn std::any::Any>;
}

impl ModuleDispatchView for SimContext {
    fn object_has_client_update(&self, owner: ObjectSlot, name: &str) -> Bool {
        if self.object_has_drawable(owner) == FALSE {
            return FALSE;
        }
        let found = self.world.objects.get(owner).and_then(|o| {
            o.thing
                .template_override()
                .get_final(&self.rules.thing_factory)
        });
        Bool::from(found.is_some_and(|t| {
            t.get_client_update_module_info()
                .nuggets()
                .iter()
                .any(|n| n.name == name)
        }))
    }
    fn object_has_template_module(&self, owner: ObjectSlot, name: &str) -> Bool {
        Bool::from(self.world.objects.get(owner).is_some_and(|o| {
            o.thing
                .template_override()
                .get_final(&self.rules.thing_factory)
                .is_some_and(|t| {
                    t.get_behavior_module_info()
                        .nuggets()
                        .iter()
                        .chain(t.get_client_update_module_info().nuggets())
                        .any(|n| n.name == name)
                })
        }))
    }
    fn lifetime_die_frame(&self, owner: ObjectSlot) -> Option<UnsignedInt> {
        self.behavior_slots(owner).into_iter().find_map(|ms| {
            self.world
                .modules
                .payload(ms)?
                .as_any()?
                .downcast_ref::<crate::modules::update::lifetime_update::LifetimeUpdate>()
                .map(|m| m.die_frame)
        })
    }
    fn module_data(&self, id: ModuleDataId) -> Option<&dyn ModuleData> {
        self.rules.module_data_store.get(id)
    }
    fn module_sidecar(&self, slot: ModuleSlot) -> ModuleSidecar {
        self.world.modules.sidecar(slot)
    }
    fn get_wake_frame(&self, slot: ModuleSlot) -> UpdateSleepTime {
        if !self.world.modules.is_alive(slot) {
            return UpdateSleepTime::FOREVER;
        }
        self.world
            .modules
            .schedule(slot)
            .get_wake_frame(self.world.frame)
    }
    fn module_schedule(
        &self,
        slot: ModuleSlot,
    ) -> Option<crate::scheduler::UpdateModuleScheduleState> {
        if !self.world.modules.is_alive(slot) {
            return None;
        }
        Some(*self.world.modules.schedule(slot))
    }
    fn has_module_by_name_key(
        &self,
        owner: ObjectSlot,
        mod_name_key: NameKeyType,
    ) -> bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return false;
        };
        obj.behaviors.iter().any(|&(ms, _)| {
            self.world
                .modules
                .payload(ms)
                .is_some_and(|p| p.module_name_key() == mod_name_key)
        })
    }
    fn dock_is_open(&self, owner: ObjectSlot) -> Bool {
        self.dock_slot(owner)
            .and_then(|ds| self.world.modules.payload(ds))
            .and_then(|p| p.as_dock())
            .map_or(TRUE, |d| d.is_dock_open())
    }
    fn bridge_is_passable(&self, bridge_id: ObjectId) -> Bool {
        self.world
            .bridge_passable
            .get(&bridge_id)
            .copied()
            .unwrap_or(TRUE)
    }
    fn bridge_tower_id(
        &self,
        owner: ObjectSlot,
        tower_type: BridgeTowerType,
    ) -> Option<ObjectId> {
        let bs = self.world.objects.get(owner)?.bridge_slot?;
        self.world
            .modules
            .payload(bs)
            .and_then(|p| p.as_bridge())
            .map(|b| b.get_tower_id(tower_type))
    }
    fn carrier_deck_height(&self, owner: ObjectSlot) -> Real {
        let Some(obj) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| self.world.objects.slot_by_id(o.producer_id))
            .and_then(|producer| self.world.objects.get(producer))
        else {
            return 0.0;
        };
        obj.behaviors
            .iter()
            .filter_map(|&(ms, _)| self.world.modules.payload(ms))
            .find_map(|m| m.as_parking_place())
            .map_or(0.0, |pp| pp.get_landing_deck_height_offset())
    }
    fn pristine_bone_transforms(&self, owner: ObjectSlot, bone_prefix: &str) -> Vec<Matrix3D> {
        self.pristine_bone_transforms_indexed(owner, bone_prefix, 0, 1)
    }
    fn pristine_bone_transforms_indexed(
        &self,
        owner: ObjectSlot,
        bone_prefix: &str,
        start_index: Int,
        max_bones: usize,
    ) -> Vec<Matrix3D> {
        let Some(object) = self.world.objects.get(owner) else {
            return Vec::new();
        };
        let forced = object
            .thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .and_then(|t| {
                self.world
                    .pristine_bones
                    .get(&(t.get_name().to_owned(), bone_prefix.to_owned()))
            });
        if let Some(bones) = forced {
            // The entry lists the bones from index 1 (or the bare name).
            let from = start_index.saturating_sub(1).max(0) as usize;
            return bones.iter().skip(from).take(max_bones).copied().collect();
        }
        crate::object::model_bones::object_bones(&self.rules, object).map_or_else(Vec::new, |b| {
            b.pristine_bone_transforms(bone_prefix, start_index, max_bones)
        })
    }
    fn module_owner_id(&self, module: ModuleSlot) -> Option<ObjectId> {
        if !self.world.modules.is_alive(module) {
            return None;
        }
        let slot = self.world.modules.meta(module).owner_slot;
        self.world.objects.id_of(slot)
    }
    fn resident_state(&self, module: ModuleSlot) -> Option<&dyn std::any::Any> {
        self.world.modules.payload(module)?.as_any()
    }
    fn dock_supply_role(&self, owner: ObjectSlot) -> crate::modules::module::SupplyRole {
        self.dock_slot(owner)
            .and_then(|ds| self.world.modules.payload(ds))
            .and_then(|m| m.as_dock())
            .map_or(crate::modules::module::SupplyRole::None, |d| d.supply_role())
    }
}

impl ModuleDispatchApi for SimContext {
    fn set_module_sidecar(&mut self, slot: ModuleSlot, sidecar: ModuleSidecar) {
        self.world.modules.set_sidecar(slot, sidecar);
    }
    fn awaken_module(&mut self, slot: ModuleSlot, when: UnsignedInt) -> bool {
        if !self.world.modules.is_alive(slot) {
            return false;
        }
        let owner_slot = self.world.modules.meta(slot).owner_slot;
        let in_world = self.world.objects.is_in_world_list(owner_slot);
        self.world.sleepy_updates.awaken_module(
            &mut self.world.modules,
            slot,
            in_world,
            self.world.frame,
            when,
        )
    }
    fn set_wake_frame(&mut self, slot: ModuleSlot, sleep: UpdateSleepTime) {
        let when = self.world.frame.saturating_add(sleep.0);
        let _ = self.awaken_module(slot, when);
    }
    fn set_module_schedule(
        &mut self,
        slot: ModuleSlot,
        schedule: crate::scheduler::UpdateModuleScheduleState,
    ) {
        if self.world.modules.is_alive(slot) {
            self.world.sleepy_updates.restore_module_schedule(
                &mut self.world.modules,
                slot,
                schedule.next_call_frame(),
            );
        }
    }
    fn lend_module(
        &mut self,
        slot: ModuleSlot,
        module: Box<dyn BehaviorModule>,
        f: &mut dyn FnMut(&mut dyn SimApi),
    ) -> Option<Box<dyn BehaviorModule>> {
        if !self.world.modules.is_executing(slot) {
            f(self);
            return Some(module);
        }
        let generation = self.world.modules.meta(slot).generation;
        self.world.modules.restore_payload(slot, generation, module);
        f(self);
        let taken = self.world.modules.take_payload(slot).ok();
        if taken.is_none() {
            // The module was freed during the call, so the lender keeps its state from
            // before it. Counted like a refusal, so that a game that reaches it shows
            // a gap (the 2026-12-06 review, finding 12).
            self.note_refused_dispatch(Some("lendModule"), slot, std::panic::Location::caller());
        }
        taken.map(|(module, _, _)| module)
    }
    fn dispatch_on_die(&mut self, owner: ObjectSlot, dmg: &DamageInfo) {
        // `Object::onDie` first sets off a booby trap on the dying object.
        self.detonate_booby_trap(owner, None);
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::DIE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            if let Some(ctx) = self.flight_deck_context(ms) {
                crate::modules::behavior::flight_deck_behavior::kill_all_parked_units(self, ctx);
                continue;
            }
            if self.world.modules.is_executing(ms) {
                // The module killed its own owner: deliver `onDie` once it returns.
                let _ = self.world.modules.push_deferred_op(
                    ms,
                    DeferredSelfOp::Die {
                        damage_type: dmg.input.damage_type.as_i32() as u8,
                        death_type: dmg.input.death_type.as_i32() as u8,
                        source_id: dmg.input.source_id,
                        amount: dmg.input.amount,
                        kill: dmg.input.kill,
                        actual_damage_dealt: dmg.output.actual_damage_dealt,
                        actual_damage_clipped: dmg.output.actual_damage_clipped,
                    },
                );
                continue;
            }
            let _ = self.dispatch_hook(Some("onDie"), ms, |m, sim, ctx| {
                if let Some(d) = m.as_die_mut() {
                    d.on_die(sim, ctx, dmg);
                }
            });
        }
        // An object that was spawned tells its spawner that it has died.
        if let Some((slave_id, producer_id)) =
            self.world.objects.get(owner).map(|o| (o.id, o.producer_id))
        {
            if let Some(spawner) = self.find_object(producer_id) {
                self.notify_spawn_slave_died(spawner, slave_id, dmg);
            }
        }
        self.handle_partition_cell_maintenance(owner);
        self.radar_object_died(owner, dmg);
        self.reconstruction_lost(owner);
    }
    fn dispatch_on_build_complete(&mut self, owner: ObjectSlot) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::CREATE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_hook(Some("onBuildComplete"), ms, |m, sim, ctx| {
                if let Some(c) = m.as_create_mut() {
                    c.on_build_complete(sim, ctx);
                }
            });
        }
    }
    fn with_parking_place(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn ParkingPlaceFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        let Some(ps) = self.world.objects.get(owner).and_then(|o| o.parking_slot) else {
            return FALSE;
        };
        Bool::from(
            self.dispatch_parking(ps, |parking, sim, ctx| f(parking, sim, ctx))
                .is_some(),
        )
    }
    fn set_deletion_lifetime(
        &mut self,
        owner: ObjectSlot,
        min_frames: UnsignedInt,
        max_frames: UnsignedInt,
    ) {
        let Some(del_key) = self.rules.name_keys.lookup_key("DeletionUpdate") else {
            return;
        };
        let slot = self.world.objects.get(owner).and_then(|obj| {
            obj.behaviors.iter().find_map(|&(ms, _)| {
                let name_key = self.world.modules.payload(ms).map(|m| m.module_name_key());
                (name_key == Some(del_key)).then_some(ms)
            })
        });
        if let Some(ms) = slot {
            let _ = self.dispatch_hook(Some("setLifetimeRange"), ms, |m, sim, ctx| {
                if let Some(del) = m
                    .as_any_mut()
                    .and_then(|a| a.downcast_mut::<DeletionUpdate>())
                {
                    del.set_lifetime_range(sim, ctx, min_frames, max_frames);
                }
            });
        }
    }
    fn set_dock_open(&mut self, owner: ObjectSlot, open: Bool) {
        let Some(ds) = self.dock_slot(owner) else {
            return;
        };
        let _ = self.dispatch_hook(Some("setDockOpen"), ds, |m, _, _| {
            if let Some(d) = m.as_dock_mut() {
                d.set_dock_open(open);
            }
        });
    }
    fn set_dock_crippled(&mut self, owner: ObjectSlot, crippled: Bool) {
        let Some(ds) = self.dock_slot(owner) else {
            return;
        };
        let _ = self.dispatch_hook(Some("setDockCrippled"), ds, |m, sim, ctx| {
            if let Some(d) = m.as_dock_mut() {
                d.set_dock_crippled(sim, ctx, crippled);
            }
        });
    }
    fn with_dock(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn DockFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        let Some(ds) = self.dock_slot(owner) else {
            return FALSE;
        };
        self.dispatch_hook(Some("withDock"), ds, |m, sim, ctx| match m.as_dock_mut() {
            Some(dock) => {
                f(dock, sim, ctx);
                TRUE
            }
            None => FALSE,
        })
        .unwrap_or(FALSE)
    }
    fn live_supply_docks(&mut self, team_id: TeamId, warehouses: Bool) -> Vec<ObjectId> {
        let Some(index) = self.controlling_player(team_id) else {
            return Vec::new();
        };
        let world = &mut self.world;
        let Some(player) = world.players.player_mut(index) else {
            return Vec::new();
        };
        let list = if warehouses != FALSE {
            &mut player.supply_warehouses
        } else {
            &mut player.supply_centers
        };
        list.retain(|&id| world.objects.slot_by_id(id).is_some());
        list.clone()
    }
    fn with_supply_truck(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn SupplyTruckAiFacet, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        let Some(ai) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return FALSE;
        };
        self.dispatch_hook(Some("supplyTruck"), ai, |m, sim, ctx| {
            match m.as_ai_mut().and_then(|ai| ai.supply_truck()) {
                Some(truck) => {
                    f(truck, sim, ctx);
                    TRUE
                }
                None => FALSE,
            }
        })
        .unwrap_or(FALSE)
    }
    fn dispatch_on_collide(
        &mut self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
        loc: Option<&Coord3D>,
        normal: Option<&Coord3D>,
    ) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::COLLIDE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            // Tested before each module, in case a collide module sets it.
            if self
                .world
                .objects
                .get(owner)
                .is_some_and(|o| o.status.test(ObjectStatusType::NoCollisions.as_i32()) != FALSE)
            {
                break;
            }
            // `PhysicsBehavior` keeps its members on the object, so it also answers
            // from inside its own update (the landing collision). A
            // `RailroadBehavior` has those members too but overrides `onCollide`
            // (and ignores the landing collision, which has no other object).
            if physics_update::physics(self, owner).is_some_and(|p| p.mod_slot == ms)
                && self
                    .world
                    .objects
                    .get(owner)
                    .is_some_and(|o| o.railroad.is_none())
            {
                physics_update::on_collide(self, owner, other, loc, normal);
                continue;
            }
            let _ = self.dispatch_hook(Some("onCollide"), ms, |m, sim, ctx| {
                if let Some(c) = m.as_collide_mut() {
                    c.on_collide(sim, ctx, other, loc, normal);
                }
            });
        }
    }
    fn reset_supply_dropzone_timer(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.observe(Observation::SupplyDropzoneReset(id));
        }
        // `findUpdateModule("OCLUpdate")->resetTimer()`.
        if let Some(ms) = self.module_by_name(owner, "OCLUpdate") {
            let _ = self.dispatch_hook(Some("resetTimer"), ms, |m, sim, _| {
                if let Some(ocl) = m.as_any_mut().and_then(|a| a.downcast_mut::<OclUpdate>()) {
                    ocl.reset_timer(sim);
                }
            });
        }
    }
    fn with_bridge_scaffold(
        &mut self,
        owner: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn BridgeScaffoldFacet),
    ) {
        self.with_scaffold_facet(owner, f);
    }
    fn reserve_parking_space(
        &mut self,
        airfield: ObjectSlot,
        aircraft_id: ObjectId,
        offset: Real,
    ) -> Option<ParkingPlaceInfo> {
        let ps = self
            .world
            .objects
            .get(airfield)
            .and_then(|o| o.parking_slot)?;
        let airfield_id = self
            .world
            .objects
            .id_of(airfield)
            .unwrap_or(ObjectId::INVALID);
        let mut info = ParkingPlaceInfo::default();
        let reserved = self
            .dispatch_parking(ps, |pp, sim, ctx| {
                pp.reserve_space(sim, ctx, aircraft_id, offset, Some(&mut info))
            })
            .unwrap_or(FALSE);
        if reserved != FALSE {
            self.world
                .parking_reservations
                .insert(aircraft_id, airfield_id);
            Some(info)
        } else {
            None
        }
    }
    fn release_parking_space(&mut self, airfield: ObjectSlot, aircraft_id: ObjectId) {
        self.world.parking_reservations.remove(&aircraft_id);
        let Some(ps) = self
            .world
            .objects
            .get(airfield)
            .and_then(|o| o.parking_slot)
        else {
            return;
        };
        if self.world.modules.is_executing(ps) {
            let _ = self
                .world
                .modules
                .push_deferred_op(ps, DeferredSelfOp::ParkingRelease(aircraft_id));
            return;
        }
        let _ = self.dispatch_parking(ps, |pp, sim, ctx| pp.release_space(sim, ctx, aircraft_id));
    }
    fn with_behavior_named(
        &mut self,
        owner: ObjectSlot,
        name: &str,
        f: &mut dyn FnMut(&mut dyn BehaviorModule, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        let Some(key) = self.rules.name_keys.lookup_key(name) else {
            return FALSE;
        };
        let found = self.behavior_slots(owner).into_iter().find(|&ms| {
            self.world
                .modules
                .payload(ms)
                .is_some_and(|p| p.module_name_key() == key)
        });
        let Some(ms) = found else {
            return FALSE;
        };
        Bool::from(
            self.dispatch_hook(Some("withBehaviorNamed"), ms, |m, sim, ctx| f(m, sim, ctx))
                .is_ok(),
        )
    }
    fn take_deferred_ops(&mut self, module: ModuleSlot) -> Vec<crate::arena::DeferredSelfOp> {
        self.world.modules.drain_deferred_ops(module)
    }
    fn resident_state_mut(&mut self, module: ModuleSlot) -> Option<&mut dyn std::any::Any> {
        self.world.modules.payload_mut(module)?.as_any_mut()
    }
}
