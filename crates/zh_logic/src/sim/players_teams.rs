//! Player, team, money, power, radar and production-bookkeeping methods of `SimContext`.
//!
//! Declares and implements `PlayerTeamView` / `PlayerTeamApi`, this topic's part of `SimView` / `SimApi`.

use super::SimContext;
use crate::arena::{ModuleSlot, ObjectSlot};
use crate::combat::damage::PlayerMaskType;
use crate::economy::energy::EnergyObjectInfo;
use crate::economy::MAX_PLAYER_COUNT;
use crate::gamelogic::global_data::{PlayerType, WeaponBonusConditionType};
use crate::modules::update::ai_update::AiCall;
use crate::modules::update::battle_plan_update::PlayerBattlePlans;
use crate::modules::{CommandSourceType, MaxHealthChangeType};
use crate::player::player::Player;
use crate::player::seams::AiKind;
use crate::rules::command_button::CommandButtonId;
use crate::rules::kind_of::KindOfMaskType;
use crate::rules::object_status_types::ObjectStatusType;
use std::collections::BTreeSet;
use zh_common::math::Coord3D;
use zh_common::types::{
    Bool, Int, Real, Relationship, TeamId, UnsignedInt, UnsignedShort, FALSE, TRUE,
};
use crate::sim::prelude::*;

impl SimContext {
    /// Resolves the controlling player index for `team_id` (`team_players` override or `team_id.0`).
    #[inline]
    pub(super) fn player_index_for_team(&self, team_id: TeamId) -> Int {
        self.world
            .team_players
            .get(&team_id)
            .copied()
            .unwrap_or(team_id.0)
    }

    /// Every `ResourceGatheringManager`, last player first.
    pub(super) fn each_resource_manager(&mut self, mut add: impl FnMut(&mut Player)) {
        for index in (0..MAX_PLAYER_COUNT as Int).rev() {
            if let Some(p) = self.world.players.player_mut(index) {
                if p.has_economy_trackers {
                    add(p);
                }
            }
        }
    }

    /// `Object::setCustomIndicatorColor` (the drawable's `changedTeam` is the client's).
    pub fn set_custom_indicator_color(&mut self, slot: ObjectSlot, color: Int) {
        if let Some(obj) = self.world.objects.get_mut(slot) {
            if obj.indicator_color != color {
                obj.indicator_color = color;
            }
        }
    }

    /// `Object::removeCustomIndicatorColor`.
    pub fn remove_custom_indicator_color(&mut self, slot: ObjectSlot) {
        self.set_custom_indicator_color(slot, 0);
    }

    /// `Object::hasCustomIndicatorColor`.
    pub fn has_custom_indicator_color(&self, slot: ObjectSlot) -> bool {
        self.world
            .objects
            .get(slot)
            .is_some_and(|o| o.indicator_color != 0)
    }

    /// `ScriptEngine::transferObjectName`'s colour: a name handed to a new object takes the old
    /// object's custom indicator colour, or loses any of its own.
    pub fn copy_custom_indicator_color(&mut self, from: ObjectSlot, to: ObjectSlot) {
        match self.world.objects.get(from).map(|o| o.indicator_color) {
            Some(color) if color != 0 => self.set_custom_indicator_color(to, color),
            _ => self.remove_custom_indicator_color(to),
        }
    }

    /// `Object::setReceivingDifficultyBonus`, with `Player::friend_applyDifficultyBonusesForObject`:
    /// a single player game scales the health and sets the solo weapon bonus of the player's
    /// type and difficulty.
    pub fn set_receiving_difficulty_bonus(&mut self, slot: ObjectSlot, receive: Bool) {
        let Some(obj) = self.world.objects.get_mut(slot) else {
            return;
        };
        if receive == obj.is_receiving_difficulty_bonus {
            return;
        }
        obj.is_receiving_difficulty_bonus = receive;
        if self.world.single_player_game == FALSE {
            return;
        }
        let team = obj.team_id;
        let difficulty = <Self as PlayerTeamView>::player_difficulty_of(self, slot).clamp(0, 2) as usize;
        let player_type = self
            .player_of_member(team)
            .map_or(PlayerType::Human, |p| p.player_type) as usize;
        let factor = self
            .rules
            .global_data
            .solo_player_health_bonus_for_difficulty[player_type][difficulty];
        if factor != 1.0 {
            let max = <Self as CombatView>::object_max_health(self, slot);
            let new_max = if receive != FALSE {
                max * factor
            } else {
                max / factor
            };
            <Self as CombatApi>::set_max_health(
                self,
                slot,
                new_max,
                MaxHealthChangeType::PreserveRatio,
            );
        }
        let cond = [
            [
                WeaponBonusConditionType::SoloHumanEasy,
                WeaponBonusConditionType::SoloHumanNormal,
                WeaponBonusConditionType::SoloHumanHard,
            ],
            [
                WeaponBonusConditionType::SoloAiEasy,
                WeaponBonusConditionType::SoloAiNormal,
                WeaponBonusConditionType::SoloAiHard,
            ],
        ][player_type][difficulty];
        if receive != FALSE {
            <Self as CombatApi>::set_weapon_bonus_condition(self, slot, cond);
        } else {
            <Self as CombatApi>::clear_weapon_bonus_condition(self, slot, cond);
        }
    }

    /// The player `Object::getRelationship` takes a member of `team_id` for.
    pub(crate) fn player_of_member(&self, team_id: TeamId) -> Option<&Player> {
        self.world
            .players
            .player(self.player_index_for_team(team_id))
    }

    /// The first lines of `Object::setTeam`: `team`, or the neutral player's default team
    /// (player 0) if `team`'s controlling player is not `isPlayerActive`.
    pub(super) fn team_unless_player_inactive(&self, team: TeamId) -> TeamId {
        let inactive = self
            .controlling_player(team)
            .and_then(|index| self.world.players.player(index))
            .is_some_and(|p| p.observer || p.is_dead);
        if !inactive {
            return team;
        }
        self.world
            .players
            .player(0)
            .and_then(|neutral| neutral.default_team)
            .unwrap_or(team)
    }

    /// `Object::setTeam` between two teams of the SAME controlling player. All of it
    /// runs, `onCapture` included: only the orders `onCapture` gives a unit are for a
    /// change of player.
    ///
    /// A team whose player is an observer or dead is not joined: `Object::setTeam`
    /// gives the object to the neutral player's default team instead, so that a dead
    /// player's teams get no new units.
    pub fn set_object_team_same_player(&mut self, owner: ObjectSlot, new_team: TeamId) {
        let new_team = self.team_unless_player_inactive(new_team);
        let Some((old_team, obj_id)) = self.world.objects.get(owner).map(|o| (o.team_id, o.id))
        else {
            return;
        };
        if old_team == new_team {
            return;
        }
        // Queued before the capture, so that moves its modules make come after.
        self.world
            .pending_team_member_moves
            .push((obj_id, old_team, new_team));
        LifecycleApi::capture_object(self, owner, new_team);
    }

    /// What `Object::setOrRestoreTeam` gives a unit from its new team's prototype:
    /// `m_initialTeamAttitude`, then the attack priority set if the team has one.
    pub(super) fn adopt_team_orders(&mut self, owner: ObjectSlot) {
        let team = self.world.objects.get(owner).map(|o| o.team_id);
        if let Some(&attitude) = team.and_then(|t| self.world.team_attitudes.get(&t)) {
            self.write_ai_attitude(owner, attitude);
        }
        let Some(name) = team
            .and_then(|t| self.world.team_attack_priorities.get(&t))
            .filter(|&name| AiOrderView::attack_priority_set(self, name).is_some())
            .cloned()
        else {
            return;
        };
        let ai = self.world.objects.get(owner).and_then(|o| o.ai_slot);
        if let Some(ai) = ai
            .and_then(|ms| self.world.modules.payload_mut(ms))
            .and_then(|m| m.as_any_mut())
            .and_then(|a| a.downcast_mut::<crate::modules::update::ai_update::AiUpdate>())
        {
            ai.attack_info = name;
        }
    }

    /// The `AutoDepositUpdate` part of `Player::becomingTeamMember(obj, true)`.
    pub(super) fn award_capture_bonus(&mut self, owner: ObjectSlot) {
        if self.is_neutral_controlled(owner) != FALSE {
            return;
        }
        // `findUpdateModule("AutoDepositUpdate")`.
        let Some(ms) = self.module_by_name(owner, "AutoDepositUpdate") else {
            return;
        };
        let _ = self.dispatch_hook(Some("awardInitialCaptureBonus"), ms, |m, sim, ctx| {
            if let Some(deposit) = m.as_auto_deposit_mut() {
                deposit.award_initial_capture_bonus(sim, ctx);
            }
        });
    }

    /// `Object::getControllingPlayer` of a member of `team_id`; a null `Team*` has none.
    pub(crate) fn controlling_player(&self, team_id: TeamId) -> Option<Int> {
        (team_id != TeamId::INVALID).then(|| self.player_index_for_team(team_id))
    }

    /// Records the player of a team, and with it `Object::isNeutralControlled`.
    pub(super) fn assign_team_player(&mut self, team_id: TeamId, player_idx: Int) {
        let neutral = self.player_index_for_team(self.world.neutral_team_id);
        self.world.team_players.insert(team_id, player_idx);
        self.world
            .team_is_neutral
            .insert(team_id, Bool::from(player_idx == neutral));
    }

    /// The player's team prototypes in `Player::m_playerTeamPrototypes` order. Teams
    /// that are in no list follow: the default team first, then by id.
    pub(super) fn player_prototypes(&self, player_idx: Int) -> Vec<Vec<TeamId>> {
        let owned = |team: TeamId| self.player_index_for_team(team) == player_idx;
        let listed: BTreeSet<TeamId> = self
            .world
            .player_team_prototypes
            .values()
            .flatten()
            .flatten()
            .copied()
            .collect();
        let mut out: Vec<Vec<TeamId>> = self
            .world
            .player_team_prototypes
            .get(&player_idx)
            .into_iter()
            .flatten()
            .map(|p| p.iter().copied().filter(|&t| owned(t)).collect())
            .collect();
        let default_team = self.world.player_default_teams.get(&player_idx).copied();
        let others = self.world.team_members.keys().copied();
        let unlisted = default_team
            .into_iter()
            .chain(others.filter(|&t| Some(t) != default_team));
        out.extend(
            unlisted
                .filter(|&t| !listed.contains(&t) && owned(t))
                .map(|t| vec![t]),
        );
        out
    }

    /// `TeamPrototype`'s constructor with its first instance: the prototype joins the
    /// end of the player's list (`Player::addTeamToList`).
    pub fn add_player_team(&mut self, team_id: TeamId, player_idx: Int) {
        let mut list = self.player_prototypes(player_idx);
        list.retain(|p| !p.contains(&team_id));
        list.push(vec![team_id]);
        self.assign_team_player(team_id, player_idx);
        self.world.player_team_prototypes.insert(player_idx, list);
    }

    /// `TeamFactory::createTeamOnPrototype`: another instance of `sibling`'s prototype,
    /// ahead of the older ones.
    pub fn add_team_instance(&mut self, team_id: TeamId, sibling: TeamId) {
        let player_idx = self.player_index_for_team(sibling);
        let mut list = self.player_prototypes(player_idx);
        match list.iter_mut().find(|p| p.contains(&sibling)) {
            Some(prototype) => prototype.insert(0, team_id),
            None => list.push(vec![team_id, sibling]),
        }
        self.assign_team_player(team_id, player_idx);
        if let Some(&attitude) = self.world.team_attitudes.get(&sibling) {
            self.world.team_attitudes.insert(team_id, attitude);
        }
        if let Some(name) = self.world.team_attack_priorities.get(&sibling).cloned() {
            self.world.team_attack_priorities.insert(team_id, name);
        }
        self.world.player_team_prototypes.insert(player_idx, list);
    }

    /// `TeamPrototype::setControllingPlayer`: every instance changes player, and the
    /// prototype goes to the end of the new player's list.
    pub(super) fn move_team_prototype(&mut self, team_id: TeamId, new_player: Int) {
        let old_player = self.player_index_for_team(team_id);
        let mut old_list = self.player_prototypes(old_player);
        let prototype = match old_list.iter().position(|p| p.contains(&team_id)) {
            Some(at) => old_list.remove(at),
            None => vec![team_id],
        };
        self.world
            .player_team_prototypes
            .insert(old_player, old_list);
        let mut new_list = self.player_prototypes(new_player);
        // If the player does not change, the instances just removed from its list are
        // back as unlisted teams, one entry each.
        new_list.retain(|p| !p.iter().any(|t| prototype.contains(t)));
        for &instance in &prototype {
            self.assign_team_player(instance, new_player);
        }
        new_list.push(prototype);
        self.world
            .player_team_prototypes
            .insert(new_player, new_list);
    }

    /// Collects the objects of `player_idx` in `Player::iterateObjects` order: team
    /// prototypes, their instances, then each team's member list.
    pub(crate) fn player_object_slots(&self, player_idx: Int) -> Vec<ObjectSlot> {
        self.player_prototypes(player_idx)
            .iter()
            .flatten()
            .filter_map(|team| self.world.team_members.get(team))
            .flatten()
            .copied()
            .collect()
    }

    /// The next member after `slot` in the list it is in now.
    pub(super) fn team_member_after(&self, slot: ObjectSlot) -> Option<ObjectSlot> {
        let team = self.world.objects.get(slot)?.team_id;
        let members = self.world.team_members.get(&team)?;
        let at = members.iter().position(|&s| s == slot)?;
        members.get(at + 1).copied()
    }

    pub(super) fn controlling_player_index(&self, team_id: TeamId) -> Option<usize> {
        let idx = self.player_index_for_team(team_id);
        if (0..MAX_PLAYER_COUNT as Int).contains(&idx)
            && self.world.player_default_teams.contains_key(&idx)
        {
            Some(idx as usize)
        } else {
            None
        }
    }

    /// `PlayerList::getPlayersWithRelationship` derived from `player_default_teams`.
    pub(super) fn players_with_relationship(
        &self,
        team_id: TeamId,
        allow_same: bool,
        allow_allies: bool,
        allow_enemies: bool,
        allow_neutral: bool,
    ) -> PlayerMaskType {
        if !allow_same && !allow_allies && !allow_enemies && !allow_neutral {
            return 0;
        }
        let Some(src_idx) = self.controlling_player_index(team_id) else {
            return 0;
        };
        let mut mask: PlayerMaskType = 0;
        if allow_same {
            mask |= 1u16 << (src_idx as u32);
        }
        for (&idx, &def_team) in &self.world.player_default_teams {
            if !(0..MAX_PLAYER_COUNT as Int).contains(&idx) || idx as usize == src_idx {
                continue;
            }
            let target_player = self.player_index_for_team(def_team);
            let include = match self.team_relationship_to_player(team_id, target_player) {
                Relationship::Enemies => allow_enemies,
                Relationship::Allies => allow_allies,
                Relationship::Neutral => allow_neutral,
            };
            if include {
                mask |= 1u16 << (idx as u32);
            }
        }
        mask
    }

    /// `Team::setControllingPlayer`: moves the team's prototype to the new player and
    /// refreshes shroud (or runs `onCapture` in non-retail builds) for all members.
    pub fn set_team_controlling_player(&mut self, team_id: TeamId, new_player: Int) {
        let old_player = self.player_index_for_team(team_id);
        self.move_team_prototype(team_id, new_player);
        let slots: Vec<ObjectSlot> = self
            .world
            .team_members
            .get(&team_id)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|&slot| {
                self.world
                    .objects
                    .get(slot)
                    .is_some_and(|o| o.team_id == team_id)
            })
            .collect();
        #[cfg(feature = "retail-crc")]
        let _ = old_player;
        // The modules and the score keeper name players by a team they own. A player
        // whose default team is the one that moved gets a stand-in for the call.
        #[cfg(not(feature = "retail-crc"))]
        let stand_in = TeamId(-1 - old_player);
        #[cfg(not(feature = "retail-crc"))]
        let (old_owner_team, new_owner_team, ally_key) = {
            let default = |p: &Int| self.world.player_default_teams.get(p).copied();
            let owned_by = |p: Int| default(&p).filter(|&t| self.player_index_for_team(t) == p);
            // `oldOwner->getRelationship(newOwner->getDefaultTeam())`: whoever owns it.
            let ally_key =
                default(&new_player).map_or(new_player, |t| self.player_index_for_team(t));
            (
                owned_by(old_player).unwrap_or(stand_in),
                owned_by(new_player).unwrap_or(team_id),
                ally_key,
            )
        };
        #[cfg(not(feature = "retail-crc"))]
        if old_owner_team == stand_in {
            self.world.team_players.insert(stand_in, old_player);
        }
        for slot in slots {
            #[cfg(feature = "retail-crc")]
            self.handle_partition_cell_maintenance(slot);
            #[cfg(not(feature = "retail-crc"))]
            {
                let beh_slots: Vec<ModuleSlot> =
                    self.world.objects.get(slot).map_or_else(Vec::new, |o| {
                        o.behaviors.iter().map(|&(ms, _)| ms).collect()
                    });
                if old_player != new_player
                    && self.world.player_relation(old_player, ally_key)
                        != Some(Relationship::Allies)
                {
                    self.ai_idle(slot, CommandSourceType::FromAi);
                    self.call_ai(slot, &AiCall::CancelAllDozerTasks);
                }
                self.record_object_captured(slot, new_owner_team);
                for ms in beh_slots {
                    if self.world.modules.is_alive(ms) {
                        let _ = self.dispatch_hook(Some("onCapture"), ms, |m, sim, ctx| {
                            m.on_capture(sim, ctx, old_owner_team, new_owner_team);
                        });
                    }
                }
                self.handle_partition_cell_maintenance(slot);
                self.clear_unsellable(slot);
                self.sell_captured_building(slot, old_player, new_player);
            }
        }
        #[cfg(not(feature = "retail-crc"))]
        self.world.team_players.remove(&stand_in);
    }

    pub(super) fn extend_rods(&mut self, owner: ObjectSlot, extend: Bool) {
        for ms in self.behavior_slots(owner) {
            let _ = self.dispatch_hook(Some("extendRods"), ms, |m, sim, ctx| {
                if let Some(f) = m.as_power_plant_mut() {
                    f.extend_rods(sim, ctx, extend);
                }
            });
        }
    }

    pub(super) fn energy_object_info(&self, owner: ObjectSlot) -> Option<EnergyObjectInfo> {
        let obj = self.world.objects.get(owner)?;
        let tmpl = obj
            .thing
            .template_override()
            .get_final(&self.rules.thing_factory)?;
        Some(EnergyObjectInfo {
            energy_production: tmpl.get_energy_production(),
            energy_bonus: tmpl.get_energy_bonus(),
            is_disabled: obj.is_disabled(),
        })
    }

    /// The energy half of `Player::becomingTeamMember`, which every `Object::setTeam`
    /// runs (also at construction and destruction): unless under construction,
    /// `Object::friend_adjustPowerForPlayer`. A disabled producer is not counted.
    pub(super) fn adjust_team_power(&mut self, owner: ObjectSlot, team_id: TeamId, incoming: Bool) {
        let under_construction =
            self.world.objects.get(owner).is_none_or(|o| {
                o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE
            });
        let Some(info) = self.energy_object_info(owner) else {
            return;
        };
        let Some(player_idx) = self.controlling_player(team_id) else {
            return;
        };
        if under_construction
            || info.energy_production == 0
            || (info.is_disabled != FALSE && info.energy_production > 0)
        {
            return;
        }
        self.change_energy(player_idx, |energy, frame, told| {
            if incoming != FALSE {
                energy.object_entering_influence(Some(info), frame, told);
            } else {
                energy.object_leaving_influence(Some(info), frame, told);
            }
        });
    }

    pub(super) fn adjust_power_on_disabled_edge(
        &mut self,
        owner: ObjectSlot,
        becoming_disabled: Bool,
    ) {
        let Some((team_id, under_const, power)) = self.world.objects.get(owner).and_then(|o| {
            let tmpl = o
                .thing
                .template_override()
                .get_final(&self.rules.thing_factory)?;
            Some((
                o.team_id,
                o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE,
                tmpl.get_energy_production(),
            ))
        }) else {
            return;
        };
        #[cfg(feature = "retail-crc")]
        let _ = under_const;
        #[cfg(not(feature = "retail-crc"))]
        if under_const {
            return;
        }
        if power > 0 {
            self.adjust_player_power(team_id, power, Bool::from(becoming_disabled == FALSE));
        }
    }
}

/// The `SimView` queries about players, teams, money, power and radar.
pub trait PlayerTeamView {
    /// The battle plan members of the player with this index.
    fn player_battle_plans(&self, player: Int) -> Option<&PlayerBattlePlans>;
    /// `CommandSet::getCommandButton`, including the script overrides.
    fn command_set_button(&self, set_name: &str, index: usize) -> Option<CommandButtonId>;
    /// `Object::getCommandSetString`.
    fn object_command_set_string(&self, owner: ObjectSlot) -> String;
    fn player_relationship(&self, a: ObjectSlot, b: ObjectSlot) -> Relationship;
    fn player_is_preorder(&self, team_id: TeamId) -> Bool;
    fn player_money(&self, team_id: TeamId) -> UnsignedInt;
    fn player_is_human(&self, team_id: TeamId) -> Bool;
    /// `Player::getAiBaseCenter`.
    fn player_ai_base_center(&self, team_id: TeamId) -> Option<Coord3D>;
    /// `Player::isPlayableSide` of the player controlling `team_id`.
    fn player_is_playable_side(&self, team_id: TeamId) -> Bool;
    fn player_energy_production(&self, team_id: TeamId) -> Int;
    fn player_radar_counts(&self, team_id: TeamId) -> (Int, Int);
    fn production_cost_change(&self, team_id: TeamId, kindof: &KindOfMaskType) -> Real;
    fn player_is_active(&self, team_id: TeamId) -> Bool;
    fn player_bounty_percent(&self, team_id: TeamId) -> Real;
    fn neutral_team_id(&self) -> TeamId;
    fn player_index(&self, team_id: TeamId) -> Int;
    fn player_mask(&self, team_id: TeamId) -> UnsignedShort;
    /// `Player::getPlayerDifficulty` of the controlling player: 0 easy, 1
    /// normal, 2 hard.
    fn player_difficulty_of(&self, owner: ObjectSlot) -> Int;
    fn local_player_index(&self) -> Int;
    /// `Player::getDefaultTeam()` of the player controlling `team_id`.
    fn player_default_team(&self, team_id: TeamId) -> TeamId;
    fn player_is_skirmish_ai(&self, team_id: TeamId) -> Bool;
    /// `Player::getRelationship` from the controller of `team_id` toward the default
    /// team of `player_index`.
    fn team_relationship_to_player(&self, team_id: TeamId, player_index: Int) -> Relationship;
    /// `Team::getRelationship`.
    fn team_relationship(&self, this: TeamId, that: TeamId) -> Relationship;
    /// `Team::getRelationship` toward the default team of `player_index`, which
    /// the team's overrides take part in.
    fn team_to_player_relationship(&self, this: TeamId, player_index: Int) -> Relationship;
    /// `Player::getRelationship(const Team*)` of the player `from_player` toward
    /// that very team, whose player need not have it as the default team.
    fn player_to_team_relationship(&self, from_player: Int, that: TeamId) -> Relationship;
    /// `Player::getPlayerColor` of the team's player.
    fn player_color(&self, team_id: TeamId) -> Int;
    /// `PlayerTemplate::getSide` of the team's player.
    fn player_side(&self, team_id: TeamId) -> String;
    /// The members of a team, from the head of its list.
    fn team_members_of(&self, team: TeamId) -> Vec<ObjectSlot>;
    /// The controlling player's objects, in `Player::iterateObjects` order.
    fn controlling_player_objects(&self, team_id: TeamId) -> Vec<ObjectSlot>;
    /// The objects of every player who counts `team_id`'s player as an enemy, in player order.
    fn enemy_player_objects(&self, team_id: TeamId) -> Vec<ObjectSlot>;
}

/// The `SimApi` calls about players, teams, money, power and radar.
pub trait PlayerTeamApi {
    fn player_battle_plans_mut(&mut self, player: Int) -> &mut PlayerBattlePlans;
    /// `AcademyStats::recordBattlePlanSelected` for the owner's player.
    fn record_battle_plan_selected(&mut self, owner: ObjectSlot);
    /// `GameLogic::selectObject`; selection state is recorded, not kept.
    fn select_object(&mut self, owner: ObjectSlot, create_new: Bool, player_mask: UnsignedShort);
    /// `AcademyStats::recordBuildingCapture`.
    fn record_building_capture(&mut self, team_id: TeamId);
    /// `Money::deposit` without income tracking.
    fn deposit_player_money(&mut self, team_id: TeamId, amount: UnsignedInt, track_income: Bool);
    fn register_supply_center(&mut self, owner: ObjectSlot);
    fn register_supply_warehouse(&mut self, owner: ObjectSlot);
    fn spawn_ocl(&mut self, ocl_name: &str, creator: ObjectSlot, pos: &Coord3D, target_pos: &Coord3D);
    fn create_ocl(
        &mut self,
        ocl_name: &str,
        args: crate::object::ocl_runtime::OclCreateArgs,
    ) -> Option<ObjectSlot>;
    fn trigger_fx_list(&mut self, fx_name: &str, pos: &Coord3D);
    /// `TheScriptEngine->transferObjectName(from->getName(), to)`: the name of `from`
    /// (none, nothing happens) passes to `to`. The names live with the script engine,
    /// outside the simulation, so the pair waits in
    /// [`SimWorld::transferred_object_names`] and the engine takes it, in order,
    /// before it next looks at a name.
    fn transfer_object_name(&mut self, from: ObjectSlot, to: ObjectSlot);
    fn add_player_money(&mut self, team_id: TeamId, amount: Int) -> Int;
    fn withdraw_player_money(&mut self, team_id: TeamId, amount: UnsignedInt) -> UnsignedInt;
    fn add_cost_modifier(&mut self, team_id: TeamId, kindof: &KindOfMaskType, percent: Real);
    fn remove_cost_modifier(&mut self, team_id: TeamId, kindof: &KindOfMaskType, percent: Real);
    fn add_radar(&mut self, team_id: TeamId, disable_proof: Bool);
    fn remove_radar(&mut self, team_id: TeamId, disable_proof: Bool);
    /// `RadarUpdate::extendRadar` on the owner's first `RadarUpdate`, if any.
    fn extend_radar_update(&mut self, owner: ObjectSlot);
    /// `PowerPlantUpdateInterface::extendRods(TRUE)` on every module that has it.
    fn extend_power_plant(&mut self, owner: ObjectSlot);
    /// `PowerPlantUpdateInterface::extendRods(FALSE)`.
    fn retract_power_plant(&mut self, owner: ObjectSlot);
    /// `ScoreKeeper::addMoneyEarned` of the player controlling `team_id`.
    fn add_money_earned(&mut self, team_id: TeamId, amount: Int);
    fn add_power_bonus(&mut self, team_id: TeamId, owner: ObjectSlot);
    fn remove_power_bonus(&mut self, team_id: TeamId, owner: ObjectSlot);
    fn adjust_player_power(&mut self, team_id: TeamId, delta: Int, adding: Bool);
    fn deselect_object(
        &mut self,
        owner: ObjectSlot,
        player_mask: UnsignedShort,
        affect_drag_selection: Bool,
    );
    fn set_object_team(&mut self, owner: ObjectSlot, new_team: TeamId);
    /// `obj->getTeam()->setActive()`: queues the activation of the team `owner` is on, for
    /// the team factory to apply ([`SimWorld::pending_team_activations`]).
    fn activate_object_team(&mut self, owner: ObjectSlot);
    /// `Player::onStructureConstructionComplete`, without the computer player's
    /// `onStructureProduced`.
    fn player_on_structure_construction_complete(
        &mut self,
        structure: ObjectSlot,
        is_rebuild: Bool,
    );
    /// `InGameUI::addFloatingText` of an "add cash" message.
    fn add_floating_money_text(&mut self, owner: ObjectSlot, pos: &Coord3D, amount: Int);
}

impl PlayerTeamView for SimContext {
    fn player_battle_plans(&self, player: Int) -> Option<&PlayerBattlePlans> {
        self.world.players.player(player).map(|p| &p.battle_plans)
    }
    fn command_set_button(
        &self,
        set_name: &str,
        index: usize,
    ) -> Option<CommandButtonId> {
        if let Some(over) = self
            .world
            .control_bar_overrides
            .get(&(set_name.to_owned(), index as Int))
        {
            return *over;
        }
        self.rules
            .command_store
            .find_command_set(set_name)
            .and_then(|set| set.buttons.get(index).copied().flatten())
    }
    fn object_command_set_string(&self, owner: ObjectSlot) -> String {
        let Some(o) = self.world.objects.get(owner) else {
            return String::new();
        };
        if !o.command_set_override.is_empty() {
            return o.command_set_override.clone();
        }
        o.thing
            .template_override()
            .get_final(&self.rules.thing_factory)
            .map_or_else(String::new, |t| {
                t.friend_get_command_set_string().to_owned()
            })
    }
    /// `a`'s `Object::getRelationship(b)`; the argument order matters.
    fn player_relationship(&self, a: ObjectSlot, b: ObjectSlot) -> Relationship {
        let Some(oa) = self.world.objects.get(a) else {
            return Relationship::Neutral;
        };
        let Some(ob) = self.world.objects.get(b) else {
            return Relationship::Neutral;
        };
        // An undetected defector auto-acquires nobody, and everybody takes it for their own.
        if oa.is_undetected_defector() != FALSE {
            return Relationship::Neutral;
        }
        if ob.is_undetected_defector() != FALSE {
            return Relationship::Allies;
        }
        self.world.relation_of_team(oa.team_id, ob.team_id)
    }
    fn player_is_preorder(&self, team_id: TeamId) -> Bool {
        Bool::from(self.player_of_team(team_id).is_some_and(|p| p.is_preorder))
    }
    fn player_money(&self, team_id: TeamId) -> UnsignedInt {
        self.controlling_player(team_id)
            .map_or(0, |p| self.money_of(p))
    }
    fn player_is_human(&self, team_id: TeamId) -> Bool {
        Bool::from(
            self.player_of_member(team_id)
                .is_some_and(|p| p.player_type == PlayerType::Human),
        )
    }
    fn player_ai_base_center(&self, team_id: TeamId) -> Option<Coord3D> {
        self.world
            .ai_players
            .get(&self.player_index_for_team(team_id))
            .filter(|ai| ai.base_center_set != FALSE)
            .map(|ai| ai.base_center)
    }
    fn player_is_playable_side(&self, team_id: TeamId) -> Bool {
        Bool::from(self.player_of_team(team_id).is_some_and(|p| p.playable_side))
    }
    fn player_energy_production(&self, team_id: TeamId) -> Int {
        self.controlling_player(team_id)
            .and_then(|p| self.world.players.player(p))
            .map_or(0, |p| p.energy.get_production(self.world.frame))
    }
    fn player_radar_counts(&self, team_id: TeamId) -> (Int, Int) {
        self.player_of_team(team_id)
            .map_or((0, 0), |p| (p.radar_count, p.disable_proof_radar_count))
    }
    fn production_cost_change(&self, team_id: TeamId, kindof: &KindOfMaskType) -> Real {
        self.player_of_team(team_id)
            .map_or(1.0, |p| p.production_cost_change_for(kindof))
    }
    fn player_is_active(&self, team_id: TeamId) -> Bool {
        let out = self.player_of_member(team_id).is_some_and(|p| p.observer || p.is_dead);
        Bool::from(!out && !self.world.player_inactive.contains(&team_id))
    }
    fn player_bounty_percent(&self, team_id: TeamId) -> Real {
        self.player_of_team(team_id)
            .map_or(0.0, |p| p.cash_bounty_percent)
    }
    fn neutral_team_id(&self) -> TeamId {
        self.world.neutral_team_id
    }
    fn player_index(&self, team_id: TeamId) -> Int {
        self.player_index_for_team(team_id)
    }
    fn player_mask(&self, team_id: TeamId) -> UnsignedShort {
        let idx = self.player_index_for_team(team_id);
        if (0..16).contains(&idx) {
            1u16 << (idx as u32)
        } else {
            0
        }
    }
    fn player_difficulty_of(&self, owner: ObjectSlot) -> Int {
        // A player without a computer player plays at the script engine's
        // global difficulty.
        self.world
            .objects
            .get(owner)
            .and_then(|o| {
                self.world
                    .ai_players
                    .get(&self.player_index_for_team(o.team_id))
            })
            .map_or(self.world.global_difficulty, |ai| ai.difficulty)
    }
    fn local_player_index(&self) -> Int {
        self.world.local_player_index
    }
    fn player_default_team(&self, team_id: TeamId) -> TeamId {
        let idx = self.player_index_for_team(team_id);
        self.world
            .player_default_teams
            .get(&idx)
            .copied()
            .unwrap_or(team_id)
    }
    fn player_is_skirmish_ai(&self, team_id: TeamId) -> Bool {
        Bool::from(
            self.player_of_member(team_id)
                .is_some_and(|p| p.ai == Some(AiKind::Skirmish)),
        )
    }
    fn team_relationship_to_player(
        &self,
        team_id: TeamId,
        player_index: Int,
    ) -> Relationship {
        let that = self.world.player_default_teams.get(&player_index).copied();
        self.world
            .relation_of_player(self.player_index_for_team(team_id), that, player_index)
    }
    fn team_relationship(&self, this: TeamId, that: TeamId) -> Relationship {
        self.world.relation_of_team(this, that)
    }
    fn team_to_player_relationship(
        &self,
        this: TeamId,
        player_index: Int,
    ) -> Relationship {
        match self.world.player_default_teams.get(&player_index) {
            Some(&that) => self.world.relation_of_team(this, that),
            None => self.team_relationship_to_player(this, player_index),
        }
    }
    fn player_to_team_relationship(&self, from_player: Int, that: TeamId) -> Relationship {
        self.world
            .relation_of_player(from_player, Some(that), self.player_index_for_team(that))
    }
    fn player_color(&self, team_id: TeamId) -> Int {
        self.player_of_team(team_id).map_or(0, |p| p.color)
    }
    fn player_side(&self, team_id: TeamId) -> String {
        self.player_of_team(team_id)
            .map_or_else(String::new, |p| p.side.clone())
    }
    fn team_members_of(&self, team: TeamId) -> Vec<ObjectSlot> {
        self.world.team_members.get(&team).cloned().unwrap_or_default()
    }
    fn controlling_player_objects(&self, team_id: TeamId) -> Vec<ObjectSlot> {
        self.player_object_slots(self.player_index_for_team(team_id))
    }
    fn enemy_player_objects(&self, team_id: TeamId) -> Vec<ObjectSlot> {
        let them = self.player_index_for_team(team_id);
        (0..MAX_PLAYER_COUNT as Int)
            .filter(|&n| self.world.player_relation(n, them) == Some(Relationship::Enemies))
            .flat_map(|n| self.player_object_slots(n))
            .collect()
    }
}

impl PlayerTeamApi for SimContext {
    fn player_battle_plans_mut(&mut self, player: Int) -> &mut PlayerBattlePlans {
        // Every caller names a player of the list.
        &mut self
            .world
            .players
            .player_mut(player)
            .expect("player")
            .battle_plans
    }
    fn record_battle_plan_selected(&mut self, owner: ObjectSlot) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if let Some(academy) = self.academy(team) {
            academy.record_battle_plan_selected();
        }
    }
    fn select_object(
        &mut self,
        owner: ObjectSlot,
        create_new: Bool,
        player_mask: UnsignedShort,
    ) {
        let Some((id, team)) = self.world.objects.get(owner).map(|o| (o.id, o.team_id)) else {
            return;
        };
        let local = Bool::from(self.player_index(team) == self.world.local_player_index);
        self.world
            .selected_objects
            .push((id, create_new, player_mask, local));
        crate::gamelogic::command_target::select_object(self, id, create_new, player_mask);
    }
    fn record_building_capture(&mut self, team_id: TeamId) {
        if let Some(academy) = self.academy(team_id) {
            academy.record_building_capture();
        }
    }
    fn deposit_player_money(
        &mut self,
        team_id: TeamId,
        amount: UnsignedInt,
        track_income: Bool,
    ) {
        if let Some(player) = self.controlling_player(team_id) {
            self.deposit_to_player(player, amount, track_income);
        }
    }
    fn register_supply_center(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.each_resource_manager(|p| p.supply_centers.push(id));
        }
    }
    fn register_supply_warehouse(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.each_resource_manager(|p| p.supply_warehouses.push(id));
        }
    }
    fn spawn_ocl(
        &mut self,
        ocl_name: &str,
        creator: ObjectSlot,
        pos: &Coord3D,
        target_pos: &Coord3D,
    ) {
        let _ = crate::object::ocl_runtime::create_ocl(
            self,
            ocl_name,
            crate::object::ocl_runtime::OclCreateArgs::position_angle(
                creator,
                *pos,
                Some(*target_pos),
                crate::object::ocl_runtime::INVALID_ANGLE,
            ),
        );
    }
    fn create_ocl(
        &mut self,
        ocl_name: &str,
        args: crate::object::ocl_runtime::OclCreateArgs,
    ) -> Option<ObjectSlot> {
        crate::object::ocl_runtime::create_ocl(self, ocl_name, args)
    }
    fn trigger_fx_list(&mut self, fx_name: &str, pos: &Coord3D) {
        self.world
            .triggered_fx_lists
            .push((fx_name.to_owned(), *pos));
    }
    fn transfer_object_name(&mut self, from: ObjectSlot, to: ObjectSlot) {
        let ids = (self.world.objects.id_of(from), self.world.objects.id_of(to));
        if let (Some(from), Some(to)) = ids {
            self.world.transferred_object_names.push((from, to));
        }
    }
    fn add_player_money(&mut self, team_id: TeamId, amount: Int) -> Int {
        // The same `Money::deposit`; a negative amount converts as in C++.
        self.deposit_player_money(team_id, amount as UnsignedInt, TRUE);
        amount
    }
    fn withdraw_player_money(
        &mut self,
        team_id: TeamId,
        amount: UnsignedInt,
    ) -> UnsignedInt {
        let Some(player_idx) = self.controlling_player(team_id) else {
            return 0;
        };
        self.withdraw_from_player(player_idx, amount)
    }
    fn add_cost_modifier(
        &mut self,
        team_id: TeamId,
        kindof: &KindOfMaskType,
        percent: Real,
    ) {
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.add_production_cost_change(kindof.clone(), percent);
        }
    }
    fn remove_cost_modifier(
        &mut self,
        team_id: TeamId,
        kindof: &KindOfMaskType,
        percent: Real,
    ) {
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.remove_production_cost_change(kindof, percent);
        }
    }
    fn add_radar(&mut self, team_id: TeamId, disable_proof: Bool) {
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.add_radar(disable_proof != FALSE);
        }
    }
    fn remove_radar(&mut self, team_id: TeamId, disable_proof: Bool) {
        if let Some(p) = self.player_of_team_mut(team_id) {
            p.remove_radar(disable_proof != FALSE);
        }
    }
    fn extend_radar_update(&mut self, owner: ObjectSlot) {
        for ms in self.behavior_slots(owner) {
            let mut handled = false;
            let _ = self.dispatch_hook(Some("extendRadar"), ms, |m, sim, ctx| {
                if let Some(f) = m.as_radar_mut() {
                    f.extend_radar(sim, ctx);
                    handled = true;
                }
            });
            if handled {
                break;
            }
        }
    }
    fn extend_power_plant(&mut self, owner: ObjectSlot) {
        self.extend_rods(owner, TRUE);
    }
    fn retract_power_plant(&mut self, owner: ObjectSlot) {
        self.extend_rods(owner, FALSE);
    }
    fn add_money_earned(&mut self, team_id: TeamId, amount: Int) {
        if let Some(score_keeper) = self.score_keeper(team_id) {
            score_keeper.add_money_earned(amount);
        }
    }
    fn add_power_bonus(&mut self, team_id: TeamId, owner: ObjectSlot) {
        let info = self.energy_object_info(owner);
        if let Some(p) = self.controlling_player(team_id) {
            self.change_energy(p, |e, now, told| e.add_power_bonus(info, now, told));
        }
    }
    fn remove_power_bonus(&mut self, team_id: TeamId, owner: ObjectSlot) {
        let info = self.energy_object_info(owner);
        if let Some(p) = self.controlling_player(team_id) {
            self.change_energy(p, |e, now, told| e.remove_power_bonus(info, now, told));
        }
    }
    fn adjust_player_power(&mut self, team_id: TeamId, delta: Int, adding: Bool) {
        if let Some(p) = self.controlling_player(team_id) {
            self.change_energy(p, |e, now, told| e.adjust_power(delta, adding, now, told));
        }
    }
    fn deselect_object(
        &mut self,
        owner: ObjectSlot,
        player_mask: UnsignedShort,
        affect_drag_selection: Bool,
    ) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world
                .deselected_objects
                .push((id, player_mask, affect_drag_selection));
            crate::gamelogic::command_target::deselect_object(self, id, player_mask);
        }
    }
    /// `Object::setTeam`: a dead player's team is redirected to the neutral default team.
    fn set_object_team(&mut self, owner: ObjectSlot, new_team: TeamId) {
        let team = if self.player_is_active(new_team) == FALSE {
            self.player_default_team(self.neutral_team_id())
        } else {
            new_team
        };
        self.capture_object(owner, team);
    }
    /// `obj->getTeam()->setActive()` (`AIMoveAndEvacuateState::update`,
    /// `ChinookEvacuateState::onEnter`): the team is the factory's, so the call is queued
    /// for `flush_pending_team_member_moves`.
    fn activate_object_team(&mut self, owner: ObjectSlot) {
        let Some(team) = self.world.objects.get(owner).map(|o| o.team_id) else {
            return;
        };
        if team != TeamId::INVALID {
            self.world.pending_team_activations.push(team);
        }
    }
    fn player_on_structure_construction_complete(
        &mut self,
        structure: ObjectSlot,
        is_rebuild: Bool,
    ) {
        self.world.object_count_changed_frame = self.world.frame;
        self.remove_object_from_pathfind_map(structure);
        self.add_object_to_pathfind_map(structure);
        if is_rebuild == FALSE {
            self.record_structure_built(structure);
        }
        self.friend_adjust_power_for_player(structure, TRUE);
        if let Some((team, id)) = self.world.objects.get(structure).map(|o| (o.team_id, o.id)) {
            if let Some(player) = self.controlling_player(team) {
                if let Some(ai) = self.world.ai_players.get_mut(&player) {
                    ai.team_delay = 0;
                    ai.build_delay = 0;
                    self.world.pending_structures_produced.push((player, id));
                }
            }
        }
        self.structure_superweapon_detected(structure);
    }
    fn add_floating_money_text(
        &mut self,
        owner: ObjectSlot,
        pos: &Coord3D,
        amount: Int,
    ) {
        if let Some(id) = self.world.objects.id_of(owner) {
            self.world.floating_money_texts.push((id, *pos, amount));
        }
    }
}
