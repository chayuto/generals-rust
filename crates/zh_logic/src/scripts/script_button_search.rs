//! The script actions that choose a target for a command button themselves
//! (`doTeamUseCommandButtonOn...`, `doSkirmishCommandButtonOnMostValuable`), press
//! it with part of a team (`doTeamPartialUseCommandButton`) or send it along a
//! waypoint path (`doNamedUseCommandButtonAbilityUsingWaypointPath`).
//! Reference: `GameLogic/ScriptEngine/ScriptActions.cpp`, packet `PKT-431`; the
//! partition filters in `GameLogic/Object/PartitionManager.cpp`.
//! Test: `tests/scripts/golden_script_named_orders.rs`.

use crate::ai::ai_group::{center, member_ids};
use crate::ai::command_button_order::{do_command_button, group_do_command_button_at, ButtonAim};
use crate::ai::command_button_target::{
    button_source, do_command_button_using_waypoints, is_valid_to_use_on,
};
use crate::arena::ObjectSlot;
use crate::rules::command_button::{CommandButtonId, MAX_COMMANDS_PER_SET};
use crate::rules::kind_of::KindOfType;
use crate::sim::PRIVATE_STATUS_OFF_MAP;
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::math::Coord3D;
use zh_common::types::{Int, ObjectId, Real, Relationship, FALSE};

use super::LiveWorld;
use crate::scripts::script_engine::{ButtonOrder, ButtonSearch, ScriptTeamId, ScriptWorld};
use crate::sim::prelude::*;

/// `REALLY_FAR`.
const REALLY_FAR: Real = 1_000_000.0;

impl LiveWorld<'_> {
    pub(super) fn button_order_now(&mut self, order: ButtonOrder<'_>) {
        match order {
            ButtonOrder::Path {
                unit,
                ability,
                path,
            } => self.press_on_path(unit, ability, path),
            ButtonOrder::Partial {
                team,
                percentage,
                ability,
            } => self.partial_press(team, percentage, ability),
            ButtonOrder::Search {
                team,
                ability,
                search,
            } => self.search_press(team, ability, search),
        }
    }

    fn press_on_path(&mut self, unit: ObjectId, name: &str, path: &str) {
        let Some(slot) = self.sim.find_object(unit) else {
            return;
        };
        let Some(at) = self.sim.object(slot).map(|o| *o.thing.get_position()) else {
            return;
        };
        let on_path = self
            .sim
            .terrain
            .terrain_logic()
            .is_some_and(|t| t.closest_waypoint_on_path(&at, path).is_some());
        if !on_path {
            return;
        }
        let set = self.sim.object_command_set_string(slot);
        let Some(wanted) = self.sim.rules.command_store.find_command_button(name) else {
            return;
        };
        for index in 0..MAX_COMMANDS_PER_SET {
            if self
                .sim
                .rules
                .command_store
                .find_command_set(&set)
                .is_some()
                && self.sim.command_set_button(&set, index) == Some(wanted)
            {
                do_command_button_using_waypoints(self.sim, slot, wanted);
            }
        }
    }

    /// Asks `isValidToUseOn`, counting a question that has no port as a refusal.
    fn button_allowed(
        &mut self,
        source: ObjectSlot,
        target: Option<ObjectSlot>,
        button: CommandButtonId,
    ) -> bool {
        is_valid_to_use_on(self.sim, source, target, button).unwrap_or_else(|call| {
            self.missing(call);
            false
        })
    }

    /// The first members the button is valid for, up to the share of them, with no
    /// group formed. The share is truncated.
    fn partial_press(&mut self, team: ScriptTeamId, percentage: Real, name: &str) {
        let Some(button) = self.sim.rules.command_store.find_command_button(name) else {
            return;
        };
        let mut able = Vec::new();
        for id in self.team_members(team) {
            if let Some(slot) = self.sim.find_object(id) {
                if self.button_allowed(slot, None, button) {
                    able.push((id, slot));
                }
            }
        }
        let wanted = (percentage / 100.0 * able.len() as Real) as Int;
        for (count, (id, slot)) in able.into_iter().enumerate() {
            if count as Int >= wanted {
                return;
            }
            if let Some(call) = do_command_button(self.sim, id, slot, button) {
                self.missing(call);
            }
        }
    }

    /// The objects the searcher's filters pass, nearest first: a relationship the
    /// mask allows or an object of the searcher's own player, `extra`, the button
    /// valid on it, and the searcher's map status.
    fn button_targets(
        &mut self,
        source: ObjectSlot,
        from: &Coord3D,
        range: Real,
        neutrals: bool,
        button: CommandButtonId,
        extra: &dyn Fn(&LiveWorld<'_>, ObjectSlot) -> bool,
    ) -> Vec<ObjectSlot> {
        let Some((team, off_map)) = self
            .sim
            .object(source)
            .map(|o| (o.team_id, o.private_status & PRIVATE_STATUS_OFF_MAP))
        else {
            return Vec::new();
        };
        let player = self.sim.player_index(team);
        let near = self.sim.objects_near_to_far_at(
            from,
            range,
            DistanceCalculationType::FromCenter2d,
            &mut |_| true,
        );
        let mut found = Vec::new();
        for other in near {
            let Some((their, their_map)) = self
                .sim
                .object(other)
                .map(|o| (o.team_id, o.private_status & PRIVATE_STATUS_OFF_MAP))
            else {
                continue;
            };
            let rel = self.sim.player_to_team_relationship(player, their);
            let affiliated = rel == Relationship::Enemies
                || (neutrals && rel == Relationship::Neutral)
                || self.sim.player_index(their) == player;
            if affiliated
                && extra(self, other)
                && self.button_allowed(source, Some(other), button)
                && their_map == off_map
            {
                found.push(other);
            }
        }
        found
    }

    fn slot_is_kind(&self, slot: ObjectSlot, kind: Int) -> bool {
        self.sim
            .object(slot)
            .is_some_and(|o| self.object_is_kind(o.id, kind))
    }

    /// `getClosestObject` over the objects in `allowed`, with its distance.
    fn closest_of(&self, from: &Coord3D, allowed: &[ObjectSlot]) -> Option<(ObjectSlot, Real)> {
        self.sim
            .closest_object_and_distance(from, REALLY_FAR, &mut |slot| allowed.contains(&slot))
    }

    fn search_press(&mut self, team: ScriptTeamId, name: &str, search: ButtonSearch) {
        // The group is formed before the button is looked up.
        let group = self.team_group(team);
        let Some(button) = self.sim.rules.command_store.find_command_button(name) else {
            return;
        };
        let Some(source) = button_source(self.sim, group, button) else {
            return;
        };
        let members = member_ids(self.sim, group);
        if members.is_empty() {
            return;
        }
        let middle = center(self.sim, group).1;
        let structure = KindOfType::Structure as Int;
        let nearest = |world: &mut Self,
                       neutrals: bool,
                       extra: &dyn Fn(&LiveWorld<'_>, ObjectSlot) -> bool| {
            let found = world.button_targets(source, &middle, REALLY_FAR, neutrals, button, extra);
            world.closest_of(&middle, &found)
        };
        let target = match search {
            ButtonSearch::Named(unit) => {
                let Some(target) = unit.and_then(|id| self.sim.find_object(id)) else {
                    return;
                };
                self.button_allowed(source, Some(target), button)
                    .then_some(target)
            }
            ButtonSearch::NearestEnemy => nearest(self, false, &|_, _| true).map(|f| f.0),
            ButtonSearch::Garrisoned => nearest(self, false, &|world, other| {
                world.slot_is_kind(other, structure)
                    && world.sim.contain_is_garrisonable(other) != FALSE
            })
            .map(|f| f.0),
            ButtonSearch::Kind(kind) => {
                nearest(self, false, &|world, other| world.slot_is_kind(other, kind)).map(|f| f.0)
            }
            ButtonSearch::Building => nearest(self, false, &|world, other| {
                world.slot_is_kind(other, structure)
            })
            .map(|f| f.0),
            ButtonSearch::BuildingClass(kind) => nearest(self, false, &|world, other| {
                world.slot_is_kind(other, structure) && world.slot_is_kind(other, kind)
            })
            .map(|f| f.0),
            ButtonSearch::ObjectTypes { name, list } => {
                // A template of that name wins over an object type list.
                let single = self.sim.rules.thing_factory.find_template(name).is_some();
                let wanted = if single { vec![name.to_owned()] } else { list };
                let mut best: Option<(ObjectSlot, Real)> = None;
                for template in wanted {
                    if self
                        .sim
                        .rules
                        .thing_factory
                        .find_template(&template)
                        .is_none()
                    {
                        continue;
                    }
                    let found = nearest(self, true, &|world, other| {
                        world.is_equivalent(&template, other)
                    });
                    if let Some(found) = found {
                        if best.is_none_or(|(_, dist)| found.1 < dist) {
                            best = Some(found);
                        }
                    }
                }
                best.map(|f| f.0)
            }
            ButtonSearch::MostValuable(range) => {
                let found =
                    self.button_targets(source, &middle, range, false, button, &|_, _| true);
                self.sim
                    .objects_expensive_to_cheap(&middle, range, &mut |slot| found.contains(&slot))
                    .first()
                    .copied()
            }
        };
        let Some(target) = target.and_then(|slot| self.sim.object(slot)).map(|o| o.id) else {
            return;
        };
        for call in group_do_command_button_at(self.sim, group, button, ButtonAim::Object(target)) {
            self.missing(call);
        }
    }

    /// `ThingTemplate::isEquivalentTo` of the wanted template and the object's.
    fn is_equivalent(&self, wanted: &str, other: ObjectSlot) -> bool {
        let factory = &self.sim.rules.thing_factory;
        let theirs = self
            .sim
            .object(other)
            .and_then(|o| o.thing.template_override().get_final(factory));
        match (factory.find_template_final(wanted), theirs) {
            (Some(wanted), Some(theirs)) => wanted.is_equivalent_to(theirs) != FALSE,
            _ => false,
        }
    }
}
