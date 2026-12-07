//! Veterancy, experience, upgrade and science methods of `SimContext`.
//!
//! Declares and implements `VeterancyView` / `VeterancyApi`, this topic's part of `SimView` / `SimApi`.

use super::{ObjectExpParent, SimContext};
use crate::arena::{DeferredSelfOp, FacetMask, ModuleSlot, ObjectSlot};
use crate::gamelogic::global_data::WeaponBonusConditionType;
use crate::player::player_snapshots::UPGRADE_STATUS_COMPLETE;
use crate::rules::combat_types::WeaponSetType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::rules::science::ScienceType;
use crate::rules::upgrade::{UpgradeMaskType, UpgradeType};
use zh_common::types::{
    Bool, Int, ObjectId, Real, Relationship, TeamId, VeterancyLevel, FALSE, TRUE,
};
use crate::sim::prelude::*;

impl SimContext {
    /// `Player::addUpgrade(.., UPGRADE_STATUS_COMPLETE)` and `Player::onUpgradeCompleted`:
    /// every object of the player rechecks its upgrade modules, even if the player
    /// already had the upgrade. The member lists are walked live (`DLINK_ITERATOR`).
    pub(super) fn complete_player_upgrade(
        &mut self,
        player_idx: Int,
        name: &str,
        mask: &UpgradeMaskType,
    ) {
        if let Some(player) = self.world.players.player_mut(player_idx) {
            player.add_upgrade(name, mask, UPGRADE_STATUS_COMPLETE);
        }
        let teams: Vec<TeamId> = self
            .player_prototypes(player_idx)
            .into_iter()
            .flatten()
            .collect();
        for team in teams {
            let members = self.world.team_members.get(&team);
            let mut next = members.and_then(|m| m.first().copied());
            while let Some(slot) = next {
                self.update_upgrade_modules(slot);
                next = self.team_member_after(slot);
            }
        }
    }

    /// `Object::onVeterancyLevelChanged`. The level gain animation is left out.
    pub(super) fn veterancy_level_changed(
        &mut self,
        owner: ObjectSlot,
        old_level: VeterancyLevel,
        new_level: VeterancyLevel,
        provide_feedback: Bool,
    ) {
        if cfg!(not(feature = "retail-crc"))
            && self
                .world
                .objects
                .get(owner)
                .is_some_and(|o| o.is_effectively_dead() != FALSE)
        {
            return;
        }
        self.update_upgrade_modules(owner);
        let upgrade = self
            .rules
            .upgrade_center
            .find_veterancy_upgrade(new_level, &mut self.rules.name_keys)
            .map(|u| u.upgrade_mask().clone());
        if let Some(mask) = upgrade {
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.upgrades_completed
                    .clear_and_set(&Default::default(), &mask);
            }
            self.update_upgrade_modules(owner);
        }
        if let Some(bs) = self.world.objects.get(owner).and_then(|o| o.body_slot) {
            let ran = self.dispatch_hook(Some("onVeterancyLevelChanged"), bs, |m, sim, ctx| {
                if let Some(b) = m.as_body_mut() {
                    b.on_veterancy_level_changed(sim, ctx, old_level, new_level, provide_feedback);
                }
            });
            if ran.is_err() {
                // The body is executing (a pilot snipe, from its own `attemptDamage`).
                let _ = self.world.modules.push_deferred_op(
                    bs,
                    DeferredSelfOp::VeterancyChanged {
                        old_level: old_level.as_i32(),
                        new_level: new_level.as_i32(),
                        provide_feedback,
                    },
                );
            }
        }
        let sets = [
            (
                VeterancyLevel::Veteran,
                WeaponSetType::Veteran,
                WeaponBonusConditionType::Veteran,
            ),
            (
                VeterancyLevel::Elite,
                WeaponSetType::Elite,
                WeaponBonusConditionType::Elite,
            ),
            (
                VeterancyLevel::Heroic,
                WeaponSetType::Hero,
                WeaponBonusConditionType::Hero,
            ),
        ];
        if new_level != VeterancyLevel::Invalid {
            for (level, flag, _) in sets {
                self.set_weapon_set_flag(owner, flag, Bool::from(level == new_level));
            }
            // The level's own bonus is set before the higher ones are cleared.
            for (level, _, bonus) in sets {
                if level == new_level {
                    self.set_weapon_bonus_condition(owner, bonus);
                } else {
                    self.clear_weapon_bonus_condition(owner, bonus);
                }
            }
        }
        if let Some(id) = self.world.objects.id_of(owner) {
            self.client
                .on_veterancy_changed(id, old_level.as_i32(), new_level.as_i32());
        }
    }

    pub(super) fn add_experience_to(&mut self, owner: ObjectSlot, gain: Int) {
        let Some((sink, scalar, tmpl_ov)) = self.world.objects.get(owner).map(|o| {
            (
                o.experience_tracker.experience_sink,
                o.experience_tracker.experience_scalar,
                o.thing.template_override(),
            )
        }) else {
            return;
        };
        if sink != ObjectId::INVALID {
            if let Some(sink_slot) = self.world.objects.slot_by_id(sink) {
                let scaled = zh_common::math::cpp_mul_i32_f32(gain, scalar);
                self.add_experience_to(sink_slot, scaled);
                return;
            }
        }
        let tmpl = tmpl_ov
            .get_final(&self.rules.thing_factory)
            .cloned()
            .unwrap_or_default();
        let mut parent = ObjectExpParent {
            tmpl: &tmpl,
            killer_rel: Relationship::Neutral,
            level_change: None,
        };
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.experience_tracker
                .add_experience_points(&mut parent, gain, TRUE);
        }
        if let Some((old_lvl, new_lvl, fb)) = parent.level_change {
            self.veterancy_level_changed(owner, old_lvl, new_lvl, fb);
        }
    }

    /// Completes a player-level upgrade for the player controlling `team_id`
    /// (`Player::addUpgrade`).
    pub fn grant_player_upgrade(&mut self, team_id: TeamId, upgrade_name: &str) {
        let Some(upgrade_mask) = self
            .rules
            .upgrade_center
            .find_upgrade(upgrade_name, &mut self.rules.name_keys)
            .map(|ut| ut.upgrade_mask().clone())
        else {
            return;
        };
        if let Some(player_idx) = self.controlling_player(team_id) {
            self.complete_player_upgrade(player_idx, upgrade_name, &upgrade_mask);
        }
    }
}

/// The `SimView` queries about veterancy, experience, upgrades and sciences.
pub trait VeterancyView {
    fn player_has_science(&self, team_id: TeamId, science: ScienceType) -> Bool;
    fn player_has_upgrade(&self, team_id: TeamId, mask: &UpgradeMaskType) -> Bool;
    /// `getControllingPlayer()->getCompletedUpgradeMask()`.
    fn player_completed_upgrades(&self, team_id: TeamId) -> UpgradeMaskType;
    fn object_veterancy_level(&self, owner: ObjectSlot) -> VeterancyLevel;
    fn object_has_upgrade(&self, owner: ObjectSlot, mask: &UpgradeMaskType) -> Bool;
    /// `Player::hasUpgradeInProduction`.
    fn player_has_upgrade_in_production(&self, team_id: TeamId, mask: &UpgradeMaskType) -> Bool;
}

/// The `SimApi` calls about veterancy, experience, upgrades and sciences.
pub trait VeterancyApi {
    /// `ExperienceTracker::addExperiencePoints`, following the experience sink.
    fn add_experience_points(&mut self, owner: ObjectSlot, gain: Int);
    /// `Player::addSkillPoints` on the team's player; the world also totals what was
    /// awarded.
    fn add_skill_points(&mut self, team_id: TeamId, points: Int);
    fn grant_upgrade(&mut self, owner: ObjectSlot, upgrade_name: &str, record_stats: Bool);
    fn set_veterancy_level(
        &mut self,
        owner: ObjectSlot,
        level: VeterancyLevel,
        min_only: Bool,
        provide_feedback: Bool,
    );
    fn grant_player_science(&mut self, team_id: TeamId, science: ScienceType) -> Bool;
    fn remove_upgrade(&mut self, owner: ObjectSlot, upgrade_name: &str);
    fn set_experience_scalar(&mut self, owner: ObjectSlot, scalar: Real);
    fn add_experience_scalar(&mut self, owner: ObjectSlot, delta: Real);
    fn update_upgrade_modules(&mut self, owner: ObjectSlot);
    fn dispatch_attempt_upgrade(&mut self, owner: ObjectSlot, mask: &UpgradeMaskType);
    fn dispatch_reset_upgrade(&mut self, owner: ObjectSlot, mask: &UpgradeMaskType);
    /// `ExperienceTracker::setExperienceAndLevel` without feedback.
    fn set_experience_and_level(&mut self, owner: ObjectSlot, experience: Int);
    /// The mask of the template in the `static` of `AutoDepositUpdate`'s
    /// `getUpgradedSupplyBoost`: the first call looks `name` up, later calls ignore it.
    fn auto_deposit_boost_upgrade(&mut self, name: &str) -> Option<UpgradeMaskType>;
}

impl VeterancyView for SimContext {
    fn player_has_science(&self, team_id: TeamId, science: ScienceType) -> Bool {
        Bool::from(
            self.player_of_team(team_id)
                .is_some_and(|p| p.has_science(science)),
        )
    }
    fn player_has_upgrade(&self, team_id: TeamId, mask: &UpgradeMaskType) -> Bool {
        if self
            .controlling_player(team_id)
            .and_then(|p| self.world.players.player(p))
            .is_some_and(|p| p.upgrades_completed.test_for_any(mask) != FALSE)
        {
            TRUE
        } else {
            FALSE
        }
    }
    fn player_completed_upgrades(&self, team_id: TeamId) -> UpgradeMaskType {
        self.controlling_player(team_id)
            .and_then(|p| self.world.players.player(p))
            .map_or_else(UpgradeMaskType::new, |p| p.upgrades_completed.clone())
    }
    fn object_veterancy_level(&self, owner: ObjectSlot) -> VeterancyLevel {
        self.world
            .objects
            .get(owner)
            .map_or(VeterancyLevel::Regular, |o| {
                o.experience_tracker.get_veterancy_level()
            })
    }
    fn object_has_upgrade(&self, owner: ObjectSlot, mask: &UpgradeMaskType) -> Bool {
        self.world
            .objects
            .get(owner)
            .map_or(FALSE, |o| o.upgrades_completed.test_for_any(mask))
    }
    fn player_has_upgrade_in_production(
        &self,
        team_id: TeamId,
        mask: &UpgradeMaskType,
    ) -> Bool {
        Bool::from(
            self.controlling_player(team_id)
                .and_then(|p| self.world.players.player(p))
                .is_some_and(|p| p.upgrades_in_progress.test_for_all(mask) != FALSE),
        )
    }
}

impl VeterancyApi for SimContext {
    fn add_experience_points(&mut self, owner: ObjectSlot, gain: Int) {
        self.add_experience_to(owner, gain);
    }
    fn add_skill_points(&mut self, team_id: TeamId, points: Int) {
        let player = self.player_index_for_team(team_id);
        let total = self.world.skill_points_awarded.entry(player).or_insert(0);
        *total = total.wrapping_add(points);
        self.add_player_skill_points(player, points);
    }
    fn grant_upgrade(
        &mut self,
        owner: ObjectSlot,
        upgrade_name: &str,
        record_stats: Bool,
    ) {
        let Some((upgrade_type, upgrade_mask, classification)) = self
            .rules
            .upgrade_center
            .find_upgrade(upgrade_name, &mut self.rules.name_keys)
            .map(|ut| {
                (
                    ut.upgrade_type(),
                    ut.upgrade_mask().clone(),
                    ut.academy_classification_type(),
                )
            })
        else {
            return;
        };
        let Some(team_id) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        let empty_mask = UpgradeMaskType::new();
        if upgrade_type == UpgradeType::Player {
            if let Some(player_idx) = self.controlling_player(team_id) {
                self.complete_player_upgrade(player_idx, upgrade_name, &upgrade_mask);
            }
        } else {
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.upgrades_completed
                    .clear_and_set(&empty_mask, &upgrade_mask);
            }
            self.update_upgrade_modules(owner);
        }
        if record_stats != FALSE {
            // `AcademyStats::recordUpgrade`, granted.
            if let Some(academy) = self.academy(team_id) {
                academy.record_upgrade(classification, TRUE);
            }
            self.world
                .upgrades_recorded
                .push((team_id, upgrade_name.to_owned()));
        }
    }
    fn set_veterancy_level(
        &mut self,
        owner: ObjectSlot,
        level: VeterancyLevel,
        min_only: Bool,
        provide_feedback: Bool,
    ) {
        let Some(tmpl_ov) = self
            .world
            .objects
            .get(owner)
            .map(|o| o.thing.template_override())
        else {
            return;
        };
        let tmpl = tmpl_ov
            .get_final(&self.rules.thing_factory)
            .cloned()
            .unwrap_or_default();
        let mut parent = ObjectExpParent {
            tmpl: &tmpl,
            killer_rel: Relationship::Neutral,
            level_change: None,
        };
        if let Some(obj) = self.world.objects.get_mut(owner) {
            if min_only != FALSE {
                obj.experience_tracker.set_min_veterancy_level(
                    &mut parent,
                    level,
                    provide_feedback,
                );
            } else {
                obj.experience_tracker
                    .set_veterancy_level(&mut parent, level, provide_feedback);
            }
        }
        if let Some((old_lvl, new_lvl, fb)) = parent.level_change {
            self.veterancy_level_changed(owner, old_lvl, new_lvl, fb);
        }
    }
    fn grant_player_science(&mut self, team_id: TeamId, science: ScienceType) -> Bool {
        // `Player::grantScience`.
        if !self.rules.science_store.is_science_grantable(science) {
            return FALSE;
        }
        let Some(player) = self.controlling_player(team_id) else {
            return FALSE;
        };
        let added = self
            .world
            .players
            .player_mut(player)
            .is_some_and(|p| p.push_science(science));
        if added {
            crate::player::science_purchase::science_added_to_world(self, player, science);
        }
        Bool::from(added)
    }
    fn remove_upgrade(&mut self, owner: ObjectSlot, upgrade_name: &str) {
        let Some((upgrade_key, upgrade_mask)) = self
            .rules
            .upgrade_center
            .find_upgrade(upgrade_name, &mut self.rules.name_keys)
            .map(|ut| (ut.upgrade_name_key(), ut.upgrade_mask().clone()))
        else {
            return;
        };
        if let Some(obj) = self.world.objects.get_mut(owner) {
            let empty_set = UpgradeMaskType::new();
            obj.upgrades_completed
                .clear_and_set(&upgrade_mask, &empty_set);
        } else {
            return;
        }
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::UPGRADE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            if self.world.modules.is_executing(ms) {
                let _ = self
                    .world
                    .modules
                    .push_deferred_op(ms, DeferredSelfOp::UpgradeResetKey(upgrade_key));
            } else {
                let _ = self.dispatch_hook(Some("resetUpgrade"), ms, |m, sim, ctx| {
                    if let Some(u) = m.as_upgrade_mut() {
                        let _ = u.reset_upgrade(sim, ctx, &upgrade_mask);
                    }
                });
            }
        }
    }
    fn set_experience_scalar(&mut self, owner: ObjectSlot, scalar: Real) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.experience_tracker.experience_scalar = scalar;
        }
    }
    fn add_experience_scalar(&mut self, owner: ObjectSlot, delta: Real) {
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.experience_tracker.experience_scalar += delta;
        }
    }
    fn update_upgrade_modules(&mut self, owner: ObjectSlot) {
        let Some((team_id, obj_mask, under_const, destroyed)) =
            self.world.objects.get(owner).map(|o| {
                (
                    o.team_id,
                    o.upgrades_completed.clone(),
                    o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE,
                    o.is_destroyed(),
                )
            })
        else {
            return;
        };
        if under_const || destroyed {
            return;
        }
        let Some(player_idx) = self.controlling_player(team_id) else {
            return;
        };
        let empty_mask = UpgradeMaskType::new();
        let mut mask_to_check = self
            .world
            .players
            .player(player_idx)
            .map(|p| p.upgrades_completed.clone())
            .unwrap_or_default();
        mask_to_check.clear_and_set(&empty_mask, &obj_mask);
        self.dispatch_attempt_upgrade(owner, &mask_to_check);
    }
    fn dispatch_attempt_upgrade(&mut self, owner: ObjectSlot, mask: &UpgradeMaskType) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::UPGRADE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_hook(Some("isAlreadyUpgraded"), ms, |m, sim, ctx| {
                if let Some(u) = m.as_upgrade_mut() {
                    if u.is_already_upgraded() == FALSE {
                        let _ = u.attempt_upgrade(sim, ctx, mask);
                    }
                }
            });
        }
    }
    fn dispatch_reset_upgrade(&mut self, owner: ObjectSlot, mask: &UpgradeMaskType) {
        let slots: Vec<ModuleSlot> = self.world.objects.get(owner).map_or_else(Vec::new, |o| {
            o.behaviors
                .iter()
                .filter(|(_, m)| m.contains(FacetMask::UPGRADE))
                .map(|&(s, _)| s)
                .collect()
        });
        for ms in slots {
            let _ = self.dispatch_hook(Some("resetUpgrade"), ms, |m, sim, ctx| {
                if let Some(u) = m.as_upgrade_mut() {
                    let _ = u.reset_upgrade(sim, ctx, mask);
                }
            });
        }
    }
    fn set_experience_and_level(&mut self, owner: ObjectSlot, experience: Int) {
        let Some(tmpl_ov) = self
            .world
            .objects
            .get(owner)
            .map(|o| o.thing.template_override())
        else {
            return;
        };
        let tmpl = tmpl_ov
            .get_final(&self.rules.thing_factory)
            .cloned()
            .unwrap_or_default();
        let mut parent = ObjectExpParent {
            tmpl: &tmpl,
            killer_rel: Relationship::Neutral,
            level_change: None,
        };
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.experience_tracker
                .set_experience_and_level(&mut parent, experience, FALSE);
        }
        if let Some((old_lvl, new_lvl, fb)) = parent.level_change {
            self.veterancy_level_changed(owner, old_lvl, new_lvl, fb);
        }
    }
    fn auto_deposit_boost_upgrade(&mut self, name: &str) -> Option<UpgradeMaskType> {
        if self.world.auto_deposit_boost_upgrade.is_none() {
            let mask = self
                .rules
                .upgrade_center
                .find_upgrade(name, &mut self.rules.name_keys)
                .map(|t| t.upgrade_mask().clone());
            self.world.auto_deposit_boost_upgrade = Some(mask);
        }
        self.world.auto_deposit_boost_upgrade.clone().flatten()
    }
}
