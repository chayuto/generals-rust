//! `PKT-432`: the `ScriptConditions` about trigger areas, and the skirmish ones
//! about areas, special powers, tech buildings and unmanned units. Reference:
//! `GameLogic/ScriptEngine/ScriptConditions.cpp`, `Team::allInside` and its
//! siblings in `Common/RTS/Team.cpp`, and
//! `ScriptEngine::getQualifiedTriggerAreaByName`. Golden test:
//! `tests/scripts/golden_script_areas.rs`.
//!
//! The world reports facts ([`AreaUnit`] and friends); the decisions, the cached
//! answers and the reference's quirks are here.

use zh_common::types::{Int, ObjectId, Real, UnsignedInt};

use super::script_engine::{compare, parm, ScriptEngine, ScriptPlayer, ScriptTeamId, ScriptWorld};
use super::script_types::condition_type as ct;
use super::scripts::{
    Condition, ENEMY_INNER_PERIMETER, ENEMY_OUTER_PERIMETER, INNER_PERIMETER, MY_INNER_PERIMETER,
    MY_OUTER_PERIMETER, OUTER_PERIMETER,
};

/// `LOCOMOTORSURFACE_GROUND`.
const SURFACE_GROUND: u32 = 1 << 0;
/// `LOCOMOTORSURFACE_AIR`.
const SURFACE_AIR: u32 = 1 << 3;

/// A member of a team as the area conditions see it, against one area.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AreaUnit {
    pub id: ObjectId,
    pub template_name: String,
    /// The locomotor set's surfaces of a unit with an AI.
    pub surfaces: Option<u32>,
    pub effectively_dead: bool,
    pub inert: bool,
    pub projectile: bool,
    pub is_crate: bool,
    pub build_cost: Int,
    pub unmanned: bool,
    pub entered: bool,
    pub exited: bool,
    pub inside: bool,
}

/// A named unit against one area.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct UnitArea {
    /// The position itself lies in the polygon.
    pub position_inside: bool,
    pub entered: bool,
    pub exited: bool,
}

/// A usable special power module of one of a player's objects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PowerModuleState {
    pub ready: bool,
    pub ready_frame: UnsignedInt,
}

/// `locoSetMatches`: bit 0 of the parameter asks for ground, bit 1 for air. A
/// thing without an AI counts as a ground unit.
fn surfaces_match(unit: &AreaUnit, wanted: u32) -> bool {
    let mut mask = 0;
    if wanted & 1 != 0 {
        mask |= SURFACE_GROUND;
    }
    if wanted & 2 != 0 {
        mask |= SURFACE_AIR;
    }
    unit.surfaces.unwrap_or(SURFACE_GROUND) & mask != 0
}

/// The members a team condition looks at.
fn considered(units: &[AreaUnit], wanted: u32) -> impl Iterator<Item = &AreaUnit> {
    units
        .iter()
        .filter(move |u| surfaces_match(u, wanted) && !u.effectively_dead && !u.inert)
}

fn all_inside(
    world: &dyn ScriptWorld,
    team: ScriptTeamId,
    units: &[AreaUnit],
    wanted: u32,
) -> bool {
    if !world.team_has_any_objects(team) {
        return false;
    }
    let mut any = false;
    for unit in considered(units, wanted) {
        if !unit.inside {
            return false;
        }
        any = true;
    }
    any
}

fn some_inside_some_outside(units: &[AreaUnit], wanted: u32) -> bool {
    considered(units, wanted).any(|u| u.inside) && considered(units, wanted).any(|u| !u.inside)
}

impl ScriptEngine {
    /// `getQualifiedTriggerAreaByName`: the area's name, if the map has it.
    pub(crate) fn qualified_area(&self, world: &dyn ScriptWorld, name: &str) -> Option<String> {
        let name = if name == MY_INNER_PERIMETER || name == MY_OUTER_PERIMETER {
            let index = world
                .player_start_index(self.current_player?)
                .wrapping_add(1);
            let base = if name == MY_INNER_PERIMETER {
                INNER_PERIMETER
            } else {
                OUTER_PERIMETER
            };
            format!("{base}{index}")
        } else if name == ENEMY_INNER_PERIMETER || name == ENEMY_OUTER_PERIMETER {
            let index = self
                .current_player
                .and_then(|p| world.player_current_enemy(p))
                .map_or(-1, |e| world.player_start_index(e).wrapping_add(1));
            let base = if name == ENEMY_INNER_PERIMETER {
                INNER_PERIMETER
            } else {
                OUTER_PERIMETER
            };
            format!("{base}{index}")
        } else {
            name.to_owned()
        };
        world.trigger_area_exists(&name).then_some(name)
    }

    /// Whether a team of the player had a member enter or leave an area.
    fn player_area_traffic(&self, world: &dyn ScriptWorld, player: ScriptPlayer) -> bool {
        world
            .player_teams_in_order(player)
            .into_iter()
            .any(|t| world.team_entered_or_exited(t))
    }

    /// The members of all the player's teams.
    fn player_units(
        &self,
        world: &dyn ScriptWorld,
        player: ScriptPlayer,
        area: &str,
    ) -> Vec<AreaUnit> {
        world
            .player_teams_in_order(player)
            .into_iter()
            .flat_map(|t| world.area_units(t, area))
            .collect()
    }

    /// The area conditions; `None` for other types.
    pub(crate) fn evaluate_area_condition(
        &mut self,
        world: &mut dyn ScriptWorld,
        c: &mut Condition,
    ) -> Option<bool> {
        let answer = match c.condition_type {
            ct::TEAM_INSIDE_AREA_PARTIALLY => self.team_inside(world, c, false),
            ct::TEAM_INSIDE_AREA_ENTIRELY => self.team_inside(world, c, true),
            ct::TEAM_OUTSIDE_AREA_ENTIRELY => {
                !(self.team_inside(world, c, true) || self.team_inside(world, c, false))
            }
            ct::TEAM_ENTERED_AREA_ENTIRELY
            | ct::TEAM_ENTERED_AREA_PARTIALLY
            | ct::TEAM_EXITED_AREA_ENTIRELY
            | ct::TEAM_EXITED_AREA_PARTIALLY => self.team_crossed(world, c),
            ct::NAMED_INSIDE_AREA => self.named_area(world, c).is_some_and(|u| u.position_inside),
            // Also true for a unit or area that does not exist.
            ct::NAMED_OUTSIDE_AREA => !self.named_area(world, c).is_some_and(|u| u.position_inside),
            ct::NAMED_ENTERED_AREA => self.named_area(world, c).is_some_and(|u| u.entered),
            ct::NAMED_EXITED_AREA => self.named_area(world, c).is_some_and(|u| u.exited),
            ct::PLAYER_HAS_COMPARISON_UNIT_TYPE_IN_TRIGGER_AREA => self.type_in_area(world, c),
            ct::PLAYER_HAS_COMPARISON_UNIT_KIND_IN_TRIGGER_AREA => self.kind_in_area(world, c),
            ct::SKIRMISH_VALUE_IN_AREA => self.value_in_area(world, c),
            ct::SKIRMISH_PLAYER_HAS_UNITS_IN_AREA => self.units_in_area(world, c),
            ct::SKIRMISH_PLAYER_IS_OUTSIDE_AREA => {
                let name = parm(&c.parms, 1).string_val;
                if self.player_from_parm(world, &mut c.parms, 0).is_none()
                    || self.qualified_area(world, &name).is_none()
                {
                    false
                } else {
                    !self.units_in_area(world, c)
                }
            }
            ct::SKIRMISH_SPECIAL_POWER_READY => self.special_power_ready(world, c),
            ct::SKIRMISH_COMMAND_BUTTON_READY_ALL | ct::SKIRMISH_COMMAND_BUTTON_READY_PARTIAL => {
                let all = c.condition_type == ct::SKIRMISH_COMMAND_BUTTON_READY_ALL;
                let (team, button) = (parm(&c.parms, 1), parm(&c.parms, 2));
                let found = self.team_named(world, &team.string_val);
                world.command_button_ready(&team, found, &button, all)
            }
            ct::SKIRMISH_TECH_BUILDING_WITHIN_DISTANCE => self.tech_building_near(world, c),
            ct::SKIRMISH_UNOWNED_FACTION_UNIT_EXISTS => {
                let count = world.neutral_player().map_or(None, |neutral| {
                    Some(
                        world
                            .player_teams_in_order(neutral)
                            .into_iter()
                            .flat_map(|t| world.area_units(t, ""))
                            .filter(|u| u.unmanned)
                            .count() as Int,
                    )
                });
                count.is_some_and(|n| {
                    compare(parm(&c.parms, 1).int_val, n, parm(&c.parms, 2).int_val)
                })
            }
            _ => return None,
        };
        Some(answer)
    }

    /// `evaluateTeamInsideAreaEntirely` and `...Partially`.
    fn team_inside(&self, world: &dyn ScriptWorld, c: &Condition, entirely: bool) -> bool {
        let team = self.team_named(world, &parm(&c.parms, 0).string_val);
        let area = self.qualified_area(world, &parm(&c.parms, 1).string_val);
        let (Some(team), Some(area)) = (team, area) else {
            return false;
        };
        let wanted = parm(&c.parms, 2).int_val as u32;
        let units = world.area_units(team, &area);
        if entirely {
            all_inside(world, team, &units, wanted)
        } else {
            some_inside_some_outside(&units, wanted) || all_inside(world, team, &units, wanted)
        }
    }

    /// `didAllEnter`, `didPartialEnter`, `didAllExit` and `didPartialExit`.
    fn team_crossed(&self, world: &dyn ScriptWorld, c: &Condition) -> bool {
        let Some(team) = self.team_named(world, &parm(&c.parms, 0).string_val) else {
            return false;
        };
        let Some(area) = self.qualified_area(world, &parm(&c.parms, 1).string_val) else {
            return false;
        };
        if !world.team_entered_or_exited(team) {
            return false;
        }
        let wanted = parm(&c.parms, 2).int_val as u32;
        let units = world.area_units(team, &area);
        let mut units = considered(&units, wanted);
        match c.condition_type {
            ct::TEAM_ENTERED_AREA_PARTIALLY => units.any(|u| u.entered),
            ct::TEAM_EXITED_AREA_PARTIALLY => units.any(|u| u.exited),
            ct::TEAM_ENTERED_AREA_ENTIRELY => {
                let mut entered = false;
                for unit in units {
                    if unit.entered {
                        entered = true;
                    } else if !unit.inside {
                        return false;
                    }
                }
                entered
            }
            _ => {
                let mut exited = false;
                for unit in units {
                    if unit.exited {
                        exited = true;
                    } else if unit.inside {
                        return false;
                    }
                }
                exited
            }
        }
    }

    fn named_area(&self, world: &dyn ScriptWorld, c: &Condition) -> Option<UnitArea> {
        let unit: ObjectId = self.unit_named(&parm(&c.parms, 0).string_val)?;
        if !world.object_exists(unit) {
            return None;
        }
        let area = self.qualified_area(world, &parm(&c.parms, 1).string_val)?;
        Some(world.unit_area(unit, &area))
    }

    /// The answer kept while no team member crossed an area and, by `stale`, no
    /// object was made or destroyed.
    fn kept_area_answer(
        &self,
        world: &dyn ScriptWorld,
        player: ScriptPlayer,
        c: &Condition,
        stale: bool,
    ) -> Option<bool> {
        if c.custom_data == 0 || stale || self.player_area_traffic(world, player) {
            return None;
        }
        match c.custom_data {
            1 => Some(true),
            -1 => Some(false),
            _ => None,
        }
    }

    fn keep_area_answer(&self, c: &mut Condition, answer: bool) -> bool {
        c.custom_data = if answer { 1 } else { -1 };
        c.custom_frame = self.frame_object_count_changed;
        answer
    }

    /// `evaluatePlayerHasUnitTypeInArea`.
    fn type_in_area(&mut self, world: &dyn ScriptWorld, c: &mut Condition) -> bool {
        let Some(area) = self.qualified_area(world, &parm(&c.parms, 4).string_val) else {
            return false;
        };
        let Some(player) = self.player_from_parm(world, &mut c.parms, 0) else {
            return false;
        };
        let stale = self.frame_object_count_changed > c.custom_frame;
        if let Some(answer) = self.kept_area_answer(world, player, c, stale) {
            return answer;
        }
        let name = parm(&c.parms, 3).string_val;
        let in_set = |template: &str| match self.object_types(&name) {
            Some(types) => {
                (0..types.get_list_size()).any(|i| types.get_nth_in_list(i).to_string() == template)
            }
            None => template == name,
        };
        let count = self
            .player_units(world, player, &area)
            .iter()
            .filter(|u| in_set(&u.template_name) && u.inside)
            // Crates count although they are dead.
            .filter(|u| !(u.effectively_dead || u.inert) || u.is_crate)
            .count() as Int;
        let answer = compare(parm(&c.parms, 1).int_val, count, parm(&c.parms, 2).int_val);
        self.keep_area_answer(c, answer)
    }

    /// `evaluatePlayerHasUnitKindInArea`. It keeps the object count frame where
    /// the answer belongs and never sets the frame.
    fn kind_in_area(&mut self, world: &dyn ScriptWorld, c: &mut Condition) -> bool {
        let Some(area) = self.qualified_area(world, &parm(&c.parms, 4).string_val) else {
            return false;
        };
        let kind = parm(&c.parms, 3).int_val;
        let Some(player) = self.player_from_parm(world, &mut c.parms, 0) else {
            return false;
        };
        let stale = self.frame_object_count_changed > c.custom_frame;
        if let Some(answer) = self.kept_area_answer(world, player, c, stale) {
            return answer;
        }
        let count = self
            .player_units(world, player, &area)
            .iter()
            .filter(|u| world.object_is_kind(u.id, kind) && u.inside)
            .filter(|u| !(u.effectively_dead || u.inert))
            .count() as Int;
        let answer = compare(parm(&c.parms, 1).int_val, count, parm(&c.parms, 2).int_val);
        c.custom_data = self.frame_object_count_changed as Int;
        answer
    }

    /// `evaluateSkirmishValueInArea`.
    fn value_in_area(&mut self, world: &dyn ScriptWorld, c: &mut Condition) -> bool {
        let Some(player) = self.player_from_parm(world, &mut c.parms, 0) else {
            return false;
        };
        let Some(area) = self.qualified_area(world, &parm(&c.parms, 3).string_val) else {
            return false;
        };
        let stale = self.frame_object_count_changed != c.custom_frame;
        if let Some(answer) = self.kept_area_answer(world, player, c, stale) {
            return answer;
        }
        let total = self
            .player_units(world, player, &area)
            .iter()
            .filter(|u| !u.inert && u.inside && !u.effectively_dead)
            .fold(0 as Int, |sum, u| sum.wrapping_add(u.build_cost));
        let answer = compare(parm(&c.parms, 1).int_val, total, parm(&c.parms, 2).int_val);
        self.keep_area_answer(c, answer)
    }

    /// `evaluateSkirmishPlayerHasUnitsInArea`.
    fn units_in_area(&mut self, world: &dyn ScriptWorld, c: &mut Condition) -> bool {
        let Some(area) = self.qualified_area(world, &parm(&c.parms, 1).string_val) else {
            return false;
        };
        let Some(player) = self.player_from_parm(world, &mut c.parms, 0) else {
            return false;
        };
        let stale = self.frame_object_count_changed > c.custom_frame;
        if let Some(answer) = self.kept_area_answer(world, player, c, stale) {
            return answer;
        }
        let answer = self
            .player_units(world, player, &area)
            .iter()
            .any(|u| u.inside && !(u.effectively_dead || u.inert || u.projectile));
        self.keep_area_answer(c, answer)
    }

    /// `evaluateSkirmishSpecialPowerIsReady`. The parameter's number keeps the
    /// frame before which it need not look again, or -1 for never.
    fn special_power_ready(&mut self, world: &mut dyn ScriptWorld, c: &mut Condition) -> bool {
        let cached = parm(&c.parms, 1).int_val;
        let frame = world.frame();
        if cached == -1 || (cached > 0 && cached as UnsignedInt > frame) {
            return false;
        }
        let mut next = (frame as Int).wrapping_add(300);
        let power = parm(&c.parms, 1).string_val;
        if !world.has_special_power(&power) {
            if let Some(p) = c.parms.get_mut(1) {
                p.int_val = -1;
            }
            return false;
        }
        let Some(player) = self.player_from_parm(world, &mut c.parms, 0) else {
            return false;
        };
        for module in world.special_power_modules(player, &power) {
            if module.ready {
                return true;
            }
            if module.ready_frame < next as UnsignedInt {
                next = module.ready_frame as Int;
            }
        }
        if let Some(p) = c.parms.get_mut(1) {
            p.int_val = next;
        }
        false
    }

    /// `evaluateSkirmishPlayerTechBuildingWithinDistancePerimeter`: asked once.
    fn tech_building_near(&mut self, world: &dyn ScriptWorld, c: &mut Condition) -> bool {
        let Some(player) = self.player_from_parm(world, &mut c.parms, 0) else {
            return false;
        };
        match c.custom_data {
            1 => return true,
            -1 => return false,
            _ => {}
        }
        let Some(area) = self.qualified_area(world, &parm(&c.parms, 2).string_val) else {
            return false;
        };
        let distance: Real = parm(&c.parms, 1).real_val;
        let answer = world.tech_building_within(player, &area, distance);
        c.custom_data = if answer { 1 } else { -1 };
        answer
    }
}
