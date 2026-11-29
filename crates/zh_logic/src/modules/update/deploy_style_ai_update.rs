//! `PKT-319`: `DeployStyleAIUpdate`, a unit that unpacks to attack and packs up
//! to move. Reference: `DeployStyleAIUpdate.cpp` (no packet document). Golden
//! test: `golden_s18_deploy_style.rs`.
//!
//! The sounds and the drawable's animation frame of manual animations are
//! client state and are left out. Loading a saved module is not supported.

use std::any::Any;
use std::sync::Arc;

use crate::ai::ai_state_machine::{self as machine, state_id};
use crate::arena::ModuleContext;
use crate::modules::module::{AiUpdateFacet, BehaviorModule, ModuleData};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{boolean, duration};
use crate::modules::update::ai_update::{self, turrets, AiUpdate, AiUpdateModuleData, DerivedAi};
use crate::object::weapon_queries;
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::SimApi;
use zh_common::types::{Bool, Int, UnsignedInt, UpdateSleepTime, XferVersion, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

module_data! {
    /// `DeployStyleAIUpdateModuleData`.
    DeployStyleAIUpdateModuleData = "DeployStyleAIUpdate";
    part ai: AiUpdateModuleData = AiUpdateModuleData::new;
    "UnpackTime" => unpack_time: UnsignedInt = 0, duration;
    "PackTime" => pack_time: UnsignedInt = 0, duration;
    "ResetTurretBeforePacking" => reset_turret_before_packing: Bool = FALSE, boolean;
    "TurretsFunctionOnlyWhenDeployed" =>
        turrets_function_only_when_deployed: Bool = FALSE, boolean;
    "TurretsMustCenterBeforePacking" =>
        turrets_must_center_before_packing: Bool = FALSE, boolean;
    "ManualDeployAnimations" => manual_deploy_animations: Bool = FALSE, boolean;
}

/// `DeployStateTypes`, saved as an `Int`.
pub const READY_TO_MOVE: Int = 0;
pub const DEPLOY: Int = 1;
pub const READY_TO_ATTACK: Int = 2;
pub const UNDEPLOY: Int = 3;
pub const ALIGNING_TURRETS: Int = 4;

/// The members `DeployStyleAIUpdate` adds.
#[derive(Debug, Clone)]
pub struct DeployStyleAi {
    pub data: Arc<DeployStyleAIUpdateModuleData>,
    /// `m_state`.
    pub state: Int,
    /// `m_frameToWaitForDeploy`.
    pub frame_to_wait_for_deploy: UnsignedInt,
}

impl DeployStyleAi {
    /// What `DeployStyleAIUpdate::xfer` writes after the base.
    pub fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut state = self.state.to_le_bytes();
        xfer.xfer_user(&mut state)?;
        self.state = Int::from_le_bytes(state);
        xfer.xfer_unsigned_int(&mut self.frame_to_wait_for_deploy)
    }

    /// The derived class's version byte.
    pub fn xfer_version(xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version: XferVersion = 4;
        xfer.xfer_version(&mut version, 4)
    }
}

fn deploy(ai: &mut AiUpdate) -> &mut DeployStyleAi {
    match &mut ai.derived {
        DerivedAi::DeployStyle(deploy) => deploy,
        _ => panic!("a module without the deploy states"),
    }
}

fn members(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut DeployStyleAi {
    deploy(ai_update::ai(sim, ctx))
}

/// Whether the current weapon reaches the victim, or the attacked spot.
fn is_in_range(sim: &mut dyn SimApi, ctx: ModuleContext) -> Bool {
    let owner = ctx.owner_slot;
    let Some(weapon) = sim.object(owner).and_then(|o| {
        let set = &o.weapon_set;
        if set.has_any_weapon() == FALSE {
            return None;
        }
        set.get_weapon_in_weapon_slot(set.get_cur_weapon_slot())
            .cloned()
    }) else {
        return FALSE;
    };
    let victim = ai_update::ai(sim, ctx).current_victim_id;
    if let Some(victim) = sim.find_object(victim) {
        return weapon_queries::is_within_attack_range(&weapon, &*sim, owner, victim);
    }
    // The module is out of the arena while it runs: ask it, not the object.
    let state = ai_update::ai(sim, ctx);
    if state.current_victim_id != zh_common::types::ObjectId::INVALID {
        return FALSE;
    }
    let pos = state.goal_of().1;
    let attacking = sim
        .object(owner)
        .is_some_and(|o| o.status.test(ObjectStatusType::IsAttacking.as_i32()) != FALSE);
    if !attacking {
        return FALSE;
    }
    weapon_queries::is_within_attack_range_of_position(&weapon, &*sim, owner, &pos)
}

/// `DeployStyleAIUpdate::update`.
pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
    let owner = ctx.owner_slot;
    let now = sim.frame();
    let data = members(sim, ctx).data.clone();

    let state = ai_update::ai(sim, ctx);
    let trying_to_move = state.waiting_for_path != FALSE || state.path.is_some();
    let trying_to_attack = state.is_attacking() != FALSE;
    let guard_idle =
        state.machine.current_state_id() == state_id::GUARD && state.machine.guard.is_guard_idle();
    let in_range = trying_to_attack && is_in_range(sim, ctx) != FALSE;

    let waiting = members(sim, ctx).frame_to_wait_for_deploy;
    if waiting != 0 && now >= waiting {
        match members(sim, ctx).state {
            DEPLOY => set_my_state(sim, ctx, READY_TO_ATTACK, FALSE),
            UNDEPLOY => set_my_state(sim, ctx, READY_TO_MOVE, FALSE),
            _ => {}
        }
    }

    // A moving unit may not deploy; the retail build does not ask.
    let may_deploy = cfg!(feature = "retail-crc") || !trying_to_move;
    if may_deploy && (in_range || guard_idle) {
        match members(sim, ctx).state {
            READY_TO_MOVE => set_my_state(sim, ctx, DEPLOY, FALSE),
            UNDEPLOY => {
                if members(sim, ctx).frame_to_wait_for_deploy != 0 {
                    set_my_state(sim, ctx, DEPLOY, TRUE);
                }
            }
            ALIGNING_TURRETS => set_my_state(sim, ctx, READY_TO_ATTACK, FALSE),
            _ => {}
        }
    } else if trying_to_move {
        match members(sim, ctx).state {
            READY_TO_ATTACK => {
                let centre = turrets::cur_turret(sim, ctx).is_some()
                    && data.turrets_must_center_before_packing != FALSE;
                let next = if centre { ALIGNING_TURRETS } else { UNDEPLOY };
                set_my_state(sim, ctx, next, FALSE);
            }
            DEPLOY => {
                if members(sim, ctx).frame_to_wait_for_deploy != 0 {
                    set_my_state(sim, ctx, UNDEPLOY, TRUE);
                }
            }
            ALIGNING_TURRETS => {
                if let Some(turret) = turrets::cur_turret(sim, ctx) {
                    let building = sim.object(owner).is_some_and(|o| {
                        o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE
                    });
                    let state = ai_update::ai(sim, ctx);
                    if turrets::is_in_natural_position(state, turret, building) != FALSE {
                        set_my_state(sim, ctx, UNDEPLOY, FALSE);
                    }
                }
            }
            _ => {}
        }
    }

    match members(sim, ctx).state {
        READY_TO_MOVE => {
            if trying_to_move {
                sim.set_model_condition_state(owner, ModelConditionFlagType::Moving);
            }
        }
        DEPLOY | UNDEPLOY | ALIGNING_TURRETS => {
            // `UPDATE_SLEEP_NONE` as the frame limit: one frame.
            let _ = machine::set_temporary_state(sim, ctx, state_id::BUSY, 1);
            ai_update::set_locomotor_goal_none(sim, ctx);
        }
        _ => {}
    }

    let _ = ai_update::update(sim, ctx);
    // New orders must be caught and sent into the busy state.
    UpdateSleepTime::NONE
}

fn flags(of: &[ModelConditionFlagType]) -> ModelConditionFlags {
    let mut mask = ModelConditionFlags::new();
    for kind in of {
        mask.set(kind.as_i32(), 1);
    }
    mask
}

/// The frame a deploy or pack ends on. A reversal keeps the progress, measured
/// against the unpack time in both directions; the sums wrap as in C++.
fn end_frame(
    data: &DeployStyleAIUpdateModuleData,
    held: UnsignedInt,
    now: UnsignedInt,
    full: UnsignedInt,
    reverse: Bool,
) -> UnsignedInt {
    if reverse != FALSE {
        let left = held.wrapping_sub(now);
        now.wrapping_add(data.unpack_time).wrapping_sub(left)
    } else {
        full.wrapping_add(now)
    }
}

/// `DeployStyleAIUpdate::setMyState`.
fn set_my_state(sim: &mut dyn SimApi, ctx: ModuleContext, next: Int, reverse: Bool) {
    use ModelConditionFlagType as Flag;
    let owner = ctx.owner_slot;
    let now = sim.frame();
    let own = members(sim, ctx);
    own.state = next;
    let data = own.data.clone();
    let held = own.frame_to_wait_for_deploy;
    match next {
        DEPLOY => {
            sim.clear_and_set_model_condition_flags(
                owner,
                &flags(&[Flag::Packing]),
                &flags(&[Flag::Unpacking]),
            );
            members(sim, ctx).frame_to_wait_for_deploy =
                end_frame(&data, held, now, data.unpack_time, reverse);
        }
        UNDEPLOY => {
            sim.clear_status(owner, ObjectStatusType::Deployed);
            sim.clear_and_set_model_condition_flags(
                owner,
                &flags(&[Flag::Unpacking, Flag::Deployed]),
                &flags(&[Flag::Packing]),
            );
            members(sim, ctx).frame_to_wait_for_deploy =
                end_frame(&data, held, now, data.pack_time, reverse);
            if data.turrets_function_only_when_deployed != FALSE {
                enable_turret(sim, ctx, FALSE);
            }
        }
        READY_TO_MOVE => {
            members(sim, ctx).frame_to_wait_for_deploy = 0;
            sim.clear_model_condition_state(owner, Flag::Packing);
        }
        READY_TO_ATTACK => {
            sim.set_status(owner, ObjectStatusType::Deployed);
            members(sim, ctx).frame_to_wait_for_deploy = 0;
            sim.clear_and_set_model_condition_flags(
                owner,
                &flags(&[Flag::Unpacking]),
                &flags(&[Flag::Deployed]),
            );
            if data.turrets_function_only_when_deployed != FALSE {
                enable_turret(sim, ctx, TRUE);
            }
        }
        ALIGNING_TURRETS => {
            members(sim, ctx).frame_to_wait_for_deploy = 0;
            if let Some(turret) = turrets::cur_turret(sim, ctx) {
                turrets::recenter(sim, ctx, turret);
            }
        }
        _ => {}
    }
}

/// `setTurretEnabled` of the current weapon's turret, if it is on one.
fn enable_turret(sim: &mut dyn SimApi, ctx: ModuleContext, enabled: Bool) {
    if let Some(turret) = turrets::cur_turret(sim, ctx) {
        turrets::set_enabled(sim, ctx, turret, enabled);
    }
}

pub fn create_deploy_style_ai_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let data: &dyn Any = data.as_any();
    let typed = data
        .downcast_ref::<DeployStyleAIUpdateModuleData>()
        .expect("DeployStyleAIUpdate data type mismatch");
    let mut ai = AiUpdate::new(Arc::new(typed.ai.clone()));
    ai.derived = DerivedAi::DeployStyle(Box::new(DeployStyleAi {
        data: Arc::new(typed.clone()),
        state: READY_TO_MOVE,
        frame_to_wait_for_deploy: 0,
    }));
    Box::new(ai)
}
