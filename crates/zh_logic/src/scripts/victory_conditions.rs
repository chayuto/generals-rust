//! `VictoryConditions` (PKT-435, packets/phase6/PKT-435_VictoryConditions.md,
//! golden test `golden_victory_conditions`): who of a multiplayer game has won or
//! lost. It also holds `Player::killPlayer` with the `Team` functions it uses and
//! the `Player::hasAny*` queries the conditions read.
//!
//! The vectors have no containers and no beacons: `evacuate_team` and the beacon
//! exception of `kill_team` are checked against the source only.
//!
//! The reference class is no `Snapshot`: nothing of it is saved or in a CRC.
//!
//! Not carried out, all of it the client's: the defeat message and its sound, the
//! diplomacy popup, the local player's radar being forced on and its chat type,
//! `GameSlot::setLastFrameInGame`, and the control bar of `killPlayer`.

use zh_common::types::{
    Bool, Int, ObjectId, Relationship, TeamId, UnsignedInt, FALSE, TRUE,
};

use crate::arena::ObjectSlot;
use crate::economy::MAX_PLAYER_COUNT;
use crate::modules::contain::open_contain::kill_object;
use crate::player::seams::PlayerIndex;
use crate::player::team::{flush_pending_team_member_moves, TeamFactory};
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::kind_of::KindOfType;
use crate::rules::player_template::PlayerTemplateStore;
use crate::sim::SimContext;
use crate::sim::prelude::*;

pub const VICTORY_NOBUILDINGS: Int = 1;
pub const VICTORY_NOUNITS: Int = 2;

const PLAYERS: usize = MAX_PLAYER_COUNT;

/// `Team::hasAnyObjects`, `hasAnyUnits` and `hasAnyBuildings(kindOf)`.
#[derive(Clone, Copy)]
enum Presence {
    Objects,
    Units,
    VictoryBuildings,
}

fn is_kind(sim: &SimContext, slot: ObjectSlot, kind: KindOfType) -> bool {
    sim.world.objects.get(slot).is_some_and(|o| {
        o.thing
            .template_override()
            .get_final(&sim.rules.thing_factory)
            .is_some_and(|t| t.is_kind_of(kind) != FALSE)
    })
}

fn members(sim: &SimContext, team: TeamId) -> &[ObjectSlot] {
    sim.world
        .team_members
        .get(&team)
        .map_or(&[], Vec::as_slice)
}

/// The team instances of the player, prototype by prototype.
fn player_teams(sim: &SimContext, teams: &TeamFactory, player: PlayerIndex) -> Vec<TeamId> {
    sim.world.players.player(player).map_or_else(Vec::new, |p| {
        p.team_prototypes
            .iter()
            .flat_map(|&proto| teams.instance_ids(proto))
            .collect()
    })
}

/// Not effectively dead and not destroyed.
fn is_present(sim: &SimContext, slot: ObjectSlot) -> bool {
    sim.world
        .objects
        .get(slot)
        .is_some_and(|o| o.is_effectively_dead() == FALSE && !o.is_destroyed())
}

fn player_has(sim: &SimContext, teams: &TeamFactory, player: PlayerIndex, what: Presence) -> bool {
    let left_out: &[KindOfType] = match what {
        Presence::Objects => &[KindOfType::Projectile, KindOfType::Inert, KindOfType::Mine],
        Presence::Units => &[
            KindOfType::Structure,
            KindOfType::Projectile,
            KindOfType::Mine,
        ],
        Presence::VictoryBuildings => &[],
    };
    player_teams(sim, teams, player).into_iter().any(|team| {
        members(sim, team).iter().any(|&slot| {
            is_present(sim, slot)
                && match what {
                    Presence::VictoryBuildings => {
                        is_kind(sim, slot, KindOfType::Structure)
                            && is_kind(sim, slot, KindOfType::MpCountForVictory)
                    }
                    _ => !left_out.iter().any(|&k| is_kind(sim, slot, k)),
                }
        })
    })
}

/// `Team::evacuateTeam`: the containers on the team dump what they hold.
fn evacuate_team(sim: &mut SimContext, team: TeamId) {
    let holding: Vec<ObjectSlot> = members(sim, team)
        .iter()
        .copied()
        .filter(|&slot| is_present(sim, slot) && ContainView::contain_count(sim, slot) > 0)
        .collect();
    for slot in holding {
        ContainApi::contain_remove_all(sim, slot, FALSE);
    }
}

/// `Team::deleteTeam`: the members are destroyed, and the update removes the team it
/// finds empty. A default team empties its containers first.
pub(crate) fn delete_team(
    sim: &mut SimContext,
    team: TeamId,
    player: PlayerIndex,
    ignore_dead: Bool,
) {
    if sim.world.players.player(player).and_then(|p| p.default_team) == Some(team) {
        evacuate_team(sim, team);
    }
    let doomed: Vec<ObjectSlot> = members(sim, team)
        .iter()
        .copied()
        .filter(|&slot| {
            sim.world
                .objects
                .get(slot)
                .is_some_and(|o| ignore_dead == FALSE || o.is_effectively_dead() == FALSE)
        })
        .collect();
    for slot in doomed {
        LifecycleApi::destroy_object(sim, slot);
    }
}

/// `Team::killTeam`.
pub(crate) fn kill_team(
    sim: &mut SimContext,
    team: TeamId,
    player: PlayerIndex,
    templates: &PlayerTemplateStore,
) {
    evacuate_team(sim, team);

    let beacon: Option<String> = sim
        .world
        .players
        .player(player)
        .and_then(|p| p.template_name_key)
        .and_then(|key| templates.find_player_template(key, &sim.rules.name_keys))
        .map(|t| t.beacon_template().to_owned());
    let doomed: Vec<ObjectId> = {
        let factory = &sim.rules.thing_factory;
        let beacon = beacon
            .as_deref()
            .and_then(|name| factory.find_template_final(name));
        members(sim, team)
            .iter()
            .filter_map(|&slot| sim.world.objects.get(slot))
            .filter(|o| {
                if o.is_destroyed() || o.team_id != team {
                    return false;
                }
                // Beacons are effectively dead and go all the same.
                o.is_effectively_dead() == FALSE
                    || o.thing
                        .template_override()
                        .get_final(factory)
                        .zip(beacon)
                        .is_some_and(|(own, b)| own.is_equivalent_to(b) != FALSE)
            })
            .map(|o| o.id)
            .collect()
    };
    let neutral = sim.world.players.player(0).and_then(|p| p.default_team);
    for id in doomed {
        let Some(slot) = sim.world.objects.slot_by_id(id) else {
            continue;
        };
        match neutral {
            Some(neutral) if is_kind(sim, slot, KindOfType::TechBuilding) => {
                PlayerTeamApi::set_object_team(sim, slot, neutral);
            }
            _ => kill_object(sim, slot, DamageType::Unresistable, DeathType::Normal),
        }
    }
}

/// `Player::killPlayer` of a multiplayer game. A solo mission keeps its computer
/// players alive and their money; the sim has no game mode, so that branch is not
/// carried out.
pub fn kill_player(
    sim: &mut SimContext,
    teams: &TeamFactory,
    templates: &PlayerTemplateStore,
    player: PlayerIndex,
) {
    for team in player_teams(sim, teams, player) {
        evacuate_team(sim, team);
    }
    // So that nothing spawns useful units for the player again.
    if let Some(p) = sim.world.players.player_mut(player) {
        p.is_dead = true;
    }
    for team in player_teams(sim, teams, player) {
        kill_team(sim, team, player, templates);
    }
    if let Some(money) = sim
        .world
        .players
        .player(player)
        .map(|p| p.money.count_money())
    {
        sim.withdraw_from_player(player, money);
    }
}

/// `ScriptActions::doSetObjectTeam` through `Object::setTeam`: a dead player's team is
/// redirected to the neutral default team.
fn set_object_team(sim: &mut SimContext, teams: &mut TeamFactory, id: ObjectId, team: TeamId) {
    let Some(slot) = sim.find_object(id) else {
        return;
    };
    let mut team = team;
    if PlayerTeamView::player_is_active(sim, team) == FALSE {
        let neutral = PlayerTeamView::neutral_team_id(sim);
        team = PlayerTeamView::player_default_team(sim, neutral);
    }
    sim.set_object_team_same_player(slot, team);
    sim.update_upgrade_modules(slot);
    flush_pending_team_member_moves(sim, teams);
}

/// `Player::transferAssetsFromThat`: everything of `from` but its beacons goes to the
/// default team of `to`, with the money.
pub fn transfer_player_assets(
    sim: &mut SimContext,
    teams: &mut TeamFactory,
    templates: &PlayerTemplateStore,
    to: PlayerIndex,
    from: PlayerIndex,
) {
    let Some(default_team) = sim.world.players.player(to).and_then(|p| p.default_team) else {
        return;
    };
    let beacon = beacon_template_name(sim, templates, from);
    let mut moving = Vec::new();
    {
        let factory = &sim.rules.thing_factory;
        let beacon = beacon
            .as_deref()
            .and_then(|name| factory.find_template_final(name));
        // Beacons stay, the rest is moved after the walk over the teams.
        for team in player_teams(sim, teams, from) {
            for &slot in members(sim, team) {
                let Some(o) = sim.world.objects.get(slot) else {
                    continue;
                };
                let is_beacon = o
                    .thing
                    .template_override()
                    .get_final(factory)
                    .zip(beacon)
                    .is_some_and(|(own, b)| own.is_equivalent_to(b) != FALSE);
                if !is_beacon {
                    moving.push(o.id);
                }
            }
        }
    }
    for id in moving {
        set_object_team(sim, teams, id, default_team);
    }
    let money = sim.money_of(from);
    sim.withdraw_from_player(from, money);
    sim.deposit_to_player(to, money, FALSE);
}

/// `Player::getPlayerTemplate()->getBeaconTemplate()`.
pub fn beacon_template_name(
    sim: &SimContext,
    templates: &PlayerTemplateStore,
    player: PlayerIndex,
) -> Option<String> {
    sim.world
        .players
        .player(player)
        .and_then(|p| p.template_name_key)
        .and_then(|key| templates.find_player_template(key, &sim.rules.name_keys))
        .map(|t| t.beacon_template().to_owned())
}

/// `VictoryConditions`.
#[derive(Debug, Clone)]
pub struct VictoryConditions {
    /// `m_victoryConditions`.
    pub conditions: Int,
    /// `TheRecorder->isMultiplayer()`.
    multiplayer: bool,
    players: [Option<PlayerIndex>; PLAYERS],
    local_slot: Option<usize>,
    end_frame: UnsignedInt,
    is_defeated: [bool; PLAYERS],
    is_victorious: [bool; PLAYERS],
    local_player_defeated: bool,
    single_alliance_remaining: bool,
    observer: bool,
}

impl Default for VictoryConditions {
    /// `reset`.
    fn default() -> Self {
        Self {
            conditions: VICTORY_NOBUILDINGS | VICTORY_NOUNITS,
            multiplayer: false,
            players: [None; PLAYERS],
            local_slot: None,
            end_frame: 0,
            is_defeated: [false; PLAYERS],
            is_victorious: [false; PLAYERS],
            local_player_defeated: false,
            single_alliance_remaining: false,
            observer: false,
        }
    }
}

impl VictoryConditions {
    /// What the reference's `VictoryConditions` leaves out of a saved game and a loaded
    /// game would work out again: which players are defeated and which have won. Without
    /// it a defeated player is found defeated again after a load, which reveals the map
    /// to it a second time. Kept in `CHUNK_ZhExtra`.
    pub fn xfer_state(&mut self, xfer: &mut dyn zh_common::xfer::Xfer) -> Result<(), zh_common::xfer::XferError> {
        xfer.xfer_unsigned_int(&mut self.end_frame)?;
        for flag in self
            .is_defeated
            .iter_mut()
            .chain(self.is_victorious.iter_mut())
            .chain([&mut self.local_player_defeated, &mut self.single_alliance_remaining])
        {
            let mut value = zh_common::types::Bool::from(*flag);
            xfer.xfer_bool(&mut value)?;
            *flag = value != 0;
        }
        Ok(())
    }
}

/// `areAllies`: allied both ways, and not the same player.
pub(crate) fn are_allies(sim: &SimContext, a: PlayerIndex, b: PlayerIndex) -> bool {
    let players = &sim.world.players;
    let allied = |from: PlayerIndex, to: PlayerIndex| {
        players.player(from).is_some_and(|p| {
            let team = players.player(to).and_then(|t| t.default_team);
            p.relationship(team, Some(to)) == Relationship::Allies
        })
    };
    a != b && allied(a, b) && allied(b, a)
}

impl VictoryConditions {
    /// `cachePlayerPtrs`: the sides that play, in player order.
    pub fn cache_player_ptrs(&mut self, sim: &mut SimContext, multiplayer: bool) {
        self.multiplayer = multiplayer;
        if !multiplayer {
            return;
        }
        let civilian = sim.rules.name_keys.name_to_key("FactionCivilian");
        let list = &sim.world.players;
        let local = list.local_player();
        let mut count = 0;
        for index in 0..list.player_count().min(PLAYERS as Int) {
            // Player 0 is the neutral player.
            let playing = index != 0
                && list.player(index).is_some_and(|p| {
                    p.template_name_key.is_some_and(|k| k != civilian) && !p.observer
                });
            if playing {
                self.players[count] = Some(index);
                if index == local {
                    self.local_slot = Some(count);
                }
                count += 1;
            }
        }
        for slot in &mut self.players[count..] {
            *slot = None;
        }
        if self.local_slot.is_none() {
            // Without a local player there is no defeat to look for.
            self.local_player_defeated = true;
            self.observer = true;
        }
    }

    /// `hasSinglePlayerBeenDefeated`.
    pub fn has_single_player_been_defeated(
        &self,
        sim: &SimContext,
        teams: &TeamFactory,
        player: PlayerIndex,
    ) -> bool {
        if sim.world.players.player(player).is_none() {
            return false;
        }
        let units = self.conditions & VICTORY_NOUNITS != 0;
        let buildings = self.conditions & VICTORY_NOBUILDINGS != 0;
        let what = match (units, buildings) {
            (true, true) => Presence::Objects,
            (true, false) => Presence::Units,
            (false, true) => Presence::VictoryBuildings,
            (false, false) => return false,
        };
        !player_has(sim, teams, player, what)
    }

    /// The cached players that are not defeated, in order.
    fn undefeated<'s>(
        &'s self,
        sim: &'s SimContext,
        teams: &'s TeamFactory,
    ) -> impl Iterator<Item = PlayerIndex> + 's {
        self.players
            .iter()
            .flatten()
            .copied()
            .filter(move |&p| !self.has_single_player_been_defeated(sim, teams, p))
    }

    /// `update`.
    pub fn update(
        &mut self,
        sim: &mut SimContext,
        teams: &TeamFactory,
        templates: &PlayerTemplateStore,
    ) {
        if !self.multiplayer || (self.local_slot.is_none() && !self.observer) {
            return;
        }

        // A single winning alliance.
        if !self.single_alliance_remaining {
            let mut alive = self.undefeated(sim, teams);
            let first = alive.next();
            let several = first.is_some_and(|a| alive.any(|p| !are_allies(sim, a, p)));
            drop(alive);
            if !several {
                self.single_alliance_remaining = true;
                self.end_frame = sim.world.frame;
                if let Some(winner) = first {
                    // The winner and its allies, defeated ones too.
                    for (i, player) in self.players.iter().enumerate() {
                        if player.is_some_and(|p| p == winner || are_allies(sim, p, winner)) {
                            self.is_victorious[i] = true;
                        }
                    }
                }
            }
        }

        // Eliminations.
        for i in 0..PLAYERS {
            let Some(player) = self.players[i] else {
                continue;
            };
            if self.is_defeated[i] || !self.has_single_player_been_defeated(sim, teams, player) {
                continue;
            }
            self.is_defeated[i] = true;
            if sim.world.frame > 1 {
                if (0..PLAYERS as Int).contains(&player) {
                    sim.world
                        .partition
                        .reveal_map_for_player_permanently(player as usize);
                }
            }
            kill_player(sim, teams, templates, player);
        }

        // The local player's elimination.
        if !self.local_player_defeated && !self.observer {
            let local = self.local_slot.and_then(|i| self.players[i]);
            if local.is_some_and(|p| self.has_single_player_been_defeated(sim, teams, p)) {
                self.local_player_defeated = true;
            }
        }
    }

    fn slot_of(&self, player: PlayerIndex) -> Option<usize> {
        self.players.iter().position(|&p| p == Some(player))
    }

    /// `hasAchievedVictory`.
    pub fn has_achieved_victory(&self, player: PlayerIndex) -> Bool {
        let won = self.single_alliance_remaining
            && self.slot_of(player).is_some_and(|i| self.is_victorious[i]);
        if won {
            TRUE
        } else {
            FALSE
        }
    }

    /// `hasBeenDefeated`.
    pub fn has_been_defeated(&self, player: PlayerIndex) -> Bool {
        let lost = self.single_alliance_remaining
            && self.slot_of(player).is_some_and(|i| self.is_defeated[i]);
        if lost {
            TRUE
        } else {
            FALSE
        }
    }

    /// `isLocalAlliedVictory`. The reference reads out of bounds when nothing was
    /// cached; it answers no all the same.
    pub fn is_local_allied_victory(&self) -> bool {
        if self.observer {
            return false;
        }
        let local = self.local_slot.and_then(|i| self.players[i]);
        local.is_some_and(|p| self.has_achieved_victory(p) != FALSE)
    }

    /// `isLocalAlliedDefeat`.
    pub fn is_local_allied_defeat(&self) -> bool {
        if self.observer {
            return self.single_alliance_remaining;
        }
        let local = self.local_slot.and_then(|i| self.players[i]);
        local.is_some_and(|p| self.has_been_defeated(p) != FALSE)
    }

    /// `isLocalDefeat`.
    pub fn is_local_defeat(&self) -> bool {
        !self.observer && self.local_player_defeated
    }

    /// `amIObserver`.
    pub fn am_i_observer(&self) -> bool {
        self.observer
    }

    /// `getEndFrame`.
    pub fn end_frame(&self) -> UnsignedInt {
        self.end_frame
    }
}
