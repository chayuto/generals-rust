//! The script actions that reach into the running game: special powers fired at
//! a target the computer player chooses. A child of `script_world.rs`.
//! Reference: `GameLogic/ScriptEngine/ScriptActions.cpp`. Packet `PKT-431`.
//! Verified by the recorded `dark_night` game of `tests/golden_game_frames.rs`,
//! where a skirmish computer player fires one targetless-at-start power. The
//! sneak attack move and a computer player that is not a skirmish one have not
//! run against the reference.

use super::*;
use crate::ai::ai_player_ops::{
    calc_closest_construction_zone_location, compute_superweapon_target,
    compute_superweapon_target_skirmish,
};
use crate::object::ocl_runtime::INVALID_ANGLE;
use crate::rules::command_button::COMMAND_FIRED_BY_SCRIPT;
use crate::rules::special_power::SpecialPowerTemplate;
use crate::rules::special_power_type::SpecialPowerType;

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
                        let _ = self.sim.dispatch_module(module, |m, sim, ctx| {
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
                .dispatch_module(module, |m, sim, ctx| {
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
