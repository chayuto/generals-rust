//! Special power, special ability and stealth methods of `SimContext`.
//!
//! Declares and implements `SpecialPowerView` / `SpecialPowerApi`, this topic's part of `SimView` / `SimApi`.

use super::{PowerUser, SimApi, SimContext, PRIVATE_STATUS_OFF_MAP};
use crate::arena::{
    DeferredSelfOp, FacetMask, ModuleContext, ModuleSidecar, ModuleSlot, ObjectSlot,
    ThingTemplateId,
};
use crate::modules::die::special_power_completion_die::SpecialPowerCompletionDie;
use crate::modules::module::{SpecialPowerCaller, SpecialPowerFacet};
use crate::modules::update::special_ability_update::SpecialAbilityUpdateModuleData;
use crate::rules::combat_types::DamageType;
use crate::rules::kind_of::KindOfType;
use crate::rules::model_state::ModelConditionFlagType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::rules::special_power_types::SpecialPowerType;
use crate::rules::AcademyClassificationType;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, ObjectId, Real, Relationship, TeamId, UnsignedInt, FALSE, TRUE};
use crate::modules::StealthParams;
use crate::sim::prelude::*;

impl SimContext {
    /// `ScriptActions::doNamedSetBoobytrapped` for one victim: a charge of `template` on the
    /// victim's team, put at a random spot on the perimeter of the victim's footprint and
    /// armed on it (`StickyBombUpdate::initStickyBomb`). Gives the charge.
    pub fn boobytrap_object(
        &mut self,
        template: ThingTemplateId,
        victim: ObjectSlot,
    ) -> Option<ObjectSlot> {
        let (team, geometry) = self
            .world
            .objects
            .get(victim)
            .map(|o| (o.team_id, o.geometry.clone()))?;
        let charge = self.spawn_object(template, team, Coord3D::default(), 0.0);
        self.update_upgrade_modules(charge);
        let mut found = None;
        for ms in self.behavior_slots(charge) {
            if self.dispatch_hook(Some("boobytrapObject"), ms, |m, _, _| m.as_sticky_bomb_mut().is_some()) == Ok(true) {
                found = Some(ms);
                break;
            }
        }
        let ms = found?;
        // The charge is put randomly on the outside of the perimeter, then taken to the world.
        let mut pos = Coord3D::default();
        geometry.make_random_offset_on_perimeter(&mut pos, &mut self.world.rng);
        let pos = self.world.objects.get(victim)?.thing.transform_point(&pos);
        let _ = self.dispatch_hook(Some("initStickyBombWith"), ms, |m, sim, ctx| {
            if let Some(f) = m.as_sticky_bomb_mut() {
                f.init_sticky_bomb_with(sim, ctx, victim, None, Some(pos));
            }
        });
        Some(charge)
    }

    pub(super) fn detonate_booby_trap(
        &mut self,
        owner: ObjectSlot,
        victim: Option<ObjectSlot>,
    ) -> Bool {
        const BOOBY_TRAP_SCAN_RANGE: Real = 25.0;
        let Some((id, pos, radius, off_map, trapped)) = self.world.objects.get(owner).map(|o| {
            (
                o.id,
                *o.thing.get_position(),
                o.geometry.get_bounding_circle_radius(),
                o.private_status & PRIVATE_STATUS_OFF_MAP,
                o.status.test(ObjectStatusType::BoobyTrapped.as_i32()),
            )
        }) else {
            return FALSE;
        };
        if trapped == FALSE {
            return FALSE;
        }
        let trap = self
            .find_objects_near_to_far(&pos, BOOBY_TRAP_SCAN_RANGE + radius)
            .into_iter()
            .find(|&s| {
                self.object_is_kind_of(s, KindOfType::BoobyTrap) != FALSE
                    && self.world.objects.get(s).is_some_and(|o| {
                        o.private_status & PRIVATE_STATUS_OFF_MAP == off_map && o.producer_id == id
                    })
            });
        let Some(trap) = trap else {
            return FALSE;
        };
        if self.object_has_template_module(trap, "StickyBombUpdate") == FALSE {
            return FALSE;
        }
        let teams = self
            .world
            .objects
            .get(trap)
            .zip(victim.and_then(|v| self.world.objects.get(v)))
            .map(|(t, v)| (t.team_id, v.team_id));
        // The trap's player is asked, not the trap or its team: overrides on the
        // trap's team and undetected defectors do not count.
        if let Some((trap_team, victim_team)) = teams {
            let relation = self.world.relation_of_player(
                self.player_index_for_team(trap_team),
                Some(victim_team),
                self.player_index_for_team(victim_team),
            );
            if relation == Relationship::Allies {
                return FALSE;
            }
        }
        self.sticky_bomb_detonate(trap)
    }

    pub(super) fn special_power_at_object(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
        target: ObjectSlot,
        command_options: UnsignedInt,
        forced: Bool,
    ) {
        let Some(obj) = self.world.objects.get(owner) else {
            return;
        };
        if obj.is_disabled() != FALSE {
            return;
        }
        let module = self.find_special_power_module(owner, template_id);
        if forced == FALSE {
            let store = &self.rules.special_power_store;
            let user = PowerUser {
                sim: self,
                team_id: obj.team_id,
                has_module: module.is_some(),
            };
            let template = store.find_special_power_template_by_id(template_id);
            if store.can_use_special_power(Some(&user), template) == FALSE {
                return;
            }
        }
        if let Some(ms) = module {
            let _ = self.dispatch_hook(Some("doSpecialPowerAtObject"), ms, |m, sim, ctx| {
                if let Some(sp) = m.as_special_power_mut() {
                    sp.do_special_power_at_object(sim, ctx, target, command_options);
                }
            });
        }
    }

    /// `Object::pauseAllSpecialPowers`.
    pub(super) fn pause_all_special_powers(&mut self, owner: ObjectSlot, pause: Bool) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::SPECIAL_POWER))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            if self.world.modules.is_executing(ms) {
                let _ = self
                    .world
                    .modules
                    .push_deferred_op(ms, DeferredSelfOp::SpecialPowerPause { pause });
            } else {
                let _ = self.dispatch_hook(Some("pauseCountdown"), ms, |m, sim, ctx| {
                    if let Some(sp) = m.as_special_power_mut() {
                        sp.pause_countdown(sim, ctx, pause);
                    }
                });
            }
        }
    }
}

/// The `SimView` queries about special powers, special abilities and stealth.
pub trait SpecialPowerView {
    /// `Object::findSpecialAbilityUpdate`. Reads module data, so it also finds a running module.
    fn find_special_ability_update(&self, owner: ObjectSlot, power_type: SpecialPowerType) -> Option<ModuleSlot>;
    /// `SpecialPowerUpdateInterface::isActive`.
    fn special_ability_is_active(&self, module: ModuleSlot) -> Bool;
    /// `(getSpecialObjectCount, getSpecialObjectMax, findSpecialObjectWithProducerID)`.
    fn special_ability_charges(&self, module: ModuleSlot, producer: ObjectId) -> Option<(UnsignedInt, UnsignedInt, bool)>;
    /// `StealthUpdate::isTemporaryGrant` of the owner.
    fn stealth_is_temporary_grant(&self, owner: ObjectSlot) -> Bool;
    fn find_special_power_module(
        &self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) -> Option<ModuleSlot>;
    fn special_power_uses_delay(&self) -> Bool;
    /// `getStealth()` and its accessors. `None` without a `StealthUpdate`, or while it runs.
    fn stealth_params(&self, owner: ObjectSlot) -> Option<StealthParams>;
    /// `SpecialPowerModuleInterface::getPercentReady` for a reader that must not
    /// change anything. The reference starts the player's timer of a shared power
    /// when it is read for the first time, which the world does on the changing
    /// path; this answers what that read would return, with no timer started.
    fn special_power_percent_ready_peek(&self, module: ModuleSlot) -> Real;
    /// The ready frame of a shared power's player timer; `now` when none was started.
    fn shared_special_power_ready_frame_peek(
        &self,
        team_id: TeamId,
        template_id: UnsignedInt,
    ) -> UnsignedInt;
    /// `Object::findSpecialPowerModuleInterface`.
    fn find_special_power_module_of_type(
        &self,
        owner: ObjectSlot,
        power: SpecialPowerType,
    ) -> Option<ModuleSlot>;
}

/// The `SimApi` calls about special powers, special abilities and stealth.
pub trait SpecialPowerApi {
    /// Runs `f` on the special power module in `module`.
    fn with_special_power_module(
        &mut self,
        module: ModuleSlot,
        f: &mut dyn FnMut(&mut dyn SpecialPowerFacet, &mut dyn SimApi, ModuleContext),
    );
    /// `initiateIntentToDoSpecialPower` on the update module in `update`; `None`
    /// when that module has no `SpecialPowerUpdateInterface` here.
    fn initiate_special_power_update(
        &mut self,
        update: ModuleSlot,
        caller: SpecialPowerCaller<'_>,
        template_id: UnsignedInt,
        target_obj: Option<ObjectSlot>,
        target_pos: Option<&Coord3D>,
        command_options: UnsignedInt,
    ) -> Option<Bool>;
    /// `AcademyStats::recordSpecialPowerUsed` on the controlling player.
    fn record_special_power_used(
        &mut self,
        owner: ObjectSlot,
        classification: AcademyClassificationType,
    );
    /// `AcademyStats::recordFirestormCreated` of the team's player.
    fn record_firestorm_created(&mut self, team_id: TeamId);
    /// `StickyBombUpdate::initStickyBomb` of the charge.
    fn sticky_bomb_init(&mut self, charge: ObjectSlot, target: ObjectSlot, bomber: ObjectSlot);
    /// `StickyBombUpdate::detonate`; `FALSE` without the module.
    fn sticky_bomb_detonate(&mut self, charge: ObjectSlot) -> Bool;
    /// `RebuildHoleBehavior::transferBombs`: the sticky bomb mines on `from` move to `to`.
    fn transfer_sticky_bombs(&mut self, from: ObjectId, to: ObjectId);
    /// `Object::checkAndDetonateBoobyTrap`.
    fn check_and_detonate_booby_trap(&mut self, owner: ObjectSlot, victim: ObjectSlot) -> Bool;
    /// `Object::doSpecialPowerAtObject`.
    fn do_special_power_at_object(&mut self, owner: ObjectSlot, template_id: UnsignedInt, target: ObjectSlot, command_options: UnsignedInt, forced: Bool);
    /// `startPowerRecharge` of the owner's special power module.
    fn special_power_start_recharge(&mut self, owner: ObjectSlot, template_id: UnsignedInt);
    /// `markSpecialPowerTriggered(nullptr)` of the owner's special power module.
    fn special_power_mark_triggered(&mut self, owner: ObjectSlot, template_id: UnsignedInt);
    fn on_special_power_creation(&mut self, owner: ObjectSlot);
    fn set_special_model_condition_state(
        &mut self,
        owner: ObjectSlot,
        flag: ModelConditionFlagType,
        frames: UnsignedInt,
    );
    fn trigger_damage_fx(
        &mut self,
        damage_fx_name: &str,
        damage_type: DamageType,
        damage_amount: Real,
        source: ObjectId,
        victim: ObjectSlot,
    );
    fn trigger_smc_helper(&mut self, owner: ObjectSlot, duration: UnsignedInt);
    fn grant_stealth(&mut self, owner: ObjectSlot);
    /// `getOrStartSpecialPowerReadyFrame` of the controlling player: the first
    /// read of a shared power starts its timer.
    fn shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
    ) -> UnsignedInt;
    /// `(isReady(), getReadyFrame())` of the owner's special power module.
    fn special_power_module_ready(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) -> Option<(Bool, UnsignedInt)>;
    /// `StealthUpdate::receiveGrant(TRUE, frames)`; nothing without a `StealthUpdate`.
    fn receive_temporary_stealth_grant(&mut self, owner: ObjectSlot, frames: UnsignedInt);
    fn sabotage_power(&mut self, team_id: TeamId, frames: UnsignedInt);
    fn pause_special_power(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
        pause: Bool,
    );
    fn unpause_special_power(&mut self, owner: ObjectSlot, template_id: UnsignedInt);
    fn reset_special_power_timer(&mut self, owner: ObjectSlot, template_id: UnsignedInt);
    fn express_shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
        frame: UnsignedInt,
    );
    fn reset_shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
    ) -> UnsignedInt;
    fn notify_special_power_triggered(
        &mut self,
        team_id: TeamId,
        power_name: &str,
        obj_id: ObjectId,
    );
    fn notify_special_power_complete(&mut self, obj_id: ObjectId, sp_type: SpecialPowerType);
    fn update_public_timer(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
        ready_frame: UnsignedInt,
        add: Bool,
    );
    /// `findSpecialPowerCompletionDie` and its `notifyScriptEngine`. `FALSE` if there is none.
    fn notify_special_power_completion(&mut self, owner: ObjectSlot) -> Bool;
    fn trigger_dam_break(&mut self, owner: ObjectSlot);
    fn trigger_special_ability(
        &mut self,
        owner: ObjectSlot,
        target: Option<ObjectSlot>,
        loc: Option<&Coord3D>,
    );
    /// `CleanupAreaPower`: the owner's `CleanupHazardUpdate` cleans around `loc`.
    fn trigger_cleanup_area(&mut self, owner: ObjectSlot, loc: &Coord3D, range: Real);
    fn trigger_baikonur_launch(&mut self, owner: ObjectSlot);
    fn set_special_power_creator(&mut self, owner: ObjectSlot, creator_id: ObjectId);
    fn mark_stealth_detected(&mut self, owner: ObjectSlot, frames: UnsignedInt);
    /// `StealthUpdate::receiveGrant`.
    fn receive_stealth_grant(&mut self, owner: ObjectSlot, active: Bool, frames: UnsignedInt);
    /// `AcademyStats::recordVehicleDisguised` on the controlling player.
    fn record_vehicle_disguised(&mut self, owner: ObjectSlot);
    /// The owner's `StealthUpdate::allowedToStealth(owner)`; `FALSE` without one.
    fn stealth_allowed_to_stealth(&mut self, owner: ObjectSlot) -> Bool;
    /// `StealthUpdate::disguiseAsObject`.
    fn stealth_disguise_as_object(&mut self, owner: ObjectSlot, target: Option<ObjectSlot>);
    /// `setSDEnabled` on the owner's first `StealthDetectorUpdate`.
    fn set_stealth_detector_enabled(&mut self, owner: ObjectSlot, enabled: Bool);
}

impl SpecialPowerView for SimContext {
    fn find_special_ability_update(
        &self,
        owner: ObjectSlot,
        power_type: SpecialPowerType,
    ) -> Option<ModuleSlot> {
        let obj = self.world.objects.get(owner)?;
        obj.behaviors
            .iter()
            .filter(|&&(_, mask)| mask.contains(FacetMask::SPECIAL_POWER_UPDATE))
            .map(|&(ms, _)| ms)
            .find(|&ms| {
                let data_id = self.world.modules.meta(ms).context(ms).template_data_id;
                self.module_data(data_id)
                    .and_then(|d| d.as_any().downcast_ref::<SpecialAbilityUpdateModuleData>())
                    .is_some_and(|d| d.power_type(self.rules()) == power_type)
            })
    }
    fn special_ability_is_active(&self, module: ModuleSlot) -> Bool {
        self.world
            .modules
            .payload(module)
            .and_then(|m| m.as_special_power_update())
            .map_or(FALSE, |f| f.is_active())
    }
    fn special_ability_charges(
        &self,
        module: ModuleSlot,
        producer: ObjectId,
    ) -> Option<(UnsignedInt, UnsignedInt, bool)> {
        let data_id = self
            .world
            .modules
            .meta(module)
            .context(module)
            .template_data_id;
        let max = self
            .module_data(data_id)?
            .as_any()
            .downcast_ref::<SpecialAbilityUpdateModuleData>()?
            .max_special_objects;
        let update = self
            .world
            .modules
            .payload(module)?
            .as_special_power_update()?;
        let placed = update
            .find_special_object_with_producer_id(self, producer)
            .is_some();
        Some((update.special_object_count(), max, placed))
    }
    fn stealth_is_temporary_grant(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.stealth_slot)
            .and_then(|slot| self.world.modules.payload(slot))
            .and_then(|m| m.as_stealth())
            .and_then(|st| st.stealth_params())
            .map_or(FALSE, |p| p.temporary_grant)
    }
    fn find_special_power_module(
        &self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) -> Option<ModuleSlot> {
        let obj = self.world.objects.get(owner)?;
        for &(ms, mask) in &obj.behaviors {
            if !mask.contains(FacetMask::SPECIAL_POWER) {
                continue;
            }
            if let Some(p) = self.world.modules.payload(ms) {
                if let Some(sp) = p.as_special_power() {
                    let ctx = self.world.modules.meta(ms).context(ms);
                    if sp.is_module_for_power(self, ctx, template_id) != FALSE {
                        return Some(ms);
                    }
                }
            } else if self.world.modules.is_executing(ms) {
                if let ModuleSidecar::SpecialPower {
                    template_id: tid, ..
                } = self.world.modules.sidecar(ms)
                {
                    if tid == template_id {
                        return Some(ms);
                    }
                }
            }
        }
        None
    }
    fn special_power_uses_delay(&self) -> Bool {
        self.world.special_power_uses_delay
    }
    fn stealth_params(&self, owner: ObjectSlot) -> Option<StealthParams> {
        let ss = self.world.objects.get(owner)?.stealth_slot?;
        self.world.modules.payload(ss)?.as_stealth()?.stealth_params()
    }
    fn special_power_percent_ready_peek(&self, module: ModuleSlot) -> Real {
        let ctx = self.world.modules.meta(module).context(module);
        self.world
            .modules
            .payload(module)
            .and_then(|m| m.as_special_power())
            .map_or(0.0, |sp| sp.percent_ready_peek(self, ctx))
    }
    fn shared_special_power_ready_frame_peek(
        &self,
        team_id: TeamId,
        template_id: UnsignedInt,
    ) -> UnsignedInt {
        let now = self.world.frame;
        self.player_of_team(team_id)
            .and_then(|p| p.special_power_timer_ready_frame(template_id))
            .unwrap_or(now)
    }
    fn find_special_power_module_of_type(
        &self,
        owner: ObjectSlot,
        power: SpecialPowerType,
    ) -> Option<ModuleSlot> {
        let obj = self.world.objects.get(owner)?;
        obj.behaviors.iter().map(|&(ms, _)| ms).find(|&ms| {
            let ctx = self.world.modules.meta(ms).context(ms);
            self.world
                .modules
                .payload(ms)
                .and_then(|m| m.as_special_power())
                .is_some_and(|sp| sp.has_special_power(self, ctx, power) != FALSE)
        })
    }
}

impl SpecialPowerApi for SimContext {
    fn with_special_power_module(
        &mut self,
        module: ModuleSlot,
        f: &mut dyn FnMut(&mut dyn SpecialPowerFacet, &mut dyn SimApi, ModuleContext),
    ) {
        let _ = self.dispatch_hook(Some("withSpecialPowerModule"), module, |m, sim, ctx| {
            if let Some(spm) = m.as_special_power_mut() {
                f(spm, sim, ctx);
            }
        });
    }
    fn initiate_special_power_update(
        &mut self,
        update: ModuleSlot,
        caller: SpecialPowerCaller<'_>,
        template_id: UnsignedInt,
        target_obj: Option<ObjectSlot>,
        target_pos: Option<&Coord3D>,
        command_options: UnsignedInt,
    ) -> Option<Bool> {
        self.dispatch_hook(Some("doesPassScienceTest"), update, |m, sim, ctx| {
            m.as_special_power_update_mut().map(|spu| {
                if spu.does_pass_science_test(sim, ctx) == FALSE {
                    return FALSE;
                }
                spu.initiate_intent_to_do_special_power(
                    sim,
                    ctx,
                    caller,
                    template_id,
                    target_obj,
                    target_pos,
                    command_options,
                )
            })
        })
        .ok()
        .flatten()
    }
    fn record_special_power_used(
        &mut self,
        owner: ObjectSlot,
        classification: AcademyClassificationType,
    ) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if let Some(academy) = self.academy(team) {
            academy.record_special_power_used(classification);
        }
    }
    fn record_firestorm_created(&mut self, team_id: TeamId) {
        if let Some(academy) = self.academy(team_id) {
            academy.record_firestorm_created();
        }
    }
    fn sticky_bomb_init(
        &mut self,
        charge: ObjectSlot,
        target: ObjectSlot,
        bomber: ObjectSlot,
    ) {
        for ms in self.behavior_slots(charge) {
            let found = self.dispatch_hook(Some("initStickyBomb"), ms, |m, sim, ctx| {
                m.as_sticky_bomb_mut()
                    .map(|f| f.init_sticky_bomb(sim, ctx, target, bomber))
                    .is_some()
            });
            if found == Ok(true) {
                break;
            }
        }
    }
    fn sticky_bomb_detonate(&mut self, charge: ObjectSlot) -> Bool {
        for ms in self.behavior_slots(charge) {
            let found = self.dispatch_hook(Some("detonate"), ms, |m, sim, ctx| {
                m.as_sticky_bomb_mut()
                    .map(|f| f.detonate(sim, ctx))
                    .is_some()
            });
            if found == Ok(true) {
                return TRUE;
            }
        }
        FALSE
    }
    fn transfer_sticky_bombs(&mut self, from: ObjectId, to: ObjectId) {
        for slot in self.world_object_slots() {
            if self.object_is_kind_of(slot, KindOfType::Mine) == FALSE {
                continue;
            }
            for ms in self.behavior_slots(slot) {
                let found = self.dispatch_hook(Some("retarget"), ms, |m, _, _| {
                    m.as_sticky_bomb_mut()
                        .map(|f| f.retarget(from, to))
                        .is_some()
                });
                if found == Ok(true) {
                    break;
                }
            }
        }
    }
    fn check_and_detonate_booby_trap(&mut self, owner: ObjectSlot, victim: ObjectSlot) -> Bool {
        self.detonate_booby_trap(owner, Some(victim))
    }
    fn do_special_power_at_object(&mut self, owner: ObjectSlot, template_id: UnsignedInt, target: ObjectSlot, command_options: UnsignedInt, forced: Bool) {
        self.special_power_at_object(owner, template_id, target, command_options, forced);
    }
    fn special_power_start_recharge(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) {
        if let Some(ms) = self.find_special_power_module(owner, template_id) {
            let _ = self.dispatch_hook(Some("startPowerRecharge"), ms, |m, sim, ctx| {
                if let Some(sp) = m.as_special_power_mut() {
                    sp.start_power_recharge(sim, ctx);
                }
            });
        }
    }
    fn special_power_mark_triggered(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) {
        if let Some(ms) = self.find_special_power_module(owner, template_id) {
            let _ = self.dispatch_hook(Some("markSpecialPowerTriggered"), ms, |m, sim, ctx| {
                if let Some(sp) = m.as_special_power_mut() {
                    sp.mark_special_power_triggered(sim, ctx, None);
                }
            });
        }
    }
    fn on_special_power_creation(&mut self, owner: ObjectSlot) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::SPECIAL_POWER))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_hook(Some("onSpecialPowerCreation"), ms, |m, sim, ctx| {
                if let Some(sp) = m.as_special_power_mut() {
                    sp.on_special_power_creation(sim, ctx);
                }
            });
        }
    }
    fn set_special_model_condition_state(
        &mut self,
        owner: ObjectSlot,
        flag: ModelConditionFlagType,
        frames: UnsignedInt,
    ) {
        let dur = if frames == 0 { 1 } else { frames };
        let until = self.world.frame.saturating_add(dur);
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.clear_special_model_condition_states();
            obj.set_model_condition_state(flag);
            obj.special_model_condition_until = until;
        }
        self.trigger_smc_helper(owner, until);
    }
    fn trigger_damage_fx(
        &mut self,
        damage_fx_name: &str,
        damage_type: DamageType,
        damage_amount: Real,
        source: ObjectId,
        victim: ObjectSlot,
    ) {
        let victim_id = self
            .world
            .objects
            .id_of(victim)
            .unwrap_or(ObjectId::INVALID);
        self.world.triggered_damage_fx.push((
            damage_fx_name.to_owned(),
            damage_type,
            damage_amount,
            source,
            victim_id,
        ));
    }
    fn trigger_smc_helper(&mut self, owner: ObjectSlot, when: UnsignedInt) {
        let Some(hs) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.smc_helper_slot)
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("sleepUntil"), hs, |m, sim, ctx| {
            if let Some(h) = m.as_helper_mut() {
                h.sleep_until(sim, ctx, when);
            }
        });
    }
    fn grant_stealth(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.stealth_granted.insert(id);
        }
        self.set_status(owner, ObjectStatusType::CanStealth);
    }
    fn shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
    ) -> UnsignedInt {
        let now = self.world.frame;
        self.player_of_team_mut(team_id).map_or(now, |p| {
            p.get_or_start_special_power_ready_frame(template_id, now)
        })
    }
    fn special_power_module_ready(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) -> Option<(Bool, UnsignedInt)> {
        let module = self.find_special_power_module(owner, template_id)?;
        self.dispatch_hook(Some("isReady"), module, |m, sim, ctx| {
            m.as_special_power_mut()
                .map(|sp| (sp.is_ready(sim, ctx), sp.get_ready_frame(sim, ctx)))
        })
        .ok()
        .flatten()
    }
    fn receive_temporary_stealth_grant(&mut self, owner: ObjectSlot, frames: UnsignedInt) {
        self.receive_stealth_grant(owner, TRUE, frames);
    }
    fn sabotage_power(&mut self, team_id: TeamId, frames: UnsignedInt) {
        let until = self.world.frame.wrapping_add(frames);
        if let Some(p) = self.controlling_player(team_id) {
            if let Some(player) = self.world.players.player_mut(p) {
                player.energy.set_power_sabotaged_till_frame(until);
            }
            // `SabotagePowerPlantCrateCollide::executeCrateBehavior`.
            self.on_power_brown_out_change(p, TRUE);
        }
    }
    fn pause_special_power(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
        pause: Bool,
    ) {
        let Some(ms) = self.find_special_power_module(owner, template_id) else {
            return;
        };
        if self.world.modules.is_executing(ms) {
            let _ = self
                .world
                .modules
                .push_deferred_op(ms, DeferredSelfOp::SpecialPowerPause { pause });
        } else {
            let _ = self.dispatch_hook(Some("pauseCountdown"), ms, |m, sim, ctx| {
                if let Some(sp) = m.as_special_power_mut() {
                    sp.pause_countdown(sim, ctx, pause);
                }
            });
        }
    }
    fn unpause_special_power(&mut self, owner: ObjectSlot, template_id: UnsignedInt) {
        let now = self.world.frame;
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::SPECIAL_POWER))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let (match_ok, sidecar_starts_ready) = if let Some(p) = self.world.modules.payload(ms) {
                let ctx = self.world.modules.meta(ms).context(ms);
                let ok = p
                    .as_special_power()
                    .is_some_and(|sp| sp.is_module_for_power(self, ctx, template_id) != FALSE);
                (ok, FALSE)
            } else {
                match self.world.modules.sidecar(ms) {
                    ModuleSidecar::SpecialPower {
                        template_id: tid,
                        starts_ready,
                        ..
                    } if tid == template_id => (true, starts_ready),
                    _ => (false, FALSE),
                }
            };
            if match_ok {
                if self.world.modules.is_executing(ms) {
                    let _ = self
                        .world
                        .modules
                        .push_deferred_op(ms, DeferredSelfOp::SpecialPowerPause { pause: FALSE });
                    if sidecar_starts_ready != FALSE {
                        let _ = self
                            .world
                            .modules
                            .push_deferred_op(ms, DeferredSelfOp::SpecialPowerSetReadyFrame(now));
                    }
                } else {
                    let _ = self.dispatch_hook(Some("pauseCountdown"), ms, |m, sim, ctx| {
                        if let Some(sp) = m.as_special_power_mut() {
                            sp.pause_countdown(sim, ctx, FALSE);
                            if sp.starts_ready(sim, ctx) != FALSE {
                                let cur = sim.frame();
                                sp.set_ready_frame(sim, ctx, cur);
                            }
                        }
                    });
                }
            }
        }
    }
    fn reset_special_power_timer(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
    ) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::SPECIAL_POWER))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let match_ok = if template_id == 0 {
                true
            } else if let Some(p) = self.world.modules.payload(ms) {
                let ctx = self.world.modules.meta(ms).context(ms);
                p.as_special_power()
                    .is_some_and(|sp| sp.is_module_for_power(self, ctx, template_id) != FALSE)
            } else {
                matches!(
                    self.world.modules.sidecar(ms),
                    ModuleSidecar::SpecialPower { template_id: tid, .. } if tid == template_id
                )
            };
            if match_ok {
                if self.world.modules.is_executing(ms) {
                    let _ = self
                        .world
                        .modules
                        .push_deferred_op(ms, DeferredSelfOp::SpecialPowerSetReadyFrame(u32::MAX));
                } else {
                    let _ = self.dispatch_hook(Some("startPowerRecharge"), ms, |m, sim, ctx| {
                        if let Some(sp) = m.as_special_power_mut() {
                            sp.start_power_recharge(sim, ctx);
                        }
                    });
                }
            }
        }
    }
    fn express_shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
        frame: UnsignedInt,
    ) {
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.express_special_power_ready_frame(template_id, frame);
        }
    }
    fn reset_shared_special_power_ready_frame(
        &mut self,
        team_id: TeamId,
        template_id: UnsignedInt,
    ) -> UnsignedInt {
        let reload = self
            .rules
            .special_power_store
            .find_special_power_template_by_id(template_id)
            .map_or(0, |t| t.reload_time());
        let now = self.world.frame;
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.reset_or_start_special_power_ready_frame(template_id, now, reload);
        }
        self.shared_special_power_ready_frame(team_id, template_id)
    }
    fn notify_special_power_triggered(
        &mut self,
        team_id: TeamId,
        power_name: &str,
        obj_id: ObjectId,
    ) {
        self.world
            .special_power_triggered_events
            .push((team_id, power_name.to_owned(), obj_id));
    }
    fn notify_special_power_complete(
        &mut self,
        obj_id: ObjectId,
        sp_type: SpecialPowerType,
    ) {
        self.world
            .special_power_completed_events
            .push((obj_id, sp_type));
    }
    fn update_public_timer(
        &mut self,
        owner: ObjectSlot,
        template_id: UnsignedInt,
        ready_frame: UnsignedInt,
        add: Bool,
    ) {
        if let Some(obj_id) = self.world.objects.id_of(owner) {
            self.world
                .public_timer_events
                .push((obj_id, template_id, ready_frame, add));
        }
    }
    fn notify_special_power_completion(&mut self, owner: ObjectSlot) -> Bool {
        let die = self.world.objects.get(owner).and_then(|o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::DIE))
                .map(|&(s, _)| s)
                .find(|&s| {
                    self.world.modules.payload(s).is_some_and(|m| {
                        m.as_any()
                            .is_some_and(|a| a.is::<SpecialPowerCompletionDie>())
                    })
                })
        });
        let Some(die) = die else { return FALSE };
        let _ = self.dispatch_hook(Some("notifyScriptEngine"), die, |m, sim, ctx| {
            if let Some(d) = m.as_die_mut() {
                d.notify_script_engine(sim, ctx);
            }
        });
        TRUE
    }
    fn trigger_dam_break(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.dam_break_events.push(id);
        }
    }
    fn trigger_special_ability(
        &mut self,
        owner: ObjectSlot,
        target: Option<ObjectSlot>,
        loc: Option<&Coord3D>,
    ) {
        let owner_id = self.world.objects.id_of(owner).unwrap_or(ObjectId::INVALID);
        let target_id = target.and_then(|s| self.world.objects.id_of(s));
        self.world
            .special_ability_events
            .push((owner_id, target_id, loc.copied()));
    }
    fn trigger_cleanup_area(&mut self, owner: ObjectSlot, loc: &Coord3D, range: Real) {
        let Some(id) = self.world.objects.id_of(owner) else {
            return;
        };
        self.world.cleanup_area_events.push((id, *loc));
        let modules: Vec<ModuleSlot> = self
            .world
            .objects
            .get(owner)
            .map_or_else(Vec::new, |o| o.behaviors.iter().map(|&(m, _)| m).collect());
        for ms in modules {
            let done = self.dispatch_hook(Some("setCleanupAreaParameters"), ms, |m, sim, _| {
                let hazard = m.as_any_mut().and_then(|a| {
                    a.downcast_mut::<crate::modules::update::cleanup_hazard_update::CleanupHazardUpdate>()
                });
                hazard
                    .map(|h| h.set_cleanup_area_parameters(sim, owner, loc, range))
                    .is_some()
            });
            if done == Ok(true) {
                break;
            }
        }
    }
    fn trigger_baikonur_launch(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.baikonur_launch_events.push(id);
        }
    }
    fn set_special_power_creator(&mut self, owner: ObjectSlot, creator_id: ObjectId) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::DIE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_hook(Some("setCreator"), ms, |m, _, _| {
                if let Some(d) = m.as_die_mut() {
                    d.set_creator(creator_id);
                }
            });
        }
    }
    fn mark_stealth_detected(&mut self, owner: ObjectSlot, frames: UnsignedInt) {
        let Some(obj) = self.world.objects.get(owner) else {
            return;
        };
        let obj_id = obj.id;
        let stealth_slot = obj.stealth_slot;
        self.world.stealth_detected_events.push((obj_id, frames));
        if let Some(ss) = stealth_slot {
            let _ = self.dispatch_hook(Some("markAsDetected"), ss, |m, sim, ctx| {
                if let Some(st) = m.as_stealth_mut() {
                    st.mark_as_detected(sim, ctx, frames);
                }
            });
        }
    }
    fn receive_stealth_grant(
        &mut self,
        owner: ObjectSlot,
        active: Bool,
        frames: UnsignedInt,
    ) {
        let Some((obj_id, Some(ss))) = self
            .world
            .objects
            .get(owner)
            .map(|o| (o.id, o.stealth_slot))
        else {
            return;
        };
        if active != FALSE {
            self.world.stealth_granted.insert(obj_id);
        }
        let _ = self.dispatch_hook(Some("receiveGrant"), ss, |m, sim, ctx| {
            if let Some(st) = m.as_stealth_mut() {
                st.receive_grant(sim, ctx, active, frames);
            }
        });
    }
    fn record_vehicle_disguised(&mut self, owner: ObjectSlot) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if let Some(academy) = self.academy(team) {
            academy.record_vehicle_disguised();
        }
    }
    fn stealth_allowed_to_stealth(&mut self, owner: ObjectSlot) -> Bool {
        let Some(ss) = self.world.objects.get(owner).and_then(|o| o.stealth_slot) else {
            return FALSE;
        };
        self.dispatch_hook(Some("allowedToStealth"), ss, |m, sim, ctx| {
            m.as_stealth_mut()
                .map_or(FALSE, |st| st.allowed_to_stealth(sim, ctx, owner))
        })
        .unwrap_or(FALSE)
    }
    fn stealth_disguise_as_object(
        &mut self,
        owner: ObjectSlot,
        target: Option<ObjectSlot>,
    ) {
        let Some(ss) = self.world.objects.get(owner).and_then(|o| o.stealth_slot) else {
            return;
        };
        let _ = self.dispatch_hook(Some("disguiseAsObject"), ss, |m, sim, ctx| {
            if let Some(st) = m.as_stealth_mut() {
                st.disguise_as_object(sim, ctx, target);
            }
        });
    }
    fn set_stealth_detector_enabled(&mut self, owner: ObjectSlot, enabled: Bool) {
        for ms in self.behavior_slots(owner) {
            let found = self.dispatch_hook(Some("setSdEnabled"), ms, |m, sim, ctx| {
                m.as_stealth_detector_mut()
                    .map(|f| f.set_sd_enabled(sim, ctx, enabled))
                    .is_some()
            });
            if found == Ok(true) {
                break;
            }
        }
    }
}
