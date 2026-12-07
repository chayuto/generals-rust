//! The script actions that reach into the running game: special powers fired at
//! a target the computer player chooses. A child of `script_world.rs`.
//! Reference: `GameLogic/ScriptEngine/ScriptActions.cpp`. Packet `PKT-431`.
//! Verified by the recorded `dark_night` game of `tests/golden_game_frames.rs`,
//! where a skirmish computer player fires one targetless-at-start power. The
//! sneak attack move and a computer player that is not a skirmish one have not
//! run against the reference.

use super::*;
use crate::ai::command_button_order::{
    do_command_button, do_command_button_at, group_do_command_button_at, ButtonAim,
};
use crate::modules::module::SpecialPowerFacet;
use crate::scripts::script_engine::ScriptAim;
use crate::ai::ai_player_ops::{
    calc_closest_construction_zone_location, compute_superweapon_target,
    compute_superweapon_target_skirmish,
};
use crate::object::ocl_runtime::INVALID_ANGLE;
use crate::rules::command_button::COMMAND_FIRED_BY_SCRIPT;
use crate::rules::special_power::SpecialPowerTemplate;
use crate::rules::special_power_type::SpecialPowerType;
use crate::sim::prelude::*;

impl LiveWorld<'_> {
    /// `doSkirmishFireSpecialPowerAtMostCost`, once the enemy is known: each team
    /// of the player fires from its first ready object.
    pub(super) fn fire_at_most_cost(
        &mut self,
        player: ScriptPlayer,
        name: &str,
        enemy: ScriptPlayer,
    ) {
        let Some(power) = self
            .sim
            .rules
            .special_power_store
            .find_special_power_template(name)
            .cloned()
        else {
            return;
        };
        let radius = if power.radius_cursor_radius() > 50.0 {
            power.radius_cursor_radius()
        } else {
            50.0
        };
        for team in self.player_teams(player) {
            for id in self.team_members(team.0 as ScriptTeamId) {
                let Some(slot) = self.slot(id) else {
                    continue;
                };
                let Some(module) = self.sim.find_special_power_module(slot, power.id()) else {
                    continue;
                };
                let ready = self.sim.special_power_module_ready(slot, power.id());
                if !ready.is_some_and(|(ready, _)| ready != 0) {
                    continue;
                }
                if let Some(at) = self.superweapon_target(player, slot, &power, enemy, radius) {
                    if at.x * at.x + at.y * at.y + at.z * at.z > 0.0 {
                        // The computer players go back to the world while it fires.
                        self.sim.world.ai_players = std::mem::take(self.ai_players.get_mut());
                        let _ = self.sim.dispatch_hook(Some("doSpecialPowerAtLocation"), module, |m, sim, ctx| {
                            if let Some(special) = m.as_special_power_mut() {
                                special.do_special_power_at_location(
                                    sim,
                                    ctx,
                                    &at,
                                    INVALID_ANGLE,
                                    COMMAND_FIRED_BY_SCRIPT,
                                );
                            }
                        });
                        *self.ai_players.get_mut() = std::mem::take(&mut self.sim.world.ai_players);
                    }
                }
                break;
            }
        }
    }

    /// `Player::computeSuperweaponTarget`: only a computer player has an answer.
    /// A sneak attack moves it to where its tunnel can be built.
    fn superweapon_target(
        &mut self,
        player: ScriptPlayer,
        source: ObjectSlot,
        power: &SpecialPowerTemplate,
        enemy: ScriptPlayer,
        radius: Real,
    ) -> Option<Coord3D> {
        let ai = self.ai_players.get_mut().get(&player)?.clone();
        let mut location = if ai.skirmish.is_some() {
            let record = self.sim.world.players.player(player)?.clone();
            compute_superweapon_target_skirmish(self.sim, &ai, &record, power, enemy, radius)?
        } else {
            compute_superweapon_target(self.sim, power, enemy, radius)?
        };
        if power.special_power_type() == SpecialPowerType::SneakAttack {
            let module = self.sim.find_special_power_module(source, power.id())?;
            let template = self
                .sim
                .dispatch_hook(Some("getReferenceThingTemplateName"), module, |m, sim, ctx| {
                    m.as_special_power_mut()
                        .and_then(|s| s.get_reference_thing_template_name(sim, ctx))
                })
                .ok()
                .flatten();
            if let Some(template) = template {
                let extent = self
                    .sim
                    .terrain
                    .terrain_logic()
                    .map_or_else(Default::default, |t| t.maximum_pathfind_extent());
                if !calc_closest_construction_zone_location(
                    self.sim,
                    &ai,
                    &template,
                    &mut location,
                    &extent,
                ) {
                    return None;
                }
            }
        }
        Some(location)
    }
}

impl LiveWorld<'_> {
    /// Where a script's button or power is aimed. `None` if the name is not found.
    fn button_aim(&self, aim: ScriptAim<'_>) -> Option<ButtonAim> {
        match aim {
            ScriptAim::Unit(id) => self.sim.find_object(id).map(|_| ButtonAim::Object(id)),
            ScriptAim::Waypoint(name) => self.waypoint_location(name).map(ButtonAim::Position),
        }
    }

    /// `doNamedUseCommandButtonAbility`, `...OnNamed` and `...AtWaypoint`: the
    /// unit presses every button of that name in its command set.
    pub(super) fn named_press(&mut self, unit: ObjectId, name: &str, aim: Option<ScriptAim<'_>>) {
        let Some(slot) = self.sim.find_object(unit) else {
            return;
        };
        let aim = match aim.map(|a| self.button_aim(a)) {
            Some(None) => return,
            found => found.flatten(),
        };
        // One lookup: pressing a button does not change the set that is read.
        let set = self.sim.object_command_set_string(slot);
        let Some(wanted) = self.sim.rules.command_store.find_command_button(name) else {
            return;
        };
        for index in 0..MAX_COMMANDS_PER_SET {
            if self.sim.rules.command_store.find_command_set(&set).is_none()
                || self.sim.command_set_button(&set, index) != Some(wanted)
            {
                continue;
            }
            let unported = match aim {
                Some(aim) => do_command_button_at(self.sim, slot, wanted, aim),
                None => do_command_button(self.sim, unit, slot, wanted),
            };
            if let Some(call) = unported {
                self.missing(call);
            }
        }
    }

    /// `doTeamUseCommandButtonAbilityOnNamed` and `...AtWaypoint`.
    pub(super) fn team_press_at(&mut self, team: ScriptTeamId, name: &str, aim: ScriptAim<'_>) {
        let Some(aim) = self.button_aim(aim) else {
            return;
        };
        let Some(button) = self.sim.rules.command_store.find_command_button(name) else {
            return;
        };
        let group = self.team_group(team);
        for call in group_do_command_button_at(self.sim, group, button, aim) {
            self.missing(call);
        }
    }

    /// `doNamedFireSpecialPowerAtWaypoint` and `...AtNamed`: the module is called
    /// directly, so a disabled unit is asked too.
    pub(super) fn named_power(&mut self, unit: ObjectId, name: &str, aim: ScriptAim<'_>) {
        let Some(slot) = self.sim.find_object(unit) else {
            return;
        };
        let store = &self.sim.rules.special_power_store;
        let Some(power) = store.find_special_power_template(name).map(SpecialPowerTemplate::id)
        else {
            return;
        };
        let Some(module) = self.sim.find_special_power_module(slot, power) else {
            return;
        };
        let Some(aim) = self.button_aim(aim) else {
            return;
        };
        let target = match aim {
            ButtonAim::Object(id) => self.sim.find_object(id),
            ButtonAim::Position(_) => None,
        };
        self.sim.with_special_power_module(
            module,
            &mut |sp: &mut dyn SpecialPowerFacet, sim, ctx| match (aim, target) {
                (ButtonAim::Position(at), _) => sp.do_special_power_at_location(
                    sim,
                    ctx,
                    &at,
                    INVALID_ANGLE,
                    COMMAND_FIRED_BY_SCRIPT,
                ),
                (_, Some(target)) => {
                    sp.do_special_power_at_object(sim, ctx, target, COMMAND_FIRED_BY_SCRIPT);
                }
                _ => {}
            },
        );
    }
}
