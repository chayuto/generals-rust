//! The movement, guard and stop orders of the script actions, given to the
//! running game. A child of `script_world.rs`.
//! Reference: `GameLogic/ScriptEngine/ScriptActions.cpp`. Packet `PKT-431`.
//! Golden test: `tests/golden_script_orders.rs`.

use super::*;
use crate::ai::ai_group::{
    group_follow_waypoint_path, group_guard_object, group_guard_position, group_idle,
    group_move_to_position, send_order,
};
use zh_common::types::Real;

/// `GUARDMODE_NORMAL`.
const GUARD_NORMAL: Int = 0;

/// One order of the actions that move, guard or stop. Names are looked up here,
/// at the point where the reference looks them up.
pub enum MoveOrder<'a> {
    TeamMoveTo(ScriptTeamId, &'a str),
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
    UnitGuard(ObjectId),
    TeamGuard(ScriptTeamId),
    TeamGuardWaypoint(ScriptTeamId, &'a str),
    TeamGuardObject(ScriptTeamId, ObjectId),
    /// The area's qualified name.
    TeamGuardArea(ScriptTeamId, &'a str),
    UnitStop(ObjectId),
    TeamStop(ScriptTeamId),
}

impl LiveWorld<'_> {
    pub(super) fn move_order_now(&mut self, order: MoveOrder<'_>) {
        let source = CommandSourceType::FromScript;
        match order {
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
        }
    }

    fn position_of_unit(&self, unit: ObjectId) -> Option<Coord3D> {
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
}
