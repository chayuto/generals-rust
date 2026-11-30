//! `PKT-303`: `AssaultTransportAIUpdate`, a transport that sends its healthy
//! passengers out to fight and calls the wounded back in. Reference:
//! `AssaultTransportAIUpdate.h` and `AssaultTransportAIUpdate.cpp` in
//! `vendor/GeneralsX/GeneralsMD/Code/GameEngine` (no packet document). Golden
//! test: none of its own; the generated games of `golden_game_crc_long.rs` reach
//! it.
//!
//! The module is an `AIUpdateInterface` with [`DerivedAi::AssaultTransport`]. Its
//! `crc` adds nothing to the base's, which adds nothing either. The weapon with the
//! deploy damage type tells it that it is in range of the target
//! ([`begin_assault`], called from `weapon_fire`). The members' `m_allowedToChase`
//! flag is [`AiUpdate::allowed_to_chase`], which the attack state reads. Loading a
//! saved module is as the base's.

use std::any::Any;
use std::sync::Arc;

use crate::ai::ai_state_machine::state_id;
use crate::arena::{ModuleContext, ObjectSlot};
use crate::modules::module::{BehaviorModule, CommandSourceType, ModuleData};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::real;
use crate::modules::update::ai_update::{
    self, AiCommandParms, AiCommandType, AiUpdate, AiUpdateModuleData, DerivedAi,
};
use crate::object::weapon::NO_MAX_SHOTS_LIMIT;
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView};
use zh_common::math::Coord3D;
use zh_common::types::{
    Bool, Int, ObjectId, Real, UnsignedInt, UpdateSleepTime, XferVersion, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError, XferMode};

module_data! {
    /// `AssaultTransportAIUpdateModuleData`.
    AssaultTransportAIUpdateModuleData = "AssaultTransportAIUpdate";
    part ai: AiUpdateModuleData = AiUpdateModuleData::new;
    "MembersGetHealedAtLifeRatio" => members_get_healed_at_life_ratio: Real = 0.0, real;
    "ClearRangeRequiredToContinueAttackMove" =>
        clear_range_required_to_continue_attack_move: Real = 50.0, real;
}

/// `MAX_TRANSPORT_SLOTS`.
pub const MAX_TRANSPORT_SLOTS: usize = 10;

/// `AssaultStateTypes::IDLE`; the state is never changed.
pub const IDLE: Int = 0;

/// The members `AssaultTransportAIUpdate` adds.
#[derive(Debug, Clone)]
pub struct AssaultTransportAi {
    pub data: Arc<AssaultTransportAIUpdateModuleData>,
    /// `m_memberIDs`. Slots past `current_members` keep what an earlier member left,
    /// as in the reference.
    pub member_ids: [ObjectId; MAX_TRANSPORT_SLOTS],
    /// `m_memberHealing`.
    pub member_healing: [Bool; MAX_TRANSPORT_SLOTS],
    /// `m_newMember`.
    pub new_member: [Bool; MAX_TRANSPORT_SLOTS],
    /// `m_attackMoveGoalPos`.
    pub attack_move_goal_pos: Coord3D,
    /// `m_designatedTarget`.
    pub designated_target: ObjectId,
    /// `m_state`.
    pub state: Int,
    /// `m_framesRemaining`.
    pub frames_remaining: UnsignedInt,
    /// `m_currentMembers`.
    pub current_members: Int,
    /// `m_isAttackMove`.
    pub is_attack_move: Bool,
    /// `m_isAttackObject`.
    pub is_attack_object: Bool,
    /// `m_newOccupantsAreNewMembers`.
    pub new_occupants_are_new_members: Bool,
}

impl AssaultTransportAi {
    /// The constructor: the arrays are cleared by `reset` with the count at its
    /// maximum.
    pub fn new(data: Arc<AssaultTransportAIUpdateModuleData>) -> Self {
        let mut ai = Self {
            data,
            member_ids: [ObjectId::INVALID; MAX_TRANSPORT_SLOTS],
            member_healing: [FALSE; MAX_TRANSPORT_SLOTS],
            new_member: [FALSE; MAX_TRANSPORT_SLOTS],
            attack_move_goal_pos: Coord3D::default(),
            designated_target: ObjectId::INVALID,
            state: IDLE,
            frames_remaining: 0,
            current_members: MAX_TRANSPORT_SLOTS as Int,
            is_attack_move: FALSE,
            is_attack_object: FALSE,
            new_occupants_are_new_members: FALSE,
        };
        ai.reset();
        ai
    }

    /// `AssaultTransportAIUpdate::reset`.
    pub fn reset(&mut self) {
        for i in 0..self.count() {
            self.member_ids[i] = ObjectId::INVALID;
            self.member_healing[i] = FALSE;
            self.new_member[i] = FALSE;
        }
        self.current_members = 0;
        self.attack_move_goal_pos = Coord3D::default();
        self.designated_target = ObjectId::INVALID;
        self.state = IDLE;
        self.frames_remaining = 0;
        self.is_attack_move = FALSE;
        self.is_attack_object = FALSE;
        self.new_occupants_are_new_members = FALSE;
    }

    /// `m_currentMembers` as an index bound.
    fn count(&self) -> usize {
        (self.current_members.max(0) as usize).min(MAX_TRANSPORT_SLOTS)
    }

    /// What `AssaultTransportAIUpdate::xfer` writes after the base. `version` is the
    /// one read by [`Self::xfer_version`].
    pub fn xfer(&mut self, xfer: &mut dyn Xfer, version: XferVersion) -> Result<(), XferError> {
        xfer.xfer_int(&mut self.current_members)?;
        if xfer.mode() == XferMode::Load
            && !(0..=MAX_TRANSPORT_SLOTS as Int).contains(&self.current_members)
        {
            return Err(XferError::InvalidData);
        }
        for i in 0..self.count() {
            xfer.xfer_object_id(&mut self.member_ids[i])?;
            xfer.xfer_bool(&mut self.member_healing[i])?;
            if version >= 2 {
                xfer.xfer_bool(&mut self.new_member[i])?;
            }
        }
        xfer.xfer_coord3d(&mut self.attack_move_goal_pos)?;
        xfer.xfer_object_id(&mut self.designated_target)?;
        xfer.xfer_int(&mut self.state)?;
        xfer.xfer_unsigned_int(&mut self.frames_remaining)?;
        xfer.xfer_bool(&mut self.is_attack_move)?;
        xfer.xfer_bool(&mut self.is_attack_object)?;
        if version >= 2 {
            xfer.xfer_bool(&mut self.new_occupants_are_new_members)?;
        }
        Ok(())
    }

    /// The derived class's version byte: 2, or 1 in the retail save layout. The
    /// version read is returned.
    pub fn xfer_version(xfer: &mut dyn Xfer) -> Result<XferVersion, XferError> {
        let current: XferVersion = if cfg!(feature = "retail-xfer-save") {
            1
        } else {
            2
        };
        let mut version = current;
        xfer.xfer_version(&mut version, current)?;
        Ok(version)
    }
}

fn members(sim: &mut dyn SimApi, ctx: ModuleContext) -> &mut AssaultTransportAi {
    match &mut ai_update::ai(sim, ctx).derived {
        DerivedAi::AssaultTransport(assault) => assault,
        _ => panic!("a module without the assault transport members"),
    }
}

/// `AssaultTransportAIUpdate::aiDoCommand`.
pub fn do_command(sim: &mut dyn SimApi, ctx: ModuleContext, parms: &AiCommandParms) {
    // Orders from a player or a script end whatever the transport was doing; only
    // an attack or an attack move is remembered.
    if parms.source != CommandSourceType::FromAi {
        match parms.cmd {
            AiCommandType::AttackMoveToPosition => {
                let own = members(sim, ctx);
                own.reset();
                own.attack_move_goal_pos = parms.pos;
                own.is_attack_move = TRUE;
            }
            AiCommandType::AttackObject => {
                let own = members(sim, ctx);
                own.reset();
                own.is_attack_object = TRUE;
            }
            AiCommandType::Idle => {
                members(sim, ctx).designated_target = ObjectId::INVALID;
                retrieve_members(sim, ctx);
                members(sim, ctx).reset();
            }
            _ => members(sim, ctx).reset(),
        }
    }
    ai_update::base_command(sim, ctx, parms);
}

/// `AssaultTransportAIUpdate::beginAssault`: the weapon is in range of the target.
pub fn begin_assault(sim: &mut dyn SimApi, ctx: ModuleContext, target: Option<ObjectId>) {
    if !matches!(
        ai_update::ai(sim, ctx).derived,
        DerivedAi::AssaultTransport(_)
    ) {
        return;
    }
    if let Some(target) = target {
        members(sim, ctx).designated_target = target;
    }
}

/// `isMemberWounded`.
fn is_member_wounded(sim: &mut dyn SimApi, ctx: ModuleContext, member: ObjectSlot) -> Bool {
    let ratio_limit = members(sim, ctx).data.members_get_healed_at_life_ratio;
    if sim.object(member).is_some_and(|o| o.body_slot.is_some()) {
        let ratio = sim.object_health(member) / sim.object_max_health(member);
        if ratio < ratio_limit {
            return TRUE;
        }
    }
    FALSE
}

/// `isMemberHealthy`.
fn is_member_healthy(sim: &dyn SimView, member: ObjectSlot) -> Bool {
    if sim.object(member).is_some_and(|o| o.body_slot.is_some())
        && sim.object_health(member) == sim.object_max_health(member)
    {
        return TRUE;
    }
    FALSE
}

fn is_contained(sim: &dyn SimView, member: ObjectSlot) -> bool {
    sim.object(member).is_some_and(|o| o.contained_by.is_some())
}

/// A member that is in the world and has an AI.
fn member_with_ai(sim: &mut dyn SimApi, id: ObjectId) -> Option<ObjectSlot> {
    sim.find_object(id)
        .filter(|&slot| sim.has_ai(slot) != FALSE)
}

/// `retrieveMembers`: everyone outside goes back in.
fn retrieve_members(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let owner = ctx.owner_slot;
    for i in 0..members(sim, ctx).count() {
        let id = members(sim, ctx).member_ids[i];
        let Some(member) = member_with_ai(sim, id) else {
            continue;
        };
        if !is_contained(sim, member) && sim.ai_current_state_id(member) != state_id::ENTER as Int {
            sim.ai_enter(member, owner, CommandSourceType::FromAi);
        }
    }
}

/// `giveFinalOrders`: the transport is dead, so its members get the order it had.
fn give_final_orders(sim: &mut dyn SimApi, ctx: ModuleContext) {
    for i in 0..members(sim, ctx).count() {
        let id = members(sim, ctx).member_ids[i];
        let Some(member) = member_with_ai(sim, id) else {
            continue;
        };
        let own = members(sim, ctx);
        let (target, is_attack_object, is_attack_move, goal) = (
            own.designated_target,
            own.is_attack_object,
            own.is_attack_move,
            own.attack_move_goal_pos,
        );
        let designated = sim.find_object(target);
        if let (true, Some(designated)) = (is_attack_object != FALSE, designated) {
            sim.ai_attack_object(
                member,
                designated,
                NO_MAX_SHOTS_LIMIT,
                CommandSourceType::FromPlayer,
            );
        } else if is_attack_move != FALSE {
            sim.ai_attack_move_to_position(
                member,
                &goal,
                NO_MAX_SHOTS_LIMIT,
                CommandSourceType::FromPlayer,
            );
        }
        sim.ai_set_allowed_to_chase(member, FALSE);
    }
}

/// `isAttackPointless`: the transport attacks, but no member is free to.
fn is_attack_pointless(sim: &mut dyn SimApi, ctx: ModuleContext) -> bool {
    let attacking = sim
        .object(ctx.owner_slot)
        .is_some_and(|o| o.status.test(ObjectStatusType::IsAttacking.as_i32()) != FALSE);
    if !attacking {
        return false;
    }
    let own = members(sim, ctx);
    // With no member at all the attack is as pointless.
    (0..own.count()).all(|i| own.new_member[i] != FALSE)
}

/// Takes the members that died or were given another order out of the list.
fn drop_lost_members(sim: &mut dyn SimApi, ctx: ModuleContext) {
    if members(sim, ctx).current_members == 0 {
        return;
    }
    let mut i = 0usize;
    // The count falls as members leave; the one moved into the gap is not looked at.
    while (i as Int) < members(sim, ctx).current_members {
        let id = members(sim, ctx).member_ids[i];
        let member = sim.find_object(id);
        let has_ai = member.is_some_and(|m| sim.has_ai(m) != FALSE);
        let lost = match member {
            None => true,
            Some(m) => {
                sim.object(m)
                    .is_none_or(|o| o.is_effectively_dead() != FALSE)
                    || (has_ai && sim.ai_last_command_source(m) != CommandSourceType::FromAi)
            }
        };
        if lost {
            let own = members(sim, ctx);
            let last = (own.current_members - 1) as usize;
            if last > i {
                own.member_ids[i] = own.member_ids[last];
                own.member_healing[i] = own.member_healing[last];
                own.new_member[i] = own.new_member[last];
            } else {
                own.member_ids[i] = ObjectId::INVALID;
                own.member_healing[i] = FALSE;
                own.new_member[i] = FALSE;
            }
            if let (true, Some(m)) = (has_ai, member) {
                // This ex-member is no longer under the transport's control.
                sim.ai_set_allowed_to_chase(m, FALSE);
            }
            members(sim, ctx).current_members -= 1;
        }
        i += 1;
    }
}

/// Adds the passengers that are not members yet.
fn take_new_members(sim: &mut dyn SimApi, ctx: ModuleContext) {
    let owner = ctx.owner_slot;
    if !sim.object(owner).is_some_and(|o| o.contain_slot.is_some()) {
        return;
    }
    for id in sim.contain_items(owner) {
        let Some(passenger) = sim.find_object(id) else {
            continue;
        };
        let own = members(sim, ctx);
        if (0..own.count()).any(|i| own.member_ids[i] == id) {
            continue;
        }
        // At most ten members; the rest wait.
        if own.count() >= MAX_TRANSPORT_SLOTS {
            continue;
        }
        let slot = own.count();
        own.member_ids[slot] = id;
        if sim.has_ai(passenger) != FALSE {
            // A member must be able to chase the designated enemy, which only a
            // player's order allows otherwise.
            sim.ai_set_allowed_to_chase(passenger, TRUE);
        }
        let wounded = is_member_wounded(sim, ctx, passenger);
        let own = members(sim, ctx);
        if wounded != FALSE {
            own.member_healing[slot] = TRUE;
        }
        if own.new_occupants_are_new_members != FALSE {
            // A new member does not leave until a new attack order is given.
            own.new_member[slot] = TRUE;
        }
        own.current_members += 1;
    }
    members(sim, ctx).new_occupants_are_new_members = TRUE;
}

/// `AssaultTransportAIUpdate::update`.
pub fn update(sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
    let owner = ctx.owner_slot;
    let dead = sim
        .object(owner)
        .is_some_and(|o| o.is_effectively_dead() != FALSE);
    if dead {
        give_final_orders(sim, ctx);
        return UpdateSleepTime::FOREVER;
    }

    drop_lost_members(sim, ctx);
    take_new_members(sim, ctx);

    if is_attack_pointless(sim, ctx) {
        let idle = AiCommandParms::new(AiCommandType::Idle, CommandSourceType::FromAi);
        ai_update::execute_command(sim, ctx, &idle);
        return UpdateSleepTime::NONE;
    }

    // The target must still be alive.
    let target = members(sim, ctx).designated_target;
    let designated = sim.find_object(target).filter(|&t| {
        sim.object(t)
            .is_some_and(|o| o.is_effectively_dead() == FALSE)
    });
    if let Some(designated) = designated {
        for i in 0..members(sim, ctx).count() {
            let id = members(sim, ctx).member_ids[i];
            let Some(member) = member_with_ai(sim, id) else {
                continue;
            };
            let contained = is_contained(sim, member);
            let wounded = is_member_wounded(sim, ctx, member) != FALSE;
            if contained
                && is_member_healthy(sim, member) != FALSE
                && members(sim, ctx).new_member[i] == FALSE
            {
                // Healthy members leave to fight; new ones wait.
                sim.order_ai_exit(member, owner, CommandSourceType::FromAi);
            }
            if !contained {
                if wounded {
                    if sim.ai_current_state_id(member) != state_id::ENTER as Int {
                        sim.ai_enter(member, owner, CommandSourceType::FromAi);
                    }
                } else if sim.ai_is_moving(member) == FALSE
                    && sim.object_ai_goal_object(member) != Some(designated)
                {
                    // Waiting outside: attack the designated target.
                    sim.ai_attack_object(
                        member,
                        designated,
                        NO_MAX_SHOTS_LIMIT,
                        CommandSourceType::FromAi,
                    );
                }
            }
        }
    } else {
        let (is_attack_move, is_attack_object, goal) = {
            let own = members(sim, ctx);
            (
                own.is_attack_move,
                own.is_attack_object,
                own.attack_move_goal_pos,
            )
        };
        if is_attack_move != FALSE
            && ai_update::ai(sim, ctx).machine.current_state_id() != state_id::ATTACK_MOVE_TO
        {
            let mut order = AiCommandParms::new(
                AiCommandType::AttackMoveToPosition,
                CommandSourceType::FromAi,
            );
            order.pos = goal;
            order.int_value = NO_MAX_SHOTS_LIMIT;
            ai_update::execute_command(sim, ctx, &order);
        } else if is_attack_object != FALSE {
            retrieve_members(sim, ctx);
        }
    }

    // The reference does not sleep: it must see its members every frame.
    let _ = ai_update::update(sim, ctx);
    UpdateSleepTime::NONE
}

pub fn create_assault_transport_ai_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let data: &dyn Any = data.as_any();
    let typed = data
        .downcast_ref::<AssaultTransportAIUpdateModuleData>()
        .expect("AssaultTransportAIUpdate data type mismatch");
    let mut ai = AiUpdate::new(Arc::new(typed.ai.clone()));
    ai.derived =
        DerivedAi::AssaultTransport(Box::new(AssaultTransportAi::new(Arc::new(typed.clone()))));
    Box::new(ai)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zh_common::xfer::{XferLoad, XferSave};

    fn data() -> Arc<AssaultTransportAIUpdateModuleData> {
        use crate::modules::module_data::DataOnly;
        use zh_common::types::NameKeyType;
        Arc::new(AssaultTransportAIUpdateModuleData::new(
            NameKeyType(0),
            NameKeyType(0),
        ))
    }

    #[test]
    fn a_new_module_has_no_members() {
        let ai = AssaultTransportAi::new(data());
        assert_eq!(ai.current_members, 0);
        assert!(ai.member_ids.iter().all(|&id| id == ObjectId::INVALID));
        assert_eq!(ai.designated_target, ObjectId::INVALID);
    }

    #[test]
    fn xfer_writes_only_the_members_in_use_and_loads_them_back() {
        let mut ai = AssaultTransportAi::new(data());
        ai.current_members = 2;
        ai.member_ids[0] = ObjectId(7);
        ai.member_ids[1] = ObjectId(9);
        ai.member_healing[1] = TRUE;
        ai.new_member[0] = TRUE;
        ai.designated_target = ObjectId(33);
        ai.is_attack_move = TRUE;
        ai.new_occupants_are_new_members = TRUE;

        let mut save = XferSave::new();
        ai.xfer(&mut save, 2).unwrap();
        let mut load = XferLoad::new(save.as_bytes());
        let mut back = AssaultTransportAi::new(data());
        back.xfer(&mut load, 2).unwrap();
        assert_eq!(back.current_members, 2);
        assert_eq!(&back.member_ids[..2], &[ObjectId(7), ObjectId(9)]);
        assert_eq!(back.member_healing[..2], [FALSE, TRUE]);
        assert_eq!(back.new_member[..2], [TRUE, FALSE]);
        assert_eq!(back.designated_target, ObjectId(33));
        assert_eq!(back.is_attack_move, TRUE);
        assert_eq!(back.new_occupants_are_new_members, TRUE);

        // Version 1 has neither of the flags that version 2 added.
        let mut old = XferSave::new();
        ai.xfer(&mut old, 1).unwrap();
        assert_eq!(save.as_bytes().len() - old.as_bytes().len(), 2 + 1);
    }

    #[test]
    fn a_saved_count_beyond_the_slots_is_refused() {
        let mut ai = AssaultTransportAi::new(data());
        ai.current_members = MAX_TRANSPORT_SLOTS as Int + 1;
        let mut save = XferSave::new();
        // The save writes what is there; only the load checks.
        let _ = save.xfer_int(&mut ai.current_members);
        let mut load = XferLoad::new(save.as_bytes());
        assert!(AssaultTransportAi::new(data()).xfer(&mut load, 2).is_err());
    }
}
