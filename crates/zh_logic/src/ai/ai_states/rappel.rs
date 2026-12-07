//! `PKT-429`: `AIRappelState`, a unit sliding down a rope to the ground or onto a
//! building, which it clears of up to two enemies and enters. Packet doc:
//! `packets/phase6/PKT-429_AIStates.md`. Golden test:
//! `tests/pathfind/golden_s11_container_states.rs`.
//!
//! `CombatDropKillFX` is client only and left out. The score and experience the
//! rappeller gets for the enemies it kills inside (`scoreTheKill`) are held by
//! `tests/updates/rappel_kill_scoring_sim.rs`, not by the vectors, whose sides are not
//! playable. Not held by the vectors: a drop to or from a bridge, and
//! stealthed enemies inside.

use crate::sim::container_of;
use crate::arena::{ModuleContext, ObjectSlot};
use crate::combat::damage::DamageInfo;
use crate::modules::contain::open_contain::kill_object;
use crate::modules::module::CommandSourceType;
use crate::modules::update::ai_update::{
    self, ai, AiCommandParms, AiCommandType, FAST_AS_POSSIBLE,
};
use crate::modules::update::physics_update;
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::kind_of::KindOfType;
use crate::rules::model_state::ModelConditionFlagType;
use crate::sim::{FindPositionOptions, SimApi};
use zh_common::core::state_machine::StateReturnType;
use zh_common::ini::LOGICFRAMES_PER_SECOND;
use zh_common::math::{gm_cosf, gm_fabsf, gm_sinf, PI};
use zh_common::types::{Bool, Int, Real, Relationship, XferVersion, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

/// `MAX_TO_KILL`: a rappeller that kills this many dies too.
const MAX_TO_KILL: Int = 2;

/// The members of an `AIRappelState`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RappelState {
    /// `m_rappelRate`, negative: the fastest the unit may fall.
    pub rate: Real,
    pub dest_z: Real,
    pub target_is_bldg: Bool,
}

impl RappelState {
    /// `AIRappelState::xfer`.
    pub fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)?;
        xfer.xfer_real(&mut self.rate)?;
        xfer.xfer_real(&mut self.dest_z)?;
        xfer.xfer_bool(&mut self.target_is_bldg)
    }
}

/// `getMachineGoalObject`, if it still lives.
fn live_goal(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<ObjectSlot> {
    let id = ai(sim, ctx).machine.goal_object_id;
    let slot = sim.find_object(id)?;
    let alive = sim.object(slot)?.is_effectively_dead() == FALSE;
    alive.then_some(slot)
}

pub fn on_enter(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    if sim.object_is_kind_of(owner, KindOfType::CanRappel) == FALSE {
        return StateReturnType::Failure;
    }
    sim.set_model_condition_state(owner, ModelConditionFlagType::Rappelling);
    physics_update::reset_dynamic_physics(sim, owner);

    let bldg =
        live_goal(sim, ctx).filter(|&b| sim.object_is_kind_of(b, KindOfType::Structure) != FALSE);
    let Some(pos) = sim.object(owner).map(|o| *o.thing.get_position()) else {
        return StateReturnType::Failure;
    };
    let layer = sim.get_highest_layer_for_destination(&pos, TRUE);
    let mut dest_z = sim.get_layer_height(pos.x, pos.y, layer);
    match bldg.and_then(|b| sim.object(b)) {
        Some(o) => dest_z += o.geometry.get_max_height_above_position(),
        None => sim.set_object_layer(owner, layer),
    }

    let gravity = sim.rules().global_data.gravity;
    let max_rate = gm_fabsf(gravity) * LOGICFRAMES_PER_SECOND as Real * 2.5;
    let desired = ai(sim, ctx).desired_speed;
    let rate = -(if desired < max_rate {
        desired
    } else {
        max_rate
    });
    ai(sim, ctx).machine.rappel = RappelState {
        rate,
        dest_z,
        target_is_bldg: Bool::from(bldg.is_some()),
    };
    StateReturnType::Continue
}

pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> StateReturnType {
    let owner = ctx.owner_slot;
    let Some(pos) = sim.object(owner).map(|o| *o.thing.get_position()) else {
        return StateReturnType::Failure;
    };
    let mut state = ai(sim, ctx).machine.rappel;
    let bldg = live_goal(sim, ctx);
    // A destroyed target leaves the ground to head for.
    if state.target_is_bldg != FALSE && bldg.is_none() {
        state.target_is_bldg = FALSE;
        state.dest_z = sim.terrain().get_ground_height(pos.x, pos.y, None);
    }

    if let Some(physics) = physics_update::physics_mut(sim, owner) {
        physics.scrub_velocity_2d(0.0);
        physics.scrub_velocity_z(state.rate);
    }

    if state.target_is_bldg == FALSE {
        // Every frame: the unit may have moved over other ground.
        let layer = sim.object(owner).map(|o| o.layer);
        if let Some(layer) = layer {
            state.dest_z = sim.get_layer_height(pos.x, pos.y, layer);
        }
    }
    ai(sim, ctx).machine.rappel = state;
    if !(pos.z <= state.dest_z) {
        return StateReturnType::Continue;
    }

    let mut landed = pos;
    landed.z = state.dest_z;
    sim.set_object_position(owner, &landed);
    if let Some(bldg) = bldg.filter(|_| state.target_is_bldg != FALSE) {
        arrive(sim, ctx, bldg);
    }
    StateReturnType::Success
}

/// The rappeller reaches the roof: it kills enemies inside, and enters unless
/// it killed two or the building takes it not.
fn arrive(sim: &mut dyn SimApi, ctx: ModuleContext, bldg: ObjectSlot) {
    let owner = ctx.owner_slot;
    if kill_enemies_in_container(sim, owner, bldg) == MAX_TO_KILL {
        kill_object(sim, owner, DamageType::Unresistable, DeathType::Normal);
    } else if sim.object_has_contain(bldg) != FALSE
        && sim.is_valid_container_for(bldg, owner, TRUE) != FALSE
    {
        sim.contain_add(bldg, owner);
    } else {
        put_beside(sim, ctx, bldg);
    }
}

/// `killEnemiesInContainer` with `findEnemyInContainer`.
pub fn kill_enemies_in_container(sim: &mut dyn SimApi, killer: ObjectSlot, bldg: ObjectSlot) -> Int {
    let mut killed = 0;
    while killed < MAX_TO_KILL {
        let enemy = sim
            .contain_items(bldg)
            .into_iter()
            .filter_map(|id| sim.find_object(id))
            .find(|&rider| {
                sim.object(rider)
                    .is_some_and(|o| o.is_effectively_dead() == FALSE)
                    // The killer's view of the other, not the reverse.
                    && sim.player_relationship(killer, rider) == Relationship::Enemies
            });
        let Some(enemy) = enemy else {
            break;
        };
        let holder = container_of(sim, enemy);
        if let Some(holder) = holder {
            sim.contain_remove(holder, enemy, FALSE);
        }
        // `killer->scoreTheKill(enemy)`, before the kill: the skill points, the bounty and
        // the killer's experience.
        if let Some(killer_id) = sim.object(killer).map(|o| o.id) {
            sim.notify_object_killed(enemy, killer_id, &DamageInfo::default());
        }
        kill_object(sim, enemy, DamageType::Unresistable, DeathType::Normal);
        killed += 1;
    }
    killed
}

/// A building without room: start on the ground by it, and walk out.
fn put_beside(sim: &mut dyn SimApi, ctx: ModuleContext, bldg: ObjectSlot) {
    let owner = ctx.owner_slot;
    let own_radius = sim
        .object(owner)
        .map(|o| o.geometry.get_bounding_circle_radius());
    let Some((own_radius, (radius, mut start, exit_angle, bldg_id))) =
        own_radius.zip(sim.object(bldg).map(|o| {
            (
                o.geometry.get_bounding_circle_radius(),
                *o.thing.get_position(),
                o.thing.get_orientation(),
                o.id,
            )
        }))
    else {
        return;
    };
    let offset = if own_radius < radius {
        own_radius
    } else {
        radius
    };
    let angle = sim.rng_logic_real(PI, 2.0 * PI);
    start.x += offset * gm_cosf(angle);
    start.y += offset * gm_sinf(angle);
    start.z = sim.terrain().get_ground_height(start.x, start.y, None);
    sim.set_object_position(owner, &start);
    sim.set_object_orientation(owner, exit_angle);

    let options = FindPositionOptions {
        start_angle: Some((1.5 * f64::from(PI)) as Real),
        max_radius: 200.0,
        ..FindPositionOptions::default()
    };
    if let Some(end) = sim.find_position_around(&start, &options) {
        let mut parms = AiCommandParms::new(AiCommandType::FollowPath, CommandSourceType::FromAi);
        parms.coords = vec![end];
        parms.obj = Some(bldg_id);
        ai_update::execute_command(sim, ctx, &parms);
    }
}

pub fn on_exit(sim: &mut dyn SimApi, ctx: ModuleContext) {
    sim.clear_model_condition_state(ctx.owner_slot, ModelConditionFlagType::Rappelling);
    ai(sim, ctx).desired_speed = FAST_AS_POSSIBLE;
}
