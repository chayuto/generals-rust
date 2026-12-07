//! `Object::scoreTheKill` (`Object.cpp`) and what it does to the killer's player:
//! `addSkillPointsForKill`, `addSkillPoints`, `setRankLevel` and `doBountyForKill`
//! (`Player.cpp`).
//!
//! Test: `crates/zh_logic/tests/data/golden_kill_scoring.rs`.
//!
//! `TheControlBar`, `TheEva` and the floating cash text are the client's. The rank
//! level limit of a mission (`getRankLevelLimit`) is `SimWorld::rank_level_limit`.

use super::*;
use crate::economy::score_keeper::ScoreObjectView;

/// `WWMATH_EPSILON`.
#[cfg(not(feature = "retail-crc"))]
const WWMATH_EPSILON: Real = 0.0001;

/// `REAL_TO_INT_CEIL` of a cost times the bounty percentage.
fn bounty_for(cost: Int, percent: Real) -> Int {
    #[cfg(feature = "retail-crc")]
    let value = cost as Real * percent;
    #[cfg(not(feature = "retail-crc"))]
    let value = cost as Real * percent - WWMATH_EPSILON;
    zh_common::math::gm_ceilf(value) as Int
}

impl SimContext {
    /// `Object::scoreTheKill`: `killer` killed `victim`.
    pub(super) fn score_the_kill(&mut self, killer: ObjectSlot, victim: ObjectSlot) {
        let Some((victim_team, under_construction, victim_level)) =
            self.world.objects.get(victim).map(|o| {
                (
                    o.team_id,
                    o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE,
                    o.experience_tracker.get_veterancy_level(),
                )
            })
        else {
            return;
        };
        let Some(victim_player) = self.controlling_player(victim_team) else {
            return;
        };
        if !self
            .world
            .players
            .player(victim_player)
            .is_some_and(|p| p.playable_side)
        {
            return;
        }
        if self.object_is_kind_of(victim, KindOfType::IgnoredInGui) != FALSE {
            return;
        }
        let Some(killer_team) = self.world.objects.get(killer).map(|o| o.team_id) else {
            return;
        };
        let controller = self.controlling_player(killer_team);
        let Some((template_id, skill_value, experience_value)) =
            self.object_template(victim).map(|t| {
                let level = victim_level.as_i32().clamp(0, 3) as usize;
                (
                    ThingTemplateId(u32::from(t.get_template_id())),
                    t.get_skill_point_value(level),
                    t.get_experience_value(level),
                )
            })
        else {
            return;
        };
        let Some(desc) = self.score_desc(victim) else {
            return;
        };
        let scoring = self.world.scoring_enabled;
        let view = ScoreObjectView {
            template: &desc,
            controlling_player_idx: victim_player,
            under_construction: Bool::from(under_construction),
        };
        if let Some(p) = self.world.players.player_mut(victim_player) {
            p.score_keeper.add_object_lost(&view, scoring);
        }

        if self.player_relationship(killer, victim) != Relationship::Enemies {
            return;
        }
        if controller == Some(victim_player) {
            return;
        }

        if let Some(index) = controller {
            if let Some(p) = self.world.players.player_mut(index) {
                p.score_keeper.add_object_destroyed(&view, scoring);
            }
            // `addSkillPointsForKill` and `doBountyForKill`: nothing for a victim
            // under construction.
            if !under_construction {
                self.add_player_skill_points(index, skill_value);
                let percent = self
                    .world
                    .players
                    .player(index)
                    .map_or(0.0, |p| p.cash_bounty_percent);
                let bounty = bounty_for(self.unit_cost_for(victim_team, template_id), percent);
                if bounty != 0 {
                    self.deposit_to_player(index, bounty as UnsignedInt, TRUE);
                    if let Some(p) = self.world.players.player_mut(index) {
                        p.score_keeper.add_money_earned(bounty);
                    }
                }
            }
        }

        // `isAcceptingExperiencePoints`.
        let accepting = self.world.objects.get(killer).is_some_and(|o| {
            o.experience_tracker.is_trainable() != FALSE
                || o.experience_tracker.experience_sink != ObjectId::INVALID
        });
        if accepting && !under_construction {
            // `getExperienceValue`: nothing for a victim that holds the killer an ally.
            let value = if self.player_relationship(victim, killer) == Relationship::Allies {
                0
            } else {
                experience_value
            };
            self.add_experience_to(killer, value);
        }
    }

    /// The `DISABLED_UNMANNED` part of `Object::setDisabledUntil`: a car bomb whose
    /// driver is sniped blows up, credited to the sniper; any other vehicle loses its
    /// veterancy and the healing bonus it earned.
    pub(super) fn unmanned_vehicle_fate(&mut self, owner: ObjectSlot) {
        let flags = self.world.objects.get(owner).map(|o| o.weapon_set_flags.clone());
        let car_bomb = flags.is_some_and(|flags| {
            self.object_template(owner)
                .and_then(|t| t.find_weapon_template_set(&flags))
                .is_some_and(|set| set.test_weapon_set_flag(WeaponSetType::Carbomb) != FALSE)
        });
        if car_bomb {
            if let Some(sniper) = self
                .object_last_damage(owner)
                .and_then(|(source, _)| self.world.objects.slot_by_id(source))
            {
                self.score_the_kill(sniper, owner);
            }
            crate::modules::contain::open_contain::kill_object(
                self,
                owner,
                DamageType::Unresistable,
                crate::rules::DeathType::Normal,
            );
        } else {
            self.set_experience_and_level(owner, 0);
            for ms in self.behavior_slots(owner) {
                let mut handled = false;
                let _ = self.dispatch_hook(Some("undoUpgrade"), ms, |m, _, _| {
                    if let Some(f) = m.as_auto_heal_mut() {
                        f.undo_upgrade();
                        handled = true;
                    }
                });
                if handled {
                    break;
                }
            }
        }
    }

    /// `Player::addSkillPoints`; `true` when a rank was gained.
    pub fn add_player_skill_points(&mut self, index: Int, delta: Int) -> bool {
        let Some(player) = self.world.players.player(index) else {
            return false;
        };
        let delta = zh_common::math::gm_ceilf(player.skill_points_modifier * delta as Real) as Int;
        if delta == 0 {
            return false;
        }
        // Cap at the lowest points of the last level.
        let level_cap = self
            .rules
            .ranks
            .get_rank_level_count()
            .min(self.world.rank_level_limit);
        let Some(point_cap) = self
            .rules
            .ranks
            .get_rank_info(level_cap)
            .map(|r| r.skill_points_needed)
        else {
            return false;
        };
        let Some(player) = self.world.players.player_mut(index) else {
            return false;
        };
        player.skill_points = point_cap.min(player.skill_points.wrapping_add(delta));
        let mut gained = false;
        loop {
            let Some((points, level_up, level)) = self
                .world
                .players
                .player(index)
                .map(|p| (p.skill_points, p.level_up, p.rank_level))
            else {
                break;
            };
            if points < level_up || !self.raise_rank_level(index, level.wrapping_add(1)) {
                break;
            }
            gained = true;
        }
        gained
    }

    /// `Player::setRankLevel` for a level above the present one.
    pub(crate) fn raise_rank_level(&mut self, index: Int, new_level: Int) -> bool {
        let new_level = new_level
            .min(self.rules.ranks.get_rank_level_count())
            .min(self.world.rank_level_limit);
        let Some(old_level) = self.world.players.player(index).map(|p| p.rank_level) else {
            return false;
        };
        if new_level <= old_level {
            return false;
        }
        for level in old_level.wrapping_add(1)..=new_level {
            let Some((granted, needed, sciences)) =
                self.rules.ranks.get_rank_info(level).map(|r| {
                    (
                        r.science_purchase_points_granted,
                        r.skill_points_needed,
                        r.sciences_granted.clone(),
                    )
                })
            else {
                continue;
            };
            if let Some(p) = self.world.players.player_mut(index) {
                p.science_purchase_points = p.science_purchase_points.wrapping_add(granted).max(0);
                p.skill_points = p.skill_points.max(needed);
            }
            for science in sciences {
                let added = self
                    .world
                    .players
                    .player_mut(index)
                    .is_some_and(|p| p.push_science(science));
                if added {
                    crate::player::science_purchase::science_added_to_world(self, index, science);
                }
            }
            if let Some(p) = self.world.players.player_mut(index) {
                p.level_down = needed;
            }
        }
        let level_up = self
            .rules
            .ranks
            .get_rank_info(new_level.wrapping_add(1))
            .map_or(Int::MAX, |r| r.skill_points_needed);
        if let Some(p) = self.world.players.player_mut(index) {
            p.level_up = level_up;
            p.rank_level = new_level;
        }
        // `Player.cpp:2778`: `m_levelUp` is never 0, so every change of rank tells the local
        // player `EVA_GeneralLevelUp`. The control bar's own refresh is the client's.
        if index == self.world.local_player_index {
            self.world.radar_feedback.push(super::RadarFeedback::Eva {
                message: "GENERALLEVELUP",
            });
        }
        true
    }
}
