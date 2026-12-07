//! `ScriptActions::doCreateReinforcements`: a team built from its prototype at its
//! reinforcement origin, loaded into its transports and sent to a waypoint. A child
//! of `script_world.rs`.
//! Reference: `GameLogic/ScriptEngine/ScriptActions.cpp`. Packet `PKT-431`.
//! Golden test: `tests/scripts/golden_script_reinforce.rs`.

use super::*;
use crate::ai::ai_group::{group_move_to_position, send_order};
use crate::arena::ThingTemplateId;
use crate::modules::contain::transport_contain::transport_slot_count;
use crate::modules::update::ai_update::DerivedAi;
use crate::modules::update::deliver_payload_ai_update::deliver_payload_via_module_data;
use crate::rules::disabled_types::DisabledType;
use crate::rules::kind_of::KindOfType;
use zh_common::math::partition_solver::{PartitionSolver, SolutionType};
use zh_common::types::Real;
use crate::sim::prelude::*;

/// A slot count of 0 in the partition: "lots".
const UNLIMITED_SLOTS: u32 = 0x007f_ffff;

impl LiveWorld<'_> {
    pub(super) fn create_reinforcements(&mut self, team: &str, waypoint: &str) {
        let Some(destination) = self.waypoint_location(waypoint) else {
            return;
        };
        let Some(info) = self
            .game
            .teams
            .find_team_prototype(team, &mut self.sim.rules.name_keys)
            .and_then(|id| self.game.teams.prototype(id))
            .map(|proto| proto.template.clone())
        else {
            return;
        };
        let mut origin = destination;
        let mut move_to_destination = false;
        if let Some(from) = self.waypoint_location(&info.start_reinforce_waypoint) {
            origin = from;
            move_to_destination = origin.x != destination.x || origin.y != destination.y;
        }

        flush_pending_team_member_moves(self.sim, self.game.teams);
        let mut created = None;
        self.with_players(|players, teams, env| {
            created = teams.create_inactive_team(team, players, env);
        });
        let Some(made) = created else {
            return;
        };

        // The transport comes first: whether it delivers by air changes the rest.
        let transport_template = self.template_named(&info.transport_unit_type);
        let first_transport = transport_template.map(|t| self.reinforcement(t, made, &origin));
        let delivers = first_transport.and_then(|slot| self.delivery_container(slot));
        let package = delivers.as_ref().and_then(|name| self.template_named(name));
        let delivering = first_transport.filter(|_| delivers.is_some());

        for unit in &info.units {
            let mut pos = origin;
            if let Some(template) = self.template_named(&unit.unit_thing_name) {
                let mut last = None;
                for j in 0..unit.max_units.max(0) {
                    let slot = self.sim.factory_new_object(template, made);
                    // The reference does this in double.
                    pos.x = (f64::from(origin.x)
                        + 2.25 * f64::from(j) * f64::from(self.major_radius(slot)))
                        as Real;
                    pos.z = self.sim.terrain.get_ground_height(pos.x, pos.y, None);
                    self.sim.set_object_position(slot, &pos);
                    self.sim.set_object_orientation(slot, 0.0);
                    last = Some(slot);
                }
                if let Some(slot) = last {
                    pos.y += 2.0 * self.major_radius(slot);
                }
            }
            origin.y = pos.y;
        }
        let origin = destination;

        if info.team_starts_full {
            self.fill_team_transports(made, first_transport);
        }

        let mut transport = first_transport;
        let loads = transport.filter(|&slot| self.has_contain(slot));
        if let (Some(mut container), Some(template)) = (loads, transport_template) {
            let mut count: Int = 1;
            for member in self.members(made).to_vec() {
                let Some(current) = transport else {
                    break;
                };
                if self.same_template(member, current)
                    || self
                        .sim
                        .world
                        .objects
                        .get(member)
                        .is_none_or(|o| o.contained_by.is_some())
                {
                    continue;
                }
                let mut pos = origin;
                pos.x += count as Real * self.major_radius(current);
                pos.z = self.sim.terrain.get_ground_height(pos.x, pos.y, None);
                if self.sim.is_valid_container_for(container, member, FALSE) == FALSE {
                    continue;
                }
                if self.sim.is_valid_container_for(container, member, TRUE) == FALSE {
                    let next = self.reinforcement(template, made, &pos);
                    transport = Some(next);
                    count = count.wrapping_add(1);
                    if self.has_contain(next) {
                        container = next;
                    }
                }
                let mut rider = member;
                if let Some(package) = package {
                    let wrapped = self.sim.factory_new_object(package, made);
                    self.sim.set_object_position(wrapped, &pos);
                    if self.has_contain(wrapped)
                        && self.sim.is_valid_container_for(wrapped, rider, TRUE) != FALSE
                    {
                        self.sim.contain_add(wrapped, rider);
                        rider = wrapped;
                    }
                }
                self.sim.contain_add(container, rider);
            }
        }

        if let Some(transport) = transport {
            for member in self.members(made).to_vec() {
                let cmd = if self.same_template(member, transport) {
                    if let Some(dp) = delivering {
                        // The first transport's module is told once for every
                        // transport; the others are told nothing.
                        if let Some(ctx) = AiOrderView::ai_context(self.sim, dp) {
                            deliver_payload_via_module_data(self.sim, ctx, destination);
                        }
                        continue;
                    }
                    if info.transports_exit {
                        AiCommandType::MoveToPositionAndEvacuateAndExit
                    } else {
                        AiCommandType::MoveToPositionAndEvacuate
                    }
                } else {
                    let held = self
                        .sim
                        .world
                        .objects
                        .get(member)
                        .is_none_or(|o| o.is_disabled_by_type(DisabledType::Held) != FALSE);
                    if held {
                        continue;
                    }
                    AiCommandType::MoveToPosition
                };
                if self.sim.has_ai(member) == FALSE {
                    continue;
                }
                self.sim
                    .ai_choose_locomotor_set(member, LocomotorSetType::Normal);
                let mut parms = AiCommandParms::new(cmd, CommandSourceType::FromScript);
                parms.pos = destination;
                send_order(self.sim, member, parms);
            }
        } else {
            flush_pending_team_member_moves(self.sim, self.game.teams);
            if let Some(t) = self.game.teams.team_mut(made) {
                t.set_active();
            }
            if move_to_destination {
                let group = self.team_group(made.0 as ScriptTeamId);
                group_move_to_position(
                    self.sim,
                    group,
                    &destination,
                    false,
                    CommandSourceType::FromScript,
                );
            }
        }
        flush_pending_team_member_moves(self.sim, self.game.teams);
    }

    fn template_named(&self, name: &str) -> Option<ThingTemplateId> {
        self.sim.rules.thing_factory.find_template_id(name)
    }

    /// A new object of the team at `at`, facing 0.
    fn reinforcement(
        &mut self,
        template: ThingTemplateId,
        team: TeamId,
        at: &Coord3D,
    ) -> ObjectSlot {
        let slot = self.sim.factory_new_object(template, team);
        self.sim.set_object_position(slot, at);
        self.sim.set_object_orientation(slot, 0.0);
        slot
    }

    fn major_radius(&self, slot: ObjectSlot) -> Real {
        self.sim
            .world
            .objects
            .get(slot)
            .map_or(0.0, |o| o.geometry.get_major_radius())
    }

    fn has_contain(&self, slot: ObjectSlot) -> bool {
        self.sim
            .world
            .objects
            .get(slot)
            .is_some_and(|o| o.contain_slot.is_some())
    }

    /// `ThingTemplate::isEquivalentTo` of two objects' templates.
    fn same_template(&self, a: ObjectSlot, b: ObjectSlot) -> bool {
        let template = |slot| {
            self.sim.object_template_id(slot).and_then(|id| {
                let factory = &self.sim.rules.thing_factory;
                factory.find_by_template_id_final(id.0 as u16)
            })
        };
        matches!((template(a), template(b)), (Some(a), Some(b)) if a.is_equivalent_to(b) != FALSE)
    }

    /// The `PutInContainer` name of an object's `DeliverPayloadAIUpdate`; `None`
    /// for an object without one.
    fn delivery_container(&mut self, slot: ObjectSlot) -> Option<String> {
        let module = self.sim.world.objects.get(slot)?.ai_slot?;
        let ai = self
            .sim
            .resident_state_mut(module)?
            .downcast_mut::<AiUpdate>()?;
        match &ai.derived {
            DerivedAi::DeliverPayload(d) => Some(d.data.put_in_container_name.clone()),
            _ => None,
        }
    }

    /// `teamStartsFull`: the members are shared out over the team's own
    /// transports by the fast partition.
    fn fill_team_transports(&mut self, team: TeamId, created: Option<ObjectSlot>) {
        let mut units = Vec::new();
        let mut transports = Vec::new();
        for slot in self.members(team).to_vec() {
            if Some(slot) == created {
                continue;
            }
            let Some(id) = self.sim.world.objects.id_of(slot) else {
                continue;
            };
            if self.sim.object_is_kind_of(slot, KindOfType::Transport) != 0 {
                if self.has_contain(slot) {
                    transports.push((id, self.sim.contain_max(slot) as u32));
                }
            } else {
                let slots = transport_slot_count(self.sim, slot) as u32;
                units.push((id, if slots == 0 { UNLIMITED_SLOTS } else { slots }));
            }
        }
        let mut partition =
            PartitionSolver::new(&units, &transports, SolutionType::PreferFastSolution);
        partition.solve();
        for &(unit, transport) in partition.get_solution() {
            let (Some(unit), Some(transport)) =
                (self.sim.find_object(unit), self.sim.find_object(transport))
            else {
                continue;
            };
            if self.has_contain(transport) {
                self.sim.contain_add(transport, unit);
            }
        }
    }
}
