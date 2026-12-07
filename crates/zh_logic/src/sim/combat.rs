//! Damage, healing, weapon, projectile and crush methods of `SimContext`.
//!
//! Declares and implements `CombatView` / `CombatApi`, this topic's part of `SimView` / `SimApi`.

use super::Observation;
use super::{armor_set_flags_from_u8, weapon_set_model_condition, SimContext};
use crate::arena::{DeferredSelfOp, FacetMask, ModuleSidecar, ModuleSlot, ObjectSlot};
use crate::combat::armor::Armor;
use crate::combat::damage::DamageInfo;
use crate::combat::firing_tracker::FiredWeaponInfo;
use crate::gamelogic::global_data::{BodyDamageType, WeaponBonusConditionType};
use crate::modules::update::ai_update::ProjectileCall;
use crate::modules::update::physics_update::{self};
use crate::modules::update::projectile_stream_update::ProjectileStreamUpdate;
use crate::modules::{CommandSourceType, MaxHealthChangeType};
use crate::object::weapon_set::{self, CanAttackResult, WeaponLockType, WeaponSlotType};
use crate::rules::combat_types::{
    is_subdual_damage, ArmorSetFlags, ArmorSetType, DamageType, WeaponSetType, WeaponStatus,
};
use crate::rules::disabled_types::DisabledType;
use crate::rules::kind_of::KindOfType;
use crate::rules::model_state::ModelConditionFlagType;
use crate::rules::object_status_types::{ObjectStatusMaskType, ObjectStatusType};
use zh_common::math::{div_safe_f32, Coord3D};
use zh_common::types::{Bool, Int, ObjectId, Real, Relationship, TeamId, UnsignedInt, FALSE, TRUE};
use crate::object::weapon_effects::WeaponStoreState;
use crate::sim::prelude::*;

impl SimContext {
    /// `Object::isAbleToAttack`.
    pub(super) fn is_able_to_attack(&self, owner: ObjectSlot) -> bool {
        let Some(me) = self.world.objects.get(owner) else {
            return false;
        };
        let status = |s: ObjectStatusType| me.status.test(s.as_i32()) != FALSE;
        let kind = |k: KindOfType| self.object_is_kind_of(owner, k) != FALSE;
        let disabled = |d: DisabledType| me.is_disabled_by_type(d) != FALSE;
        if status(ObjectStatusType::NoAttack) {
            return false;
        }
        if let Some(container) = me.container(|c| self.world.objects.generation(c)) {
            if self.object_has_contain(container) != FALSE
                && self.contain_is_passenger_allowed_to_fire(container, me.id) == FALSE
            {
                return false;
            }
        }
        if status(ObjectStatusType::UnderConstruction)
            || status(ObjectStatusType::Sold)
            || disabled(DisabledType::Subdued)
        {
            return false;
        }

        if kind(KindOfType::PortableStructure) || kind(KindOfType::SpawnsAreTheWeapons) {
            if disabled(DisabledType::Hacked) || disabled(DisabledType::Emp) {
                return false;
            }
            // A stinger soldier is subdued with its site.
            if kind(KindOfType::Infantry) {
                let slaver = me
                    .slaved_slot
                    .and_then(|ms| self.world.modules.payload(ms)?.as_slaved_update())
                    .map(|slaved| slaved.get_slaver_id())
                    .and_then(|id| self.world.objects.slot_by_id(id))
                    .and_then(|slot| self.world.objects.get(slot));
                if slaver.is_some_and(|o| o.is_disabled_by_type(DisabledType::Subdued) != FALSE) {
                    return false;
                }
            }
        }

        let ai = me
            .ai_slot
            .and_then(|ms| self.world.modules.payload(ms)?.as_ai());
        // Every weapon on a disabled turret means no attack.
        if let Some(ai) = ai {
            if !kind(KindOfType::CanAttack) {
                let mut any_weapon = false;
                let mut any_enabled = false;
                for slot in [
                    WeaponSlotType::Primary,
                    WeaponSlotType::Secondary,
                    WeaponSlotType::Tertiary,
                ] {
                    if me.weapon_set.get_weapon_in_weapon_slot(slot).is_none() {
                        continue;
                    }
                    any_weapon = true;
                    if ai.is_weapon_slot_enabled(slot) != FALSE {
                        any_enabled = true;
                        break;
                    }
                }
                if any_weapon && !any_enabled {
                    return false;
                }
            }
        }

        if kind(KindOfType::CanAttack) || status(ObjectStatusType::CanAttack) {
            return true;
        }
        if self.object_has_contain(owner) != FALSE
            && self.contain_is_passenger_allowed_to_fire(owner, me.id) != FALSE
            && self.contain_count(owner) > 0
        {
            return true;
        }
        if me.ai_slot.is_some() && me.weapon_set.has_any_weapon() != FALSE {
            return true;
        }
        let slaves_attack = me
            .spawn_slot
            .and_then(|ms| self.world.modules.payload(ms)?.as_spawn_behavior())
            .is_some_and(|spawn| spawn.can_any_slaves_attack(self) != FALSE);
        if slaves_attack {
            return true;
        }
        me.thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .is_some_and(|t| t.is_enter_guard() != FALSE)
    }

    /// The end of `Object::defect`: whatever is parked here defects too, and every
    /// mine this object produced changes team, in world list order.
    pub(super) fn defect_parked_and_mines(
        &mut self,
        owner: ObjectSlot,
        new_team: TeamId,
        detection_frames: UnsignedInt,
    ) {
        if let Some(ps) = self.world.objects.get(owner).and_then(|o| o.parking_slot) {
            let _ = self.dispatch_parking(ps, |pp, sim, ctx| {
                pp.defect_all_parked_units(sim, ctx, new_team, detection_frames);
            });
        }
        let Some(id) = self.world.objects.id_of(owner) else {
            return;
        };
        let objects: Vec<ObjectSlot> = self.world.objects.world_iter().collect();
        for mine in objects {
            if self.object_is_kind_of(mine, KindOfType::Mine) != FALSE
                && self
                    .world
                    .objects
                    .get(mine)
                    .is_some_and(|o| o.producer_id == id)
            {
                self.set_object_team(mine, new_team);
            }
        }
    }

    /// The mine scan of `Object::setStatus`: enemy mines in the way detonate, all
    /// others are removed.
    pub(super) fn clear_mines_under(&mut self, owner: ObjectSlot) {
        let Some((pos, geometry, angle)) = self.world.objects.get(owner).map(|o| {
            (
                *o.thing.get_position(),
                o.geometry.clone(),
                o.thing.get_orientation(),
            )
        }) else {
            return;
        };
        for them in self.find_potential_collisions(&pos, &geometry, angle, FALSE) {
            if self.object_is_kind_of(them, KindOfType::Mine) == FALSE {
                continue;
            }
            if self.player_relationship(owner, them) == Relationship::Enemies {
                crate::modules::contain::open_contain::kill_object(
                    self,
                    them,
                    DamageType::Unresistable,
                    crate::rules::DeathType::Normal,
                );
            } else {
                self.destroy_object(them);
            }
        }
    }

    /// Routes damage through `target`'s `BodyFacet`, handling same-slot re-entrancy via
    /// armor/scalar/subdual adjustment, [`ModuleSidecar::Body`] immediate sync, and typed
    /// [`DeferredSelfOp`] queueing.
    pub fn attempt_damage_on(&mut self, target: ObjectSlot, dmg: &mut DamageInfo) {
        self.attempt_body_damage(target, dmg);
        self.apply_shock_wave(target, dmg);
        self.radar_object_damaged(target, dmg);
    }

    /// The shock wave half of `Object::attemptDamage`: units on the ground are thrown.
    pub(super) fn apply_shock_wave(&mut self, target: ObjectSlot, dmg: &DamageInfo) {
        let input = &dmg.input;
        if !(input.shock_wave_amount > 0.0 && input.shock_wave_radius > 0.0) {
            return;
        }
        let airborne = self
            .world
            .objects
            .get(target)
            .is_none_or(|o| o.status.test(ObjectStatusType::AirborneTarget.as_i32()) != FALSE);
        if airborne
            || self.has_physics(target) == FALSE
            || self.object_is_kind_of(target, KindOfType::Projectile) != FALSE
        {
            return;
        }
        let ratio = input.shock_wave_vector.length() / input.shock_wave_radius;
        // `min(1.0f, ratio)`.
        let from_center = if 1.0 < ratio { 1.0 } else { ratio };
        let taper = from_center * (1.0 - input.shock_wave_taper_off);
        let mut force = input.shock_wave_vector;
        force.normalize();
        force.scale(input.shock_wave_amount * (1.0 - taper));
        force.z = force.length();
        physics_update::apply_shock(self, target, &force);
        physics_update::apply_random_rotation(self, target);
        physics_update::set_stunned(self, target);
        self.set_model_condition_state(target, ModelConditionFlagType::StunnedFlailing);
    }

    pub(super) fn attempt_body_damage(&mut self, target: ObjectSlot, dmg: &mut DamageInfo) {
        let Some(body_slot) = self.world.objects.get(target).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(body_slot) {
            let effectively_dead = self
                .world
                .objects
                .get(target)
                .is_none_or(|o| o.is_effectively_dead() != FALSE);
            if effectively_dead {
                return;
            }
            if let ModuleSidecar::Body {
                mut health,
                max_health,
                prev_health: _,
                initial_health,
                damage_scalar,
                mut damage_state,
                front_crushed,
                back_crushed,
                indestructible,
                mut current_subdual_damage,
                subdued,
                last_damage_ts,
                last_damage_source,
                last_healing_ts,
                armor_set_bits,
            } = self.world.modules.sidecar(body_slot)
            {
                if indestructible != FALSE {
                    return;
                }
                if dmg.input.damage_type == DamageType::Healing {
                    return;
                }
                let armor_flags = armor_set_flags_from_u8(armor_set_bits);
                let mut amount = self.adjust_damage_by_armor(
                    target,
                    &armor_flags,
                    dmg.input.damage_type,
                    dmg.input.amount,
                );
                if is_subdual_damage(dmg.input.damage_type.as_i32()) {
                    current_subdual_damage += amount;
                    #[cfg(not(feature = "retail-crc"))]
                    if current_subdual_damage < 0.0 {
                        current_subdual_damage = 0.0;
                    }
                    self.world.modules.set_sidecar(
                        body_slot,
                        ModuleSidecar::Body {
                            health,
                            max_health,
                            prev_health: health,
                            initial_health,
                            damage_scalar,
                            damage_state,
                            front_crushed,
                            back_crushed,
                            indestructible,
                            current_subdual_damage,
                            subdued,
                            last_damage_ts,
                            last_damage_source,
                            last_healing_ts,
                            armor_set_bits,
                        },
                    );
                    let _ = self
                        .world
                        .modules
                        .push_deferred_op(body_slot, DeferredSelfOp::AddSubdualDamage(amount));
                    return;
                }
                if !matches!(
                    dmg.input.damage_type,
                    DamageType::Status | DamageType::KillPilot | DamageType::KillGarrisoned
                ) {
                    if dmg.input.damage_type != DamageType::Unresistable {
                        amount *= damage_scalar;
                    }
                    if amount > 0.0 || dmg.input.kill != FALSE {
                        let applied = if dmg.input.kill != FALSE {
                            health
                        } else {
                            amount
                        };
                        let prev_health = health;
                        health -= applied;
                        if health < 0.0 {
                            health = 0.0;
                        }
                        if health > max_health && max_health > 0.0 {
                            health = max_health;
                        }
                        if health <= 0.0 {
                            damage_state = BodyDamageType::Rubble.as_i32() as u8;
                        }
                        self.world.modules.set_sidecar(
                            body_slot,
                            ModuleSidecar::Body {
                                health,
                                max_health,
                                prev_health,
                                initial_health,
                                damage_scalar,
                                damage_state,
                                front_crushed,
                                back_crushed,
                                indestructible,
                                current_subdual_damage,
                                subdued,
                                last_damage_ts,
                                last_damage_source,
                                last_healing_ts,
                                armor_set_bits,
                            },
                        );
                        let _ = self.world.modules.push_deferred_op(
                            body_slot,
                            DeferredSelfOp::ApplyAdjustedDamage {
                                amount: applied,
                                damage_type: dmg.input.damage_type.as_i32() as u8,
                                death_type: dmg.input.death_type.as_i32() as u8,
                                damage_fx_override: dmg.input.damage_fx_override.as_i32() as u8,
                                damage_status_type: dmg.input.damage_status_type.as_i32() as u8,
                                kill: dmg.input.kill,
                                source_id: dmg.input.source_id,
                                source_player_mask: dmg.input.source_player_mask,
                            },
                        );
                    }
                }
            }
            return;
        }

        if let Some(p) = self.world.modules.payload(body_slot) {
            let sc = p.sync_sidecar();
            if sc != ModuleSidecar::None {
                self.world.modules.set_sidecar(body_slot, sc);
            }
        }
        let _ = self.dispatch_hook(Some("attemptDamage"), body_slot, |m, sim, ctx| {
            if let Some(body) = m.as_body_mut() {
                body.attempt_damage(sim, ctx, dmg);
            }
        });
    }

    /// Routes healing through `target`'s `BodyFacet`.
    pub fn attempt_healing_on(&mut self, target: ObjectSlot, healing: &mut DamageInfo) {
        let Some(body_slot) = self.world.objects.get(target).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(body_slot) {
            let amount = healing.input.amount;
            if amount > 0.0 {
                let _ = self.world.modules.push_deferred_op(
                    body_slot,
                    DeferredSelfOp::ChangeHealth {
                        delta: amount,
                        change_type: 0,
                    },
                );
            }
            return;
        }
        if let Some(p) = self.world.modules.payload(body_slot) {
            let sc = p.sync_sidecar();
            if sc != ModuleSidecar::None {
                self.world.modules.set_sidecar(body_slot, sc);
            }
        }
        let _ = self.dispatch_hook(Some("attemptHealing"), body_slot, |m, sim, ctx| {
            if let Some(body) = m.as_body_mut() {
                body.attempt_healing(sim, ctx, healing);
            }
        });
    }

    /// `m_weaponSet.updateWeaponSet(this)`.
    pub(super) fn update_weapon_set(&mut self, owner: ObjectSlot) {
        let frame = self.world.frame;
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let set = obj
            .thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .and_then(|t| t.find_weapon_template_set(&obj.weapon_set_flags));
        if let Some(set) = set {
            obj.weapon_set.update_weapon_set(set, frame);
        }
    }

    /// `WeaponSet::weaponSetOnWeaponBonusChange`.
    pub(super) fn weapon_set_on_weapon_bonus_change(&mut self, owner: ObjectSlot) {
        for wslot in [
            WeaponSlotType::Primary,
            WeaponSlotType::Secondary,
            WeaponSlotType::Tertiary,
        ] {
            crate::object::weapon_fire::on_weapon_bonus_change(self, owner, wslot);
        }
    }

    pub(super) fn select_and_trigger_slow_death(
        &mut self,
        owner: ObjectSlot,
        caller_slot: Option<ModuleSlot>,
        caller_applicable: Bool,
        caller_prob: Int,
        dmg: &DamageInfo,
    ) -> Bool {
        let beh_slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::SLOW_DEATH))
                .map(|&(s, _)| s)
                .collect()
        });
        let mut total: Int = 0;
        let mut applicable = Vec::new();
        for &ms in &beh_slots {
            if caller_slot == Some(ms) {
                if caller_applicable != FALSE {
                    total = total.wrapping_add(caller_prob);
                    applicable.push((ms, caller_prob));
                }
            } else if let Ok(Some(w)) =
                self.dispatch_hook(Some("isDieApplicable"), ms, |m, sim, ctx| {
                    let sd = m.as_slow_death()?;
                    if sd.is_die_applicable(sim, ctx, dmg) != FALSE {
                        Some(sd.get_probability_modifier(sim, ctx, dmg))
                    } else {
                        None
                    }
                })
            {
                total = total.wrapping_add(w);
                applicable.push((ms, w));
            }
        }
        if total <= 0 {
            return FALSE;
        }
        let mut roll = self.rng_logic_int(1, total);
        for (ms, w) in applicable {
            roll = roll.wrapping_sub(w);
            if roll <= 0 {
                if caller_slot == Some(ms) {
                    return TRUE;
                }
                let _ = self.dispatch_hook(Some("beginSlowDeath"), ms, |m, sim, ctx| {
                    if let Some(sd) = m.as_slow_death_mut() {
                        sd.begin_slow_death(sim, ctx, dmg);
                    }
                });
                return FALSE;
            }
        }
        FALSE
    }
}

/// The `SimView` queries about damage, healing, weapons, projectiles and crushing.
pub trait CombatView {
    /// `Object::isAbleToAttack`.
    fn object_is_able_to_attack(&self, owner: ObjectSlot) -> Bool;
    fn get_subdual_damage_heal_rate(&self, owner: ObjectSlot) -> UnsignedInt;
    fn get_subdual_damage_heal_amount(&self, owner: ObjectSlot) -> Real;
    fn has_any_subdual_damage(&self, owner: ObjectSlot) -> Bool;
    /// The condition flags `Weapon::computeBonus` reads: the object's own, plus its
    /// container's when that container passes weapon bonuses to passengers.
    fn weapon_bonus_condition_flags(&self, owner: ObjectSlot) -> UnsignedInt;
    /// `Object::isReloadTimeShared`.
    fn is_reload_time_shared(&self, owner: ObjectSlot) -> Bool;
    /// `Drawable::getBarrelCount`.
    fn weapon_barrel_count(&self, owner: ObjectSlot, wslot: WeaponSlotType) -> Int;
    /// `Object::getLastShotFiredFrame`.
    fn last_shot_fired_frame(&self, owner: ObjectSlot) -> UnsignedInt;
    fn adjust_damage_by_armor(
        &self,
        target: ObjectSlot,
        armor_set_flags: &ArmorSetFlags,
        damage_type: DamageType,
        amount: Real,
    ) -> Real;
    /// `wouldIgnite` of the owner's `FlammableUpdate`; `FALSE` without one.
    fn object_would_ignite(&self, owner: ObjectSlot) -> Bool;
    fn object_health_ratio(&self, owner: ObjectSlot) -> Real;
    fn object_max_health(&self, owner: ObjectSlot) -> Real;
    /// `BodyModuleInterface::getPreviousHealth`.
    fn object_previous_health(&self, owner: ObjectSlot) -> Real;
    /// `BodyModuleInterface::getCurrentSubdualDamageAmount`.
    fn object_current_subdual_damage(&self, owner: ObjectSlot) -> Real;
    /// `BodyModuleInterface::getHealth`.
    fn object_health(&self, owner: ObjectSlot) -> Real;
    /// `BodyModuleInterface::getDamageState`.
    fn object_body_damage_state(&self, owner: ObjectSlot) -> BodyDamageType;
    fn object_can_crush(&self, crusher: ObjectSlot, victim: ObjectSlot) -> Bool;
    /// `Object::estimateDamage`: what the body says the damage would do.
    fn estimate_object_damage(&self, owner: ObjectSlot, damage: &DamageInfo) -> Real;
    /// `Object::getNumConsecutiveShotsFiredAtTarget`.
    fn consecutive_shots_at_target(&self, owner: ObjectSlot, victim: Option<ObjectSlot>) -> Int;
    fn object_crusher_level(&self, owner: ObjectSlot) -> Int;
    fn object_crushable_level(&self, owner: ObjectSlot) -> Int;
    /// `getLastDamageInfo()->in.m_sourceID` and `getLastDamageTimestamp` of the body.
    fn object_last_damage(&self, owner: ObjectSlot) -> Option<(ObjectId, UnsignedInt)>;
    /// `out.m_noEffect` of the body's last damage.
    fn object_last_damage_had_no_effect(&self, owner: ObjectSlot) -> Bool;
    /// `ProjectileUpdateInterface::projectileGetLauncherID`, if it has that interface.
    fn projectile_launcher_id(&self, projectile: ObjectSlot) -> Option<ObjectId>;
    /// `BodyModuleInterface::getFrontCrushed` and `getBackCrushed`.
    fn object_crushed_ends(&self, owner: ObjectSlot) -> (Bool, Bool);
    /// `*getBodyModule()->getLastDamageTimestamp()`.
    fn object_last_damage_timestamp(&self, owner: ObjectSlot) -> Option<UnsignedInt>;
    /// `getWeaponInWeaponSlot(slot)->getLastShotFrame()`.
    fn weapon_slot_last_shot_frame(&self, owner: ObjectSlot, slot: usize) -> Option<UnsignedInt>;
    /// `Object::getAbleToAttackSpecificObject`. An entry in
    /// `SimWorld::attack_abilities` answers instead.
    fn able_to_attack_specific_object(
        &self,
        owner: ObjectSlot,
        attack_type: UnsignedInt,
        target: ObjectSlot,
        cmd_source: CommandSourceType,
    ) -> CanAttackResult;
    /// `Object::getAbleToUseWeaponAgainstTarget`. An entry in
    /// `SimWorld::attack_abilities` answers instead.
    fn able_to_use_weapon_against_target(
        &self,
        owner: ObjectSlot,
        attack_type: UnsignedInt,
        victim: Option<ObjectSlot>,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) -> CanAttackResult;
    /// The damage type of `BodyModuleInterface::getLastDamageInfo`. `None` is the
    /// null pointer of a body that keeps none.
    fn object_last_damage_type(&self, owner: ObjectSlot) -> Option<DamageType>;
    /// `ScriptEngine::adjustToppleDirection`.
    fn adjust_topple_direction(&self, owner: ObjectSlot, direction: &mut Coord3D);
}

/// The `SimApi` calls about damage, healing, weapons, projectiles and crushing.
pub trait CombatApi {
    /// `Drawable::getProjectileLaunchOffset`; `None` without a drawable's models.
    fn projectile_launch_offset(
        &mut self,
        owner: ObjectSlot,
        wslot: WeaponSlotType,
        barrel: Int,
        turret: crate::combat::WhichTurretType,
    ) -> Option<crate::object::model_bones::ProjectileLaunch>;
    /// `BodyModuleInterface::applyDamageScalar`.
    fn apply_damage_scalar(&mut self, owner: ObjectSlot, scalar: Real);
    /// `ThePlayerList->getNeutralPlayer()->getAcademyStats()->recordVehicleSniped`.
    fn record_vehicle_sniped(&mut self);
    /// Applies a shared reload time to every weapon in the owner's weapon set.
    fn share_weapon_reload(&mut self, owner: ObjectSlot, when: UnsignedInt, status: WeaponStatus);
    fn attempt_damage(&mut self, target: ObjectSlot, dmg: &mut DamageInfo);
    fn attempt_healing(&mut self, target: ObjectSlot, healing: &mut DamageInfo);
    fn attempt_healing_from_sole_benefactor(
        &mut self,
        target: ObjectSlot,
        amount: Real,
        source: ObjectId,
        duration: UnsignedInt,
    ) -> Bool;
    fn dispatch_on_damage(&mut self, owner: ObjectSlot, dmg: &mut DamageInfo);
    /// `BodyModuleInterface::internalChangeHealth` on the owner's body.
    fn body_internal_change_health(&mut self, owner: ObjectSlot, delta: Real);
    /// `setScootParms` on the first `LandMineInterface` module of the owner.
    fn set_land_mine_scoot_parms(&mut self, owner: ObjectSlot, start: &Coord3D, end: &Coord3D);
    /// `AutoHealBehavior::stopHealing` on the owner's first `AutoHealBehavior`.
    fn stop_auto_healing(&mut self, owner: ObjectSlot);
    /// `attempt_damage` by a module on its own owner. A module cannot be called back while it
    /// executes: this returns the owner's status when the `onDamage` loop reached `watch`.
    fn attempt_damage_watching(
        &mut self,
        target: ObjectSlot,
        dmg: &mut DamageInfo,
        watch: ModuleSlot,
    ) -> Option<ObjectStatusMaskType>;
    /// `tryToIgnite` on the owner's `FlammableUpdate`, if it has one.
    fn try_to_ignite(&mut self, owner: ObjectSlot);
    /// `startFireSpreading` on the owner's `FireSpreadUpdate`, if it has one.
    fn start_fire_spreading(&mut self, owner: ObjectSlot);
    /// `BodyModuleInterface::setAflame`, which only rebuilds client effects.
    fn set_body_aflame(&mut self, owner: ObjectSlot, setting: Bool);
    fn dispatch_on_healing(&mut self, owner: ObjectSlot, dmg: &mut DamageInfo);
    fn dispatch_on_body_damage_state_change(
        &mut self,
        owner: ObjectSlot,
        dmg: &DamageInfo,
        old_state: BodyDamageType,
        new_state: BodyDamageType,
    );
    fn record_attacked_by(&mut self, victim: ObjectSlot, attacker: ObjectId);
    fn notify_subdual_damage(&mut self, owner: ObjectSlot, amount: Real);
    fn lock_weapon_slot(
        &mut self,
        owner: ObjectSlot,
        weapon_slot: WeaponSlotType,
        lock_type: WeaponLockType,
    ) -> Bool;
    fn notify_bone_fx_damage_state_change(
        &mut self,
        owner: ObjectSlot,
        old_state: BodyDamageType,
        new_state: BodyDamageType,
    );
    fn set_weapon_bonus_condition(
        &mut self,
        owner: ObjectSlot,
        cond: WeaponBonusConditionType,
    );
    fn clear_weapon_bonus_condition(
        &mut self,
        owner: ObjectSlot,
        cond: WeaponBonusConditionType,
    );
    /// `GameClient::addScorch`; drawing only, so the call is just recorded.
    fn add_scorch(&mut self, pos: &Coord3D, radius: Real);
    fn trigger_status_damage(
        &mut self,
        owner: ObjectSlot,
        status: ObjectStatusType,
        duration: Real,
    );
    fn trigger_subdual_damage(&mut self, owner: ObjectSlot, amount: Real);
    fn trigger_defection(
        &mut self,
        owner: ObjectSlot,
        detection_frames: UnsignedInt,
        with_fx: Bool,
    );
    fn trigger_temp_weapon_bonus(
        &mut self,
        owner: ObjectSlot,
        bonus_type: WeaponBonusConditionType,
        duration: UnsignedInt,
    );
    fn trigger_weapon_status(&mut self, owner: ObjectSlot);
    fn trigger_repulsor(&mut self, owner: ObjectSlot, until_frame: UnsignedInt);
    fn trigger_slow_death(&mut self, owner: ObjectSlot, dmg: &DamageInfo);
    fn set_armor_set_flag(&mut self, owner: ObjectSlot, flag: ArmorSetType, set: Bool);
    fn set_weapon_set_flag(&mut self, owner: ObjectSlot, flag: WeaponSetType, set: Bool);
    fn set_max_health(
        &mut self,
        owner: ObjectSlot,
        new_max: Real,
        change_type: MaxHealthChangeType,
    );
    /// `FiringTracker::shotFired` of the owner's tracker.
    fn notify_firing_tracker_shot_fired(
        &mut self,
        owner: ObjectSlot,
        fired: &FiredWeaponInfo,
        victim: ObjectId,
    );
    /// What a `DAMAGE_DISARM` shot does to `victim`: a land mine is disarmed, any
    /// other mine or trap destroyed, and the academy told.
    fn disarm_weapon_victim(&mut self, source: ObjectSlot, victim: ObjectSlot);
    /// Notes a shot where `Weapon::privateFireWeapon` calls `fireWeaponTemplate`. `detonation`
    /// carries the bonus flags of a projectile's warhead. `FALSE` means the template is not to
    /// be run: differential suites whose oracle replaces `fireWeaponTemplate` ask for that.
    fn record_weapon_fire(
        &mut self,
        owner: ObjectSlot,
        weapon_name: &str,
        target: Option<ObjectSlot>,
        target_pos: &Coord3D,
        detonation: Option<UnsignedInt>,
    ) -> Bool;
    /// The delayed damage queue and historic damage of `WeaponStore`.
    fn weapon_store_state(&mut self) -> &mut WeaponStoreState;
    /// `ProjectileStreamUpdate::setPosition` then `addProjectile` on `stream`.
    fn add_to_projectile_stream(
        &mut self,
        stream: ObjectSlot,
        source_pos: &Coord3D,
        source_id: ObjectId,
        projectile_id: ObjectId,
        victim_id: ObjectId,
        victim_pos: &Coord3D,
    );
    fn apply_cash_bounty_percent(&mut self, team_id: TeamId, percent: Real);
    fn set_crushed(&mut self, owner: ObjectSlot, front: Option<Bool>, back: Option<Bool>);
    fn set_demoralized(&mut self, owner: ObjectSlot, frames: UnsignedInt);
    /// `BodyModuleInterface::setDamageState`.
    fn set_body_damage_state(&mut self, owner: ObjectSlot, new_state: BodyDamageType);
    /// `ProjectileUpdateInterface::projectileHandleCollision`.
    fn projectile_handle_collision(&mut self, owner: ObjectSlot, other: Option<ObjectSlot>)
        -> Bool;
    fn launch_projectile(
        &mut self,
        proj: ObjectSlot,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        launcher: ObjectSlot,
        wslot: WeaponSlotType,
        weapon_name: &str,
        barrel: Int,
        exhaust_name: &str,
    );
    /// `ProjectileUpdateInterface::projectileFireAtObjectOrPosition` of a projectile
    /// that a transport drops. `FALSE`, and nothing done, for an object that is not
    /// a projectile.
    fn fire_projectile(
        &mut self,
        proj: ObjectSlot,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        weapon_name: &str,
        exhaust_name: &str,
    ) -> Bool;
    fn report_missile_to_countermeasures(&mut self, target: ObjectSlot, missile: ObjectSlot);
    /// `Object::calculateCountermeasureToDivertTo`: asked of the victim.
    fn calculate_countermeasure_to_divert_to(&mut self, victim: ObjectSlot) -> ObjectId;
    /// `CountermeasuresBehaviorInterface::reloadCountermeasures` of the object, if any.
    fn reload_countermeasures(&mut self, owner: ObjectSlot);
    /// `ProjectileUpdateInterface::projectileNowJammed`.
    fn projectile_now_jammed(&mut self, projectile: ObjectSlot);
    fn divert_projectile_to_target(&mut self, missile: ObjectSlot, frames: UnsignedInt);
    fn notify_bridge_tower_damage(&mut self, bridge_slot: ObjectSlot, dmg: &mut DamageInfo);
    /// `getBodyModule()->setIndestructible`.
    fn set_body_indestructible(&mut self, owner: ObjectSlot, indestructible: Bool);
    fn record_mine_detonation(&mut self, mine_id: ObjectId, trigger_id: ObjectId);
    fn trigger_slow_death_with_caller(
        &mut self,
        owner: ObjectSlot,
        caller_slot: ModuleSlot,
        caller_applicable: Bool,
        caller_prob: Int,
        dmg: &DamageInfo,
    ) -> Bool;
    /// `BodyModuleInterface::setInitialHealth`.
    fn set_initial_health(&mut self, owner: ObjectSlot, initial_percent: Int);
    /// `BodyModuleInterface::evaluateVisualCondition`.
    fn body_evaluate_visual_condition(&mut self, owner: ObjectSlot);
    /// `Object::topple`.
    fn topple_object(
        &mut self,
        owner: ObjectSlot,
        direction: &Coord3D,
        speed: Real,
        options: UnsignedInt,
    );
}

impl CombatView for SimContext {
    fn object_is_able_to_attack(&self, owner: ObjectSlot) -> Bool {
        // An entry in `attack_abilities` answers where a test sets one; without one the
        // object is asked.
        self.world
            .objects
            .id_of(owner)
            .and_then(|id| self.world.attack_abilities.get(&id))
            .map_or_else(
                || Bool::from(self.is_able_to_attack(owner)),
                |entry| entry.able,
            )
    }
    fn get_subdual_damage_heal_rate(&self, owner: ObjectSlot) -> UnsignedInt {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0;
        };
        if let Some(body) = self.world.modules.payload(bs).and_then(|m| m.as_body()) {
            return body.get_subdual_damage_heal_rate();
        }
        if !self.world.modules.is_alive(bs) {
            return 0;
        }
        let data_id = self.world.modules.meta(bs).template_data_id;
        self.rules
            .module_data_store
            .get(data_id)
            .map_or(0, |d| d.subdual_damage_heal_rate())
    }
    fn get_subdual_damage_heal_amount(&self, owner: ObjectSlot) -> Real {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        if let Some(body) = self.world.modules.payload(bs).and_then(|m| m.as_body()) {
            return body.get_subdual_damage_heal_amount();
        }
        if !self.world.modules.is_alive(bs) {
            return 0.0;
        }
        let data_id = self.world.modules.meta(bs).template_data_id;
        self.rules
            .module_data_store
            .get(data_id)
            .map_or(0.0, |d| d.subdual_damage_heal_amount())
    }
    fn has_any_subdual_damage(&self, owner: ObjectSlot) -> Bool {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return FALSE;
        };
        if let Some(body) = self.world.modules.payload(bs).and_then(|m| m.as_body()) {
            return body.has_any_subdual_damage();
        }
        match self.world.modules.sidecar(bs) {
            ModuleSidecar::Body {
                current_subdual_damage,
                ..
            } => Bool::from(current_subdual_damage > 0.0),
            _ => FALSE,
        }
    }
    fn weapon_bonus_condition_flags(&self, owner: ObjectSlot) -> UnsignedInt {
        let Some(obj) = self.world.objects.get(owner) else {
            return 0;
        };
        let mut flags = obj.weapon_bonus_condition;
        if let Some(container) = obj
            .container(|c| self.world.objects.generation(c))
            .and_then(|c| self.world.objects.get(c))
        {
            if container.contain_passes_weapon_bonus != FALSE {
                flags |= container.weapon_bonus_condition;
            }
        }
        flags
    }
    fn is_reload_time_shared(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .map_or(FALSE, |o| o.weapon_set.is_shared_reload_time())
    }
    fn weapon_barrel_count(&self, owner: ObjectSlot, wslot: WeaponSlotType) -> Int {
        let Some(object) = self.world.objects.get(owner) else {
            return 0;
        };
        let slot = wslot.as_i32() as usize;
        match object.weapon_barrel_count[slot] {
            0 => crate::object::model_bones::object_bones(&self.rules, object)
                .map_or(0, |b| b.barrel_count(slot)),
            set => set,
        }
    }
    fn last_shot_fired_frame(&self, owner: ObjectSlot) -> UnsignedInt {
        self.world.objects.get(owner).map_or(0, |o| {
            o.weapon_set
                .weapons
                .iter()
                .flatten()
                .fold(0, |recent, w| recent.max(w.last_fire_frame))
        })
    }
    fn adjust_damage_by_armor(
        &self,
        target: ObjectSlot,
        armor_set_flags: &ArmorSetFlags,
        damage_type: DamageType,
        amount: Real,
    ) -> Real {
        let Some(obj) = self.world.objects.get(target) else {
            return amount;
        };
        let Some(tmpl) = obj
            .thing
            .template_override()
            .get_final(&self.rules.thing_factory)
        else {
            return amount;
        };
        let armor_tmpl = tmpl
            .find_armor_template_set(armor_set_flags)
            .and_then(|set| set.get_armor_template());
        Armor::new(armor_tmpl).adjust_damage(damage_type, amount)
    }
    fn object_would_ignite(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|obj| {
                obj.behaviors.iter().find_map(|&(ms, _)| {
                    self.world
                        .modules
                        .payload(ms)
                        .and_then(|m| m.as_flammable())
                })
            })
            .map_or(FALSE, |f| f.would_ignite())
    }
    fn object_health_ratio(&self, owner: ObjectSlot) -> Real {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        if let Some(b) = self.world.modules.payload(bs).and_then(|p| p.as_body()) {
            return div_safe_f32(b.get_health(), b.get_max_health());
        }
        match self.world.modules.sidecar(bs) {
            ModuleSidecar::Body {
                health, max_health, ..
            } => div_safe_f32(health, max_health),
            _ => 0.0,
        }
    }
    fn object_max_health(&self, owner: ObjectSlot) -> Real {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        if let Some(b) = self.world.modules.payload(bs).and_then(|p| p.as_body()) {
            return b.get_max_health();
        }
        match self.world.modules.sidecar(bs) {
            ModuleSidecar::Body { max_health, .. } => max_health,
            _ => 0.0,
        }
    }
    fn object_previous_health(&self, owner: ObjectSlot) -> Real {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        if let Some(b) = self.world.modules.payload(bs).and_then(|p| p.as_body()) {
            return b.get_previous_health();
        }
        // The body is out of its slot while it dispatches its own death.
        match self.world.modules.sidecar(bs) {
            ModuleSidecar::Body { prev_health, .. } => prev_health,
            _ => 0.0,
        }
    }
    fn object_current_subdual_damage(&self, owner: ObjectSlot) -> Real {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        if let Some(b) = self.world.modules.payload(bs).and_then(|p| p.as_body()) {
            return b.get_current_subdual_damage();
        }
        match self.world.modules.sidecar(bs) {
            ModuleSidecar::Body {
                current_subdual_damage,
                ..
            } => current_subdual_damage,
            _ => 0.0,
        }
    }
    fn object_health(&self, owner: ObjectSlot) -> Real {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        if let Some(b) = self.world.modules.payload(bs).and_then(|p| p.as_body()) {
            return b.get_health();
        }
        match self.world.modules.sidecar(bs) {
            ModuleSidecar::Body { health, .. } => health,
            _ => 0.0,
        }
    }
    fn object_body_damage_state(&self, owner: ObjectSlot) -> BodyDamageType {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.body_slot)
            .and_then(|bs| self.world.modules.payload(bs))
            .and_then(|p| p.as_body())
            .map_or(BodyDamageType::Pristine, |b| b.get_damage_state())
    }
    fn object_can_crush(&self, crusher: ObjectSlot, victim: ObjectSlot) -> Bool {
        let Some(oc) = self.world.objects.get(crusher) else {
            return FALSE;
        };
        if self.world.objects.get(victim).is_none() {
            return FALSE;
        }
        // An unmanned vehicle crushes nobody; its riders were just booted out around it.
        if oc.is_disabled_by_type(DisabledType::Unmanned) != FALSE {
            return FALSE;
        }
        // Order matters: whether the crusher considers the victim an ally.
        if self.player_relationship(crusher, victim) == Relationship::Allies {
            return FALSE;
        }
        let level = self.object_crusher_level(crusher) as u8;
        let crushable = self.object_crushable_level(victim) as u8;
        Bool::from(level != 0 && level > crushable)
    }
    fn estimate_object_damage(&self, owner: ObjectSlot, damage: &DamageInfo) -> Real {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return 0.0;
        };
        let context = self.world.modules.meta(ms).context(ms);
        self.world
            .modules
            .payload(ms)
            .and_then(|m| m.as_body())
            .map_or(0.0, |body| body.estimate_damage(self, context, damage))
    }
    fn consecutive_shots_at_target(
        &self,
        owner: ObjectSlot,
        victim: Option<ObjectSlot>,
    ) -> Int {
        let victim = victim.and_then(|v| self.world.objects.id_of(v));
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.firing_tracker_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_firing_tracker())
            .map_or(0, |t| t.get_num_consecutive_shots_at_victim(victim))
    }
    fn object_crusher_level(&self, owner: ObjectSlot) -> Int {
        self.world
            .objects
            .get(owner)
            .and_then(|o| {
                o.thing
                    .template_override()
                    .get_final(&self.rules.thing_factory)
                    .map(|t| t.get_crusher_level() as Int)
            })
            .unwrap_or(0)
    }
    fn object_crushable_level(&self, owner: ObjectSlot) -> Int {
        self.world
            .objects
            .get(owner)
            .and_then(|o| {
                o.thing
                    .template_override()
                    .get_final(&self.rules.thing_factory)
                    .map(|t| t.get_crushable_level() as Int)
            })
            .unwrap_or(0)
    }
    fn object_last_damage(&self, owner: ObjectSlot) -> Option<(ObjectId, UnsignedInt)> {
        let bs = self.world.objects.get(owner)?.body_slot?;
        let Some(body) = self.world.modules.payload(bs).and_then(|p| p.as_body()) else {
            // The body is out of its slot while it dispatches its own death.
            return match self.world.modules.sidecar(bs) {
                ModuleSidecar::Body {
                    last_damage_source,
                    last_damage_ts,
                    ..
                } => Some((last_damage_source, last_damage_ts)),
                _ => None,
            };
        };
        let source = body.get_last_damage_info()?.input.source_id;
        Some((source, body.get_last_damage_timestamp()?))
    }
    fn object_last_damage_had_no_effect(&self, owner: ObjectSlot) -> Bool {
        let info = || {
            let bs = self.world.objects.get(owner)?.body_slot?;
            let body = self.world.modules.payload(bs)?.as_body()?;
            Some(body.get_last_damage_info()?.output.no_effect)
        };
        info().unwrap_or(FALSE)
    }
    fn projectile_launcher_id(&self, projectile: ObjectSlot) -> Option<ObjectId> {
        let ms = self.world.objects.get(projectile)?.projectile_slot?;
        let module = self.world.modules.payload(ms)?;
        module
            .as_projectile()
            .map(|p| p.projectile_get_launcher_id())
    }
    fn object_crushed_ends(&self, owner: ObjectSlot) -> (Bool, Bool) {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.body_slot)
            .and_then(|bs| self.world.modules.payload(bs))
            .and_then(|m| m.as_body())
            .map_or((FALSE, FALSE), |b| {
                (b.get_front_crushed(), b.get_back_crushed())
            })
    }
    fn object_last_damage_timestamp(&self, owner: ObjectSlot) -> Option<UnsignedInt> {
        let bs = self.world.objects.get(owner)?.body_slot?;
        self.world.modules.payload(bs)?.as_body()?.get_last_damage_timestamp()
    }
    fn weapon_slot_last_shot_frame(&self, owner: ObjectSlot, slot: usize) -> Option<UnsignedInt> {
        let weapon = self.world.objects.get(owner)?.weapon_set.weapons.get(slot)?;
        weapon.as_ref().map(|w| w.last_fire_frame)
    }
    fn able_to_attack_specific_object(
        &self,
        owner: ObjectSlot,
        attack_type: UnsignedInt,
        target: ObjectSlot,
        cmd_source: CommandSourceType,
    ) -> CanAttackResult {
        match self.scripted_attack_ability(owner) {
            Some(entry) => entry.specific_object,
            None => weapon_set::able_to_attack_specific_object(
                self,
                owner,
                attack_type,
                target,
                cmd_source,
            ),
        }
    }
    fn able_to_use_weapon_against_target(
        &self,
        owner: ObjectSlot,
        attack_type: UnsignedInt,
        victim: Option<ObjectSlot>,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) -> CanAttackResult {
        match self.scripted_attack_ability(owner) {
            Some(entry) => entry.weapon_against_target,
            None => weapon_set::able_to_use_weapon_against_target(
                self,
                owner,
                attack_type,
                victim,
                pos,
                cmd_source,
            ),
        }
    }
    fn object_last_damage_type(&self, owner: ObjectSlot) -> Option<DamageType> {
        let obj = self.world.objects.get(owner)?;
        match self.world.modules.payload(obj.body_slot?) {
            Some(body) => Some(body.as_body()?.get_last_damage_info()?.input.damage_type),
            // The body is running (a death inside its own damage handling).
            None => obj.body_last_damage_type,
        }
    }
    fn adjust_topple_direction(&self, owner: ObjectSlot, direction: &mut Coord3D) {
        let scripted = self
            .world
            .objects
            .id_of(owner)
            .and_then(|id| self.world.script_topple_directions.get(&id));
        if let Some(&scripted) = scripted {
            *direction = scripted;
            direction.normalize();
        }
    }
}

impl CombatApi for SimContext {
    fn projectile_launch_offset(
        &mut self,
        owner: ObjectSlot,
        wslot: WeaponSlotType,
        barrel: Int,
        turret: crate::combat::WhichTurretType,
    ) -> Option<crate::object::model_bones::ProjectileLaunch> {
        let object = self.world.objects.get(owner)?;
        let bones = crate::object::model_bones::object_bones(&self.rules, object)?;
        Some(bones.projectile_launch_offset(
            wslot.as_i32() as usize,
            barrel,
            turret,
            &mut self.world.attach_bone_offsets,
        ))
    }
    fn apply_damage_scalar(&mut self, owner: ObjectSlot, scalar: Real) {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(ms) {
            let _ = self
                .world
                .modules
                .push_deferred_op(ms, DeferredSelfOp::ApplyDamageScalar(scalar));
            return;
        }
        let _ = self.dispatch_hook(Some("applyDamageScalar"), ms, |m, _, _| {
            if let Some(body) = m.as_body_mut() {
                body.apply_damage_scalar(scalar);
            }
        });
    }
    fn record_vehicle_sniped(&mut self) {
        let neutral = self.world.neutral_team_id;
        if let Some(academy) = self.academy(neutral) {
            academy.record_vehicle_sniped();
        }
    }
    fn share_weapon_reload(
        &mut self,
        owner: ObjectSlot,
        when: UnsignedInt,
        status: WeaponStatus,
    ) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            for w in obj.weapon_set.weapons.iter_mut().flatten() {
                w.set_possible_next_shot_frame(when);
                w.status = status;
            }
        }
    }
    fn attempt_damage(&mut self, target: ObjectSlot, dmg: &mut DamageInfo) {
        self.attempt_damage_on(target, dmg);
    }
    fn attempt_healing(&mut self, target: ObjectSlot, healing: &mut DamageInfo) {
        self.attempt_healing_on(target, healing);
    }
    fn attempt_healing_from_sole_benefactor(
        &mut self,
        target: ObjectSlot,
        amount: Real,
        source: ObjectId,
        duration: UnsignedInt,
    ) -> Bool {
        if source == ObjectId::INVALID {
            return FALSE;
        }
        let now = self.world.frame;
        let Some(obj) = self.world.objects.get_mut(target) else {
            return FALSE;
        };
        if now > obj.sole_healing_benefactor_expiration_frame
            || obj.sole_healing_benefactor_id == source
        {
            obj.sole_healing_benefactor_id = source;
            obj.sole_healing_benefactor_expiration_frame = now.saturating_add(duration);
            let mut healing = DamageInfo::default();
            healing.input.damage_type = DamageType::Healing;
            healing.input.death_type = crate::rules::combat_types::DeathType::NoneType;
            healing.input.source_id = source;
            healing.input.amount = amount;
            self.attempt_healing_on(target, &mut healing);
            TRUE
        } else {
            FALSE
        }
    }
    fn dispatch_on_damage(&mut self, owner: ObjectSlot, dmg: &mut DamageInfo) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::DAMAGE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let status = self.world.objects.get(owner).map(|o| o.status.clone());
            if let Some((watch, seen)) = self.world.damage_watch.as_mut() {
                if *watch == ms {
                    *seen = status;
                }
            }
            let _ = self.dispatch_hook(Some("onDamage"), ms, |m, sim, ctx| {
                if let Some(d) = m.as_damage_mut() {
                    d.on_damage(sim, ctx, dmg);
                }
            });
        }
        if dmg.output.actual_damage_clipped != 0.0 {
            if let Some(id) = self.world.objects.id_of(owner) {
                self.client.on_damage(id, dmg.output.actual_damage_clipped);
            }
        }
    }
    fn body_internal_change_health(&mut self, owner: ObjectSlot, delta: Real) {
        let Some(body_slot) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        let _ = self.dispatch_hook(Some("internalChangeHealth"), body_slot, |m, sim, ctx| {
            if let Some(body) = m.as_body_mut() {
                body.internal_change_health(sim, ctx, delta);
            }
        });
    }
    fn set_land_mine_scoot_parms(
        &mut self,
        owner: ObjectSlot,
        start: &Coord3D,
        end: &Coord3D,
    ) {
        for ms in self.behavior_slots(owner) {
            let mut handled = false;
            let _ = self.dispatch_hook(Some("setScootParms"), ms, |m, sim, ctx| {
                if let Some(f) = m.as_land_mine_mut() {
                    f.set_scoot_parms(sim, ctx, start, end);
                    handled = true;
                }
            });
            if handled {
                break;
            }
        }
    }
    fn stop_auto_healing(&mut self, owner: ObjectSlot) {
        for ms in self.behavior_slots(owner) {
            let mut handled = false;
            let _ = self.dispatch_hook(Some("stopHealing"), ms, |m, sim, ctx| {
                if let Some(f) = m.as_auto_heal_mut() {
                    f.stop_healing(sim, ctx);
                    handled = true;
                }
            });
            if handled {
                break;
            }
        }
    }
    fn attempt_damage_watching(
        &mut self,
        target: ObjectSlot,
        dmg: &mut DamageInfo,
        watch: ModuleSlot,
    ) -> Option<ObjectStatusMaskType> {
        let outer = self.world.damage_watch.replace((watch, None));
        self.attempt_damage_on(target, dmg);
        std::mem::replace(&mut self.world.damage_watch, outer).and_then(|(_, status)| status)
    }
    fn try_to_ignite(&mut self, owner: ObjectSlot) {
        let found = self.world.objects.get(owner).and_then(|obj| {
            obj.behaviors.iter().map(|&(ms, _)| ms).find(|&ms| {
                self.world
                    .modules
                    .payload(ms)
                    .is_some_and(|m| m.as_flammable().is_some())
            })
        });
        if let Some(ms) = found {
            let _ = self.dispatch_hook(Some("tryToIgnite"), ms, |m, sim, ctx| {
                if let Some(f) = m.as_flammable_mut() {
                    f.try_to_ignite(sim, ctx);
                }
            });
        }
    }
    fn start_fire_spreading(&mut self, owner: ObjectSlot) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors.iter().map(|&(ms, _)| ms).collect()
        });
        for ms in slots {
            let mut handled = false;
            let _ = self.dispatch_hook(Some("startFireSpreading"), ms, |m, sim, ctx| {
                if let Some(f) = m.as_fire_spread_mut() {
                    f.start_fire_spreading(sim, ctx);
                    handled = true;
                }
            });
            if handled {
                break;
            }
        }
    }
    fn set_body_aflame(&mut self, owner: ObjectSlot, setting: Bool) {
        // A body that is executing is skipped: the call changes nothing in the simulation.
        if let Some(body) = self.world.objects.get(owner).and_then(|o| o.body_slot) {
            let _ = self.dispatch_hook(Some("setAflame"), body, |m, sim, ctx| {
                if let Some(b) = m.as_body_mut() {
                    b.set_aflame(sim, ctx, setting);
                }
            });
        }
    }
    fn dispatch_on_healing(&mut self, owner: ObjectSlot, dmg: &mut DamageInfo) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::DAMAGE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_hook(Some("onHealing"), ms, |m, sim, ctx| {
                if let Some(d) = m.as_damage_mut() {
                    d.on_healing(sim, ctx, dmg);
                }
            });
        }
    }
    fn dispatch_on_body_damage_state_change(
        &mut self,
        owner: ObjectSlot,
        dmg: &DamageInfo,
        old_state: BodyDamageType,
        new_state: BodyDamageType,
    ) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::DAMAGE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_hook(Some("onBodyDamageStateChange"), ms, |m, sim, ctx| {
                if let Some(d) = m.as_damage_mut() {
                    d.on_body_damage_state_change(sim, ctx, dmg, old_state, new_state);
                }
            });
        }
        if let Some(id) = self.world.objects.id_of(owner) {
            self.client.on_body_damage_state_change(id, new_state);
        }
    }
    fn record_attacked_by(&mut self, victim: ObjectSlot, attacker: ObjectId) {
        if attacker == ObjectId::INVALID {
            return;
        }
        let Some(victim_team) = self.world.objects.get(victim).map(|o| o.team_id) else {
            return;
        };
        let Some(atk_slot) = self.world.objects.slot_by_id(attacker) else {
            return;
        };
        let Some(atk_team) = self.world.objects.get(atk_slot).map(|o| o.team_id) else {
            return;
        };
        // `Player::setAttackedBy`.
        let atk_player = self.player_index_for_team(atk_team);
        let frame = self.world.frame;
        let Some(victim) = self.player_of_team_mut(victim_team) else {
            return;
        };
        if let Some(by) = usize::try_from(atk_player)
            .ok()
            .and_then(|at| victim.attacked_by.get_mut(at))
        {
            *by = true;
        }
        victim.attacked_frame = frame;
    }
    fn notify_subdual_damage(&mut self, owner: ObjectSlot, amount: Real) {
        let Some(hs) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.subdual_damage_helper_slot)
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("notifySubdualDamage"), hs, |m, sim, ctx| {
            if let Some(h) = m.as_helper_mut() {
                h.notify_subdual_damage(sim, ctx, amount);
            }
        });
    }
    fn lock_weapon_slot(
        &mut self,
        owner: ObjectSlot,
        weapon_slot: WeaponSlotType,
        lock_type: WeaponLockType,
    ) -> Bool {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return FALSE;
        };
        obj.weapon_set.set_weapon_lock(weapon_slot, lock_type)
    }
    fn notify_bone_fx_damage_state_change(
        &mut self,
        owner: ObjectSlot,
        old_state: BodyDamageType,
        new_state: BodyDamageType,
    ) {
        let bone_fx_key = self.rules.name_keys.name_to_key("BoneFXUpdate");
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::UPDATE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let is_bfx = self
                .world
                .modules
                .payload(ms)
                .is_some_and(|p| p.module_name_key() == bone_fx_key);
            if is_bfx {
                let _ = self.dispatch_hook(Some("changeBodyDamageState"), ms, |m, sim, ctx| {
                    if let Some(upd) = m.as_update_mut() {
                        upd.change_body_damage_state(sim, ctx, old_state, new_state);
                    }
                });
            }
        }
    }
    fn set_weapon_bonus_condition(
        &mut self,
        owner: ObjectSlot,
        cond: WeaponBonusConditionType,
    ) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let old = obj.weapon_bonus_condition;
        obj.set_weapon_bonus_condition(cond);
        if old != obj.weapon_bonus_condition {
            self.weapon_set_on_weapon_bonus_change(owner);
        }
    }
    fn clear_weapon_bonus_condition(
        &mut self,
        owner: ObjectSlot,
        cond: WeaponBonusConditionType,
    ) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        let old = obj.weapon_bonus_condition;
        obj.clear_weapon_bonus_condition(cond);
        if old != obj.weapon_bonus_condition {
            self.weapon_set_on_weapon_bonus_change(owner);
        }
    }
    fn add_scorch(&mut self, pos: &Coord3D, radius: Real) {
        self.world.scorches.push((*pos, radius));
    }
    fn trigger_status_damage(
        &mut self,
        owner: ObjectSlot,
        status: ObjectStatusType,
        duration: Real,
    ) {
        let Some(hs) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.status_damage_helper_slot)
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("doStatusDamage"), hs, |m, sim, ctx| {
            if let Some(h) = m.as_helper_mut() {
                h.do_status_damage(sim, ctx, status, duration);
            }
        });
    }
    fn trigger_subdual_damage(&mut self, owner: ObjectSlot, amount: Real) {
        self.notify_subdual_damage(owner, amount);
    }
    fn trigger_defection(
        &mut self,
        owner: ObjectSlot,
        detection_frames: UnsignedInt,
        with_fx: Bool,
    ) {
        let Some(hs) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.defection_helper_slot)
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("startDefectionTimer"), hs, |m, sim, ctx| {
            if let Some(h) = m.as_helper_mut() {
                h.start_defection_timer(sim, ctx, detection_frames, with_fx);
            }
        });
    }
    fn trigger_temp_weapon_bonus(
        &mut self,
        owner: ObjectSlot,
        bonus_type: WeaponBonusConditionType,
        duration: UnsignedInt,
    ) {
        let Some(hs) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.temp_weapon_bonus_helper_slot)
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("doTempWeaponBonus"), hs, |m, sim, ctx| {
            if let Some(h) = m.as_helper_mut() {
                h.do_temp_weapon_bonus(sim, ctx, bonus_type, duration);
            }
        });
    }
    fn trigger_weapon_status(&mut self, owner: ObjectSlot) {
        let now = self.world.frame;
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.adjust_model_condition_for_weapon_status(now);
        }
    }
    fn trigger_repulsor(&mut self, owner: ObjectSlot, until_frame: UnsignedInt) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.status.set(ObjectStatusType::Repulsor.as_i32(), 1);
        }
        let Some(hs) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.repulsor_helper_slot)
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("sleepUntil"), hs, |m, sim, ctx| {
            if let Some(h) = m.as_helper_mut() {
                h.sleep_until(sim, ctx, until_frame);
            }
        });
    }
    fn trigger_slow_death(&mut self, owner: ObjectSlot, dmg: &DamageInfo) {
        let _ = self.select_and_trigger_slow_death(owner, None, FALSE, 0, dmg);
    }
    fn set_armor_set_flag(&mut self, owner: ObjectSlot, flag: ArmorSetType, set: Bool) {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(bs) {
            if let ModuleSidecar::Body {
                health,
                max_health,
                prev_health,
                initial_health,
                damage_scalar,
                damage_state,
                front_crushed,
                back_crushed,
                indestructible,
                current_subdual_damage,
                subdued,
                last_damage_ts,
                last_damage_source,
                last_healing_ts,
                mut armor_set_bits,
            } = self.world.modules.sidecar(bs)
            {
                let bit = flag.as_i32();
                if (0..8).contains(&bit) {
                    if set != FALSE {
                        armor_set_bits |= 1u8 << bit;
                    } else {
                        armor_set_bits &= !(1u8 << bit);
                    }
                }
                self.world.modules.set_sidecar(
                    bs,
                    ModuleSidecar::Body {
                        health,
                        max_health,
                        prev_health,
                        initial_health,
                        damage_scalar,
                        damage_state,
                        front_crushed,
                        back_crushed,
                        indestructible,
                        current_subdual_damage,
                        subdued,
                        last_damage_ts,
                        last_damage_source,
                        last_healing_ts,
                        armor_set_bits,
                    },
                );
            }
            let _ = self
                .world
                .modules
                .push_deferred_op(bs, DeferredSelfOp::SetArmorSetFlag { flag, set });
            return;
        }
        let _ = self.dispatch_hook(Some("setArmorSetFlag"), bs, |m, _, _| {
            if let Some(b) = m.as_body_mut() {
                if set != FALSE {
                    b.set_armor_set_flag(flag);
                } else {
                    b.clear_armor_set_flag(flag);
                }
            }
        });
    }
    fn set_weapon_set_flag(
        &mut self,
        owner: ObjectSlot,
        flag: WeaponSetType,
        set: Bool,
    ) {
        let has_drawable = self.world.objects.is_in_world_list(owner);
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.weapon_set_flags
                .set(flag.as_i32(), i32::from(set != FALSE));
            // `Object::setWeaponSetFlag` mirrors the flag onto the drawable.
            if let Some(condition) = weapon_set_model_condition(flag).filter(|_| has_drawable) {
                if set != FALSE {
                    obj.set_model_condition_state(condition);
                } else {
                    obj.clear_model_condition_state(condition);
                }
            }
        }
        self.update_weapon_set(owner);
    }
    fn set_max_health(
        &mut self,
        owner: ObjectSlot,
        new_max: Real,
        change_type: MaxHealthChangeType,
    ) {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(bs) {
            if let ModuleSidecar::Body {
                mut health,
                max_health: prev_max,
                prev_health: _,
                initial_health: _,
                damage_scalar,
                damage_state,
                front_crushed,
                back_crushed,
                indestructible,
                current_subdual_damage,
                subdued,
                last_damage_ts,
                last_damage_source,
                last_healing_ts,
                armor_set_bits,
            } = self.world.modules.sidecar(bs)
            {
                let prev_health = health;
                match change_type {
                    MaxHealthChangeType::PreserveRatio => {
                        let ratio = div_safe_f32(health, prev_max);
                        health = new_max * ratio;
                    }
                    MaxHealthChangeType::AddCurrentHealthToo => {
                        health += new_max - prev_max;
                    }
                    MaxHealthChangeType::SameCurrentHealth => {}
                    MaxHealthChangeType::FullyHeal => {
                        health = new_max;
                    }
                }
                if health > new_max {
                    health = new_max;
                }
                if health < 0.0 {
                    health = 0.0;
                }
                self.world.modules.set_sidecar(
                    bs,
                    ModuleSidecar::Body {
                        health,
                        max_health: new_max,
                        prev_health,
                        initial_health: new_max,
                        damage_scalar,
                        damage_state,
                        front_crushed,
                        back_crushed,
                        indestructible,
                        current_subdual_damage,
                        subdued,
                        last_damage_ts,
                        last_damage_source,
                        last_healing_ts,
                        armor_set_bits,
                    },
                );
            }
            let _ = self.world.modules.push_deferred_op(
                bs,
                DeferredSelfOp::SetMaxHealth {
                    new_max,
                    change_type: change_type.as_i32() as u8,
                },
            );
            return;
        }
        let _ = self.dispatch_hook(Some("setMaxHealth"), bs, |m, sim, ctx| {
            if let Some(b) = m.as_body_mut() {
                b.set_max_health(sim, ctx, new_max, change_type);
            }
        });
    }
    fn notify_firing_tracker_shot_fired(
        &mut self,
        owner: ObjectSlot,
        fired: &FiredWeaponInfo,
        victim: ObjectId,
    ) {
        let Some(ms) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.firing_tracker_slot)
        else {
            return;
        };
        let _ = self.dispatch_hook(Some("shotFiredBy"), ms, |m, sim, ctx| {
            if let Some(tracker) = m.as_firing_tracker_mut() {
                tracker.shot_fired_by(sim, ctx, fired, victim);
            }
        });
    }
    fn disarm_weapon_victim(&mut self, source: ObjectSlot, victim: ObjectSlot) {
        let mut found = false;
        let land_mine = self
            .world
            .objects
            .get(victim)
            .and_then(|o| o.land_mine_slot);
        if let Some(ms) = land_mine {
            let _ = self.dispatch_hook(Some("disarm"), ms, |m, sim, ctx| {
                if let Some(mine) = m.as_land_mine_mut() {
                    mine.disarm(sim, ctx);
                }
            });
            found = true;
        }
        let is = |sim: &Self, kind| sim.object_is_kind_of(victim, kind) != FALSE;
        if (!found && is(self, KindOfType::Mine))
            || is(self, KindOfType::BoobyTrap)
            || is(self, KindOfType::Demotrap)
        {
            self.destroy_object(victim);
            found = true;
        }
        if let Some(team) = self.world.objects.get(source).map(|o| o.team_id) {
            if found {
                if let Some(academy) = self.academy(team) {
                    academy.record_mine_cleared();
                }
            }
        }
    }
    fn record_weapon_fire(
        &mut self,
        owner: ObjectSlot,
        weapon_name: &str,
        target: Option<ObjectSlot>,
        target_pos: &Coord3D,
        detonation: Option<UnsignedInt>,
    ) -> Bool {
        let owner_id = self.world.objects.id_of(owner).unwrap_or(ObjectId::INVALID);
        match detonation {
            Some(flags) => self.observe(Observation::ProjectileDetonation(
                owner_id,
                weapon_name,
                *target_pos,
                flags,
            )),
            None => {
                let target_id = target.and_then(|s| self.world.objects.id_of(s));
                self.observe(Observation::WeaponFire(
                    owner_id,
                    weapon_name,
                    target_id,
                    *target_pos,
                ));
            }
        }
        Bool::from(!self.world.weapon_templates_stubbed)
    }
    fn weapon_store_state(&mut self) -> &mut WeaponStoreState {
        &mut self.world.weapon_store_state
    }
    fn add_to_projectile_stream(
        &mut self,
        stream: ObjectSlot,
        source_pos: &Coord3D,
        source_id: ObjectId,
        projectile_id: ObjectId,
        victim_id: ObjectId,
        victim_pos: &Coord3D,
    ) {
        let slots: Vec<ModuleSlot> = self
            .world
            .objects
            .get(stream)
            .map_or_else(Vec::new, |o| o.behaviors.iter().map(|&(s, _)| s).collect());
        for ms in slots {
            let found = self.dispatch_hook(Some("setPosition"), ms, |m, sim, ctx| {
                let Some(update) = m
                    .as_any_mut()
                    .and_then(|a| a.downcast_mut::<ProjectileStreamUpdate>())
                else {
                    return false;
                };
                update.set_position(sim, ctx, source_pos);
                update.add_projectile(source_id, projectile_id, victim_id, Some(victim_pos));
                true
            });
            if found == Ok(true) {
                break;
            }
        }
    }
    fn apply_cash_bounty_percent(&mut self, team_id: TeamId, percent: Real) {
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.cash_bounty_percent = percent;
        }
    }
    fn set_crushed(
        &mut self,
        owner: ObjectSlot,
        front: Option<Bool>,
        back: Option<Bool>,
    ) {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        if self.world.modules.is_executing(bs) {
            if let ModuleSidecar::Body {
                health,
                max_health,
                prev_health,
                initial_health,
                damage_scalar,
                damage_state,
                mut front_crushed,
                mut back_crushed,
                indestructible,
                current_subdual_damage,
                subdued,
                last_damage_ts,
                last_damage_source,
                last_healing_ts,
                armor_set_bits,
            } = self.world.modules.sidecar(bs)
            {
                if let Some(f) = front {
                    front_crushed = f;
                }
                if let Some(bk) = back {
                    back_crushed = bk;
                }
                self.world.modules.set_sidecar(
                    bs,
                    ModuleSidecar::Body {
                        health,
                        max_health,
                        prev_health,
                        initial_health,
                        damage_scalar,
                        damage_state,
                        front_crushed,
                        back_crushed,
                        indestructible,
                        current_subdual_damage,
                        subdued,
                        last_damage_ts,
                        last_damage_source,
                        last_healing_ts,
                        armor_set_bits,
                    },
                );
            }
            let _ = self
                .world
                .modules
                .push_deferred_op(bs, DeferredSelfOp::SetCrushed { front, back });
            return;
        }
        let _ = self.dispatch_hook(Some("setFrontCrushed"), bs, |m, _, _| {
            if let Some(b) = m.as_body_mut() {
                if let Some(f) = front {
                    b.set_front_crushed(f);
                }
                if let Some(bk) = back {
                    b.set_back_crushed(bk);
                }
            }
        });
    }
    fn set_demoralized(&mut self, owner: ObjectSlot, frames: UnsignedInt) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.observe(Observation::Demoralized(id, frames));
        }
    }
    fn set_body_damage_state(&mut self, owner: ObjectSlot, new_state: BodyDamageType) {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        let _ = self.dispatch_hook(Some("setDamageState"), bs, |m, sim, ctx| {
            if let Some(b) = m.as_body_mut() {
                b.set_damage_state(sim, ctx, new_state);
            }
        });
    }
    fn projectile_handle_collision(
        &mut self,
        owner: ObjectSlot,
        other: Option<ObjectSlot>,
    ) -> Bool {
        let Some(ms) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.projectile_slot)
        else {
            return FALSE;
        };
        if let Some(handled) = self.call_ai_projectile(ms, &ProjectileCall::Collide(other)) {
            return handled;
        }
        self.dispatch_hook(Some("projectileHandleCollision"), ms, |m, sim, ctx| {
            m.as_projectile_mut()
                .map_or(FALSE, |p| p.projectile_handle_collision(sim, ctx, other))
        })
        .unwrap_or(FALSE)
    }
    fn launch_projectile(
        &mut self,
        proj: ObjectSlot,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        launcher: ObjectSlot,
        wslot: WeaponSlotType,
        weapon_name: &str,
        barrel: Int,
        exhaust_name: &str,
    ) {
        let proj_id = self.world.objects.id_of(proj).unwrap_or(ObjectId::INVALID);
        let victim_id = victim.and_then(|v| self.world.objects.id_of(v));
        self.observe(Observation::ProjectileLaunch(proj_id, victim_id, *victim_pos));

        if let Some(ps) = self.world.objects.get(proj).and_then(|o| o.projectile_slot) {
            let det_name = if weapon_name.is_empty() {
                None
            } else {
                Some(weapon_name)
            };
            let call = ProjectileCall::Launch {
                victim,
                victim_pos: *victim_pos,
                launcher: Some(launcher),
                wslot,
                barrel,
                weapon: det_name,
                exhaust: exhaust_name,
            };
            if self.call_ai_projectile(ps, &call).is_some() {
                return;
            }
            let _ = self.dispatch_hook(Some("projectileLaunchAtObjectOrPosition"), ps, |m, sim, ctx| {
                if let Some(p) = m.as_projectile_mut() {
                    p.projectile_launch_at_object_or_position(
                        sim,
                        ctx,
                        victim,
                        victim_pos,
                        Some(launcher),
                        wslot,
                        barrel,
                        det_name,
                        Some(exhaust_name),
                    );
                }
            });
        }
    }
    fn fire_projectile(
        &mut self,
        proj: ObjectSlot,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        weapon_name: &str,
        exhaust_name: &str,
    ) -> Bool {
        let Some(ps) = self.world.objects.get(proj).and_then(|o| o.projectile_slot) else {
            return FALSE;
        };
        let det_name = if weapon_name.is_empty() {
            None
        } else {
            Some(weapon_name)
        };
        let call = ProjectileCall::Fire {
            victim,
            victim_pos: *victim_pos,
            weapon: det_name,
            exhaust: exhaust_name,
        };
        if self.call_ai_projectile(ps, &call).is_some() {
            return TRUE;
        }
        let _ = self.dispatch_hook(Some("projectileFireAtObjectOrPosition"), ps, |m, sim, ctx| {
            if let Some(p) = m.as_projectile_mut() {
                p.projectile_fire_at_object_or_position(
                    sim,
                    ctx,
                    victim,
                    victim_pos,
                    det_name,
                    Some(exhaust_name),
                );
            }
        });
        TRUE
    }
    fn report_missile_to_countermeasures(
        &mut self,
        target: ObjectSlot,
        missile: ObjectSlot,
    ) {
        let target_id = self
            .world
            .objects
            .id_of(target)
            .unwrap_or(ObjectId::INVALID);
        let missile_id = self
            .world
            .objects
            .id_of(missile)
            .unwrap_or(ObjectId::INVALID);
        self.observe(Observation::CountermeasureReport(target_id, missile_id));
        if let Some(cm_slot) = self
            .world
            .objects
            .get(target)
            .and_then(|o| o.countermeasures_slot)
        {
            let _ = self.dispatch_hook(Some("reportMissileForCountermeasures"), cm_slot, |m, sim, ctx| {
                if let Some(cm) = m.as_countermeasures_mut() {
                    cm.report_missile_for_countermeasures(sim, ctx, missile);
                }
            });
        }
    }
    fn calculate_countermeasure_to_divert_to(&mut self, victim: ObjectSlot) -> ObjectId {
        let Some(ms) = self
            .world
            .objects
            .get(victim)
            .and_then(|o| o.countermeasures_slot)
        else {
            return ObjectId::INVALID;
        };
        self.dispatch_hook(Some("calculateCountermeasureToDivertTo"), ms, |m, sim, ctx| {
            m.as_countermeasures_mut().map_or(ObjectId::INVALID, |cm| {
                cm.calculate_countermeasure_to_divert_to(sim, ctx, victim)
            })
        })
        .unwrap_or(ObjectId::INVALID)
    }
    fn reload_countermeasures(&mut self, owner: ObjectSlot) {
        let slot = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.countermeasures_slot);
        if let Some(ms) = slot {
            let _ = self.dispatch_hook(Some("reloadCountermeasures"), ms, |m, sim, ctx| {
                if let Some(cm) = m.as_countermeasures_mut() {
                    cm.reload_countermeasures(sim, ctx);
                }
            });
        }
    }
    fn projectile_now_jammed(&mut self, projectile: ObjectSlot) {
        let Some(ms) = self
            .world
            .objects
            .get(projectile)
            .and_then(|o| o.projectile_slot)
        else {
            return;
        };
        if self.call_ai_projectile(ms, &ProjectileCall::Jam).is_some() {
            return;
        }
        let _ = self.dispatch_hook(Some("projectileNowJammed"), ms, |m, _, _| {
            if let Some(p) = m.as_projectile_mut() {
                p.projectile_now_jammed();
            }
        });
    }
    fn divert_projectile_to_target(&mut self, missile: ObjectSlot, frames: UnsignedInt) {
        if let Some(ps) = self
            .world
            .objects
            .get(missile)
            .and_then(|o| o.projectile_slot)
        {
            if self
                .call_ai_projectile(ps, &ProjectileCall::Divert(frames))
                .is_some()
            {
                return;
            }
            let _ = self.dispatch_hook(Some("setFramesTillCountermeasureDiversionOccurs"), ps, |m, _, _| {
                if let Some(p) = m.as_projectile_mut() {
                    p.set_frames_till_countermeasure_diversion_occurs(frames);
                }
            });
        }
    }
    fn notify_bridge_tower_damage(
        &mut self,
        bridge_slot: ObjectSlot,
        dmg: &mut DamageInfo,
    ) {
        let Some(bs) = self
            .world
            .objects
            .get(bridge_slot)
            .and_then(|o| o.body_slot)
        else {
            return;
        };
        if self.world.modules.is_executing(bs) {
            return;
        }
        self.attempt_damage_on(bridge_slot, dmg);
    }
    fn set_body_indestructible(&mut self, owner: ObjectSlot, indestructible: Bool) {
        if let Some(body) = self.world.objects.get(owner).and_then(|o| o.body_slot) {
            let _ = self.dispatch_hook(Some("setIndestructible"), body, |m, sim, ctx| {
                if let Some(b) = m.as_body_mut() {
                    b.set_indestructible(sim, ctx, indestructible);
                }
            });
        }
    }
    fn record_mine_detonation(&mut self, mine_id: ObjectId, trigger_id: ObjectId) {
        self.observe(Observation::MineDetonation(mine_id, trigger_id));
    }
    fn trigger_slow_death_with_caller(
        &mut self,
        owner: ObjectSlot,
        caller_slot: ModuleSlot,
        caller_applicable: Bool,
        caller_prob: Int,
        dmg: &DamageInfo,
    ) -> Bool {
        self.select_and_trigger_slow_death(
            owner,
            Some(caller_slot),
            caller_applicable,
            caller_prob,
            dmg,
        )
    }
    fn set_initial_health(&mut self, owner: ObjectSlot, initial_percent: Int) {
        let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return;
        };
        let _ = self.dispatch_hook(Some("setInitialHealth"), bs, |m, sim, ctx| {
            if let Some(b) = m.as_body_mut() {
                b.set_initial_health(sim, ctx, initial_percent);
            }
        });
    }
    fn body_evaluate_visual_condition(&mut self, owner: ObjectSlot) {
        if let Some(body) = self.world.objects.get(owner).and_then(|o| o.body_slot) {
            let _ = self.dispatch_hook(Some("evaluateVisualCondition"), body, |m, sim, ctx| {
                if let Some(body) = m.as_body_mut() {
                    body.evaluate_visual_condition(sim, ctx);
                }
            });
        }
    }
    fn topple_object(
        &mut self,
        owner: ObjectSlot,
        direction: &Coord3D,
        speed: Real,
        options: UnsignedInt,
    ) {
        // `findModule("ToppleUpdate")`. A running module is not entered again.
        let Some(ms) = self.module_by_name(owner, "ToppleUpdate") else {
            return;
        };
        let _ = self.dispatch_hook(Some("isAbleToBeToppled"), ms, |m, sim, ctx| {
            if let Some(t) = m.as_topple_mut() {
                if t.is_able_to_be_toppled() != FALSE {
                    t.apply_toppling_force(sim, ctx, direction, speed, options);
                }
            }
        });
    }
}
