//! AI order, pathfinder, locomotor and slave methods of `SimContext`.
//!
//! Moved out of `sim/mod.rs` without change. The `SimView` / `SimApi` impls there forward to these
//! methods under the same names; a method of the same name on the type wins over the trait one.

use super::{
    ActionQuery, AttackAbility, ExitPathOrder, FindPositionOptions, SimApi, SimContext, SimView,
    AI_IDLE_COUNTDOWN_DELAY, FPF_IGNORE_ALL_OBJECTS,
};
use crate::arena::{DeferredSelfOp, FacetMask, ModuleContext, ModuleSlot, ObjectSlot};
use crate::combat::damage::DamageInfo;
use crate::combat::locomotor::Locomotor;
use crate::combat::locomotor_set::LocomotorSetType;
use crate::combat::WhichTurretType;
use crate::modules::module::AiUpdateFacet;
use crate::modules::module::SpawnBehaviorFacet;
use crate::modules::update::ai_update::AiUpdate;
use crate::modules::update::ai_update::{AiCall, AiCommandParms, AiCommandType, ProjectileCall};
use crate::modules::update::physics_update::{self};
use crate::modules::update::prone_update::ProneUpdate;
use crate::modules::{AttitudeType, CommandSourceType, JetAiState};
use crate::object::weapon_set::CanAttackResult;
use crate::pathfinder::pathfind_cell::CellType as PathfindCellType;
use crate::pathfinder::pathfind_constants::PathfindLayerEnum;
use crate::rules::disabled_types::DisabledType;
use crate::rules::kind_of::KindOfType;
use crate::rules::object_status_types::ObjectStatusType;
use zh_common::math::Coord3D;
use zh_common::types::{Bool, Int, ObjectId, Real, UnsignedInt, FALSE, TRUE};

impl SimContext {
    /// The test's answers for this object's weapons, if it gave any.
    pub(super) fn scripted_attack_ability(&self, owner: ObjectSlot) -> Option<AttackAbility> {
        let id = self.world.objects.id_of(owner)?;
        self.world.attack_abilities.get(&id).copied()
    }

    /// `aiDoCommand` for a caller outside the world (`AIGroup`). `false` for an
    /// object without a resident AI module.
    pub(crate) fn deliver_ai_command(&mut self, owner: ObjectSlot, parms: AiCommandParms) -> bool {
        self.call_ai(owner, &AiCall::Command(parms))
    }

    /// `AIUpdateInterface::joinTeam` from the AI player ready-team transition.
    pub fn ai_join_team(&mut self, owner: ObjectSlot) {
        let _ = self.call_ai(owner, &AiCall::JoinTeam);
    }

    /// `AIUpdateInterface::aiDock` from `AIPlayer::onUnitProduced` / `queueSupplyTruck`.
    pub fn ai_dock(
        &mut self,
        owner: ObjectSlot,
        target_id: ObjectId,
        cmd_source: CommandSourceType,
    ) {
        let mut parms = AiCommandParms::new(AiCommandType::Dock, cmd_source);
        parms.obj = Some(target_id);
        let _ = self.deliver_ai_command(owner, parms);
    }

    /// Delivers `call` to the owner's AI if that is a resident module with a
    /// command entry. `false` for module stand-ins.
    pub(crate) fn call_ai(&mut self, owner: ObjectSlot, call: &AiCall) -> bool {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return false;
        };
        let Some(entry) = self
            .world
            .modules
            .payload(ms)
            .and_then(|m| m.ai_call_entry())
        else {
            return false;
        };
        let ctx = self.world.modules.meta(ms).context(ms);
        entry(self, ctx, call);
        true
    }

    /// The projectile entry of a resident AI module; `None` when the module in `ms`
    /// is not one.
    pub(super) fn call_ai_projectile(
        &mut self,
        ms: ModuleSlot,
        call: &ProjectileCall<'_>,
    ) -> Option<Bool> {
        let entry = self
            .world
            .modules
            .payload(ms)
            .and_then(|m| m.ai_projectile_entry())?;
        let ctx = self.world.modules.meta(ms).context(ms);
        Some(entry(self, ctx, call))
    }

    /// [`Self::call_ai`] with a command.
    pub(super) fn command_ai(
        &mut self,
        owner: ObjectSlot,
        cmd: AiCommandType,
        cmd_source: CommandSourceType,
        fill: impl FnOnce(&SimContext, &mut AiCommandParms),
    ) -> bool {
        let mut parms = AiCommandParms::new(cmd, cmd_source);
        fill(self, &mut parms);
        self.call_ai(owner, &AiCall::Command(parms))
    }

    /// Records an order and sends it to a resident AI. `false`, and nothing
    /// done, for an object with a stand-in record in place of an AI module.
    pub(super) fn resident_order(
        &mut self,
        owner: ObjectSlot,
        order: &str,
        cmd: AiCommandType,
        cmd_source: CommandSourceType,
        fill: impl FnOnce(&SimContext, &mut AiCommandParms),
    ) -> bool {
        let Some((obj_id, ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return false;
        };
        let resident = self
            .world
            .modules
            .payload(ms)
            .and_then(|m| m.ai_call_entry())
            .is_some();
        if !resident {
            return false;
        }
        self.world.ai_commands.push((obj_id, order.to_owned()));
        self.command_ai(owner, cmd, cmd_source, fill)
    }

    /// Sends an order to the owner's AI module, which is where the AI port reacts to it.
    #[track_caller]
    pub(super) fn order_ai(
        &mut self,
        owner: ObjectSlot,
        order: &str,
        f: impl FnOnce(&mut dyn AiUpdateFacet, &mut dyn SimApi, ModuleContext),
    ) {
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world.ai_commands.push((obj_id, order.to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("orderAi"), ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    f(ai, sim, ctx);
                }
            });
        }
    }

    /// Runs `f` on the spawn behavior of an object whose spawns are its weapons.
    #[track_caller]
    pub(super) fn with_weapon_slaves(
        &mut self,
        owner: ObjectSlot,
        f: impl FnOnce(&mut dyn SpawnBehaviorFacet, &mut dyn SimApi),
    ) {
        if self.object_is_kind_of(owner, KindOfType::SpawnsAreTheWeapons) == FALSE {
            return;
        }
        let Some(ss) = self.world.objects.get(owner).and_then(|o| o.spawn_slot) else {
            return;
        };
        if !self.world.modules.is_executing(ss) {
            let _ = self.dispatch_hook(Some("withWeaponSlaves"), ss, |m, sim, _| {
                if let Some(s) = m.as_spawn_behavior_mut() {
                    f(s, sim);
                }
            });
        }
    }

    pub(super) fn ai_is_idle(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .map_or(TRUE, |ai| ai.is_idle())
    }

    pub(super) fn ai_is_busy(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .map_or(FALSE, |ai| ai.is_busy())
    }

    pub(super) fn spawn_may_self_task_ai(
        &self,
        owner: ObjectSlot,
        max_self_taskers_ratio: Real,
    ) -> Option<Bool> {
        let ms = self.world.objects.get(owner)?.spawn_slot?;
        let spawn = self.world.modules.payload(ms)?.as_spawn_behavior()?;
        let ctx = self.world.modules.meta(ms).context(ms);
        Some(spawn.may_spawn_self_task_ai(self, ctx, max_self_taskers_ratio))
    }

    pub(super) fn ai_is_moving(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .map_or(FALSE, |ai| ai.is_moving())
    }

    pub(super) fn ai_current_state_id(&self, owner: ObjectSlot) -> Int {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .map_or(-1, |ai| ai.current_state_id())
    }

    pub(super) fn ai_attack_priority(&self, owner: ObjectSlot, victim: ObjectSlot) -> Option<Int> {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .and_then(|ai| ai.attack_priority(self, victim))
    }

    pub(super) fn has_countermeasures(&self, object: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(object)
            .and_then(|o| o.countermeasures_slot)
            .and_then(|slot| self.world.modules.payload(slot))
            .and_then(|m| m.as_countermeasures())
            .map_or(FALSE, |f| f.is_active())
    }

    pub(super) fn object_jet_ai(&self, owner: ObjectSlot) -> Option<JetAiState> {
        let obj = self.world.objects.get(owner)?;
        obj.behaviors
            .iter()
            .find_map(|&(ms, _)| self.world.modules.payload(ms)?.as_ai()?.jet_ai())
    }

    pub(super) fn ai_turret_for_cur_weapon(&self, owner: ObjectSlot) -> WhichTurretType {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return WhichTurretType::Invalid;
        };
        let Some(ai) = self.world.modules.payload(ms).and_then(|m| m.as_ai()) else {
            return WhichTurretType::Invalid;
        };
        let ctx = self.world.modules.meta(ms).context(ms);
        ai.which_turret_for_cur_weapon(self, ctx)
    }

    pub(super) fn ai_turret_in_natural_position(
        &self,
        owner: ObjectSlot,
        turret: WhichTurretType,
    ) -> Bool {
        let under_construction =
            self.world.objects.get(owner).is_some_and(|o| {
                o.status.test(ObjectStatusType::UnderConstruction as i32) != FALSE
            });
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms)?.as_ai())
            .map_or(FALSE, |ai| {
                ai.turret_natural_position(turret, under_construction)
            })
    }

    pub(super) fn scripted_action_answer(
        &self,
        actor: ObjectSlot,
        target: ObjectSlot,
        query: ActionQuery,
    ) -> Option<Bool> {
        let answers = self.world.action_permissions.as_ref()?;
        let ids = self
            .world
            .objects
            .id_of(actor)
            .zip(self.world.objects.id_of(target));
        Some(Bool::from(
            ids.is_some_and(|(a, t)| answers.contains(&(a, t, query))),
        ))
    }

    pub(super) fn object_has_ai(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .map_or(FALSE, |o| Bool::from(o.ai_slot.is_some()))
    }

    pub(super) fn object_ai_goal_object(&self, owner: ObjectSlot) -> Option<ObjectSlot> {
        let obj = self.world.objects.get(owner)?;
        // The AI holds the goal as an id. The record field is only written for an
        // object whose goal is set up without an order.
        obj.ai_slot
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .and_then(|ai| ai.goal_of().0)
            .and_then(|id| self.find_object(id))
            .or(obj.ai_goal_object)
    }

    pub(super) fn spawn_slave_count(&self, owner: ObjectSlot) -> Option<Int> {
        let ms = self.world.objects.get(owner)?.spawn_slot?;
        let spawn = self.world.modules.payload(ms)?.as_spawn_behavior()?;
        Some(spawn.get_slave_count())
    }

    pub(super) fn ai_is_clearing_mines(&self, owner: ObjectSlot) -> Bool {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return FALSE;
        };
        let ctx = self.world.modules.meta(ms).context(ms);
        self.world
            .modules
            .payload(ms)
            .and_then(|m| m.as_ai())
            .map_or(FALSE, |ai| ai.is_clearing_mines(self, ctx))
    }

    pub(super) fn horde_member_state(&self, owner: ObjectSlot) -> Option<Bool> {
        let obj = self.world.objects.get(owner)?;
        obj.behaviors
            .iter()
            .filter(|&&(_, mask)| mask.contains(FacetMask::HORDE_UPDATE))
            .find_map(|&(ms, _)| self.world.modules.payload(ms)?.as_horde())
            .map(|horde| horde.is_true_horde_member())
    }

    pub(super) fn spawn_slaves_use_weapon_against_target(
        &self,
        owner: ObjectSlot,
        attack_type: UnsignedInt,
        victim: Option<ObjectSlot>,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) -> Option<CanAttackResult> {
        let ms = self.world.objects.get(owner)?.spawn_slot?;
        let spawn = self.world.modules.payload(ms)?.as_spawn_behavior()?;
        Some(spawn.get_can_any_slaves_use_weapon_against_target(
            self,
            attack_type,
            victim,
            pos,
            cmd_source,
        ))
    }

    pub(super) fn team_stored_target(&self, owner: ObjectSlot) -> Option<ObjectId> {
        let team = self.world.objects.get(owner)?.team_id;
        let world = &self.world;
        world
            .team_common_targets
            .get(&team)
            .or_else(|| world.team_guard_targets.get(&team))
            .copied()
    }

    pub(super) fn attack_priority_set(
        &self,
        name: &str,
    ) -> Option<&crate::ai::ai::AttackPriorityInfo> {
        self.world
            .attack_priorities
            .iter()
            .find(|set| !name.is_empty() && set.name == name)
    }

    pub(super) fn team_keeps_common_target(&self, owner: ObjectSlot) -> Bool {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return FALSE;
        };
        // `DIFFICULTY_EASY` is 0.
        Bool::from(
            self.player_is_human(team) == FALSE
                && self
                    .world
                    .ai_players
                    .get(&self.player_index_for_team(team))
                    .is_some_and(|ai| ai.difficulty != 0),
        )
    }

    pub(super) fn player_units_should_hunt(&self, owner: ObjectSlot) -> Bool {
        let team = self.world.objects.get(owner).map(|o| o.team_id);
        Bool::from(
            team.and_then(|t| self.player_of_member(t))
                .is_some_and(|p| p.units_should_hunt),
        )
    }

    pub(super) fn ai_is_in_dead_state(&self, owner: ObjectSlot) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        if obj.ai_slot.is_none() {
            return FALSE;
        }
        if let Some(ai_ms) = obj.ai_slot {
            if let Some(ai) = self.world.modules.payload(ai_ms).and_then(|p| p.as_ai()) {
                if ai.is_ai_in_dead_state() != FALSE {
                    return TRUE;
                }
            }
        }
        obj.ai_dead
    }

    pub(super) fn object_ai_enter_target(&self, owner: ObjectSlot) -> Option<ObjectSlot> {
        let obj = self.world.objects.get(owner)?;
        if let Some(ai_ms) = obj.ai_slot {
            if let Some(ai) = self.world.modules.payload(ai_ms).and_then(|p| p.as_ai()) {
                if let Some(id) = ai.enter_target_id() {
                    return self.world.objects.slot_by_id(id);
                }
                if let Some(tgt) = ai.get_enter_target() {
                    return Some(tgt);
                }
            }
        }
        obj.ai_enter_target
    }

    pub(super) fn ai_ignored_obstacle_id(&self, owner: ObjectSlot) -> ObjectId {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .map_or(ObjectId::INVALID, |ai| ai.get_ignored_obstacle_id())
    }

    pub(super) fn ai_free_to_exit(&self, owner: ObjectSlot) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return TRUE;
        };
        if obj.ai_free_to_exit == FALSE {
            return FALSE;
        }
        if let Some(ai_ms) = obj.ai_slot {
            if let Some(ai) = self.world.modules.payload(ai_ms).and_then(|m| m.as_ai()) {
                let ctx = self.world.modules.meta(ai_ms).context(ai_ms);
                return ai.is_free_to_exit(self, ctx);
            }
        }
        TRUE
    }

    pub(super) fn ai_current_victim(&self, owner: ObjectSlot) -> Option<ObjectSlot> {
        let obj = self.world.objects.get(owner)?;
        if let Some(ai_ms) = obj.ai_slot {
            if let Some(ai) = self.world.modules.payload(ai_ms).and_then(|m| m.as_ai()) {
                if let Some(id) = ai.current_victim_id() {
                    return self.world.objects.slot_by_id(id);
                }
                if let Some(v) = ai.get_current_victim() {
                    return Some(v);
                }
            }
        }
        obj.ai_current_victim
    }

    pub(super) fn ai_current_victim_pos(&self, owner: ObjectSlot) -> Option<Coord3D> {
        let obj = self.world.objects.get(owner)?;
        if let Some(ai_ms) = obj.ai_slot {
            if let Some(ai) = self.world.modules.payload(ai_ms).and_then(|m| m.as_ai()) {
                // `getCurrentVictimPos`: attacking with no victim means a spot.
                if let Some(id) = ai.current_victim_id() {
                    let attacking =
                        obj.status.test(ObjectStatusType::IsAttacking.as_i32()) != FALSE;
                    return (attacking && id == ObjectId::INVALID).then(|| ai.goal_of().1);
                }
                if let Some(pos) = ai.get_current_victim_pos() {
                    return Some(pos);
                }
            }
        }
        obj.ai_current_victim_pos
    }

    pub(super) fn ai_has_cur_locomotor(&self, owner: ObjectSlot) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        if let Some(ai_ms) = obj.ai_slot {
            if let Some(ai) = self.world.modules.payload(ai_ms).and_then(|m| m.as_ai()) {
                if ai.has_cur_locomotor() != FALSE {
                    return TRUE;
                }
            }
        }
        obj.ai_has_locomotor
    }

    pub(super) fn ai_context(&self, owner: ObjectSlot) -> Option<ModuleContext> {
        let ms = self.world.objects.get(owner)?.ai_slot?;
        self.world.modules.payload(ms)?.resident()?;
        Some(self.world.modules.meta(ms).context(ms))
    }

    pub(super) fn ai_is_doing_ground_movement(&self, owner: ObjectSlot) -> Bool {
        let Some(obj) = self.world.objects.get(owner) else {
            return FALSE;
        };
        // `JetAIUpdate` overrides the question: never.
        if self.object_jet_ai(owner).is_some() {
            return FALSE;
        }
        if obj.is_disabled_by_type(DisabledType::Unmanned) != FALSE
            && self.object_is_kind_of(owner, KindOfType::ProducedAtHelipad) != FALSE
        {
            return TRUE;
        }
        let air = crate::rules::combat_types::LocomotorSurfaceType::Air.as_i32();
        let valid_surfaces = self.locomotor_set_surfaces(owner);
        if valid_surfaces == air {
            return FALSE;
        }
        let Some(loco) = self.cur_locomotor(owner) else {
            return FALSE;
        };
        if loco.get_legal_surfaces() & air != 0
            || obj.is_disabled_by_type(DisabledType::Held) != FALSE
        {
            return FALSE;
        }
        let allowed_to_fall = crate::modules::update::physics_update::physics(self, owner)
            .is_some_and(|p| p.flag(crate::modules::update::physics_update::ALLOW_TO_FALL));
        // The height is read (and cached) first, as in the reference.
        let above = self.object_is_above_terrain(owner) != FALSE;
        Bool::from(!(above && allowed_to_fall))
    }

    pub(super) fn spawn_closest_slave(
        &self,
        owner: ObjectSlot,
        pos: &Coord3D,
    ) -> Option<Option<ObjectSlot>> {
        let ss = self.world.objects.get(owner)?.spawn_slot?;
        let spawn = self.world.modules.payload(ss)?.as_spawn_behavior()?;
        Some(spawn.get_closest_slave(self, pos))
    }

    pub(super) fn slaved_is_self_tasking(&self, owner: ObjectSlot) -> Bool {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.slaved_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_slaved_update())
            .map_or(FALSE, |s| s.is_self_tasking())
    }

    pub(super) fn cur_locomotor(&self, owner: ObjectSlot) -> Option<&Locomotor> {
        let obj = self.world.objects.get(owner)?;
        obj.ai_slot
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .and_then(|ai| ai.cur_locomotor())
            .or(obj.ai_locomotor.as_deref())
    }

    pub(super) fn ai_goal_of(&self, owner: ObjectSlot) -> (Option<ObjectId>, Coord3D) {
        self.world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot)
            .and_then(|ms| self.world.modules.payload(ms))
            .and_then(|m| m.as_ai())
            .map_or((None, Coord3D::default()), |ai| ai.goal_of())
    }

    pub(super) fn ai_last_command_source(&self, owner: ObjectSlot) -> CommandSourceType {
        self.world
            .objects
            .get(owner)
            .map_or(CommandSourceType::FromAi, |o| o.ai_last_command_source)
    }

    pub(super) fn ai_busy(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        if self.resident_order(owner, "aiBusy", AiCommandType::Busy, cmd_source, |_, _| {}) {
            return;
        }
        self.order_ai(owner, "aiBusy", |ai, sim, ctx| {
            ai.ai_busy(sim, ctx, cmd_source)
        });
    }

    pub(super) fn ai_move_to_object(
        &mut self,
        owner: ObjectSlot,
        target: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(
            owner,
            "aiMoveToObject",
            AiCommandType::MoveToObject,
            cmd_source,
            |s, p| p.obj = s.world.objects.id_of(target),
        ) {
            return;
        }
        self.order_ai(owner, "aiMoveToObject", |ai, sim, ctx| {
            ai.ai_move_to_object(sim, ctx, target, cmd_source)
        });
    }

    pub(super) fn ai_attack_object(
        &mut self,
        owner: ObjectSlot,
        target: ObjectSlot,
        max_shots: Int,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(
            owner,
            "aiAttackObject",
            AiCommandType::AttackObject,
            cmd_source,
            |s, p| {
                p.obj = s.world.objects.id_of(target);
                p.int_value = max_shots;
            },
        ) {
            return;
        }
        self.order_ai(owner, "aiAttackObject", |ai, sim, ctx| {
            ai.ai_attack_object(sim, ctx, target, max_shots, cmd_source)
        });
    }

    pub(super) fn ai_face_object(
        &mut self,
        owner: ObjectSlot,
        target: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(
            owner,
            "aiFaceObject",
            AiCommandType::FaceObject,
            cmd_source,
            |s, p| p.obj = s.world.objects.id_of(target),
        ) {
            return;
        }
        self.order_ai(owner, "aiFaceObject", |ai, sim, ctx| {
            ai.ai_face_object(sim, ctx, target, cmd_source)
        });
    }

    pub(super) fn ai_face_position(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(
            owner,
            "aiFacePosition",
            AiCommandType::FacePosition,
            cmd_source,
            |_, p| p.pos = *pos,
        ) {
            return;
        }
        self.order_ai(owner, "aiFacePosition", |ai, sim, ctx| {
            ai.ai_face_position(sim, ctx, pos, cmd_source)
        });
    }

    pub(super) fn ai_enter(
        &mut self,
        owner: ObjectSlot,
        target: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(
            owner,
            "aiEnter",
            AiCommandType::Enter,
            cmd_source,
            |s, p| p.obj = s.world.objects.id_of(target),
        ) {
            return;
        }
        self.order_ai(owner, "aiEnter", |ai, sim, ctx| {
            ai.ai_enter(sim, ctx, target, cmd_source)
        });
    }

    pub(super) fn ai_ignore_obstacle(&mut self, owner: ObjectSlot, obstacle: ObjectId) {
        let Some(ai_ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return;
        };
        let _ = self.dispatch_hook(Some("ignoreObstacle"), ai_ms, |m, _, _| {
            if let Some(ai) = m.as_ai_mut() {
                ai.ignore_obstacle(obstacle);
            }
        });
    }

    pub(super) fn set_command_button_hunt(&mut self, owner: ObjectSlot, button_name: &str) {
        for ms in self.behavior_slots(owner) {
            let found = self.dispatch_hook(Some("setCommandButton"), ms, |m, sim, ctx| {
                m.as_command_button_hunt_mut()
                    .map(|f| f.set_command_button(sim, ctx, button_name))
                    .is_some()
            });
            if found == Ok(true) {
                break;
            }
        }
    }

    pub(super) fn set_locomotor_set(&mut self, owner: ObjectSlot, set_type: LocomotorSetType) {
        // `LocomotorSetUpgrade` calls `setLocomotorUpgrade(true)`.
        let upgraded = Bool::from(set_type == LocomotorSetType::NormalUpgraded);
        if self.call_ai(owner, &AiCall::SetLocomotorUpgrade(upgraded)) {
            return;
        }
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.cur_locomotor_set = set_type;
        }
    }

    pub(super) fn ai_process_collision(&mut self, owner: ObjectSlot, other: ObjectSlot) -> Bool {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return FALSE;
        };
        if let Some(entry) = self
            .world
            .modules
            .payload(ms)
            .and_then(|m| m.ai_collision_entry())
        {
            let ctx = self.world.modules.meta(ms).context(ms);
            return entry(self, ctx, other);
        }
        self.dispatch_hook(Some("processCollision"), ms, |m, sim, ctx| {
            m.as_ai_mut()
                .map_or(FALSE, |ai| ai.process_collision(sim, ctx, other))
        })
        .unwrap_or(FALSE)
    }

    pub(super) fn notify_spawn_slave_died(
        &mut self,
        master: ObjectSlot,
        slave_id: ObjectId,
        dmg: &DamageInfo,
    ) {
        let Some(ss) = self.world.objects.get(master).and_then(|o| o.spawn_slot) else {
            return;
        };
        if self.world.modules.is_executing(ss) {
            let _ = self.world.modules.push_deferred_op(
                ss,
                DeferredSelfOp::SpawnNotifySlaveDied {
                    slave_id,
                    source_id: dmg.input.source_id,
                },
            );
            return;
        }
        let _ = self.dispatch_hook(Some("onSpawnDeath"), ss, |m, sim, ctx| {
            if let Some(sb) = m.as_spawn_behavior_mut() {
                sb.on_spawn_death(sim, ctx, slave_id, Some(dmg));
            }
        });
    }

    pub(super) fn order_passenger(&mut self, passenger_id: ObjectId, order: &str) {
        self.world
            .passenger_orders
            .push((passenger_id, order.to_owned()));
    }

    pub(super) fn ai_mark_as_dead(&mut self, owner: ObjectSlot) {
        if self.call_ai(owner, &AiCall::MarkAsDead) {
            if let Some(obj) = self.world.objects.get_mut(owner) {
                obj.ai_dead = TRUE;
            }
            return;
        }
        let ai_slot = match self.world.objects.get_mut(owner) {
            Some(obj) if obj.ai_slot.is_some() => {
                obj.ai_dead = TRUE;
                obj.ai_slot
            }
            _ => return,
        };
        if let Some(ms) = ai_slot {
            if !self.world.modules.is_executing(ms) {
                let _ = self.dispatch_hook(Some("markAsDead"), ms, |m, _, _| {
                    if let Some(ai) = m.as_ai_mut() {
                        ai.mark_as_dead();
                    }
                });
            }
        }
    }

    pub(super) fn apply_fling_physics(
        &mut self,
        owner: ObjectSlot,
        force: &Coord3D,
        orientation: Real,
    ) {
        if physics_update::physics(self, owner).is_none() {
            return;
        }
        self.set_physics_allow_to_fall(owner, TRUE);
        physics_update::apply_force(self, owner, force);
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.extra_bounciness = -1.0;
            p.extra_friction = -3.0_f32 * (1.0_f32 / 30.0_f32);
            p.set_flag(physics_update::ALLOW_BOUNCE, TRUE);
        }
        physics_update::set_angles(self, owner, orientation, 0.0, 0.0);
    }

    pub(super) fn notify_slaver_die(&mut self, owner: ObjectSlot) {
        let Some(obj) = self.world.objects.get(owner) else {
            return;
        };
        let slaved_slot = obj.slaved_slot;
        if let Some(ss) = slaved_slot {
            if !self.world.modules.is_executing(ss) {
                let _ = self.dispatch_hook(Some("onSlaverDie"), ss, |m, sim, ctx| {
                    if let Some(su) = m.as_slaved_update_mut() {
                        su.on_slaver_die(sim, ctx, None);
                    }
                });
            }
        }
    }

    pub(super) fn spawn_all_slaves_stealthed(&mut self, owner: ObjectSlot) -> Option<Bool> {
        let ss = self.world.objects.get(owner)?.spawn_slot?;
        if self.world.modules.is_executing(ss) {
            return None;
        }
        self.dispatch_hook(Some("areAllSlavesStealthed"), ss, |m, sim, _| {
            m.as_spawn_behavior()
                .map(|s| s.are_all_slaves_stealthed(sim))
        })
        .ok()
        .flatten()
    }

    pub(super) fn spawn_give_slaves_stealth_upgrade(
        &mut self,
        owner: ObjectSlot,
        grant_stealth: Bool,
    ) {
        let Some(ss) = self.world.objects.get(owner).and_then(|o| o.spawn_slot) else {
            return;
        };
        if !self.world.modules.is_executing(ss) {
            let _ = self.dispatch_hook(Some("giveSlavesStealthUpgrade"), ss, |m, sim, _| {
                if let Some(s) = m.as_spawn_behavior_mut() {
                    s.give_slaves_stealth_upgrade(sim, grant_stealth);
                }
            });
        }
    }

    pub(super) fn slaved_on_enslave(&mut self, slave: ObjectSlot, slaver: ObjectSlot) {
        let Some(ss) = self.world.objects.get(slave).and_then(|o| o.slaved_slot) else {
            return;
        };
        if !self.world.modules.is_executing(ss) {
            let _ = self.dispatch_hook(Some("onEnslave"), ss, |m, sim, ctx| {
                if let Some(su) = m.as_slaved_update_mut() {
                    su.on_enslave(sim, ctx, Some(slaver));
                }
            });
        }
    }

    pub(super) fn slaved_on_slaver_damage(&mut self, slave: ObjectSlot, dmg: &DamageInfo) {
        let Some(ss) = self.world.objects.get(slave).and_then(|o| o.slaved_slot) else {
            return;
        };
        if !self.world.modules.is_executing(ss) {
            let _ = self.dispatch_hook(Some("onSlaverDamage"), ss, |m, sim, ctx| {
                if let Some(su) = m.as_slaved_update_mut() {
                    su.on_slaver_damage(sim, ctx, dmg);
                }
            });
        }
    }

    pub(super) fn ai_force_attack_object(
        &mut self,
        owner: ObjectSlot,
        victim: ObjectSlot,
        max_shots_to_fire: Int,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(
            owner,
            "aiForceAttackObject",
            AiCommandType::ForceAttackObject,
            cmd_source,
            |s, p| {
                p.obj = s.world.objects.id_of(victim);
                p.int_value = max_shots_to_fire;
            },
        ) {
            return;
        }
        self.order_ai(owner, "aiForceAttackObject", |ai, sim, ctx| {
            ai.ai_force_attack_object(sim, ctx, victim, max_shots_to_fire, cmd_source);
        });
    }

    pub(super) fn ai_attack_position(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        max_shots_to_fire: Int,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(
            owner,
            "aiAttackPosition",
            AiCommandType::AttackPosition,
            cmd_source,
            |_, p| {
                p.pos = *pos;
                p.int_value = max_shots_to_fire;
            },
        ) {
            return;
        }
        let pos = *pos;
        self.order_ai(owner, "aiAttackPosition", |ai, sim, ctx| {
            ai.ai_attack_position(sim, ctx, &pos, max_shots_to_fire, cmd_source);
        });
    }

    pub(super) fn ai_attack_move_to_position(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        max_shots_to_fire: Int,
        cmd_source: CommandSourceType,
    ) {
        let _ = self.resident_order(
            owner,
            "aiAttackMoveToPosition",
            AiCommandType::AttackMoveToPosition,
            cmd_source,
            |_, p| {
                p.pos = *pos;
                p.int_value = max_shots_to_fire;
            },
        );
    }

    pub(super) fn ai_go_prone(
        &mut self,
        owner: ObjectSlot,
        dmg: &DamageInfo,
        _cmd_source: CommandSourceType,
    ) {
        if self
            .world
            .objects
            .get(owner)
            .is_none_or(|o| o.ai_slot.is_none())
        {
            return;
        }
        self.order_ai(owner, "aiGoProne", |_, _, _| {});
        // `AIUpdateInterface::isAllowedToRespondToAiCommands` drops commands to the dead
        // (its sleeping mood test is left to the AI port); `privateGoProne` then only
        // forwards to the `ProneUpdate`.
        if self
            .world
            .objects
            .get(owner)
            .is_some_and(|o| o.is_effectively_dead() != FALSE)
        {
            return;
        }
        let Some(ms) = self.module_by_name(owner, "ProneUpdate") else {
            return;
        };
        if !self.world.modules.is_executing(ms) {
            let _ = self.dispatch_hook(Some("goProne"), ms, |m, sim, ctx| {
                if let Some(prone) = m.as_any_mut().and_then(|a| a.downcast_mut::<ProneUpdate>()) {
                    prone.go_prone(sim, ctx, dmg);
                }
            });
        }
    }

    pub(super) fn set_locomotor_use_precise_z_pos(&mut self, owner: ObjectSlot, precise: Bool) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        if let Some(loco) = obj.ai_locomotor.as_mut() {
            loco.set_use_precise_z_pos(precise);
        }
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("setLocomotorUsePreciseZPos"), ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_use_precise_z_pos(precise);
                }
            });
        }
    }

    pub(super) fn spawn_reveal_slaves(&mut self, owner: ObjectSlot) {
        let Some(ss) = self.world.objects.get(owner).and_then(|o| o.spawn_slot) else {
            return;
        };
        if !self.world.modules.is_executing(ss) {
            let _ = self.dispatch_hook(Some("revealSlaves"), ss, |m, sim, _| {
                if let Some(s) = m.as_spawn_behavior_mut() {
                    s.reveal_slaves(sim);
                }
            });
        }
    }

    pub(super) fn pathfinder_reseat_unit(&mut self, owner: ObjectSlot) {
        let Some((pos, layer)) = self.world.objects.get(owner).map(|o| {
            let pos = *o.thing.get_position();
            (pos, SimView::get_layer_for_destination(self, &pos))
        }) else {
            return;
        };
        self.remove_unit_from_pathfind_map(owner);
        self.update_pathfind_position(owner);
        SimApi::pathfinder_update_goal(self, owner, &pos, layer);
    }

    pub(super) fn order_ai_exit(
        &mut self,
        rider: ObjectSlot,
        container: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        let rider_id = self.world.objects.id_of(rider).unwrap_or(ObjectId::INVALID);
        let container_id = self
            .world
            .objects
            .id_of(container)
            .unwrap_or(ObjectId::INVALID);
        self.world
            .ai_exit_orders
            .push((rider_id, container_id, cmd_source));
        // A resident AI takes the order through its command entry.
        if self.command_ai(rider, AiCommandType::Exit, cmd_source, |s, p| {
            p.obj = s.world.objects.id_of(container)
        }) {
            return;
        }
        if let Some(ai_ms) = self.world.objects.get(rider).and_then(|o| o.ai_slot) {
            if !self.world.modules.is_executing(ai_ms) {
                let _ = self.dispatch_hook(Some("aiExit"), ai_ms, |m, sim, ctx| {
                    if let Some(ai) = m.as_ai_mut() {
                        ai.ai_exit(sim, ctx, container, cmd_source);
                    }
                });
            }
        }
    }

    pub(super) fn set_physics_allow_to_fall(&mut self, owner: ObjectSlot, allow: Bool) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.set_flag(physics_update::ALLOW_TO_FALL, allow);
        }
    }

    pub(super) fn physics_clear_acceleration(&mut self, owner: ObjectSlot) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.accel = Coord3D::default();
        }
    }

    pub(super) fn physics_scrub_velocity_2d(&mut self, owner: ObjectSlot, desired_velocity: Real) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.scrub_velocity_2d(desired_velocity);
        }
    }

    pub(super) fn physics_set_roll_rate(&mut self, owner: ObjectSlot, rate: Real) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.set_roll_rate(rate);
        }
    }

    pub(super) fn set_locomotor_max_braking(&mut self, owner: ObjectSlot, max_braking: Real) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.loco_max_braking = max_braking;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("setLocomotorMaxBraking"), ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_max_braking(max_braking);
                }
            });
        }
    }

    pub(super) fn physics_set_yaw_rate(&mut self, owner: ObjectSlot, rate: Real) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.set_yaw_rate(rate);
        }
    }

    pub(super) fn pathfinder_create_wall(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.pathfind_walls.insert(id);
        }
        self.classify_pathfind_wall(owner, true);
    }

    pub(super) fn pathfinder_remove_wall(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.pathfind_walls.remove(&id);
        }
        self.classify_pathfind_wall(owner, false);
    }

    pub(super) fn physics_set_pitch_rate(&mut self, owner: ObjectSlot, rate: Real) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.set_pitch_rate(rate);
        }
    }

    pub(super) fn physics_set_is_in_free_fall(&mut self, owner: ObjectSlot, in_free_fall: Bool) {
        if let Some(p) = physics_update::physics_mut(self, owner) {
            p.set_flag(physics_update::IS_IN_FREEFALL, in_free_fall);
        }
    }

    pub(super) fn ai_idle(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        if self.resident_order(owner, "aiIdle", AiCommandType::Idle, cmd_source, |_, _| {}) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world.ai_commands.push((obj_id, "aiIdle".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("aiIdle"), ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.ai_idle(sim, ctx, cmd_source);
                }
            });
        }
        // `AIUpdateInterface::privateIdle`: re-enter `AI_IDLE` (one PRNG draw), then idle
        // everything this object contains. `isAllowedToRespondToAiCommands` drops commands to
        // the dead first.
        let ready = self.world.objects.get(owner).is_some_and(|o| {
            o.ai_state_machine_ready != FALSE
                && o.is_effectively_dead() == FALSE
                && o.thing
                    .is_kind_of(&self.rules.thing_factory, KindOfType::Projectile)
                    == FALSE
        });
        if ready {
            let _ = self.rng_logic_int(0, AI_IDLE_COUNTDOWN_DELAY);
            for id in self.contain_items(owner) {
                if let Some(rider) = self.find_object(id) {
                    self.ai_idle(rider, cmd_source);
                }
            }
        }
    }

    pub(super) fn ai_hunt(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        if self.resident_order(owner, "aiHunt", AiCommandType::Hunt, cmd_source, |_, _| {}) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world.ai_commands.push((obj_id, "aiHunt".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("aiHunt"), ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.ai_hunt(sim, ctx, cmd_source);
                }
            });
        }
    }

    pub(super) fn ai_move_to_position(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(
            owner,
            "aiMoveToPosition",
            AiCommandType::MoveToPosition,
            cmd_source,
            |_, p| p.pos = *pos,
        ) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world
            .ai_commands
            .push((obj_id, "aiMoveToPosition".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("aiMoveToPosition"), ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.ai_move_to_position(sim, ctx, pos, cmd_source);
                }
            });
        }
    }

    pub(super) fn ai_follow_path(
        &mut self,
        owner: ObjectSlot,
        path: &[Coord3D],
        ignore_obj: Option<ObjectSlot>,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(
            owner,
            "aiFollowPath",
            AiCommandType::FollowPath,
            cmd_source,
            |s, p| {
                p.coords = path.to_vec();
                p.obj = ignore_obj.and_then(|o| s.world.objects.id_of(o));
            },
        ) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world
            .ai_commands
            .push((obj_id, "aiFollowPath".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("aiFollowPath"), ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.ai_follow_path(sim, ctx, path, ignore_obj, cmd_source);
                }
            });
        }
    }

    pub(super) fn ai_follow_waypoint_path(
        &mut self,
        owner: ObjectSlot,
        waypoint: UnsignedInt,
        cmd_source: CommandSourceType,
    ) {
        let Some(name) = self
            .terrain
            .terrain_logic()
            .and_then(|t| t.waypoint_by_id(waypoint))
            .map(|w| w.name.clone())
        else {
            return;
        };
        let _ = self.resident_order(
            owner,
            "aiFollowWaypointPath",
            AiCommandType::FollowWaypointPath,
            cmd_source,
            |_, p| p.waypoint = Some((waypoint, name)),
        );
    }

    pub(super) fn ai_rappel_into(
        &mut self,
        owner: ObjectSlot,
        target: Option<ObjectId>,
        pos: &Coord3D,
        cmd_source: CommandSourceType,
    ) {
        let pos = *pos;
        self.resident_order(
            owner,
            "aiRappelInto",
            AiCommandType::RappelInto,
            cmd_source,
            |_, p| {
                p.obj = target;
                p.pos = pos;
            },
        );
    }

    pub(super) fn ai_hack_internet(&mut self, owner: ObjectSlot, cmd_source: CommandSourceType) {
        if self.resident_order(
            owner,
            "aiHackInternet",
            AiCommandType::HackInternet,
            cmd_source,
            |_, _| {},
        ) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world
            .ai_commands
            .push((obj_id, "aiHackInternet".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("aiHackInternet"), ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.ai_hack_internet(sim, ctx, cmd_source);
                }
            });
        }
    }

    pub(super) fn ai_set_attitude(&mut self, owner: ObjectSlot, attitude: AttitudeType) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.ai_attitude = attitude;
        let obj_id = obj.id;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        self.world
            .ai_commands
            .push((obj_id, "setAttitude".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("setAttitude"), ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_attitude(attitude);
                }
            });
        }
    }

    pub(super) fn object_take_clearable_last_attacker(&mut self, owner: ObjectSlot) -> ObjectId {
        let Some(body_slot) = self.world.objects.get(owner).and_then(|o| o.body_slot) else {
            return ObjectId::INVALID;
        };
        let Some(body) = self
            .world
            .modules
            .payload_mut(body_slot)
            .and_then(|m| m.as_body_mut())
        else {
            return ObjectId::INVALID;
        };
        let attacker = body.get_clearable_last_attacker();
        if attacker != ObjectId::INVALID {
            body.clear_last_attacker();
        }
        attacker
    }

    pub(super) fn set_team_common_target(&mut self, owner: ObjectSlot, target: ObjectId) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if let Some(stored) = self.world.team_common_targets.get_mut(&team) {
            *stored = target;
        } else {
            self.world.team_guard_targets.insert(team, target);
        }
    }

    pub(super) fn ai_wake_up_and_attempt_to_target(&mut self, owner: ObjectSlot) {
        if self.call_ai(owner, &AiCall::WakeUpAndAttemptToTarget) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world
            .ai_commands
            .push((obj_id, "wakeUpAndAttemptToTarget".to_owned()));
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("wakeUpAndAttemptToTarget"), ai_ms, |m, sim, ctx| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.wake_up_and_attempt_to_target(sim, ctx);
                }
            });
        }
    }

    pub(super) fn set_locomotor_max_lift(&mut self, owner: ObjectSlot, max_lift: Real) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.loco_max_lift = max_lift;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("setLocomotorMaxLift"), ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_max_lift(max_lift);
                }
            });
        }
    }

    pub(super) fn set_locomotor_max_turn_rate(&mut self, owner: ObjectSlot, max_turn_rate: Real) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.loco_max_turn_rate = max_turn_rate;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("setLocomotorMaxTurnRate"), ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_max_turn_rate(max_turn_rate);
                }
            });
        }
    }

    pub(super) fn set_locomotor_allow_invalid_position(&mut self, owner: ObjectSlot, allow: Bool) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        if let Some(loco) = obj.ai_locomotor.as_mut() {
            loco.set_allow_invalid_position(allow);
        }
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("setLocomotorAllowInvalidPosition"), ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_allow_invalid_position(allow);
                }
            });
        }
    }

    pub(super) fn set_locomotor_ultra_accurate(&mut self, owner: ObjectSlot, ultra: Bool) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.loco_ultra_accurate = ultra;
        if let Some(loco) = obj.ai_locomotor.as_mut() {
            loco.set_ultra_accurate(ultra);
        }
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("setLocomotorUltraAccurate"), ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_ultra_accurate(ultra);
                }
            });
        }
    }

    pub(super) fn set_locomotor_close_enough_dist(&mut self, owner: ObjectSlot, dist: Real) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.loco_close_enough_dist = dist;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("setLocomotorCloseEnoughDist"), ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_close_enough_dist(dist);
                }
            });
        }
    }

    pub(super) fn set_locomotor_close_enough_dist_3d(&mut self, owner: ObjectSlot, is_3d: Bool) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.loco_close_enough_dist_3d = is_3d;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("setLocomotorCloseEnoughDist3d"), ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_locomotor_close_enough_dist_3d(is_3d);
                }
            });
        }
    }

    pub(super) fn pathfinder_add_object(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.pathfind_map_objects.insert(id);
        }
        self.classify_on_pathfind_map(owner, true);
    }

    pub(super) fn pathfinder_adjust_destination(
        &mut self,
        owner: ObjectSlot,
        dest: &mut Coord3D,
    ) -> Bool {
        if let Some(found) = self.adjust_destination_on_map(owner, dest) {
            return Bool::from(found);
        }
        if self.object_is_kind_of(owner, KindOfType::Projectile) != FALSE {
            return TRUE;
        }
        let layer = self.get_layer_for_destination(dest);
        let (cell_x, cell_y, center) = self.pathfind_goal_cell(owner, dest);
        // Without a map: no spiral search, unit footprints or zones.
        if self.pathfind_cell_type(layer, cell_x, cell_y) != PathfindCellType::Clear {
            return FALSE;
        }
        self.adjust_coord_to_cell(cell_x, cell_y, center, dest, layer);
        TRUE
    }

    pub(super) fn ai_follow_exit_production_path(
        &mut self,
        owner: ObjectSlot,
        path: &[Coord3D],
        ignore_obj: Option<ObjectSlot>,
        cmd_source: CommandSourceType,
    ) {
        // A resident AI takes the order; the record below is kept for both.
        let mut parms = AiCommandParms::new(AiCommandType::FollowExitProductionPath, cmd_source);
        parms.coords = path.to_vec();
        parms.obj = ignore_obj.and_then(|o| self.world.objects.id_of(o));
        let airfield_busy = ignore_obj
            .and_then(|o| self.world.objects.get(o))
            .and_then(|o| o.parking_slot)
            .is_some_and(|ps| self.world.modules.is_executing(ps));
        if airfield_busy && self.object_jet_ai(owner).is_some() {
            self.world.pending_jet_exit = Some((owner, parms));
        } else {
            self.call_ai(owner, &AiCall::Command(parms));
        }
        let Some(obj_id) = self.world.objects.id_of(owner) else {
            return;
        };
        let ignore = ignore_obj
            .and_then(|slot| self.world.objects.id_of(slot))
            .unwrap_or(ObjectId::INVALID);
        self.world
            .ai_commands
            .push((obj_id, "aiFollowExitProductionPath".to_owned()));
        self.world.exit_path_orders.push(ExitPathOrder {
            object: obj_id,
            path: path.to_vec(),
            ignore,
            cmd_source,
        });
    }

    pub(super) fn pathfinder_adjust_to_possible_destination(
        &mut self,
        owner: ObjectSlot,
        dest: &mut Coord3D,
    ) -> Bool {
        if let Some(found) = self.adjust_to_possible_destination_on_map(owner, dest) {
            return Bool::from(found);
        }
        let layer = self.get_layer_for_destination(dest);
        if self.valid_movement_terrain(layer, owner, dest) != FALSE {
            return TRUE;
        }
        let opts = FindPositionOptions {
            flags: FPF_IGNORE_ALL_OBJECTS,
            min_radius: 0.0,
            max_radius: 40.0,
            start_angle: Some(0.0),
            ..FindPositionOptions::default()
        };
        if let Some(found) = self.find_position_around(dest, &opts) {
            *dest = found;
            TRUE
        } else {
            FALSE
        }
    }

    pub(super) fn pathfinder_update_goal(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        layer: PathfindLayerEnum,
    ) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.pathfind_goals.insert(id, (*pos, layer));
        }
        self.update_goal_on_map(owner, pos, layer);
    }

    pub(super) fn ai_set_turret_enabled(
        &mut self,
        owner: ObjectSlot,
        turret: WhichTurretType,
        enabled: Bool,
    ) {
        if self.call_ai(owner, &AiCall::SetTurretEnabled(turret, enabled)) {
            return;
        }
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return;
        };
        let _ = self.dispatch_hook(Some("setTurretEnabled"), ms, |m, _, _| {
            if let Some(ai) = m.as_ai_mut() {
                ai.set_turret_enabled(turret, enabled);
            }
        });
    }

    pub(super) fn ai_recenter_turret(&mut self, owner: ObjectSlot, turret: WhichTurretType) {
        if self.call_ai(owner, &AiCall::RecenterTurret(turret)) {
            return;
        }
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return;
        };
        let _ = self.dispatch_hook(Some("recenterTurret"), ms, |m, _, _| {
            if let Some(ai) = m.as_ai_mut() {
                ai.recenter_turret(turret);
            }
        });
    }

    pub(super) fn ai_get_healed(
        &mut self,
        owner: ObjectSlot,
        heal_unit: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        if self.resident_order(
            owner,
            "aiGetHealed",
            AiCommandType::GetHealed,
            cmd_source,
            |s, p| p.obj = s.world.objects.id_of(heal_unit),
        ) {
            return;
        }
        let Some((obj_id, ai_ms)) = self
            .world
            .objects
            .get(owner)
            .and_then(|o| o.ai_slot.map(|ms| (o.id, ms)))
        else {
            return;
        };
        self.world
            .ai_commands
            .push((obj_id, "aiGetHealed".to_owned()));
        let _ = self.dispatch_hook(Some("aiGetHealed"), ai_ms, |m, sim, ctx| {
            if let Some(ai) = m.as_ai_mut() {
                ai.ai_get_healed(sim, ctx, heal_unit, cmd_source);
            }
        });
    }

    pub(super) fn request_assist_from(
        &mut self,
        assistant: ObjectSlot,
        requesting: ObjectSlot,
        victim: ObjectSlot,
    ) -> Bool {
        let key = self.rules.name_keys.lookup_key("AssistedTargetingUpdate");
        let module = self.world.objects.get(assistant).and_then(|o| {
            o.behaviors.iter().map(|&(ms, _)| ms).find(|&ms| {
                self.world
                    .modules
                    .payload(ms)
                    .is_some_and(|p| Some(p.module_name_key()) == key)
            })
        });
        let Some(module) = module else {
            return FALSE;
        };
        self.dispatch_hook(Some("isFreeToAssist"), module, |m, sim, ctx| {
            let Some(assist) = m.as_assisted_targeting_mut() else {
                return FALSE;
            };
            if assist.is_free_to_assist(sim, ctx) == FALSE {
                return FALSE;
            }
            assist.assist_attack(sim, ctx, requesting, victim);
            TRUE
        })
        .unwrap_or(FALSE)
    }

    pub(super) fn ai_formation_speed(&mut self, owner: ObjectSlot) -> Option<Real> {
        let object = self.world.objects.get(owner)?;
        if object.formation_id == crate::ai::ai_group::NO_FORMATION_ID {
            return None;
        }
        let group = object.ai_group?;
        Some(crate::ai::ai_group::speed(self, group))
    }

    pub(super) fn ai_group_speed_and_center(
        &mut self,
        owner: ObjectSlot,
    ) -> Option<(Real, Coord3D)> {
        let group = self.world.objects.get(owner)?.ai_group?;
        let speed = crate::ai::ai_group::speed(self, group);
        Some((speed, crate::ai::ai_group::center(self, group).1))
    }

    pub(super) fn ai_group_recompute_speed(&mut self, owner: ObjectSlot) {
        if let Some(group) = self.world.objects.get(owner).and_then(|o| o.ai_group) {
            crate::ai::ai_group::recompute_speed(self, group);
        }
    }

    pub(super) fn ai_set_team_waypoint(
        &mut self,
        owner: ObjectSlot,
        waypoint: Option<UnsignedInt>,
    ) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        match waypoint {
            Some(id) => self.world.team_waypoints.insert(team, id),
            None => self.world.team_waypoints.remove(&team),
        };
    }

    pub(super) fn ai_team_as_group_center(&mut self, owner: ObjectSlot) -> (Coord3D, Int) {
        let team = self.world.objects.get(owner).map(|o| o.team_id);
        let members: Vec<ObjectId> = team
            .and_then(|team| self.world.team_members.get(&team))
            .into_iter()
            .flatten()
            .filter_map(|&slot| self.world.objects.get(slot).map(|o| o.id))
            .collect();
        crate::ai::ai_group::team_group_center(self, &members)
    }

    pub(super) fn queue_for_path(&mut self, id: ObjectId) -> Bool {
        match self.world.pathfinder.as_deref_mut() {
            Some(pathfinder) => Bool::from(pathfinder.queue_for_path(id)),
            None => self.paths.queue_for_path(id),
        }
    }

    pub(super) fn new_locomotor(&mut self, name: &str) -> Option<Locomotor> {
        let frame = self.world.frame;
        let template = self.rules.locomotor_store.find_by_name(name)?;
        Some(Locomotor::new(template, &mut self.world.rng, frame))
    }

    pub(super) fn ai_evacuate_instantly(
        &mut self,
        owner: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        self.command_ai(
            owner,
            AiCommandType::EvacuateInstantly,
            cmd_source,
            |_, p| {
                p.int_value = TRUE as Int;
            },
        );
    }

    pub(super) fn order_ai_exit_instantly(
        &mut self,
        rider: ObjectSlot,
        container: ObjectSlot,
        cmd_source: CommandSourceType,
    ) {
        self.command_ai(rider, AiCommandType::ExitInstantly, cmd_source, |s, p| {
            p.obj = s.world.objects.id_of(container)
        });
    }

    pub(super) fn ai_clear_goal_object(&mut self, owner: ObjectSlot) {
        if self.call_ai(owner, &AiCall::SetGoalObject(None)) {
            return;
        }
        if let Some(o) = self.world.objects.get_mut(owner) {
            o.ai_goal_object = None;
        }
    }

    pub(super) fn ai_resume_construction(&mut self, builder: ObjectSlot, target: ObjectSlot) {
        let mut parms = crate::modules::update::ai_update::AiCommandParms::new(
            crate::modules::update::ai_update::AiCommandType::ResumeConstruction,
            CommandSourceType::FromAi,
        );
        parms.obj = self.world.objects.id_of(target);
        let _ = self.deliver_ai_command(builder, parms);
    }

    pub(super) fn ai_transfer_attack(&mut self, owner: ObjectSlot, from: ObjectId, to: ObjectId) {
        let _ = self.call_ai(
            owner,
            &crate::modules::update::ai_update::AiCall::TransferAttack(from, to),
        );
    }

    pub(super) fn ai_init_state_machine(&mut self, owner: ObjectSlot) {
        if self.world.objects.get(owner).is_none() {
            return;
        }
        // `AIStateMachine` owns three attack-move / follow-waypoint states that each build an
        // idle sub-machine, then enters its own default state: four `AIIdleState::onEnter`.
        for _ in 0..4 {
            let _ = self.rng_logic_int(0, AI_IDLE_COUNTDOWN_DELAY);
        }
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.ai_state_machine_ready = TRUE;
        }
    }

    pub(super) fn ai_locomotor_distance_to_goal(&mut self, owner: ObjectSlot) -> Real {
        let Some(ms) = self.world.objects.get(owner).and_then(|o| o.ai_slot) else {
            return 0.0;
        };
        let resident = self
            .world
            .modules
            .payload(ms)
            .and_then(|m| m.ai_call_entry())
            .is_some();
        if !resident {
            return 0.0;
        }
        let ctx = self.world.modules.meta(ms).context(ms);
        crate::modules::update::ai_update::locomotor_distance_to_goal(self, ctx)
    }

    pub(super) fn ai_next_mood_target(
        &mut self,
        owner: ObjectSlot,
        called_by_ai: Bool,
        called_during_idle: Bool,
    ) -> Option<ObjectSlot> {
        let ms = self.world.objects.get(owner)?.ai_slot?;
        self.world.modules.payload(ms)?.ai_call_entry()?;
        let ctx = self.world.modules.meta(ms).context(ms);
        let id = crate::modules::update::ai_update::next_mood_target(
            self,
            ctx,
            called_by_ai,
            called_during_idle,
        )?;
        self.world.objects.slot_by_id(id)
    }

    pub(super) fn ai_choose_locomotor_set(
        &mut self,
        owner: ObjectSlot,
        set_type: LocomotorSetType,
    ) {
        if self.call_ai(owner, &AiCall::ChooseLocomotorSet(set_type)) {
            return;
        }
        let Some(obj) = self.world.objects.get(owner) else {
            return;
        };
        if obj.ai_locomotor_set == Some(set_type) {
            return;
        }
        let names: Vec<String> = obj
            .thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .map_or_else(Vec::new, |t| t.get_locomotor_set(set_type).to_vec());
        if names.is_empty() {
            return;
        }
        let frame = self.world.frame;
        let (layer, pos) = (obj.layer, *obj.thing.get_position());
        let mut locomotors: Vec<Locomotor> = Vec::new();
        for name in &names {
            let Some(tmpl) = self.rules.locomotor_store.find_by_name(name) else {
                continue;
            };
            locomotors.push(Locomotor::new(tmpl, &mut self.world.rng, frame));
        }
        // `chooseBestLocomotorForPosition`: the first that can move on the surfaces
        // at the object's spot; without a pathfind map, the first entry.
        let best = match self.pathfinder() {
            Some(p) => {
                let mask = p.locomotor_surfaces_at(layer, &pos);
                locomotors
                    .iter()
                    .position(|l| l.get_legal_surfaces() & mask != 0)
            }
            None => (!locomotors.is_empty()).then_some(0),
        };
        let current: Option<Box<Locomotor>> = best.map(|i| Box::new(locomotors.swap_remove(i)));
        if let Some(obj) = self.world.objects.get_mut(owner) {
            obj.ai_has_locomotor = Bool::from(current.is_some());
            obj.ai_locomotor = current;
            obj.ai_locomotor_set = Some(set_type);
            obj.cur_locomotor_set = set_type;
        }
    }

    pub(super) fn pathfinder_remove_object(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.pathfind_map_objects.remove(&id);
        }
        self.classify_on_pathfind_map(owner, false);
    }

    pub(super) fn leave_ai_group(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            crate::ai::ai_group::leave_group(self, id);
        }
    }

    /// `AIUpdateInterface::setAttitude`.
    pub(crate) fn write_ai_attitude(&mut self, owner: ObjectSlot, attitude: AttitudeType) {
        let Some(obj) = self.world.objects.get_mut(owner) else {
            return;
        };
        obj.ai_attitude = attitude;
        let Some(ai_ms) = obj.ai_slot else {
            return;
        };
        if let Some(ai) = self
            .resident_state_mut(ai_ms)
            .and_then(|state| state.downcast_mut::<AiUpdate>())
        {
            ai.attitude = attitude;
        } else if !self.world.modules.is_executing(ai_ms) {
            let _ = self.dispatch_hook(Some("setAttitude"), ai_ms, |m, _, _| {
                if let Some(ai) = m.as_ai_mut() {
                    ai.set_attitude(attitude);
                }
            });
        }
    }
}
