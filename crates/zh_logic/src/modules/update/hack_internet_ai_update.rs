//! `PKT-332`: `HackInternetAIUpdate`: unpacking, hacking for money and packing,
//! and the one order held back until the packing is over.
//!
//! Packet doc: `packets/phase5/PKT-332_HackInternetAIUpdate.md`. Golden test:
//! `tests/ai/golden_s15_supply_gather.rs`.
//!
//! The module is an `AIUpdateInterface` with [`DerivedAi::HackInternet`]. Its
//! machine is the AI's own with three more states
//! ([`state_id::HACKER_UNPACKING`] and the two after it), whose counters are in
//! [`AiStateMachine::hacker_frames`].
//!
//! Left out: the sounds, the animation durations and the floating cash text.
//! A held back order's team is saved with an empty name, and loading a save is
//! not supported.
//!
//! [`AiStateMachine::hacker_frames`]: crate::ai::ai_state_machine::AiStateMachine

use std::any::Any;
use std::sync::Arc;

use crate::ai::ai_state_machine::{self as machine, state_id};
use crate::arena::ModuleContext;
use crate::combat::damage::DamageInfo;
use crate::modules::module::{BehaviorModule, CommandSourceType, ModuleData};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{duration, real, uint};
use crate::modules::update::ai_update::{
    self, AiCommandParms, AiCommandType, AiUpdate, AiUpdateModuleData, DerivedAi,
};
use crate::rules::disabled_types::DisabledType;
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::sim::{SimApi, SimView};
use zh_common::core::state_machine::{StateId, StateReturnType};
use zh_common::types::{
    Bool, Int, ObjectId, Real, UnsignedInt, UpdateSleepTime, VeterancyLevel, XferVersion, FALSE,
    TRUE,
};
use zh_common::math::Coord3D;
use zh_common::xfer::{Xfer, XferError, XferMode};

module_data! {
    /// `HackInternetAIUpdateModuleData`.
    HackInternetAIUpdateModuleData = "HackInternetAIUpdate";
    part ai: AiUpdateModuleData = AiUpdateModuleData::new;
    "UnpackTime" => unpack_time: UnsignedInt = 0, duration;
    "PackTime" => pack_time: UnsignedInt = 0, duration;
    "PackUnpackVariationFactor" => pack_unpack_variation_factor: Real = 0.0, real;
    "CashUpdateDelay" => cash_update_delay: UnsignedInt = 0, duration;
    "CashUpdateDelayFast" => cash_update_delay_fast: UnsignedInt = 0, duration;
    "RegularCashAmount" => regular_cash_amount: UnsignedInt = 0, uint;
    "VeteranCashAmount" => veteran_cash_amount: UnsignedInt = 0, uint;
    "EliteCashAmount" => elite_cash_amount: UnsignedInt = 0, uint;
    "HeroicCashAmount" => heroic_cash_amount: UnsignedInt = 0, uint;
    "XpPerCashUpdate" => xp_per_cash_update: UnsignedInt = 0, uint;
}

/// The members `HackInternetAIUpdate` adds.
#[derive(Debug, Clone)]
pub struct HackInternetAi {
    pub data: Arc<HackInternetAIUpdateModuleData>,
    /// `m_pendingCommand`, if `m_hasPendingCommand`.
    pub pending: Option<AiCommandParms>,
}

fn hacker(ai: &mut AiUpdate) -> &mut HackInternetAi {
    match &mut ai.derived {
        DerivedAi::HackInternet(hacker) => hacker,
        _ => panic!("a module without the hacking states"),
    }
}

fn data(sim: &mut dyn SimApi, ctx: ModuleContext) -> Option<Arc<HackInternetAIUpdateModuleData>> {
    match &ai_update::ai(sim, ctx).derived {
        DerivedAi::HackInternet(hacker) => Some(hacker.data.clone()),
        _ => None,
    }
}

/// `HackInternetAIUpdate::update`.
pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
    // The base's idle question: the held back order does not count here.
    let ai = ai_update::ai(sim, ctx);
    if ai.is_base_idle() != FALSE {
        if let Some(parms) = hacker(ai).pending.take() {
            ai_update::execute_command(sim, ctx, &parms);
        }
    }
    let _ = ai_update::update(sim, ctx);
    UpdateSleepTime::NONE
}

/// `HackInternetAIUpdate::aiDoCommand`.
pub fn do_command(sim: &mut dyn SimApi, ctx: ModuleContext, parms: &AiCommandParms) {
    if !ai_update::is_allowed_to_respond(sim, ctx, parms) {
        return;
    }
    let current = ai_update::ai(sim, ctx).machine.current_state_id();
    if cfg!(not(feature = "retail-crc")) {
        let setting_up =
            current == state_id::HACKER_UNPACKING || current == state_id::HACKER_HACKING;
        if parms.cmd == AiCommandType::Idle
            && parms.source == CommandSourceType::FromPlayer
            && setting_up
            && sim
                .object(ctx.owner_slot)
                .is_some_and(|o| o.contained_by.is_some())
        {
            return;
        }
        if parms.cmd == AiCommandType::HackInternet && setting_up {
            return;
        }
    }
    if current == state_id::HACKER_HACKING || current == state_id::HACKER_PACKING {
        hacker(ai_update::ai(sim, ctx)).pending = Some(parms.clone());
        if current == state_id::HACKER_HACKING {
            machine::clear(sim, ctx);
            ai_update::set_command_source(sim, ctx, CommandSourceType::FromAi);
            let _ = machine::set_state(sim, ctx, state_id::HACKER_PACKING);
        }
        return;
    }
    hacker(ai_update::ai(sim, ctx)).pending = None;
    ai_update::base_command(sim, ctx, parms);
}

/// The rest of `privateHackInternet`: `hackInternet`.
pub fn start(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let _ = machine::set_state(sim, ctx, state_id::HACKER_UNPACKING);
}

fn counter(id: StateId) -> usize {
    (id - state_id::HACKER_UNPACKING) as usize
}

fn mask(list: &[ModelConditionFlagType]) -> ModelConditionFlags {
    let mut mask = ModelConditionFlags::new();
    for &flag in list {
        mask.set(flag.as_i32(), 1);
    }
    mask
}

/// `getCashUpdateDelay`: the fast one inside a container.
fn cash_delay(
    sim: &mut dyn SimApi,
    ctx: ModuleContext,
    data: &HackInternetAIUpdateModuleData,
) -> UnsignedInt {
    if sim
        .object(ctx.owner_slot)
        .is_some_and(|o| o.contained_by.is_some())
    {
        data.cash_update_delay_fast
    } else {
        data.cash_update_delay
    }
}

/// `onEnter` of the three states.
pub fn on_enter(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    use ModelConditionFlagType as M;
    let Some(data) = data(sim, ctx) else {
        return StateReturnType::Failure;
    };
    let owner = ctx.owner_slot;
    let frames = if id == state_id::HACKER_HACKING {
        sim.clear_and_set_model_condition_flags(
            owner,
            &mask(&[M::Unpacking]),
            &mask(&[M::FiringA]),
        );
        cash_delay(sim, ctx, &data)
    } else {
        let time = if id == state_id::HACKER_UNPACKING {
            sim.clear_and_set_model_condition_flags(
                owner,
                &mask(&[M::Packing, M::FiringA, M::Unpacking]),
                &mask(&[]),
            );
            sim.set_model_condition_state(owner, M::Unpacking);
            data.unpack_time
        } else {
            sim.clear_and_set_model_condition_flags(
                owner,
                &mask(&[M::FiringA]),
                &mask(&[M::Packing]),
            );
            // No packing is needed to leave a building.
            if sim.object(owner).is_some_and(|o| o.contained_by.is_some()) {
                0
            } else {
                data.pack_time
            }
        };
        let factor = data.pack_unpack_variation_factor;
        let variation = sim.rng_logic_real(1.0 - factor, 1.0 + factor);
        (time as Real * variation) as UnsignedInt
    };
    ai_update::ai(sim, ctx).machine.hacker_frames[counter(id)] = frames;
    StateReturnType::Continue
}

/// `update` of the three states.
pub fn state_update(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) -> StateReturnType {
    let owner = ctx.owner_slot;
    if id == state_id::HACKER_UNPACKING {
        sim.set_model_condition_state(owner, ModelConditionFlagType::Unpacking);
    }
    let data = data(sim, ctx);
    if id == state_id::HACKER_HACKING {
        if data.is_none() {
            return StateReturnType::Failure;
        }
        if sim
            .object(owner)
            .is_some_and(|o| o.is_disabled_by_type(DisabledType::Hacked) != FALSE)
        {
            return StateReturnType::Continue;
        }
    }
    let frames = &mut ai_update::ai(sim, ctx).machine.hacker_frames[counter(id)];
    if *frames > 0 {
        *frames -= 1;
        return StateReturnType::Continue;
    }
    if id != state_id::HACKER_HACKING {
        return StateReturnType::Success;
    }
    let Some(data) = data else {
        return StateReturnType::Failure;
    };
    pay(sim, ctx, &data);
    let delay = cash_delay(sim, ctx, &data);
    ai_update::ai(sim, ctx).machine.hacker_frames[counter(id)] = delay;
    StateReturnType::Continue
}

/// One payment: the amount of the veterancy level, or of the next lower one with
/// an amount, and 1 if none has one.
fn pay(sim: &mut dyn SimApi, ctx: ModuleContext, data: &HackInternetAIUpdateModuleData) {
    let owner = ctx.owner_slot;
    let amounts = [
        data.regular_cash_amount,
        data.veteran_cash_amount,
        data.elite_cash_amount,
        data.heroic_cash_amount,
    ];
    let levels = match sim.object_veterancy_level(owner) {
        VeterancyLevel::Regular => 1,
        VeterancyLevel::Veteran => 2,
        VeterancyLevel::Elite => 3,
        VeterancyLevel::Heroic => 4,
        VeterancyLevel::Invalid => 0,
    };
    let amount = amounts
        .iter()
        .take(levels)
        .rev()
        .copied()
        .find(|&amount| amount != 0)
        .unwrap_or(1);
    let Some(team) = sim.object(owner).map(|o| o.team_id) else {
        return;
    };
    sim.deposit_player_money(team, amount, TRUE);
    sim.add_money_earned(team, amount as Int);
    sim.add_experience_points(owner, data.xp_per_cash_update as Int);
}

/// `onExit` of the three states.
pub fn on_exit(sim: &mut dyn SimApi, ctx: ModuleContext, id: StateId) {
    let flag = match id {
        state_id::HACKER_UNPACKING => ModelConditionFlagType::Unpacking,
        state_id::HACKER_HACKING => ModelConditionFlagType::FiringA,
        _ => ModelConditionFlagType::Packing,
    };
    sim.clear_model_condition_state(ctx.owner_slot, flag);
}

/// `AICommandType` as the reference numbers it.
pub(crate) fn command_number(cmd: AiCommandType) -> Int {
    use AiCommandType as C;
    match cmd {
        C::MoveToPosition => 0,
        C::MoveToObject => 1,
        C::TightenToPosition => 2,
        C::MoveToPositionAndEvacuate => 3,
        C::MoveToPositionAndEvacuateAndExit => 4,
        C::Idle => 5,
        C::FollowWaypointPath => 6,
        C::FollowWaypointPathAsTeam => 7,
        C::FollowPath => 9,
        C::FollowExitProductionPath => 10,
        C::AttackObject => 11,
        C::ForceAttackObject => 12,
        C::AttackTeam => 13,
        C::AttackPosition => 14,
        C::AttackMoveToPosition => 15,
        C::AttackFollowWaypointPath => 16,
        C::AttackFollowWaypointPathAsTeam => 17,
        C::Hunt => 18,
        C::Repair => 19,
        C::ResumeConstruction => 20,
        C::GetHealed => 21,
        C::GetRepaired => 22,
        C::Enter => 23,
        C::Dock => 24,
        C::Exit => 25,
        C::Evacuate => 26,
        C::ExecuteRailedTransport => 27,
        C::GuardPosition => 29,
        C::GuardObject => 30,
        C::GuardArea => 31,
        C::AttackArea => 33,
        C::HackInternet => 34,
        C::FaceObject => 35,
        C::FacePosition => 36,
        C::RappelInto => 37,
        C::CombatDrop => 38,
        C::Wander => 42,
        C::WanderInPlace => 43,
        C::Panic => 44,
        C::Busy => 45,
        C::FollowWaypointPathExact => 46,
        C::FollowWaypointPathAsTeamExact => 47,
        C::MoveAwayFromUnit => 48,
        C::FollowPathAppend => 49,
        C::MoveToPositionEvenIfSleeping => 50,
        C::GuardTunnelNetwork => 51,
        C::EvacuateInstantly => 52,
        C::ExitInstantly => 53,
        C::GuardRetaliate => 54,
    }
}

impl HackInternetAi {
    /// What `HackInternetAIUpdate::xfer` writes after the base: the flag, then
    /// `AICommandParmsStorage::doXfer`.
    pub fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer_pending_command(&mut self.pending, xfer)
    }

    /// The derived class's version byte.
    pub fn xfer_version(xfer: &mut dyn Xfer) -> Result<(), XferError> {
        let mut version: XferVersion = 1;
        xfer.xfer_version(&mut version, 1)
    }
}

/// The inverse of [`command_number`].
fn command_from_number(number: Int) -> Option<AiCommandType> {
    use AiCommandType as C;
    const COMMANDS: [C; 49] = [
        C::MoveToPosition,
        C::MoveToObject,
        C::TightenToPosition,
        C::MoveToPositionAndEvacuate,
        C::MoveToPositionAndEvacuateAndExit,
        C::Idle,
        C::FollowWaypointPath,
        C::FollowWaypointPathAsTeam,
        C::FollowPath,
        C::FollowExitProductionPath,
        C::AttackObject,
        C::ForceAttackObject,
        C::AttackTeam,
        C::AttackPosition,
        C::AttackMoveToPosition,
        C::AttackFollowWaypointPath,
        C::AttackFollowWaypointPathAsTeam,
        C::Hunt,
        C::Repair,
        C::ResumeConstruction,
        C::GetHealed,
        C::GetRepaired,
        C::Enter,
        C::Dock,
        C::Exit,
        C::Evacuate,
        C::ExecuteRailedTransport,
        C::GuardPosition,
        C::GuardObject,
        C::GuardArea,
        C::AttackArea,
        C::HackInternet,
        C::FaceObject,
        C::FacePosition,
        C::RappelInto,
        C::CombatDrop,
        C::Wander,
        C::WanderInPlace,
        C::Panic,
        C::Busy,
        C::FollowWaypointPathExact,
        C::FollowWaypointPathAsTeamExact,
        C::MoveAwayFromUnit,
        C::FollowPathAppend,
        C::MoveToPositionEvenIfSleeping,
        C::GuardTunnelNetwork,
        C::EvacuateInstantly,
        C::ExitInstantly,
        C::GuardRetaliate,
    ];
    COMMANDS.into_iter().find(|&c| command_number(c) == number)
}

/// The centre point of a loaded command's area, which a guard order reads, and its
/// waypoint (`TheTerrainLogic->getWaypointByID`: none if the map has no such id).
pub(super) fn find_area_centre(parms: &mut AiCommandParms, sim: &dyn SimView) {
    if let Some((id, name)) = &mut parms.waypoint {
        if name.is_empty() {
            match sim.terrain().terrain_logic().and_then(|t| t.waypoint_by_id(*id)) {
                Some(way) => *name = way.name.clone(),
                None => parms.waypoint = None,
            }
        }
    }
    let Some((name, centre)) = &mut parms.area else {
        return;
    };
    let terrain = sim.terrain();
    if let Some(mut area) = terrain.trigger_area(name).cloned() {
        *centre = area.get_center_point(|x, y| terrain.get_ground_height(x, y, None));
    }
}

/// A flag and, if it is set, the pending command.
pub(super) fn xfer_pending_command(
    pending: &mut Option<AiCommandParms>,
    xfer: &mut dyn Xfer,
) -> Result<(), XferError> {
    let mut flag = Bool::from(pending.is_some());
    xfer.xfer_bool(&mut flag)?;
    if xfer.mode() == XferMode::Load {
        // The source is not saved: the reference's storage keeps what its zeroed
        // pool left there.
        *pending = (flag != FALSE).then(|| {
            AiCommandParms::new(AiCommandType::MoveToPosition, CommandSourceType::FromPlayer)
        });
    }
    match pending {
        Some(parms) => xfer_command(parms, xfer),
        None => Ok(()),
    }
}

/// What `AICommandParmsStorage::doXfer` leaves out and a game goes on to use (the
/// source of the command, which a load gives as the zeroed pool's `CMD_FROM_PLAYER`,
/// and the team): the port's extra block holds it, either direction.
pub(super) fn xfer_command_hidden(
    parms: &mut AiCommandParms,
    xfer: &mut dyn Xfer,
) -> Result<(), XferError> {
    let mut version: XferVersion = 1;
    xfer.xfer_version(&mut version, 1)?;
    let mut source = parms.source as Int;
    xfer.xfer_int(&mut source)?;
    let mut team = parms.team.map_or(-1, |t| t.0 as Int);
    xfer.xfer_int(&mut team)?;
    if xfer.mode() == XferMode::Load {
        parms.source = match source {
            1 => CommandSourceType::FromScript,
            2 => CommandSourceType::FromAi,
            3 => CommandSourceType::FromDozer,
            4 => CommandSourceType::DefaultSwitchWeapon,
            _ => CommandSourceType::FromPlayer,
        };
        parms.team = (team >= 0).then(|| zh_common::types::TeamId(team as _));
    }
    Ok(())
}

/// `AICommandParmsStorage::doXfer`. What the port does not keep (the other object,
/// the team name, the damage and the command button) is read and dropped, which
/// saving the object again shows.
pub(super) fn xfer_command(
    parms: &mut AiCommandParms,
    xfer: &mut dyn Xfer,
) -> Result<(), XferError> {
    let load = xfer.mode() == XferMode::Load;
    // The reference writes the command twice; the source is not written.
    let mut command = command_number(parms.cmd);
    xfer.xfer_int(&mut command)?;
    xfer.xfer_int(&mut command)?;
    if load {
        parms.cmd = command_from_number(command).ok_or(XferError::InvalidData)?;
    }
    xfer.xfer_coord3d(&mut parms.pos)?;
    let mut object = parms.obj.unwrap_or(ObjectId::INVALID);
    xfer.xfer_object_id(&mut object)?;
    if load {
        parms.obj = Some(object).filter(|&id| id != ObjectId::INVALID);
    }
    let mut other = ObjectId::INVALID;
    xfer.xfer_object_id(&mut other)?;
    xfer.xfer_ascii_string(&mut String::new())?;
    let mut count = parms.coords.len() as Int;
    xfer.xfer_int(&mut count)?;
    if load {
        let count = usize::try_from(count).map_err(|_| XferError::InvalidData)?;
        parms.coords.clear();
        for _ in 0..count {
            let mut point = Coord3D::default();
            xfer.xfer_coord3d(&mut point)?;
            parms.coords.push(point);
        }
    } else {
        for point in &mut parms.coords {
            xfer.xfer_coord3d(point)?;
        }
    }
    let mut waypoint = parms.waypoint.as_ref().map_or(0x7fff_ffff, |(id, _)| *id);
    xfer.xfer_unsigned_int(&mut waypoint)?;
    let mut trigger = parms
        .area
        .as_ref()
        .map_or_else(String::new, |(name, _)| name.clone());
    xfer.xfer_ascii_string(&mut trigger)?;
    if load {
        // The waypoint's name and the area's centre follow in [`find_area_centre`].
        parms.waypoint = Some((waypoint, String::new())).filter(|&(id, _)| id != 0x7fff_ffff);
        parms.area = Some((trigger, Coord3D::default())).filter(|(name, _)| !name.is_empty());
    }
    xfer.xfer_int(&mut parms.int_value)?;
    xfer.xfer_snapshot(&mut DamageInfo::default())?;
    // No command button and no path.
    xfer.xfer_ascii_string(&mut String::new())?;
    let mut has_path = FALSE;
    xfer.xfer_bool(&mut has_path)?;
    if has_path != FALSE {
        return Err(XferError::InvalidData);
    }
    Ok(())
}

pub fn create_hack_internet_ai_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let data: &dyn Any = data.as_any();
    let typed = data
        .downcast_ref::<HackInternetAIUpdateModuleData>()
        .expect("HackInternetAIUpdate data type mismatch");
    let mut ai = AiUpdate::new(Arc::new(typed.ai.clone()));
    ai.derived = DerivedAi::HackInternet(Box::new(HackInternetAi {
        data: Arc::new(typed.clone()),
        pending: None,
    }));
    Box::new(ai)
}

#[cfg(test)]
mod hidden_tests {
    use super::*;
    use zh_common::xfer::{XferLoad, XferSave};

    /// The source of a command is not in `AICommandParmsStorage::doXfer`; the extra
    /// block holds it.
    #[test]
    fn the_source_and_team_of_a_command_save_and_load_back() {
        let mut parms =
            AiCommandParms::new(AiCommandType::MoveToPosition, CommandSourceType::FromScript);
        parms.team = Some(zh_common::types::TeamId(5));
        let mut save = XferSave::new();
        xfer_command_hidden(&mut parms, &mut save).expect("save");
        let bytes = save.into_bytes();
        let mut back =
            AiCommandParms::new(AiCommandType::MoveToPosition, CommandSourceType::FromPlayer);
        xfer_command_hidden(&mut back, &mut XferLoad::new(&bytes)).expect("load");
        assert_eq!(back.source, CommandSourceType::FromScript);
        assert_eq!(back.team, Some(zh_common::types::TeamId(5)));
    }
}
