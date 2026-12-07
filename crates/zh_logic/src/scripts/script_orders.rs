//! The movement, guard and stop orders of the script actions, given to the
//! running game. A child of `script_world.rs`.
//! Reference: `GameLogic/ScriptEngine/ScriptActions.cpp`. Packet `PKT-431`.
//! Golden test: `tests/scripts/golden_script_orders.rs`.

use super::*;
use crate::ai::ai_group::{
    group_follow_waypoint_path, group_guard_object, group_guard_position, group_idle,
    group_evacuate, group_move_to_position, group_order_on_object, send_order, set_attitude,
};
use crate::modules::contain::transport_contain::transport_slot_count;
use crate::combat::locomotor_set::LocomotorSetType;
use crate::modules::module::AttitudeType;
use crate::ai::ai_player_ops::check_bridges;
use crate::player::action_manager::can_player_garrison;
use crate::sim::PRIVATE_STATUS_OFF_MAP;
use crate::spatial::DistanceCalculationType;
use crate::ai::ai_group::center as group_center;
use crate::rules::DisabledType;
use crate::player::team::estimate_team_position;
use super::super::script_engine::skirmish_enemy_of;
use crate::modules::update::ai_update::DerivedAi;
use crate::rules::kind_of::KindOfType;
use zh_common::math::partition_solver::{PartitionSolver, SolutionType};
use zh_common::types::Real;
use crate::sim::prelude::*;

/// `REALLY_FAR`.
const REALLY_FAR: Real = 1_000_000.0;

/// `GUARDMODE_NORMAL`.
const GUARD_NORMAL: Int = 0;

/// One order of the actions that move, guard or stop. Names are looked up here,
/// at the point where the reference looks them up.
#[derive(Debug)]
pub enum MoveOrder<'a> {
    TeamMoveTo(ScriptTeamId, &'a str),
    /// To the closest object of a type, or of an object type list, in the area
    /// of the qualified name.
    TeamMoveTowardsNearest {
        team: ScriptTeamId,
        object_type: &'a str,
        /// The names of the object type list of that name, if there is one.
        listed: Option<Vec<String>>,
        area: String,
    },
    /// `doMoveUnitTowardsNearest`, once the unit and the area are found: the unit's own position
    /// stands in for the team's, and it keeps its group.
    UnitMoveTowardsNearest {
        unit: ObjectId,
        object_type: &'a str,
        listed: Option<Vec<String>>,
        area: String,
    },
    UnitMoveTo(ObjectId, &'a str),
    TeamFollow {
        team: ScriptTeamId,
        label: &'a str,
        as_team: bool,
        exact: bool,
    },
    UnitFollow {
        unit: ObjectId,
        label: &'a str,
        exact: bool,
    },
    /// `doTeamWander`: each member wanders along the path of the label, from the
    /// closest waypoint; one member without a waypoint ends the order.
    TeamWander(ScriptTeamId, &'a str),
    UnitGuard(ObjectId),
    /// The approach path to the enemy of the script's current player: the label
    /// gets that enemy's start position number.
    TeamSkirmishApproach {
        team: ScriptTeamId,
        label: &'a str,
        current: Option<ScriptPlayer>,
        /// `Some(as_team)` follows the path; `None` moves to its closest point.
        follow: Option<bool>,
    },
    TeamGuard(ScriptTeamId),
    TeamGuardWaypoint(ScriptTeamId, &'a str),
    TeamGuardObject(ScriptTeamId, ObjectId),
    /// The area's qualified name.
    TeamGuardArea(ScriptTeamId, &'a str),
    TeamGuardTunnelNetwork(ScriptTeamId),
    UnitStop(ObjectId),
    TeamStop(ScriptTeamId),
    /// The unit, then what it gets into.
    UnitEnter(ObjectId, ObjectId),
    TeamEnter(ScriptTeamId, ObjectId),
    /// A transport puts everyone out.
    UnitExitAll(ObjectId),
    TeamExitAll(ScriptTeamId),
    /// Only a structure nobody else has entered takes the team.
    TeamGarrison(ScriptTeamId, ObjectId),
    TeamExitBuildings(ScriptTeamId),
    /// An `AttitudeType` value.
    UnitAttitude(ObjectId, Int),
    TeamAttitude(ScriptTeamId, Int),
    /// The team's units are told to enter its transports.
    TeamLoadTransports(ScriptTeamId),
    /// `doTeamGarrisonNearestBuilding`: the infantry fill the buildings near the
    /// first member, nearest first.
    TeamGarrisonNearest(ScriptTeamId),
    /// `doTeamCaptureNearestUnownedFactionUnit`: the team enters the nearest
    /// unmanned object that is not an ally's.
    TeamCaptureNearestUnowned(ScriptTeamId),
    /// `doTeamWanderInPlace`.
    TeamWanderInPlace(ScriptTeamId),
    /// `doTeamPanic`: like a wander along the path of the label.
    TeamPanic(ScriptTeamId, &'a str),
    /// `doTeamFaceWaypoint`: the waypoint's name.
    TeamFaceWaypoint(ScriptTeamId, &'a str),
    /// `doUnitGarrisonSpecificBuilding`: the unit, then the structure.
    UnitGarrison(ObjectId, ObjectId),
    /// `doExitSpecificBuilding`.
    ExitBuilding(ObjectId),
    /// `Player::setUnitsShouldIdleOrResume( true )`.
    PlayerIdle(ScriptPlayer),
    /// `Player::setUnitsShouldIdleOrResume( false )`: an idle supply truck is made to look for
    /// work again.
    PlayerResume(ScriptPlayer),
    /// `doUnitExitBuilding`.
    UnitExit(ObjectId),
    /// `doNamedFaceWaypoint`.
    UnitFaceWaypoint(ObjectId, &'a str),
    /// `doTeamFaceNamed`: every member with AI faces the named object.
    TeamFaceNamed(ScriptTeamId, ObjectId),
}

impl LiveWorld<'_> {
    /// `doMoveUnitTowardsNearest`, once the unit and the area are found: the closest object of
    /// the type, or of the listed types, in the area and on the unit's map status, measured from
    /// the unit. With none the unit is still ordered to move to nothing.
    fn unit_move_towards_nearest(
        &mut self,
        unit: ObjectId,
        object_type: &str,
        listed: Option<&[String]>,
        area: &str,
    ) {
        if self.object(unit).is_none_or(|o| o.ai_slot.is_none()) {
            return;
        }
        let Some(from) = self.position_of_unit(unit) else {
            return;
        };
        let nearest = |world: &Self, name: &str| {
            world
                .sim
                .script_nearest_of_template(unit, &from, name, area)
        };
        let known = self
            .sim
            .rules
            .thing_factory
            .find_template_id(object_type)
            .is_some();
        let best = if known {
            let Some((best, _)) = nearest(self, object_type) else {
                return;
            };
            Some(best)
        } else {
            let mut best: Option<(ObjectId, Real)> = None;
            for name in listed.unwrap_or_default() {
                if let Some(found) = nearest(self, name) {
                    if best.is_none_or(|(_, closest)| found.1 < closest) {
                        best = Some(found);
                    }
                }
            }
            best.map(|(id, _)| id)
        };
        let mut parms =
            AiCommandParms::new(AiCommandType::MoveToObject, CommandSourceType::FromScript);
        parms.obj = best;
        self.order_unit(unit, parms, false);
    }

    /// `doMoveTeamTowardsNearest`, once the team and the area are found.
    fn move_towards_nearest(
        &mut self,
        team: ScriptTeamId,
        object_type: &str,
        listed: Option<&[String]>,
        area: &str,
    ) {
        let members = self.team_members(team);
        // The first member with AI, or the last one, stands for the team in the
        // map status filter.
        let has_ai = |world: &Self, id: ObjectId| {
            world.object(id).is_some_and(|o| o.ai_slot.is_some())
        };
        let Some(&probe) = members
            .iter()
            .find(|&&id| has_ai(self, id))
            .or(members.last())
        else {
            return;
        };
        let Some(from) = estimate_team_position(self.sim, team_id(team)) else {
            return;
        };
        let nearest = |world: &Self, name: &str| {
            world
                .sim
                .script_nearest_of_template(probe, &from, name, area)
        };
        let known = |name: &str| {
            self.sim
                .rules
                .thing_factory
                .find_template_id(name)
                .is_some()
        };
        let best = if known(object_type) {
            let Some((best, _)) = nearest(self, object_type) else {
                return;
            };
            Some(best)
        } else {
            let mut best: Option<(ObjectId, Real)> = None;
            for name in listed.unwrap_or_default() {
                if let Some(found) = nearest(self, name) {
                    if best.is_none_or(|(_, closest)| found.1 < closest) {
                        best = Some(found);
                    }
                }
            }
            best.map(|(id, _)| id)
        };
        for id in members {
            // A member without AI ends the loop.
            if !has_ai(self, id) {
                return;
            }
            let mut parms =
                AiCommandParms::new(AiCommandType::MoveToObject, CommandSourceType::FromScript);
            parms.obj = best;
            self.order_unit(id, parms, false);
        }
    }

    pub(super) fn move_order_now(&mut self, order: MoveOrder<'_>) {
        let source = CommandSourceType::FromScript;
        match order {
            MoveOrder::TeamLoadTransports(team) => self.load_transports(team),
            MoveOrder::TeamGarrisonNearest(team) => self.garrison_nearest(team),
            MoveOrder::TeamMoveTowardsNearest {
                team,
                object_type,
                listed,
                area,
            } => self.move_towards_nearest(team, object_type, listed.as_deref(), &area),
            MoveOrder::UnitMoveTowardsNearest {
                unit,
                object_type,
                listed,
                area,
            } => self.unit_move_towards_nearest(unit, object_type, listed.as_deref(), &area),
            MoveOrder::TeamMoveTo(team, waypoint) => {
                let group = self.team_group(team);
                if let Some(to) = self.waypoint_location(waypoint) {
                    group_move_to_position(self.sim, group, &to, false, source);
                }
            }
            MoveOrder::UnitMoveTo(unit, waypoint) => {
                let Some(to) = self.waypoint_location(waypoint) else {
                    return;
                };
                self.clear_waypoint_queue(unit);
                let mut parms = AiCommandParms::new(AiCommandType::MoveToPosition, source);
                parms.pos = to;
                self.order_unit(unit, parms, true);
            }
            MoveOrder::TeamFollow {
                team,
                label,
                as_team,
                exact,
            } => {
                let group = self.team_group(team);
                let Some(center) = self.team_average_position(team) else {
                    return;
                };
                let Some(way) = self.waypoint_on_path(&center, label) else {
                    return;
                };
                let cmd = match (as_team, exact) {
                    (false, false) => AiCommandType::FollowWaypointPath,
                    (true, false) => AiCommandType::FollowWaypointPathAsTeam,
                    (false, true) => AiCommandType::FollowWaypointPathExact,
                    (true, true) => AiCommandType::FollowWaypointPathAsTeamExact,
                };
                group_follow_waypoint_path(self.sim, group, cmd, way, source);
            }
            MoveOrder::TeamWander(team, label) => {
                for id in self.team_members(team) {
                    let Some(slot) = self.slot(id) else {
                        continue;
                    };
                    if self.sim.object(slot).is_none_or(|o| o.ai_slot.is_none()) {
                        continue;
                    }
                    let Some(at) = self.position_of_unit(id) else {
                        continue;
                    };
                    let Some(way) = self.waypoint_on_path(&at, label) else {
                        return;
                    };
                    self.sim
                        .ai_choose_locomotor_set(slot, LocomotorSetType::Wander);
                    let mut parms = AiCommandParms::new(AiCommandType::Wander, source);
                    parms.waypoint = Some(way);
                    send_order(self.sim, slot, parms);
                }
            }
            MoveOrder::TeamWanderInPlace(team) => {
                for id in self.team_members(team) {
                    let Some(slot) = self.slot(id) else {
                        continue;
                    };
                    if self.sim.object(slot).is_none_or(|o| o.ai_slot.is_none()) {
                        continue;
                    }
                    self.sim
                        .ai_choose_locomotor_set(slot, LocomotorSetType::Wander);
                    let parms = AiCommandParms::new(AiCommandType::WanderInPlace, source);
                    send_order(self.sim, slot, parms);
                }
            }
            MoveOrder::TeamPanic(team, label) => {
                for id in self.team_members(team) {
                    let Some(slot) = self.slot(id) else {
                        continue;
                    };
                    if self.sim.object(slot).is_none_or(|o| o.ai_slot.is_none()) {
                        continue;
                    }
                    let Some(at) = self.position_of_unit(id) else {
                        continue;
                    };
                    let Some(way) = self.waypoint_on_path(&at, label) else {
                        return;
                    };
                    self.sim
                        .ai_choose_locomotor_set(slot, LocomotorSetType::Panic);
                    let mut parms = AiCommandParms::new(AiCommandType::Panic, source);
                    parms.waypoint = Some(way);
                    send_order(self.sim, slot, parms);
                }
            }
            MoveOrder::UnitExit(unit) => {
                let parms = AiCommandParms::new(AiCommandType::Exit, source);
                self.order_unit(unit, parms, false);
            }
            MoveOrder::UnitFaceWaypoint(unit, name) => {
                let Some(to) = self.waypoint_location(name) else {
                    return;
                };
                if self.object(unit).is_none_or(|o| o.ai_slot.is_none()) {
                    return;
                }
                self.clear_waypoint_queue(unit);
                let mut parms = AiCommandParms::new(AiCommandType::FacePosition, source);
                parms.pos = to;
                self.order_unit(unit, parms, true);
            }
            MoveOrder::TeamFaceNamed(team, face) => {
                for id in self.team_members(team) {
                    if self.object(id).is_none_or(|o| o.ai_slot.is_none()) {
                        continue;
                    }
                    self.clear_waypoint_queue(id);
                    let mut parms = AiCommandParms::new(AiCommandType::FaceObject, source);
                    parms.obj = Some(face);
                    self.order_unit(id, parms, true);
                }
            }
            MoveOrder::TeamFaceWaypoint(team, name) => {
                let Some(to) = self.waypoint_location(name) else {
                    return;
                };
                for id in self.team_members(team) {
                    if self.object(id).is_none_or(|o| o.ai_slot.is_none()) {
                        continue;
                    }
                    self.clear_waypoint_queue(id);
                    let mut parms = AiCommandParms::new(AiCommandType::FacePosition, source);
                    parms.pos = to;
                    self.order_unit(id, parms, true);
                }
            }
            MoveOrder::UnitGarrison(unit, building) => {
                let Some(slot) = self.slot(building) else {
                    return;
                };
                let Some((module, _)) = self.sim.contain_module(slot) else {
                    return;
                };
                let Some(contain) = module.as_contain() else {
                    return;
                };
                let entered = u32::from(contain.get_player_entered_mask());
                if self.sim.object_is_kind_of(slot, KindOfType::Structure) == 0 {
                    return;
                }
                let owner = self
                    .object(unit)
                    .and_then(|o| self.sim.controlling_player(o.team_id));
                if entered != 0 && owner.is_none_or(|p| entered != 1u32.wrapping_shl(p as u32)) {
                    return;
                }
                let mut parms = AiCommandParms::new(AiCommandType::Enter, source);
                parms.obj = Some(building);
                self.order_unit(unit, parms, false);
            }
            MoveOrder::ExitBuilding(building) => {
                let Some(slot) = self.slot(building) else {
                    return;
                };
                if self.sim.object_is_kind_of(slot, KindOfType::Structure) == 0 {
                    return;
                }
                if self.object(building).is_some_and(|o| o.ai_slot.is_some()) {
                    let parms = AiCommandParms::new(AiCommandType::Evacuate, source);
                    self.order_unit(building, parms, false);
                } else if self.sim.contain_module(slot).is_some() {
                    self.sim.contain_remove_all(slot, FALSE);
                }
            }
            MoveOrder::PlayerIdle(player) => {
                for team in self.player_teams(player) {
                    for id in self.team_members(team.0 as ScriptTeamId) {
                        let Some(slot) = self.slot(id) else {
                            continue;
                        };
                        if self.sim.object_is_kind_of(slot, KindOfType::Structure) != 0 {
                            continue;
                        }
                        let Some(at) = self.position_of_unit(id) else {
                            continue;
                        };
                        // Moving to where it stands makes it stop.
                        let mut parms = AiCommandParms::new(AiCommandType::MoveToPosition, source);
                        parms.pos = at;
                        send_order(self.sim, slot, parms);
                    }
                }
            }
            MoveOrder::PlayerResume(player) => {
                for team in self.player_teams(player) {
                    for id in self.team_members(team.0 as ScriptTeamId) {
                        let Some(slot) = self.slot(id) else {
                            continue;
                        };
                        if self.sim.object_is_kind_of(slot, KindOfType::Structure) != 0 {
                            continue;
                        }
                        let Some(module) = self.object(id).and_then(|o| o.ai_slot) else {
                            continue;
                        };
                        let idle = self
                            .sim
                            .resident_state_mut(module)
                            .and_then(|a| a.downcast_mut::<AiUpdate>())
                            .is_some_and(|ai| ai.is_idle() != FALSE);
                        if !idle {
                            continue;
                        }
                        // A worker keeps the flag in its own supply half.
                        let mut worker = false;
                        if let Some(ai) = self
                            .sim
                            .resident_state_mut(module)
                            .and_then(|a| a.downcast_mut::<AiUpdate>())
                        {
                            if let DerivedAi::Worker(w) = &mut ai.derived {
                                w.supply.force_pending = TRUE;
                                worker = true;
                            }
                        }
                        if !worker {
                            self.sim.with_supply_truck(slot, &mut |truck, _, _| {
                                truck.set_force_wanting_state(TRUE)
                            });
                        }
                    }
                }
            }
            MoveOrder::UnitFollow { unit, label, exact } => {
                let Some(at) = self.position_of_unit(unit) else {
                    return;
                };
                let Some(way) = self.waypoint_on_path(&at, label) else {
                    return;
                };
                let cmd = if exact {
                    AiCommandType::FollowWaypointPathExact
                } else {
                    AiCommandType::FollowWaypointPath
                };
                let mut parms = AiCommandParms::new(cmd, source);
                parms.waypoint = Some(way);
                self.order_unit(unit, parms, true);
            }
            MoveOrder::TeamSkirmishApproach {
                team,
                label,
                current,
                follow,
            } => self.skirmish_approach(team, label, current, follow),
            MoveOrder::UnitGuard(unit) => {
                let Some(at) = self.position_of_unit(unit) else {
                    return;
                };
                let mut parms = AiCommandParms::new(AiCommandType::GuardPosition, source);
                parms.pos = at;
                parms.int_value = GUARD_NORMAL;
                self.order_unit(unit, parms, true);
            }
            MoveOrder::TeamGuard(team) => {
                for id in self.team_members(team) {
                    let Some(slot) = self.slot(id) else {
                        continue;
                    };
                    let Some(at) = self.position_of_unit(id) else {
                        continue;
                    };
                    let mut parms = AiCommandParms::new(AiCommandType::GuardPosition, source);
                    parms.pos = at;
                    parms.int_value = GUARD_NORMAL;
                    send_order(self.sim, slot, parms);
                }
            }
            MoveOrder::TeamGuardTunnelNetwork(team) => {
                for id in self.team_members(team) {
                    if let Some(slot) = self.slot(id) {
                        let parms = AiCommandParms::guard_tunnel_network(GUARD_NORMAL, source);
                        send_order(self.sim, slot, parms);
                    }
                }
            }
            MoveOrder::TeamGuardWaypoint(team, waypoint) => {
                let Some(at) = self.waypoint_location(waypoint) else {
                    return;
                };
                let group = self.team_group(team);
                group_guard_position(self.sim, group, &at, GUARD_NORMAL, source);
            }
            MoveOrder::TeamGuardObject(team, victim) => {
                if self.slot(victim).is_none() {
                    return;
                }
                let group = self.team_group(team);
                group_guard_object(self.sim, group, victim, GUARD_NORMAL, source);
            }
            MoveOrder::TeamGuardArea(team, name) => {
                let Some(mut area) = self.sim.terrain.trigger_area(name).cloned() else {
                    return;
                };
                let terrain = &self.sim.terrain;
                let center = area.get_center_point(|x, y| terrain.get_ground_height(x, y, None));
                let group = self.team_group(team);
                group_order_on_area(
                    self.sim,
                    group,
                    AiCommandType::GuardArea,
                    (name.to_owned(), center),
                    GUARD_NORMAL,
                    source,
                );
            }
            MoveOrder::UnitStop(unit) => {
                let Some(slot) = self.slot(unit) else {
                    return;
                };
                let parms = AiCommandParms::new(AiCommandType::Idle, source);
                send_order(self.sim, slot, parms);
            }
            MoveOrder::TeamStop(team) => {
                let group = self.team_group(team);
                group_idle(self.sim, group, source);
            }
            MoveOrder::UnitEnter(unit, target) => {
                if self.slot(target).is_none() {
                    return;
                }
                let mut parms = AiCommandParms::new(AiCommandType::Enter, source);
                parms.obj = Some(target);
                self.order_unit(unit, parms, true);
            }
            MoveOrder::TeamEnter(team, target) => {
                if self.slot(target).is_none() {
                    return;
                }
                let group = self.team_group(team);
                group_order_on_object(self.sim, group, AiCommandType::Enter, target, source);
            }
            MoveOrder::TeamCaptureNearestUnowned(team) => self.capture_nearest_unowned(team),
            MoveOrder::UnitExitAll(unit) => {
                let parms = AiCommandParms::new(AiCommandType::Evacuate, source);
                self.order_unit(unit, parms, true);
            }
            MoveOrder::TeamExitAll(team) => {
                let group = self.team_group(team);
                group_evacuate(self.sim, group, source);
            }
            MoveOrder::TeamGarrison(team, building) => {
                if !self.may_garrison(team, building) {
                    return;
                }
                let group = self.team_group(team);
                group_order_on_object(self.sim, group, AiCommandType::Enter, building, source);
            }
            MoveOrder::TeamExitBuildings(team) => {
                for id in self.team_members(team) {
                    let parms = AiCommandParms::new(AiCommandType::Exit, source);
                    self.order_unit(id, parms, false);
                }
            }
            MoveOrder::UnitAttitude(unit, value) => {
                let Some(module) = self.object(unit).and_then(|o| o.ai_slot) else {
                    return;
                };
                let attitude = AttitudeType::from_dict_value(value);
                if let Some(ai) = self
                    .sim
                    .resident_state_mut(module)
                    .and_then(|a| a.downcast_mut::<AiUpdate>())
                {
                    ai.attitude = attitude;
                } else {
                    let _ = self.sim.dispatch_hook(Some("setAttitude"), module, |m, _, _| {
                        if let Some(ai) = m.as_ai_mut() {
                            ai.set_attitude(attitude);
                        }
                    });
                }
            }
            MoveOrder::TeamAttitude(team, value) => {
                let group = self.team_group(team);
                set_attitude(self.sim, group, AttitudeType::from_dict_value(value));
            }
        }
    }

    /// The checks of `doTeamGarrisonSpecificBuilding`: a container that is a
    /// structure and that no other player has entered.
    fn may_garrison(&self, team: ScriptTeamId, building: ObjectId) -> bool {
        let Some(slot) = self.slot(building) else {
            return false;
        };
        let Some((module, _)) = self.sim.contain_module(slot) else {
            return false;
        };
        let Some(contain) = module.as_contain() else {
            return false;
        };
        let entered = contain.get_player_entered_mask();
        if self.sim.object_is_kind_of(slot, KindOfType::Structure) == 0 {
            return false;
        }
        entered == 0
            || self
                .team_controlling_player(team)
                .is_some_and(|p| u32::from(entered) == 1u32.wrapping_shl(p as u32))
    }

    pub(super) fn position_of_unit(&self, unit: ObjectId) -> Option<Coord3D> {
        self.object(unit).map(|o| *o.thing.get_position())
    }

    /// The mean position of every member, summed in member order. `None` for an
    /// empty team.
    fn team_average_position(&self, team: ScriptTeamId) -> Option<Coord3D> {
        let mut sum = Coord3D::default();
        let mut count: Int = 0;
        for id in self.team_members(team) {
            let Some(at) = self.position_of_unit(id) else {
                continue;
            };
            sum.x += at.x;
            sum.y += at.y;
            sum.z += at.z;
            count += 1;
        }
        if count == 0 {
            return None;
        }
        sum.x /= count as Real;
        sum.y /= count as Real;
        sum.z /= count as Real;
        Some(sum)
    }

    /// `doTeamFollowSkirmishApproachPath` and `doTeamMoveToSkirmishApproachPath`.
    /// The group is made before anything can return, and the enemy is asked for
    /// only for a team with members.
    fn skirmish_approach(
        &mut self,
        team: ScriptTeamId,
        label: &str,
        current: Option<ScriptPlayer>,
        follow: Option<bool>,
    ) {
        let group = self.team_group(team);
        let first = self.team_members(team).first().copied();
        let (Some(center), Some(current)) = (self.team_average_position(team), current) else {
            return;
        };
        let Some(enemy) = skirmish_enemy_of(current, self) else {
            return;
        };
        let label = format!("{label}{}", self.player_start_index(enemy) + 1);
        let Some((way, location)) = self.sim.terrain.terrain_logic().and_then(|t| {
            t.closest_waypoint_on_path(&center, &label)
                .map(|w| ((w.id, w.name.clone()), w.location))
        }) else {
            return;
        };
        let source = CommandSourceType::FromScript;
        let Some(as_team) = follow else {
            group_move_to_position(self.sim, group, &location, false, source);
            return;
        };
        if let Some(slot) = first.and_then(|id| self.sim.find_object(id)) {
            self.check_bridges_to(current, slot, way.0);
        }
        let cmd = if as_team {
            AiCommandType::FollowWaypointPathAsTeam
        } else {
            AiCommandType::FollowWaypointPath
        };
        group_follow_waypoint_path(self.sim, group, cmd, way, source);
    }

    /// `Player::checkBridges` from the waypoint of id `way`.
    fn check_bridges_to(&mut self, player: ScriptPlayer, unit: ObjectSlot, way: UnsignedInt) {
        let Some(ai) = self.ai_players.get_mut().get_mut(&player) else {
            return;
        };
        let start = self
            .sim
            .terrain
            .terrain_logic()
            .and_then(|t| t.waypoints().find(|w| w.id == way));
        check_bridges(self.sim, ai, unit, start);
    }

    /// `getClosestWaypointOnPath`, as the id and name an order carries.
    fn waypoint_on_path(&self, near: &Coord3D, label: &str) -> Option<(UnsignedInt, String)> {
        let terrain = self.sim.terrain.terrain_logic()?;
        terrain
            .closest_waypoint_on_path(near, label)
            .map(|w| (w.id, w.name.clone()))
    }

    /// `AIUpdateInterface::clearWaypointQueue` on a resident AI.
    fn clear_waypoint_queue(&mut self, unit: ObjectId) {
        let Some(module) = self.object(unit).and_then(|o| o.ai_slot) else {
            return;
        };
        if let Some(ai) = self
            .sim
            .resident_state_mut(module)
            .and_then(|a| a.downcast_mut::<AiUpdate>())
        {
            ai.clear_waypoint_queue();
        }
    }

    /// `ScriptActions::doLoadAllTransports`: the members that are not transports
    /// are shared out over those that are, by the fast partition.
    /// `ScriptActions::doTeamGarrisonNearestBuilding`. The buildings are those
    /// the team's controlling player may garrison (or an internet center, for a
    /// money hacker leader) that share the leader's map status, nearest first.
    /// The members are dealt out in team order: each building takes as many
    /// infantry as it has room for, and a member that is not infantry is passed
    /// over without taking a place.
    fn garrison_nearest(&mut self, team: ScriptTeamId) {
        let members = self.team_members(team);
        let Some(&leader) = members.first() else {
            return;
        };
        let Some(leader_slot) = self.slot(leader) else {
            return;
        };
        let hacker = self.sim.object_is_kind_of(leader_slot, KindOfType::MoneyHacker) != 0;
        let off_map = |sim: &SimContext, slot: ObjectSlot| {
            sim.object(slot)
                .map_or(0, |o| o.private_status & PRIVATE_STATUS_OFF_MAP)
        };
        let mine = off_map(self.sim, leader_slot);
        let player_team = team_id(team);
        let buildings = self.sim.objects_from_near_to_far(
            leader_slot,
            REALLY_FAR,
            DistanceCalculationType::FromCenter3d,
            &mut |other| {
                let wanted = if hacker {
                    self.sim
                        .object_is_kind_of(other, KindOfType::FsInternetCenter)
                        != 0
                } else {
                    can_player_garrison(&*self.sim, player_team, other)
                };
                wanted && off_map(self.sim, other) == mine
            },
        );
        let source = CommandSourceType::FromScript;
        let mut next = 0;
        for building in buildings {
            if self.sim.object_has_contain(building) == FALSE {
                continue;
            }
            // `Int slotsAvailable = getContainMax() - getContainCount()`, the
            // count being unsigned.
            let room = (self.sim.contain_max(building) as UnsignedInt)
                .wrapping_sub(self.sim.contain_count(building)) as Int;
            let Some(target) = self.sim.object(building).map(|o| o.id) else {
                continue;
            };
            let mut placed: Int = 0;
            while placed < room {
                let Some(&id) = members.get(next) else {
                    return;
                };
                let Some(slot) = self.slot(id) else {
                    return;
                };
                let infantry = self.sim.object_is_kind_of(slot, KindOfType::Infantry) != 0
                    && self.sim.object_is_kind_of(slot, KindOfType::NoGarrison) == 0;
                if self.object(id).is_some_and(|o| o.ai_slot.is_some()) && infantry {
                    let mut parms = AiCommandParms::new(AiCommandType::Enter, source);
                    parms.obj = Some(target);
                    send_order(self.sim, slot, parms);
                    placed += 1;
                }
                next += 1;
            }
        }
    }

    /// `ScriptActions::doTeamCaptureNearestUnownedFactionUnit`: the closest
    /// object (from the group's centre, flat) that is unmanned, on the map and
    /// passes `PartitionFilterPlayerAffiliation(player, ALLOW_ENEMIES |
    /// ALLOW_NEUTRAL, true)`, which lets the player's own objects through too.
    fn capture_nearest_unowned(&mut self, team: ScriptTeamId) {
        // One group, as `createGroup` and `getTeamAsAIGroup` make: its id is spent once.
        let group = self.team_group(team);
        let (_, center) = group_center(self.sim, group);
        let me = self.sim.player_index(team_id(team));
        let found = self.sim.closest_object_to_position(
            &center,
            REALLY_FAR,
            DistanceCalculationType::FromCenter2d,
            &mut |other| {
                let Some(o) = self.sim.object(other) else {
                    return false;
                };
                let affiliated = match self.sim.player_to_team_relationship(me, o.team_id) {
                    Relationship::Enemies | Relationship::Neutral => true,
                    Relationship::Allies => self.sim.player_index(o.team_id) == me,
                };
                affiliated
                    && o.is_disabled_by_type(DisabledType::Unmanned) != FALSE
                    && o.private_status & PRIVATE_STATUS_OFF_MAP == 0
            },
        );
        let Some(target) = found.and_then(|slot| self.sim.object(slot).map(|o| o.id)) else {
            return;
        };
        let source = CommandSourceType::FromScript;
        group_order_on_object(self.sim, group, AiCommandType::Enter, target, source);
    }

    fn load_transports(&mut self, team: ScriptTeamId) {
        let mut units = Vec::new();
        let mut transports = Vec::new();
        for id in self.team_members(team) {
            let Some(slot) = self.slot(id) else {
                continue;
            };
            if self.sim.object_is_kind_of(slot, KindOfType::Transport) != 0 {
                // A transport without a container is left out of both lists.
                if self.object(id).is_some_and(|o| o.contain_slot.is_some()) {
                    transports.push((id, self.sim.contain_max(slot) as u32));
                }
            } else {
                units.push((id, transport_slot_count(self.sim, slot) as u32));
            }
        }
        let mut partition =
            PartitionSolver::new(&units, &transports, SolutionType::PreferFastSolution);
        partition.solve();
        for &(unit, transport) in partition.get_solution() {
            if self.slot(unit).is_none() || self.slot(transport).is_none() {
                continue;
            }
            let source = CommandSourceType::FromScript;
            let mut parms = AiCommandParms::new(AiCommandType::Enter, source);
            parms.obj = Some(transport);
            self.order_unit(unit, parms, false);
        }
    }
}
