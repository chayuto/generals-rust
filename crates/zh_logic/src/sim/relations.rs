//! `Object::getRelationship`, `Team::getRelationship` and
//! `Player::getRelationship(const Team*)` (PKT-431 sets what they read). Golden
//! test: `golden_script_relations.rs`.

use crate::player::team::{RelationMap, TeamFactory};
use crate::sim::SimWorld;
use zh_common::types::{Int, Relationship, TeamId, UnsignedInt};

/// `Team::m_teamRelations` and `m_playerRelations`: the sim's copy of what the
/// `TeamFactory` holds and saves. Only teams with an entry are listed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeamOverrides {
    pub teams: RelationMap,
    pub players: RelationMap,
}

/// What one of the script override actions asks for. Team ids as the script
/// engine names them; a value of `None` removes the override.
#[derive(Debug, Clone, Copy)]
pub enum OverrideChange {
    TeamToTeam(UnsignedInt, UnsignedInt, Option<Int>),
    TeamToPlayer(UnsignedInt, Int, Option<Int>),
    TeamRemoveAll(UnsignedInt),
    PlayerToTeam(Int, UnsignedInt, Option<Int>),
}

fn relationship(value: Int) -> Relationship {
    match value {
        0 => Relationship::Enemies,
        2 => Relationship::Allies,
        _ => Relationship::Neutral,
    }
}

impl SimWorld {
    /// `Team::setOverride*Relationship`, `removeOverride*Relationship`,
    /// `Player::setTeamRelationship` and `removeTeamRelationship`.
    pub fn change_override(&mut self, teams: &mut TeamFactory, change: OverrideChange) {
        let id = |team: UnsignedInt| TeamId(team as Int);
        let changed = match change {
            OverrideChange::TeamToTeam(team, other, value) => {
                if let Some(t) = teams.team_mut(id(team)) {
                    match value {
                        Some(v) => t.set_override_team_relationship(id(other), relationship(v)),
                        None => {
                            t.remove_override_team_relationship(id(other));
                        }
                    }
                }
                id(team)
            }
            OverrideChange::TeamToPlayer(team, other, value) => {
                if let Some(t) = teams.team_mut(id(team)) {
                    match value {
                        Some(v) => t.set_override_player_relationship(other, relationship(v)),
                        None => {
                            t.remove_override_player_relationship(other);
                        }
                    }
                }
                id(team)
            }
            OverrideChange::TeamRemoveAll(team) => {
                if let Some(t) = teams.team_mut(id(team)) {
                    t.remove_override_team_relationship(TeamId::INVALID);
                    t.remove_override_player_relationship(-1);
                }
                id(team)
            }
            OverrideChange::PlayerToTeam(player, team, value) => {
                if let Some(p) = self.players.player_mut(player) {
                    match value {
                        Some(v) => p.set_team_relationship(id(team), relationship(v)),
                        None => {
                            p.remove_team_relationship(Some(id(team)));
                        }
                    }
                }
                return;
            }
        };
        self.sync_team_overrides(teams, changed);
    }

    fn owner_of(&self, team: TeamId) -> Int {
        self.team_players.get(&team).copied().unwrap_or(team.0)
    }

    /// `Player::getRelationship(const Team*)` for the player `from`; `owner` is the
    /// player of `that`. A player without an entry for itself counts as its own
    /// ally, for worlds set up without the sides' relations.
    pub(crate) fn relation_of_player(
        &self,
        from: Int,
        that: Option<TeamId>,
        owner: Int,
    ) -> Relationship {
        self.players
            .player(from)
            .and_then(|p| {
                that.and_then(|t| p.team_relations.get(t.0 as u32))
                    .or_else(|| p.player_relations.get(owner as u32))
            })
            .unwrap_or(if from == owner {
                Relationship::Allies
            } else {
                Relationship::Neutral
            })
    }

    /// `Team::getRelationship`.
    pub fn relation_of_team(&self, this: TeamId, that: TeamId) -> Relationship {
        let owner = self.owner_of(that);
        if let Some(o) = self.team_overrides.get(&this) {
            if let Some(r) = o
                .teams
                .get(that.0 as u32)
                .or_else(|| o.players.get(owner as u32))
            {
                return r;
            }
        }
        self.relation_of_player(self.owner_of(this), Some(that), owner)
    }

    /// Copies the overrides of `team` out of the factory.
    pub fn sync_team_overrides(&mut self, teams: &TeamFactory, team: TeamId) {
        match teams.team(team) {
            Some(t) if !(t.team_relations.is_empty() && t.player_relations.is_empty()) => {
                self.team_overrides.insert(
                    team,
                    TeamOverrides {
                        teams: t.team_relations.clone(),
                        players: t.player_relations.clone(),
                    },
                );
            }
            _ => {
                self.team_overrides.remove(&team);
            }
        }
    }

    /// `teamAboutToBeDeleted`, for the sim's copy.
    pub fn forget_team_overrides(&mut self, team: TeamId) {
        self.team_overrides.remove(&team);
        self.team_overrides.retain(|_, o| {
            o.teams.remove(team.0 as u32);
            !(o.teams.is_empty() && o.players.is_empty())
        });
    }
}
