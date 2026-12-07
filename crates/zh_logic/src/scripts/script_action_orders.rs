//! `PKT-431`: the dispatch of the movement, guard and stop actions: the names
//! are resolved here, in the order of the reference's `do...` functions.
//! Golden test: `tests/scripts/golden_script_orders.rs`.

use super::script_engine::{parm, ButtonOrder, ButtonSearch, ScriptAim, ScriptEngine, ScriptWorld};
use super::script_types::action_type as at;
use super::script_world::MoveOrder;
use super::scripts::ScriptAction;

impl ScriptEngine {
    /// `false` if the type is not one of these orders.
    pub(crate) fn execute_move_action(
        &mut self,
        world: &mut dyn ScriptWorld,
        a: &ScriptAction,
    ) -> bool {
        let first = parm(&a.parms, 0).string_val;
        let second = parm(&a.parms, 1).string_val;
        let third = parm(&a.parms, 2).int_val;
        let kind = a.action_type;
        match kind {
            at::TEAM_USE_COMMANDBUTTON_ABILITY => {
                if let Some(team) = self.team_named(world, &first) {
                    world.team_use_command_button(team, &second);
                }
            }
            at::NAMED_USE_COMMANDBUTTON_ABILITY => {
                if let Some(unit) = self.unit_named(&first) {
                    world.named_use_command_button(unit, &second, None);
                }
            }
            at::NAMED_USE_COMMANDBUTTON_ABILITY_ON_NAMED => {
                let target = parm(&a.parms, 2).string_val;
                if let (Some(unit), Some(target)) =
                    (self.unit_named(&first), self.unit_named(&target))
                {
                    world.named_use_command_button(unit, &second, Some(ScriptAim::Unit(target)));
                }
            }
            at::NAMED_USE_COMMANDBUTTON_ABILITY_AT_WAYPOINT => {
                let way = parm(&a.parms, 2).string_val;
                if let Some(unit) = self.unit_named(&first) {
                    world.named_use_command_button(unit, &second, Some(ScriptAim::Waypoint(&way)));
                }
            }
            at::TEAM_USE_COMMANDBUTTON_ABILITY_ON_NAMED => {
                let target = parm(&a.parms, 2).string_val;
                if let Some(team) = self.team_named(world, &first) {
                    if let Some(target) = self.unit_named(&target) {
                        world.team_use_command_button_at(team, &second, ScriptAim::Unit(target));
                    }
                }
            }
            at::TEAM_USE_COMMANDBUTTON_ABILITY_AT_WAYPOINT => {
                let way = parm(&a.parms, 2).string_val;
                if let Some(team) = self.team_named(world, &first) {
                    world.team_use_command_button_at(team, &second, ScriptAim::Waypoint(&way));
                }
            }
            at::NAMED_USE_COMMANDBUTTON_ABILITY_USING_WAYPOINT_PATH => {
                let path = parm(&a.parms, 2).string_val;
                if let Some(unit) = self.unit_named(&first) {
                    world.button_order(ButtonOrder::Path {
                        unit,
                        ability: &second,
                        path: &path,
                    });
                }
            }
            at::TEAM_PARTIAL_USE_COMMANDBUTTON => {
                let percentage = parm(&a.parms, 0).real_val;
                let ability = parm(&a.parms, 2).string_val;
                if let Some(team) = self.team_named(world, &second) {
                    world.button_order(ButtonOrder::Partial {
                        team,
                        percentage,
                        ability: &ability,
                    });
                }
            }
            at::TEAM_ALL_USE_COMMANDBUTTON_ON_NAMED
            | at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_ENEMY_UNIT
            | at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_GARRISONED_BUILDING
            | at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_KINDOF
            | at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_ENEMY_BUILDING
            | at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_ENEMY_BUILDING_CLASS
            | at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_OBJECTTYPE
            | at::SKIRMISH_PERFORM_COMMANDBUTTON_ON_MOST_VALUABLE_OBJECT => {
                let name = parm(&a.parms, 2).string_val;
                let Some(team) = self.team_named(world, &first) else {
                    return true;
                };
                let search = match kind {
                    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NAMED => {
                        ButtonSearch::Named(self.unit_named(&name))
                    }
                    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_ENEMY_UNIT => {
                        ButtonSearch::NearestEnemy
                    }
                    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_GARRISONED_BUILDING => {
                        ButtonSearch::Garrisoned
                    }
                    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_KINDOF => ButtonSearch::Kind(third),
                    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_ENEMY_BUILDING => {
                        ButtonSearch::Building
                    }
                    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_ENEMY_BUILDING_CLASS => {
                        ButtonSearch::BuildingClass(third)
                    }
                    at::TEAM_ALL_USE_COMMANDBUTTON_ON_NEAREST_OBJECTTYPE => {
                        ButtonSearch::ObjectTypes {
                            name: &name,
                            list: self.object_types(&name).map_or_else(Vec::new, |types| {
                                (0..types.get_list_size())
                                    .map(|i| types.get_nth_in_list(i).to_owned())
                                    .collect()
                            }),
                        }
                    }
                    _ => ButtonSearch::MostValuable(parm(&a.parms, 2).real_val),
                };
                world.button_order(ButtonOrder::Search {
                    team,
                    ability: &second,
                    search,
                });
            }
            at::NAMED_FIRE_SPECIAL_POWER_AT_WAYPOINT => {
                let way = parm(&a.parms, 2).string_val;
                if let Some(unit) = self.unit_named(&first) {
                    world.named_fire_special_power(unit, &second, ScriptAim::Waypoint(&way));
                }
            }
            at::NAMED_FIRE_SPECIAL_POWER_AT_NAMED => {
                let target = parm(&a.parms, 2).string_val;
                if let (Some(unit), Some(target)) =
                    (self.unit_named(&first), self.unit_named(&target))
                {
                    world.named_fire_special_power(unit, &second, ScriptAim::Unit(target));
                }
            }
            at::TEAM_MOVE_TOWARDS_NEAREST_OBJECT_TYPE => {
                let area = parm(&a.parms, 2).string_val;
                if let Some(team) = self.team_named(world, &first) {
                    if let Some(area) = self.qualified_area(world, &area) {
                        let listed = self.object_types(&second).map(|types| {
                            (0..types.get_list_size())
                                .map(|i| types.get_nth_in_list(i).to_owned())
                                .collect()
                        });
                        world.move_order(MoveOrder::TeamMoveTowardsNearest {
                            team,
                            object_type: &second,
                            listed,
                            area,
                        });
                    }
                }
            }
            at::UNIT_MOVE_TOWARDS_NEAREST_OBJECT_TYPE => {
                let area = parm(&a.parms, 2).string_val;
                if let Some(unit) = self.unit_named(&first) {
                    if let Some(area) = self.qualified_area(world, &area) {
                        let listed = self.object_types(&second).map(|types| {
                            (0..types.get_list_size())
                                .map(|i| types.get_nth_in_list(i).to_owned())
                                .collect()
                        });
                        world.move_order(MoveOrder::UnitMoveTowardsNearest {
                            unit,
                            object_type: &second,
                            listed,
                            area,
                        });
                    }
                }
            }
            at::MOVE_TEAM_TO => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamMoveTo(team, &second));
                }
            }
            at::MOVE_NAMED_UNIT_TO => {
                if let Some(unit) = self.unit_named(&first) {
                    world.move_order(MoveOrder::UnitMoveTo(unit, &second));
                }
            }
            at::TEAM_FOLLOW_WAYPOINTS | at::TEAM_FOLLOW_WAYPOINTS_EXACT => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamFollow {
                        team,
                        label: &second,
                        as_team: third != 0,
                        exact: kind == at::TEAM_FOLLOW_WAYPOINTS_EXACT,
                    });
                }
            }
            at::TEAM_WANDER => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamWander(team, &second));
                }
            }
            at::TEAM_WANDER_IN_PLACE => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamWanderInPlace(team));
                }
            }
            at::TEAM_PANIC => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamPanic(team, &second));
                }
            }
            at::TEAM_FACE_NAMED => {
                if let Some(team) = self.team_named(world, &first) {
                    if let Some(face) = self.unit_named(&second) {
                        world.move_order(MoveOrder::TeamFaceNamed(team, face));
                    }
                }
            }
            at::TEAM_FACE_WAYPOINT => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamFaceWaypoint(team, &second));
                }
            }
            at::NAMED_GARRISON_SPECIFIC_BUILDING => {
                if let Some(unit) = self.unit_named(&first) {
                    if let Some(building) = self.unit_named(&second) {
                        world.move_order(MoveOrder::UnitGarrison(unit, building));
                    }
                }
            }
            at::NAMED_EXIT_BUILDING => {
                if let Some(unit) = self.unit_named(&first) {
                    world.move_order(MoveOrder::UnitExit(unit));
                }
            }
            at::NAMED_FACE_WAYPOINT => {
                if let Some(unit) = self.unit_named(&first) {
                    world.move_order(MoveOrder::UnitFaceWaypoint(unit, &second));
                }
            }
            at::EXIT_SPECIFIC_BUILDING => {
                if let Some(building) = self.unit_named(&first) {
                    world.move_order(MoveOrder::ExitBuilding(building));
                }
            }
            at::IDLE_ALL_UNITS => {
                for player in 0..world.player_count() {
                    if world.player_is_human(player) {
                        world.move_order(MoveOrder::PlayerIdle(player));
                    }
                }
            }
            at::RESUME_SUPPLY_TRUCKING => {
                // `doResumeSupplyTruckingForIdleUnits` with no player name: every human player.
                for player in 0..world.player_count() {
                    if world.player_is_human(player) {
                        world.move_order(MoveOrder::PlayerResume(player));
                    }
                }
            }
            at::NAMED_FOLLOW_WAYPOINTS | at::NAMED_FOLLOW_WAYPOINTS_EXACT => {
                if let Some(unit) = self.unit_named(&first) {
                    world.move_order(MoveOrder::UnitFollow {
                        unit,
                        label: &second,
                        exact: kind == at::NAMED_FOLLOW_WAYPOINTS_EXACT,
                    });
                }
            }
            at::SKIRMISH_FOLLOW_APPROACH_PATH | at::SKIRMISH_MOVE_TO_APPROACH_PATH => {
                if let Some(team) = self.team_named(world, &first) {
                    let follow = (kind == at::SKIRMISH_FOLLOW_APPROACH_PATH).then_some(third != 0);
                    world.move_order(MoveOrder::TeamSkirmishApproach {
                        team,
                        label: &second,
                        current: self.current_player,
                        follow,
                    });
                }
            }
            at::NAMED_GUARD => {
                if let Some(unit) = self.unit_named(&first) {
                    world.move_order(MoveOrder::UnitGuard(unit));
                }
            }
            at::TEAM_GUARD => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamGuard(team));
                }
            }
            at::TEAM_GUARD_POSITION => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamGuardWaypoint(team, &second));
                }
            }
            at::TEAM_GUARD_OBJECT => {
                let victim = self.unit_named(&second);
                if let (Some(team), Some(victim)) = (self.team_named(world, &first), victim) {
                    world.move_order(MoveOrder::TeamGuardObject(team, victim));
                }
            }
            at::TEAM_GUARD_AREA => {
                let area = self.qualified_area(world, &second);
                if let (Some(team), Some(area)) = (self.team_named(world, &first), area) {
                    world.move_order(MoveOrder::TeamGuardArea(team, &area));
                }
            }
            at::TEAM_GUARD_IN_TUNNEL_NETWORK => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamGuardTunnelNetwork(team));
                }
            }
            at::NAMED_ENTER_NAMED => {
                if let Some(unit) = self.unit_named(&first) {
                    if let Some(target) = self.unit_named(&second) {
                        world.move_order(MoveOrder::UnitEnter(unit, target));
                    }
                }
            }
            at::TEAM_ENTER_NAMED => {
                if let Some(team) = self.team_named(world, &first) {
                    if let Some(target) = self.unit_named(&second) {
                        world.move_order(MoveOrder::TeamEnter(team, target));
                    }
                }
            }
            at::NAMED_EXIT_ALL => {
                if let Some(unit) = self.unit_named(&first) {
                    world.move_order(MoveOrder::UnitExitAll(unit));
                }
            }
            at::TEAM_EXIT_ALL => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamExitAll(team));
                }
            }
            at::TEAM_GARRISON_SPECIFIC_BUILDING => {
                if let Some(team) = self.team_named(world, &first) {
                    if let Some(building) = self.unit_named(&second) {
                        world.move_order(MoveOrder::TeamGarrison(team, building));
                    }
                }
            }
            at::TEAM_GARRISON_NEAREST_BUILDING => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamGarrisonNearest(team));
                }
            }
            at::TEAM_CAPTURE_NEAREST_UNOWNED_FACTION_UNIT => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamCaptureNearestUnowned(team));
                }
            }
            at::TEAM_EXIT_ALL_BUILDINGS => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamExitBuildings(team));
                }
            }
            at::NAMED_SET_ATTITUDE => {
                if let Some(unit) = self.unit_named(&first) {
                    let attitude = parm(&a.parms, 1).int_val;
                    world.move_order(MoveOrder::UnitAttitude(unit, attitude));
                }
            }
            at::TEAM_SET_ATTITUDE => {
                if let Some(team) = self.team_named(world, &first) {
                    let attitude = parm(&a.parms, 1).int_val;
                    world.move_order(MoveOrder::TeamAttitude(team, attitude));
                }
            }
            at::TEAM_LOAD_TRANSPORTS => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamLoadTransports(team));
                }
            }
            at::NAMED_STOP => {
                if let Some(unit) = self.unit_named(&first) {
                    world.move_order(MoveOrder::UnitStop(unit));
                }
            }
            at::TEAM_STOP => {
                if let Some(team) = self.team_named(world, &first) {
                    world.move_order(MoveOrder::TeamStop(team));
                }
            }
            _ => return false,
        }
        true
    }
}
