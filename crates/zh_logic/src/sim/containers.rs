//! Container, tunnel, cave and garrison methods of `SimContext`.
//!
//! Declares and implements `ContainView` / `ContainApi`, this topic's part of `SimView` / `SimApi`.

use super::{SimApi, SimContext, TunnelTrackerState};
use crate::arena::{
    DeferredSelfOp, FacetMask, HeldGeneration, ModuleContext, ModuleSidecar, ModuleSlot, ObjectSlot,
    TakeError, ThingTemplateId,
};
use crate::combat::damage::DamageInfo;
use crate::modules::contain::helix_contain::HelixContainModuleData;
use crate::modules::contain::overlord_contain::{OverlordContain, OverlordContainModuleData};
use crate::modules::update::ai_update::{AiCall, AiCommandType};
use crate::modules::{BehaviorModule, CommandSourceType, ExitDoorType, ObjectEnterExitType};
use crate::rules::model_state::ModelConditionFlagType;
use zh_common::math::{Coord3D, Matrix3D};
use zh_common::types::{Bool, Int, ObjectId, Real, TeamId, UnsignedInt, FALSE, TRUE};
use crate::sim::prelude::*;

/// The `SimView` queries about containers, tunnels, caves and garrisons.
pub trait ContainView {
    /// `ContainModuleInterface::getApparentControllingPlayer`, as a player index.
    fn contain_apparent_controlling_player(&self, container: ObjectSlot, observer: Int) -> Option<Int>;
    fn contain_count(&self, owner: ObjectSlot) -> UnsignedInt;
    fn contain_max(&self, owner: ObjectSlot) -> Int;
    fn is_valid_container_for(
        &self,
        container: ObjectSlot,
        obj: ObjectSlot,
        check_capacity: Bool,
    ) -> Bool;
    /// `Player::getTunnelSystem` of the player at `player_index`.
    fn tunnel_tracker(&self, player_index: Int) -> Option<&TunnelTrackerState>;
    /// `GlobalData::m_maxTunnelCapacity`.
    fn max_tunnel_capacity(&self) -> Int;
    fn cave_tracker(&self, cave_index: Int) -> Option<&TunnelTrackerState>;
    fn cave_can_switch_index(&self, old_index: Int, new_index: Int) -> Bool;
    fn contain_is_special_zero_slot(&self, owner: ObjectSlot) -> Bool;
    /// `ContainModuleInterface::isBustable`.
    fn contain_is_bustable(&self, owner: ObjectSlot) -> Bool;
    /// `ContainModuleInterface::isEnclosingContainerFor`.
    fn contain_is_enclosing_container_for(&self, owner: ObjectSlot, rider: ObjectSlot) -> Bool;
    fn contain_is_special_overlord_style(&self, owner: ObjectSlot) -> Bool;
    fn contain_items(&self, owner: ObjectSlot) -> Vec<ObjectId>;
    /// The contain module itself, `None` without one or while it runs.
    fn contain_module(&self, owner: ObjectSlot) -> Option<(&dyn BehaviorModule, ModuleContext)>;
    fn contain_is_passenger_allowed_to_fire(&self, owner: ObjectSlot, id: ObjectId) -> Bool;
    /// `getObjectExitInterface()->getRallyPoint()`.
    fn exit_rally_point(&self, owner: ObjectSlot) -> Option<Coord3D>;
    fn exit_use_spawn_rally_point(&self, owner: ObjectSlot) -> Bool;
    /// `OpenContain::m_containList`, which tunnels and caves leave empty.
    fn contain_items_for_mass(&self, owner: ObjectSlot) -> Vec<ObjectId>;
    /// `GarrisonContain::loadGarrisonPoints`' query: `FIREPOINT01`.. of the owner's
    /// art garrisoned, with `damage` as its only damage flag.
    fn garrison_fire_point_bones(
        &self,
        owner: ObjectSlot,
        damage: Option<crate::rules::model_state::ModelConditionFlagType>,
        max_bones: usize,
    ) -> Vec<Matrix3D>;
    /// `GarrisonContain::loadStationGarrisonPoints`' query: `STATION01`.. of the owner's art
    /// garrisoned and pristine.
    fn garrison_station_bones(&self, owner: ObjectSlot, max_bones: usize) -> Vec<Matrix3D>;
    /// `ContainModuleInterface::calcBestGarrisonPosition` of `container`.
    fn contain_best_garrison_position(
        &self,
        container: ObjectSlot,
        target: &Coord3D,
    ) -> Option<Coord3D>;
    fn contain_is_garrisonable(&self, owner: ObjectSlot) -> Bool;
    /// `isImmuneToClearBuildingAttacks` of the object's contain module.
    fn contain_is_immune_to_clear(&self, owner: ObjectSlot) -> Bool;
    fn object_has_contain(&self, owner: ObjectSlot) -> Bool;
    fn contain_stealth_units_contained(&self, owner: ObjectSlot) -> UnsignedInt;
    fn contain_is_rider_change(&self, owner: ObjectSlot) -> Bool;
    /// `ContainModuleInterface::getClosestRider`; `None` without a contain.
    fn contain_closest_rider(&self, owner: ObjectSlot, pos: &Coord3D)
        -> Option<Option<ObjectSlot>>;
    /// `ContainModuleInterface::isHealContain` of the container; `FALSE` without one.
    fn contain_is_heal(&self, container: ObjectSlot) -> Bool;
}

/// The `SimApi` calls about containers, tunnels, caves and garrisons.
pub trait ContainApi {
    /// `Object::reactToTurretChange`: tell the contain module that a turret turned.
    fn contain_react_to_turret_change(&mut self, owner: ObjectSlot);
    /// The module loop of `SpecialPowerModule::initiateIntentToDoSpecialPower`.
    /// `SpecialAbilityUpdate::onExit` of another module.
    fn exit_special_ability(&mut self, module: ModuleSlot, cleanup: Bool);
    /// As `reserve_exit_door` with no template, for callers that must know whether
    /// there is an exit interface at all (`None` if not, or while it runs).
    fn try_reserve_exit_door(&mut self, owner: ObjectSlot) -> Option<ExitDoorType>;
    fn set_passengers_allowed_to_fire(&mut self, owner: ObjectSlot, allowed: Bool);
    fn eject_pilot_dying(&mut self, owner: ObjectSlot);
    fn contain_add(&mut self, container: ObjectSlot, passenger: ObjectSlot);
    fn contain_remove(
        &mut self,
        container: ObjectSlot,
        passenger: ObjectSlot,
        expose_stealthed: Bool,
    );
    fn contain_remove_all(&mut self, container: ObjectSlot, expose_stealthed: Bool);
    fn contain_kill_all(&mut self, container: ObjectSlot);
    /// `ContainModuleInterface::harmAndForceExitAllContained`.
    fn contain_harm_and_force_exit_all(&mut self, container: ObjectSlot, dmg: &DamageInfo);
    fn set_contained_by(&mut self, passenger: ObjectSlot, container: Option<ObjectSlot>);
    /// `getContain()->setOverrideDestination`; `FALSE` without a contain.
    fn contain_set_override_destination(&mut self, owner: ObjectSlot, pos: &Coord3D) -> Bool;
    /// A dropped item's `GenerateMinefieldBehavior` and
    /// `SmartBombTargetHomingUpdate` learn where it is headed.
    fn set_delivered_payload_targets(&mut self, item: ObjectSlot, pos: &Coord3D);
    fn tunnel_tracker_mut(&mut self, player_index: Int) -> &mut TunnelTrackerState;
    fn cave_register(&mut self, cave_index: Int);
    fn cave_unregister(&mut self, cave_index: Int);
    /// `CaveInterface::setOriginalTeam` on `cave`'s cave module. `FALSE` when the object
    /// has none to call. The executing module cannot be reached this way.
    fn cave_set_original_team(&mut self, cave: ObjectSlot, team: TeamId) -> Bool;
    fn cave_tracker_mut(&mut self, cave_index: Int) -> Option<&mut TunnelTrackerState>;
    /// `AcademyStats::recordUnitEnteredTunnelNetwork` on the controlling player.
    fn record_unit_entered_tunnel_network(&mut self, owner: ObjectSlot);
    /// `recalcApparentControllingPlayer` of the object's contain module.
    fn contain_recalc_apparent_controlling_player(&mut self, container: ObjectSlot);
    fn exit_object_by_budding(
        &mut self,
        owner: ObjectSlot,
        new_obj: ObjectSlot,
        bud_host: Option<ObjectSlot>,
    );
    /// Runs `f` on the container's contain module; `FALSE` without one, or while it
    /// runs.
    fn with_contain(
        &mut self,
        container: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn BehaviorModule, &mut dyn SimApi, ModuleContext),
    ) -> Bool;
    /// `onObjectWantsToEnterOrExit` of the container's contain module, deferred
    /// while that runs.
    fn contain_object_wants(
        &mut self,
        container: ObjectSlot,
        obj: ObjectId,
        wants: ObjectEnterExitType,
    );
    fn contain_process_damage_to_contained(&mut self, container: ObjectSlot, percent_damage: Real);
    fn exit_object_via_door(&mut self, container: ObjectSlot, obj: ObjectSlot, door: ExitDoorType);
    /// `AcademyStats::recordClearedGarrisonedBuilding` on the controlling player.
    fn record_cleared_garrisoned_building(&mut self, owner: ObjectSlot);
    /// `ContainModuleInterface::markAllPassengersDetected`.
    fn contain_mark_all_detected(&mut self, owner: ObjectSlot);
    /// `ContainModuleInterface::orderAllPassengersToIdle` (`CMD_FROM_AI`).
    fn contain_order_all_to_idle(&mut self, owner: ObjectSlot);
    /// `ContainModuleInterface::orderAllPassengersToHackInternet` (`CMD_FROM_AI`).
    fn contain_order_all_to_hack_internet(&mut self, owner: ObjectSlot);
    /// `ContainModuleInterface::orderAllPassengersToExit`.
    fn contain_order_all_to_exit(
        &mut self,
        owner: ObjectSlot,
        cmd_source: CommandSourceType,
        instantly: Bool,
    );
}

impl ContainView for SimContext {
    fn contain_apparent_controlling_player(
        &self,
        container: ObjectSlot,
        observer: Int,
    ) -> Option<Int> {
        let ms = self.world.objects.get(container)?.contain_slot?;
        let contain = self.world.modules.payload(ms)?.as_contain()?;
        let ctx = self.world.modules.meta(ms).context(ms);
        contain.apparent_controlling_player_index(self, ctx, observer)
    }
    fn contain_count(&self, owner: ObjectSlot) -> UnsignedInt {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return 0;
        };
        if let Some(c) = self.world.modules.payload(cs).and_then(|p| p.as_contain()) {
            return c.get_contain_count(self, self.world.modules.meta(cs).context(cs));
        }
        match self.world.modules.sidecar(cs) {
            ModuleSidecar::Contain { count, .. } => count,
            _ => 0,
        }
    }
    fn contain_max(&self, owner: ObjectSlot) -> Int {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return -1;
        };
        if let Some(c) = self.world.modules.payload(cs).and_then(|p| p.as_contain()) {
            return c.get_contain_max(self, self.world.modules.meta(cs).context(cs));
        }
        match self.world.modules.sidecar(cs) {
            ModuleSidecar::Contain { max, .. } => max,
            _ => -1,
        }
    }
    fn is_valid_container_for(
        &self,
        container: ObjectSlot,
        obj: ObjectSlot,
        check_capacity: Bool,
    ) -> Bool {
        let Some(cs) = self
            .world
            .objects
            .get(container)
            .and_then(|o| o.contain_slot)
        else {
            return FALSE;
        };
        if let Some(c) = self.world.modules.payload(cs).and_then(|p| p.as_contain()) {
            let ctx = self.world.modules.meta(cs).context(cs);
            return c.is_valid_container_for(self, ctx, obj, check_capacity);
        }
        FALSE
    }
    fn tunnel_tracker(&self, player_index: Int) -> Option<&TunnelTrackerState> {
        self.world.tunnel_trackers.get(&player_index)
    }
    fn max_tunnel_capacity(&self) -> Int {
        self.rules.global_data.max_tunnel_capacity
    }
    fn cave_tracker(&self, cave_index: Int) -> Option<&TunnelTrackerState> {
        self.world
            .cave_system
            .get_tunnel_tracker_for_cave_index(cave_index)
    }
    fn cave_can_switch_index(&self, old_index: Int, new_index: Int) -> Bool {
        self.world
            .cave_system
            .can_switch_index_to_index(old_index, new_index)
    }
    fn contain_is_special_zero_slot(&self, owner: ObjectSlot) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        self.world
            .modules
            .payload(cs)
            .and_then(|p| p.as_contain())
            .map_or(FALSE, |c| c.is_special_zero_slot_container())
    }
    fn contain_is_bustable(&self, owner: ObjectSlot) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        self.world
            .modules
            .payload(cs)
            .and_then(|p| p.as_contain())
            .map_or(FALSE, |c| c.is_bustable())
    }
    fn contain_is_enclosing_container_for(
        &self,
        owner: ObjectSlot,
        rider: ObjectSlot,
    ) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        self.world
            .modules
            .payload(cs)
            .and_then(|p| p.as_contain())
            .map_or(FALSE, |c| c.is_enclosing_container_for(rider))
    }
    fn contain_is_special_overlord_style(&self, owner: ObjectSlot) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        if let Some(c) = self.world.modules.payload(cs).and_then(|p| p.as_contain()) {
            return c.is_special_overlord_style_container();
        }
        // The module is running: only the template can answer.
        let data = self.module_data(self.world.modules.meta(cs).template_data_id);
        Bool::from(data.is_some_and(|d| {
            d.as_any().is::<OverlordContainModuleData>()
                || d.as_any().is::<HelixContainModuleData>()
        }))
    }
    fn contain_items(&self, owner: ObjectSlot) -> Vec<ObjectId> {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return Vec::new();
        };
        self.world
            .modules
            .payload(cs)
            .and_then(|p| p.as_contain())
            .map_or_else(Vec::new, |c| {
                let ctx = self.world.modules.meta(cs).context(cs);
                c.get_contained_items(self, ctx).to_vec()
            })
    }
    fn contain_module(
        &self,
        owner: ObjectSlot,
    ) -> Option<(&dyn BehaviorModule, ModuleContext)> {
        let cs = self.world.objects.get(owner)?.contain_slot?;
        let module = self.world.modules.payload(cs)?;
        Some((module.as_ref(), self.world.modules.meta(cs).context(cs)))
    }
    fn contain_is_passenger_allowed_to_fire(
        &self,
        owner: ObjectSlot,
        id: ObjectId,
    ) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        if let Some(c) = self.world.modules.payload(cs).and_then(|p| p.as_contain()) {
            let ctx = self.world.modules.meta(cs).context(cs);
            return c.is_passenger_allowed_to_fire(self, ctx, id);
        }
        FALSE
    }
    fn exit_rally_point(&self, owner: ObjectSlot) -> Option<Coord3D> {
        let obj = self.world.objects.get(owner)?;
        let slot = obj.exit_slot.or(obj.contain_slot)?;
        let exit = self.world.modules.payload(slot)?.as_exit()?;
        exit.get_rally_point().copied()
    }
    fn exit_use_spawn_rally_point(&self, owner: ObjectSlot) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        let Some(es) = obj.exit_slot.or(obj.contain_slot) else {
            return FALSE;
        };
        self.world
            .modules
            .payload(es)
            .and_then(|p| p.as_exit())
            .map_or(FALSE, |e| e.use_spawn_rally_point())
    }
    fn contain_items_for_mass(&self, owner: ObjectSlot) -> Vec<ObjectId> {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return Vec::new();
        };
        let Some(module) = self.world.modules.payload(cs) else {
            return Vec::new();
        };
        // `OverlordContain::getContainedItemsList` may be the rider's list.
        if let Some(rider) = module
            .as_any()
            .and_then(|a| a.downcast_ref::<OverlordContain>())
            .and_then(|o| o.redirect(self))
        {
            return self.contain_items_for_mass(rider);
        }
        module
            .as_contain()
            .map_or_else(Vec::new, |c| c.contain_list_for_mass().to_vec())
    }
    fn garrison_fire_point_bones(
        &self,
        owner: ObjectSlot,
        damage: Option<ModelConditionFlagType>,
        max_bones: usize,
    ) -> Vec<Matrix3D> {
        let Some(object) = self.world.objects.get(owner) else {
            return Vec::new();
        };
        crate::object::model_bones::garrison_fire_point_bones(
            &self.rules,
            object,
            &self.world.pristine_bones,
            damage,
            max_bones,
        )
    }
    fn garrison_station_bones(
        &self,
        owner: ObjectSlot,
        max_bones: usize,
    ) -> Vec<Matrix3D> {
        let Some(object) = self.world.objects.get(owner) else {
            return Vec::new();
        };
        crate::object::model_bones::garrison_station_bones(
            &self.rules,
            object,
            &self.world.pristine_bones,
            max_bones,
        )
    }
    fn contain_best_garrison_position(
        &self,
        container: ObjectSlot,
        target: &Coord3D,
    ) -> Option<Coord3D> {
        let cs = self.world.objects.get(container)?.contain_slot?;
        let contain = self.world.modules.payload(cs)?.as_contain()?;
        contain.best_garrison_position(self, self.world.modules.meta(cs).context(cs), target)
    }
    fn contain_is_garrisonable(&self, owner: ObjectSlot) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        if let Some(c) = self.world.modules.payload(cs).and_then(|p| p.as_contain()) {
            return c.is_garrisonable(self, self.world.modules.meta(cs).context(cs));
        }
        match self.world.modules.sidecar(cs) {
            ModuleSidecar::Contain { garrisonable, .. } => garrisonable,
            _ => FALSE,
        }
    }
    fn contain_is_immune_to_clear(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.contain_slot)
            .and_then(|cs| self.world.modules.payload(cs))
            .and_then(|p| p.as_contain())
            .map_or(FALSE, |c| c.is_immune_to_clear_building_attacks())
    }
    fn object_has_contain(&self, owner: ObjectSlot) -> Bool {
        Bool::from(self.world.objects.get(owner).is_some_and(|o| o.contain_slot.is_some()))
    }
    fn contain_stealth_units_contained(&self, owner: ObjectSlot) -> UnsignedInt {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.contain_slot)
            .and_then(|cs| self.world.modules.payload(cs))
            .and_then(|p| p.as_contain())
            .map_or(0, |c| c.get_stealth_units_contained())
    }
    fn contain_is_rider_change(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.contain_slot)
            .and_then(|cs| self.world.modules.payload(cs))
            .and_then(|p| p.as_contain())
            .map_or(FALSE, |c| c.is_rider_change_contain())
    }
    fn contain_closest_rider(
        &self,
        owner: ObjectSlot,
        pos: &Coord3D,
    ) -> Option<Option<ObjectSlot>> {
        let cs = self.world.objects.get(owner)?.contain_slot?;
        let contain = self.world.modules.payload(cs)?.as_contain()?;
        Some(contain.get_closest_rider(self, pos))
    }
    fn contain_is_heal(&self, container: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(container)
            .and_then(|o| o.contain_slot)
            .and_then(|cs| self.world.modules.payload(cs))
            .and_then(|m| m.as_contain())
            .map_or(FALSE, |c| c.is_heal_contain())
    }
}

impl ContainApi for SimContext {
    fn contain_react_to_turret_change(&mut self, owner: ObjectSlot) {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return;
        };
        let _ = self.dispatch_hook(Some("containReactToTransformChange"), cs, |m, sim, ctx| {
            if let Some(c) = m.as_contain_mut() {
                c.contain_react_to_transform_change(sim, ctx);
            }
        });
    }
    fn exit_special_ability(&mut self, module: ModuleSlot, cleanup: Bool) {
        let _ = self.dispatch_hook(Some("onExit"), module, |m, sim, ctx| {
            if let Some(f) = m.as_special_power_update_mut() {
                f.on_exit(sim, ctx, cleanup);
            }
        });
    }
    fn try_reserve_exit_door(&mut self, owner: ObjectSlot) -> Option<ExitDoorType> {
        let es = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.exit_slot.or(o.contain_slot))?;
        // The callers pass no template and no particular object.
        self.dispatch_hook(Some("reserveDoorForExit"), es, |m, sim, ctx| {
            m.as_exit_mut()
                .map(|e| e.reserve_door_for_exit(sim, ctx, ThingTemplateId(0), None))
        })
        .ok()
        .flatten()
    }
    fn set_passengers_allowed_to_fire(&mut self, owner: ObjectSlot, allowed: Bool) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.passengers_allowed_to_fire = allowed;
        }
        if let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) {
            let _ = self.dispatch_hook(Some("setPassengerAllowedToFire"), cs, |m, _, _| {
                if let Some(c) = m.as_contain_mut() {
                    c.set_passenger_allowed_to_fire(allowed);
                }
            });
        }
    }
    fn eject_pilot_dying(&mut self, owner: ObjectSlot) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::EJECT_PILOT_DIE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_hook(Some("ejectPilotDying"), ms, |m, sim, ctx| {
                if let Some(d) = m.as_die_mut() {
                    d.eject_pilot_dying(sim, ctx);
                }
            });
        }
    }
    fn contain_add(&mut self, container: ObjectSlot, passenger: ObjectSlot) {
        let Some(cs) = self
            .world
            .objects
            .get(container)
            .and_then(|o| o.contain_slot)
        else {
            return;
        };
        if self.world.modules.is_executing(cs) {
            let _ = self
                .world
                .modules
                .push_deferred_op(cs, DeferredSelfOp::ContainAdd(passenger));
            return;
        }
        let _ = self.dispatch_hook(Some("addToContain"), cs, |m, sim, ctx| {
            if let Some(c) = m.as_contain_mut() {
                c.add_to_contain(sim, ctx, passenger);
            }
        });
    }
    fn contain_remove(
        &mut self,
        container: ObjectSlot,
        passenger: ObjectSlot,
        expose_stealthed: Bool,
    ) {
        let Some(cs) = self
            .world
            .objects
            .get(container)
            .and_then(|o| o.contain_slot)
        else {
            return;
        };
        if self.world.modules.is_executing(cs) {
            let _ = self.world.modules.push_deferred_op(
                cs,
                DeferredSelfOp::ContainRemove {
                    obj: passenger,
                    expose_stealthed,
                },
            );
            return;
        }
        let _ = self.dispatch_hook(Some("removeFromContain"), cs, |m, sim, ctx| {
            if let Some(c) = m.as_contain_mut() {
                c.remove_from_contain(sim, ctx, passenger, expose_stealthed);
            }
        });
    }
    fn contain_remove_all(&mut self, container: ObjectSlot, expose_stealthed: Bool) {
        let Some(cs) = self
            .world
            .objects
            .get(container)
            .and_then(|o| o.contain_slot)
        else {
            return;
        };
        if self.world.modules.is_executing(cs) {
            let _ = self
                .world
                .modules
                .push_deferred_op(cs, DeferredSelfOp::ContainRemoveAll { expose_stealthed });
            return;
        }
        let _ = self.dispatch_hook(Some("removeAllContained"), cs, |m, sim, ctx| {
            if let Some(c) = m.as_contain_mut() {
                c.remove_all_contained(sim, ctx, expose_stealthed);
            }
        });
    }
    fn contain_kill_all(&mut self, container: ObjectSlot) {
        let Some(cs) = self
            .world
            .objects
            .get(container)
            .and_then(|o| o.contain_slot)
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("killAllContained"), cs, |m, sim, ctx| {
            if let Some(c) = m.as_contain_mut() {
                c.kill_all_contained(sim, ctx);
            }
        });
    }
    fn contain_harm_and_force_exit_all(
        &mut self,
        container: ObjectSlot,
        dmg: &DamageInfo,
    ) {
        let Some(cs) = self
            .world
            .objects
            .get(container)
            .and_then(|o| o.contain_slot)
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("harmAndForceExitAllContained"), cs, |m, sim, ctx| {
            if let Some(c) = m.as_contain_mut() {
                c.harm_and_force_exit_all_contained(sim, ctx, dmg);
            }
        });
    }
    fn set_contained_by(
        &mut self,
        passenger: ObjectSlot,
        container: Option<ObjectSlot>,
    ) {
        let frame = self.world.frame;
        let generation = HeldGeneration::of_opt(&self.world.objects, container);
        if let Some(obj) = self.world.objects.get_mut(passenger) {
            obj.contained_by = container;
            obj.contained_by_generation = generation;
            obj.contained_by_frame = if container.is_some() { frame } else { 0 };
        }
    }
    fn contain_set_override_destination(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
    ) -> Bool {
        let Some(cs) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return FALSE;
        };
        let _ = self.dispatch_hook(Some("setOverrideDestination"), cs, |m, _, _| {
            if let Some(contain) = m.as_contain_mut() {
                contain.set_override_destination(pos);
            }
        });
        TRUE
    }
    fn set_delivered_payload_targets(&mut self, item: ObjectSlot, pos: &Coord3D) {
        use crate::modules::update::smart_bomb_target_homing_update::SmartBombTargetHomingUpdate;
        let Some(modules) = self
            .world
            .objects
            .get(item)
            .map(|o| o.behaviors.iter().map(|&(ms, _)| ms).collect::<Vec<_>>())
        else {
            return;
        };
        for ms in modules {
            let _ = self.dispatch_hook(Some("setMinefieldTarget"), ms, |m, _, _| {
                if let Some(mines) = m.as_generate_minefield_mut() {
                    mines.set_minefield_target(Some(pos));
                } else if let Some(bomb) = m
                    .as_any_mut()
                    .and_then(|a| a.downcast_mut::<SmartBombTargetHomingUpdate>())
                {
                    bomb.set_target_position(pos);
                }
            });
        }
    }
    fn tunnel_tracker_mut(&mut self, player_index: Int) -> &mut TunnelTrackerState {
        self.world.tunnel_trackers.entry(player_index).or_default()
    }
    fn cave_register(&mut self, cave_index: Int) {
        self.world.cave_system.register_new_cave(cave_index);
    }
    fn cave_unregister(&mut self, cave_index: Int) {
        self.world.cave_system.unregister_cave(cave_index);
    }
    fn cave_set_original_team(&mut self, cave: ObjectSlot, team: TeamId) -> Bool {
        let slots: Vec<ModuleSlot> = self.world.objects.get(cave).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::CAVE_INTERFACE))
                .map(|&(s, _)| s)
                .collect()
        });
        let Some(&ms) = slots.first() else {
            return FALSE;
        };
        let mut found = FALSE;
        let _ = self.dispatch_hook(Some("setOriginalTeam"), ms, |m, _, _| {
            if let Some(c) = m.as_cave_mut() {
                c.set_original_team(team);
                found = TRUE;
            }
        });
        found
    }
    fn cave_tracker_mut(&mut self, cave_index: Int) -> Option<&mut TunnelTrackerState> {
        self.world
            .cave_system
            .get_tunnel_tracker_for_cave_index_mut(cave_index)
    }
    fn record_unit_entered_tunnel_network(&mut self, owner: ObjectSlot) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if let Some(academy) = self.academy(team) {
            academy.record_unit_entered_tunnel_network();
        }
    }
    fn contain_recalc_apparent_controlling_player(&mut self, container: ObjectSlot) {
        let Some(cs) = self
            .world
            .objects
            .get(container)
            .and_then(|o| o.contain_slot)
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("recalcApparentControllingPlayer"), cs, |m, sim, ctx| {
            if let Some(c) = m.as_contain_mut() {
                c.recalc_apparent_controlling_player(sim, ctx);
            }
        });
    }
    fn exit_object_by_budding(
        &mut self,
        owner: ObjectSlot,
        new_obj: ObjectSlot,
        bud_host: Option<ObjectSlot>,
    ) {
        let Some(es) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.exit_slot.or(o.contain_slot))
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("exitObjectByBudding"), es, |m, sim, ctx| {
            if let Some(e) = m.as_exit_mut() {
                e.exit_object_by_budding(sim, ctx, new_obj, bud_host);
            }
        });
    }
    fn with_contain(
        &mut self,
        container: ObjectSlot,
        f: &mut dyn FnMut(&mut dyn BehaviorModule, &mut dyn SimApi, ModuleContext),
    ) -> Bool {
        let Some(cs) = self
            .world
            .objects
            .get(container)
            .and_then(|o| o.contain_slot)
        else {
            return FALSE;
        };
        Bool::from(
            self.dispatch_hook(Some("withContain"), cs, |m, sim, ctx| f(m, sim, ctx))
                .is_ok(),
        )
    }
    fn contain_object_wants(
        &mut self,
        container: ObjectSlot,
        obj: ObjectId,
        wants: ObjectEnterExitType,
    ) {
        let Some(cs) = self
            .world
            .objects
            .get(container)
            .and_then(|o| o.contain_slot)
        else {
            return;
        };
        if self.world.modules.is_executing(cs) {
            let _ = self
                .world
                .modules
                .push_deferred_op(cs, DeferredSelfOp::ContainWants { obj, wants });
            return;
        }
        let mut waiting = None;
        let _ = self.dispatch_hook(Some("onObjectWantsToEnterOrExit"), cs, |m, _, _| {
            if let Some(contain) = m.as_contain_mut() {
                contain.on_object_wants_to_enter_or_exit(obj, wants);
                waiting = Some(contain.has_objects_wanting_to_enter_or_exit() != FALSE);
            }
        });
        if let Some(waiting) = waiting {
            crate::modules::update::chinook_ai_update::note_passengers_waiting(
                self, container, waiting,
            );
        }
    }
    fn contain_process_damage_to_contained(
        &mut self,
        container: ObjectSlot,
        percent_damage: Real,
    ) {
        let Some(cs) = self
            .world
            .objects
            .get(container)
            .and_then(|o| o.contain_slot)
        else {
            return;
        };
        if self.world.modules.is_executing(cs) {
            let _ = self
                .world
                .modules
                .push_deferred_op(cs, DeferredSelfOp::ContainProcessDamage(percent_damage));
            return;
        }
        let _ = self.dispatch_hook(Some("processDamageToContained"), cs, |m, sim, ctx| {
            if let Some(c) = m.as_contain_mut() {
                c.process_damage_to_contained(sim, ctx, percent_damage);
            }
        });
    }
    fn exit_object_via_door(
        &mut self,
        container: ObjectSlot,
        obj: ObjectSlot,
        door: ExitDoorType,
    ) {
        let Some(es) = self
            .world
            .objects
            .get(container)
            .and_then(|o| o.exit_slot.or(o.contain_slot))
        else {
            return;
        };
        if let Some(ctx) = self.flight_deck_context(es) {
            crate::modules::behavior::flight_deck_behavior::exit_object_via_door(
                self, ctx, obj, door,
            );
            return;
        }
        let done = self.dispatch_hook(Some("exitObjectViaDoor"), es, |m, sim, ctx| {
            if let Some(e) = m.as_exit_mut() {
                e.exit_object_via_door(sim, ctx, obj, door);
            }
        });
        // A jet asks its airfield about parking as soon as it is told to
        // leave, so that order waited for the airfield module to be free.
        if done != Err(TakeError::Reentered) {
            if let Some((jet, parms)) = self.world.pending_jet_exit.take() {
                self.call_ai(jet, &AiCall::Command(parms));
            }
        }
    }
    fn record_cleared_garrisoned_building(&mut self, owner: ObjectSlot) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if let Some(academy) = self.academy(team) {
            academy.record_cleared_garrisoned_building();
        }
    }
    fn contain_mark_all_detected(&mut self, owner: ObjectSlot) {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return;
        };
        let _ = self.dispatch_hook(Some("markAllPassengersDetected"), ms, |m, sim, ctx| {
            if let Some(contain) = m.as_contain_mut() {
                contain.mark_all_passengers_detected(sim, ctx);
            }
        });
    }
    fn contain_order_all_to_idle(&mut self, owner: ObjectSlot) {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return;
        };
        let _ = self.dispatch_hook(Some("orderAllPassengersToIdle"), ms, |m, sim, ctx| {
            if let Some(contain) = m.as_contain_mut() {
                contain.order_all_passengers_to_idle(sim, ctx);
            }
        });
    }
    fn contain_order_all_to_hack_internet(&mut self, owner: ObjectSlot) {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.contain_slot) else {
            return;
        };
        let _ = self.dispatch_hook(Some("orderAllPassengersToHackInternet"), ms, |m, sim, ctx| {
            if let Some(contain) = m.as_contain_mut() {
                contain.order_all_passengers_to_hack_internet(sim, ctx);
            }
        });
    }
    /// `orderAllPassengersToExit`. The contain module does not run meanwhile: a
    /// rider's exit state calls back into it.
    fn contain_order_all_to_exit(
        &mut self,
        owner: ObjectSlot,
        cmd_source: CommandSourceType,
        instantly: Bool,
    ) {
        for id in self.contain_items(owner) {
            let Some(rider) = self.world.objects.slot_by_id(id) else {
                continue;
            };
            if self.has_ai(rider) == FALSE {
                continue;
            }
            if instantly == FALSE {
                self.order_ai_exit(rider, owner, cmd_source);
            } else {
                self.command_ai(rider, AiCommandType::ExitInstantly, cmd_source, |s, p| {
                    p.obj = s.world.objects.id_of(owner)
                });
            }
        }
    }
}
