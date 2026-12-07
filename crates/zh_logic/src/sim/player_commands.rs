//! `PKT-044` player commands that need the world: `GameLogic::onDozerCancelConstruct`
//! and the retaliation `MSG_ENABLE_RETALIATION_MODE` turns on, the end of
//! `ActiveBody::attemptDamage` (`PKT-165`).
//!
//! Golden vectors: `docs/golden_vectors/L10_Dispatch.json`
//! (`crates/zh_logic/tests/world/golden_l10_dispatch.rs`).
//!
//! Declares and implements `PlayerCommandApi`, this topic's part of `SimApi`.

use super::*;
use crate::ai::ai_group::{self, NO_MAX_SHOTS_LIMIT};
use crate::modules::contain::open_contain::kill_object;
use crate::object::weapon_set::ATTACK_NEW_TARGET;
use crate::rules::DeathType;
use crate::spatial::partition_query::{IterOrderType, QueryCenter};

impl SimContext {
    /// `MSG_ENABLE_RETALIATION_MODE`: `Player::setLogicalRetaliationModeEnabled`, with
    /// the argument's byte as the message held it.
    pub fn set_retaliation_mode(&mut self, player: Int, on: Bool) {
        if let Some(player) = self.world.players.player_mut(player) {
            player.logical_retaliation_mode = on;
        }
    }

    /// `onDozerCancelConstruct` once the command's player and building are known.
    pub fn cancel_construction(&mut self, player: Int, building: ObjectSlot) {
        let Some(team) = self.object(building).map(|o| o.team_id) else {
            return;
        };
        if self.controlling_player(team) != Some(player)
            || !self.has_status_bit(building, ObjectStatusType::UnderConstruction)
        {
            return;
        }
        // A rebuilding hole's building was not paid for.
        if !self.has_status_bit(building, ObjectStatusType::Reconstructing) {
            if let Some(template) = self.object_template_id(building) {
                let amount = self.unit_cost_for(team, template) as UnsignedInt;
                self.deposit_player_money(team, amount, FALSE);
            }
        }
        kill_object(self, building, DamageType::Unresistable, DeathType::Normal);
    }

    fn has_status_bit(&self, slot: ObjectSlot, status: ObjectStatusType) -> bool {
        self.object(slot)
            .is_some_and(|o| o.status.test(status.as_i32()) != FALSE)
    }

    /// A human player in retaliation mode has the idle friends around a damaged
    /// object go after whoever damaged it, even when the object just died.
    pub(crate) fn retaliate_for(&mut self, victim: ObjectSlot, source: ObjectId) {
        let Some(team) = self.object(victim).map(|o| o.team_id) else {
            return;
        };
        let Some(player) = self.controlling_player(team) else {
            return;
        };
        let enabled = self
            .world
            .players
            .player(player)
            // The reference build tests the stored byte against 1 (`cmp w8, #0x1`).
            .is_some_and(|p| p.logical_retaliation_mode == TRUE);
        if !enabled || self.player_is_human(team) == FALSE {
            return;
        }
        let Some(damager) = self.find_object(source) else {
            return;
        };
        if !self.should_retaliate_against(victim, damager) {
            return;
        }
        for friend in self.retaliation_friends(victim, player) {
            if !self.should_retaliate(friend) {
                continue;
            }
            if self.object_is_kind_of(friend, KindOfType::Immobile) != FALSE {
                continue;
            }
            let result = self.able_to_attack_specific_object(
                friend,
                ATTACK_NEW_TARGET,
                damager,
                CommandSourceType::FromAi,
            );
            if result != CanAttackResult::Possible && result != CanAttackResult::PossibleAfterMoving
            {
                continue;
            }
            let Some((pos, victim_id)) = self
                .object(friend)
                .map(|o| *o.thing.get_position())
                .zip(self.object(damager).map(|o| o.id))
            else {
                continue;
            };
            let mut order =
                AiCommandParms::new(AiCommandType::GuardRetaliate, CommandSourceType::FromAi);
            order.obj = Some(victim_id);
            order.pos = pos;
            order.int_value = NO_MAX_SHOTS_LIMIT;
            ai_group::send_order(self, friend, order);
        }
    }

    /// `ActiveBody::shouldRetaliateAgainstAggressor`; the player was asked already.
    fn should_retaliate_against(&self, victim: ObjectSlot, damager: ObjectSlot) -> bool {
        if self.has_status_bit(damager, ObjectStatusType::AirborneTarget)
            || self.player_relationship(damager, victim) != Relationship::Enemies
        {
            return false;
        }
        let Some(pos) = self.object(damager).map(|o| *o.thing.get_position()) else {
            return false;
        };
        let distance = self.partition_distance_squared(
            victim,
            Some(damager),
            &pos,
            DistanceCalculationType::FromBoundingSphere2d,
        );
        let max = self.rules.ai_data.max_retaliate_distance;
        distance <= max * max && self.object_is_kind_of(victim, KindOfType::Drone) == FALSE
    }

    /// `ActiveBody::shouldRetaliate`.
    fn should_retaliate(&self, friend: ObjectSlot) -> bool {
        let kind = |k| self.object_is_kind_of(friend, k) != FALSE;
        !kind(KindOfType::CannotRetaliate)
            && !kind(KindOfType::Immobile)
            && !kind(KindOfType::Drone)
            && self.object_has_ai(friend) != FALSE
            && self.ai_is_idle(friend) != FALSE
            && !(self.has_status_bit(friend, ObjectStatusType::Stealthed)
                && !self.has_status_bit(friend, ObjectStatusType::Detected))
            && !self.has_status_bit(friend, ObjectStatusType::IsUsingAbility)
    }

    /// The player's allies on the map around `victim`, in `ITER_FASTEST` order.
    fn retaliation_friends(&self, victim: ObjectSlot, player: Int) -> Vec<ObjectSlot> {
        let Some((center, radius)) = self.object(victim).map(|o| {
            (
                *o.thing.get_position(),
                self.rules.ai_data.retaliate_friends_radius
                    + o.geometry.get_bounding_circle_radius(),
            )
        }) else {
            return Vec::new();
        };
        let objects = &self.world.objects;
        let factory = &self.rules.thing_factory;
        let mut allow = |id| {
            let Some(other) = objects.slot_by_id(id).and_then(|s| objects.get(s)) else {
                return false;
            };
            // `PartitionFilterPlayerAffiliation(ALLOW_ALLIES)` and `PartitionFilterOnMap`.
            let owner = self.player_index_for_team(other.team_id);
            (owner == player
                || self.world.player_relation(player, owner) == Some(Relationship::Allies))
                && other.private_status & PRIVATE_STATUS_OFF_MAP == 0
        };
        self.world
            .partition
            .iterate_objects_in_range(
                QueryCenter::Position(center),
                radius,
                DistanceCalculationType::FromCenter2d,
                IterOrderType::Fastest,
                &|id| partition_object(objects, factory, id),
                &mut allow,
            )
            .into_iter()
            .filter_map(|(id, _)| objects.slot_by_id(id))
            .collect()
    }
}

/// The `SimApi` calls about player commands.
pub trait PlayerCommandApi {
    /// The retaliation end of `ActiveBody::attemptDamage`.
    fn retaliate_after_damage(&mut self, victim: ObjectSlot, source: ObjectId);
}

impl PlayerCommandApi for SimContext {
    fn retaliate_after_damage(&mut self, victim: ObjectSlot, source: ObjectId) {
        self.retaliate_for(victim, source);
    }
}
