//! `PKT-432`: the `ScriptConditions` that read the state of single objects:
//! attackers, status bits, containers, completed waypoint paths and garrisons.
//! Reference: `GameLogic/ScriptEngine/ScriptConditions.cpp`. Golden test:
//! `tests/scripts/golden_script_conditions.rs`.

use zh_common::types::{Int, ObjectId, UnsignedInt, UnsignedShort};

use super::script_engine::{compare, parm, ScriptEngine, ScriptPlayer, ScriptTeamId, ScriptWorld};
use super::script_types::condition_type as ct;
use super::scripts::{Condition, Parameter};
use crate::rules::object_status_types::ObjectStatusMaskType;

/// `DamageInfoInput` of the body's last damage, as far as a condition reads it.
#[derive(Debug, Clone, Default)]
pub struct LastDamage {
    pub source_id: ObjectId,
    /// Empty for a null `m_sourceTemplate`.
    pub source_template: String,
    pub source_player_mask: UnsignedShort,
}

/// What a sighted condition asks of the objects in range.
#[derive(Debug, Clone, Copy)]
pub enum Sighting<'a> {
    /// `ENEMY_SIGHTED`: the `Parameter::REL_*` value the object answers to as
    /// its relationship, seen from the looking object.
    Alliance(Int),
    /// `TYPE_SIGHTED`: the template names asked for.
    Types(&'a [String]),
}

/// What `ContainModuleInterface` answers.
#[derive(Debug, Clone, Copy, Default)]
pub struct ContainReading {
    pub count: UnsignedInt,
    pub max: Int,
    pub entered_mask: UnsignedShort,
    pub garrisonable: bool,
}

/// One object as these conditions see it.
#[derive(Debug, Clone, Default)]
pub struct ConditionObject {
    pub template: String,
    pub status: ObjectStatusMaskType,
    /// `None` without a body that remembers its damage.
    pub damage: Option<LastDamage>,
    pub contain: Option<ContainReading>,
    /// `None` without an AI; `Some(None)` with no completed waypoint; else the
    /// three path labels of that waypoint.
    pub completed_path: Option<Option<[String; 3]>>,
}

impl ScriptEngine {
    /// `objectTypesFromParam`: the names of the list, or the name itself.
    fn type_names(&self, name: &str) -> Vec<String> {
        if name.is_empty() {
            return Vec::new();
        }
        match self.object_types(name) {
            Some(types) => (0..types.get_list_size())
                .map(|i| types.get_nth_in_list(i).to_string())
                .collect(),
            None => vec![name.to_string()],
        }
    }

    fn condition_unit(&self, world: &dyn ScriptWorld, name: &str) -> Option<ConditionObject> {
        world.condition_object(self.unit_named(name)?)
    }

    fn condition_members(
        &self,
        world: &dyn ScriptWorld,
        team: ScriptTeamId,
    ) -> Vec<ConditionObject> {
        world
            .team_members(team)
            .into_iter()
            .filter_map(|id| world.condition_object(id))
            .collect()
    }

    /// Whether the damage came from one of `types`: by the template the damage
    /// carries, else by the template of the attacker that still exists.
    fn damaged_by_type(world: &dyn ScriptWorld, damage: &LastDamage, types: &[String]) -> bool {
        if !damage.source_template.is_empty() {
            return types.contains(&damage.source_template);
        }
        world
            .condition_object(damage.source_id)
            .is_some_and(|a| types.contains(&a.template))
    }

    fn named_attacked_by_player(&self, world: &dyn ScriptWorld, c: &mut Condition) -> bool {
        let Some(damage) = self
            .condition_unit(world, &parm(&c.parms, 0).string_val)
            .and_then(|o| o.damage)
        else {
            return false;
        };
        let attacker = world
            .object_exists(damage.source_id)
            .then_some(damage.source_id);
        let player: Option<ScriptPlayer> = match damage.source_player_mask {
            0 => None,
            mask => world.player_from_mask(mask),
        };
        if player.is_none() && attacker.is_none() {
            return false;
        }
        // A name that finds no player matches damage that names none.
        let victim = self.player_from_parm(world, &mut c.parms, 1);
        player == victim || attacker.is_some_and(|a| world.object_controlling_player(a) == victim)
    }

    fn team_attacked_by_player(&self, world: &dyn ScriptWorld, c: &mut Condition) -> bool {
        let Some(team) = self.team_named(world, &parm(&c.parms, 0).string_val) else {
            return false;
        };
        for member in self.condition_members(world, team) {
            let Some(damage) = member.damage else {
                continue;
            };
            if !world.object_exists(damage.source_id) {
                continue;
            }
            // The player is only looked up once an attacker is found.
            let player = self.player_from_parm(world, &mut c.parms, 1);
            if world.object_controlling_player(damage.source_id) == player {
                return true;
            }
        }
        false
    }

    /// `evaluateTeamHasObjectStatus`.
    fn team_has_status(&self, world: &dyn ScriptWorld, parms: &[Parameter], entire: bool) -> bool {
        let Some(team) = self.team_named(world, &parm(parms, 0).string_val) else {
            return false;
        };
        let wanted = parm(parms, 1).object_status;
        for member in self.condition_members(world, team) {
            let has = member.status.test_for_any(&wanted) != 0;
            if entire != has {
                return has;
            }
        }
        entire
    }

    /// `evaluateUnitHasEmptied`: a container that held something when it was
    /// asked on the frame before and holds nothing now.
    fn unit_has_emptied(&mut self, world: &dyn ScriptWorld, name: &str) -> bool {
        let Some(id) = self.unit_named(name) else {
            return false;
        };
        let count = world
            .condition_object(id)
            .and_then(|o| o.contain)
            .map_or(0, |c| c.count) as Int;
        let frame = world.frame();
        let Some(status) = self.transport_statuses.iter_mut().find(|s| s.0 == id) else {
            self.transport_statuses.push((id, frame, count));
            return false;
        };
        if status.1 == frame.wrapping_sub(1) && status.2 > 0 && count == 0 {
            return true;
        }
        status.1 = frame;
        status.2 = count;
        false
    }

    fn garrisoned_buildings(&self, world: &dyn ScriptWorld, player: ScriptPlayer) -> Int {
        let mut count: Int = 0;
        for team in world.player_teams_in_order(player) {
            for member in self.condition_members(world, team) {
                if member
                    .contain
                    .is_some_and(|c| c.garrisonable && c.count > 0)
                {
                    count = count.wrapping_add(1);
                }
            }
        }
        count
    }

    /// The conditions of this module; `None` for any other type.
    pub(super) fn evaluate_state_condition(
        &mut self,
        world: &dyn ScriptWorld,
        c: &mut Condition,
    ) -> Option<bool> {
        let first = parm(&c.parms, 0).string_val;
        let answer = match c.condition_type {
            // The unit or team is looked up first, so that the player is not
            // looked up (and kept in the parameter) without one.
            ct::NAMED_DISCOVERED => self.unit_named(&first).is_some_and(|u| {
                self.player_from_parm(world, &mut c.parms, 1)
                    .is_some_and(|p| world.object_is_discovered(u, p))
            }),
            ct::TEAM_DISCOVERED => self.team_named(world, &first).is_some_and(|t| {
                self.player_from_parm(world, &mut c.parms, 1)
                    .is_some_and(|p| {
                        world
                            .team_members(t)
                            .into_iter()
                            .any(|m| world.object_is_discovered(m, p))
                    })
            }),
            // A condition saved without the player is false, as in the reference:
            // there is no parameter to look the player up in.
            ct::ENEMY_SIGHTED => self.unit_named(&first).is_some_and(|u| {
                let alliance = parm(&c.parms, 1).int_val;
                self.player_from_parm(world, &mut c.parms, 2)
                    .is_some_and(|p| world.object_sights(u, p, &Sighting::Alliance(alliance)))
            }),
            ct::TYPE_SIGHTED => self.unit_named(&first).is_some_and(|u| {
                self.player_from_parm(world, &mut c.parms, 2)
                    .is_some_and(|p| {
                        let types = self.type_names(&parm(&c.parms, 1).string_val);
                        world.object_sights(u, p, &Sighting::Types(&types))
                    })
            }),
            ct::NAMED_ATTACKED_BY_OBJECTTYPE => self
                .condition_unit(world, &first)
                .and_then(|o| o.damage)
                .is_some_and(|d| {
                    let types = self.type_names(&parm(&c.parms, 1).string_val);
                    Self::damaged_by_type(world, &d, &types)
                }),
            ct::TEAM_ATTACKED_BY_OBJECTTYPE => {
                let types = self.type_names(&parm(&c.parms, 1).string_val);
                self.team_named(world, &first).is_some_and(|t| {
                    self.condition_members(world, t)
                        .into_iter()
                        .filter_map(|o| o.damage)
                        .any(|d| Self::damaged_by_type(world, &d, &types))
                })
            }
            ct::NAMED_ATTACKED_BY_PLAYER => self.named_attacked_by_player(world, c),
            ct::TEAM_ATTACKED_BY_PLAYER => self.team_attacked_by_player(world, c),
            ct::UNIT_HAS_OBJECT_STATUS => {
                let wanted = parm(&c.parms, 1).object_status;
                self.condition_unit(world, &first)
                    .is_some_and(|o| o.status.test_for_any(&wanted) != 0)
            }
            ct::TEAM_ALL_HAS_OBJECT_STATUS => self.team_has_status(world, &c.parms, true),
            ct::TEAM_SOME_HAVE_OBJECT_STATUS => self.team_has_status(world, &c.parms, false),
            ct::BUILDING_ENTERED_BY_PLAYER => {
                let unit = parm(&c.parms, 1).string_val;
                let mask = self
                    .condition_unit(world, &unit)
                    .and_then(|o| o.contain)
                    .map_or(0, |contain| contain.entered_mask);
                mask != 0
                    && self
                        .player_from_parm(world, &mut c.parms, 0)
                        .is_some_and(|p| u32::from(mask) == 1u32.wrapping_shl(p as u32))
            }
            ct::NAMED_BUILDING_IS_EMPTY => self
                .condition_unit(world, &first)
                .and_then(|o| o.contain)
                .is_some_and(|contain| contain.count == 0),
            ct::NAMED_HAS_FREE_CONTAINER_SLOTS => self
                .condition_unit(world, &first)
                .and_then(|o| o.contain)
                .is_some_and(|contain| contain.count < contain.max as UnsignedInt),
            ct::UNIT_EMPTIED => self.unit_has_emptied(world, &first),
            ct::SKIRMISH_PLAYER_HAS_COMPARISON_GARRISONED => {
                match self.player_from_parm(world, &mut c.parms, 0) {
                    Some(p) => compare(
                        parm(&c.parms, 1).int_val,
                        self.garrisoned_buildings(world, p),
                        parm(&c.parms, 2).int_val,
                    ),
                    None => false,
                }
            }
            ct::NAMED_REACHED_WAYPOINTS_END => {
                let path = parm(&c.parms, 1).string_val;
                self.condition_unit(world, &first)
                    .and_then(|o| o.completed_path)
                    .flatten()
                    .is_some_and(|labels| labels.contains(&path))
            }
            ct::TEAM_REACHED_WAYPOINTS_END => {
                let path = parm(&c.parms, 1).string_val;
                self.team_named(world, &first).is_some_and(|t| {
                    self.condition_members(world, t)
                        .into_iter()
                        .filter_map(|o| o.completed_path.flatten())
                        .any(|labels| labels.contains(&path))
                })
            }
            // Both players are looked up, and the answer is always false.
            ct::PLAYER_DESTROYED_N_BUILDINGS_PLAYER => {
                self.player_from_parm(world, &mut c.parms, 0);
                self.player_from_parm(world, &mut c.parms, 2);
                false
            }
            _ => return None,
        };
        Some(answer)
    }
}
