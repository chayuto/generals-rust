//! Which objects are on the radar, in the order `Radar` keeps them (`PKT-406`;
//! golden test `crates/zh_logic/tests/world/golden_save_game.rs`). The lists are saved in
//! `CHUNK_Radar` and are not part of the game CRC.
//!
//! `Object` adds itself when it is built and again when its team changes; the local
//! player becoming another re-adds the containers. The reference removes an entry
//! as its object dies or is deleted; here such entries are dropped before the lists
//! are next read, which leaves the same lists.
//!
//! A car bomb conversion and a disguise change link the object again
//! ([`SimApi::radar_readd_object`], `tests/updates/academy_records_sim.rs`).
//!
//! The events the simulation raises ([`RadarEventCall`], `SimApi::radar_event`) go
//! into the same `Radar`, whose event list the save holds in `CHUNK_Radar`;
//! `tests/updates/radar_events_sim.rs` holds them. The radar's messages, sounds and EVA
//! lines (`tryUnderAttackEvent`) are the client's.
//!
//! Not ported: the re-adds of a map boundary change and a script's own indicator
//! color.
//!
//! Declares and implements `RadarApi`, this topic's part of `SimApi`.

use zh_common::math::Coord3D;
use zh_common::types::{Bool, NameKeyType, ObjectId, Relationship, TeamId, FALSE, TRUE};

use crate::arena::ObjectSlot;
use crate::combat::damage::DamageInfo;
use crate::rules::combat_types::DamageType;
use crate::player::radar::{Radar, RadarEventType, RadarObject, RadarPriorityType};
use crate::rules::kind_of::KindOfType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::rules::special_power_types::SpecialPowerType;
use crate::sim::{SimApi, SimContext, SimView};
use crate::sim::prelude::*;

/// What a caller asks of `TheRadar` to raise an event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RadarEventCall {
    /// `createEvent(pos, kind)`, which lives four seconds.
    Create { pos: Coord3D, kind: RadarEventType },
    /// `createPlayerEvent(player, pos, kind)`: the colors of the team's controlling player.
    CreatePlayer {
        team: TeamId,
        pos: Coord3D,
        kind: RadarEventType,
    },
    /// `tryEvent(kind, pos)`: not when a recent one is close.
    Try { pos: Coord3D, kind: RadarEventType },
    /// `tryUnderAttackEvent(object)`.
    UnderAttack(ObjectSlot),
    /// `tryInfiltrationEvent(object)`: only for an object of the local player.
    Infiltration(ObjectSlot),
    /// `TheEva->setShouldPlay(message)` for an object the local player views
    /// (`isLocallyViewed`): the announcer's line next to a radar event.
    Eva {
        object: ObjectSlot,
        message: &'static str,
    },
    /// `TheEva->setShouldPlay` of one of three lines by how the local player stands to
    /// `team`'s controlling player (the superweapon lines): `own` for the local player,
    /// `ally` when the player is not an enemy (neutral counts as an ally), else `enemy`.
    EvaByRelation {
        team: TeamId,
        own: &'static str,
        ally: &'static str,
        enemy: &'static str,
    },
    /// What `StealthDetectorUpdate` tells the player once its radar event was made: the
    /// sound, the message and the unit's detection EVA line (`discovered` for the
    /// detector's player, otherwise the revealed unit's player).
    StealthFeedback {
        discovered: Bool,
        eva: Option<&'static str>,
    },
}

/// What `Radar::tryUnderAttackEvent` tells the player for the object that was attacked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnderAttackKind {
    /// An infantry or vehicle: `RADAR:HarvesterUnderAttack` or `RADAR:UnitUnderAttack`.
    Unit { harvester: bool },
    /// A structure that counts for victory: `RADAR:StructureUnderAttack`, and `EVA_BaseUnderAttack`
    /// when it is the local player's (`eva_base`) or `EVA_AllyUnderAttack` when it is an ally's
    /// (`eva_ally`).
    Structure { eva_base: bool, eva_ally: bool },
    /// Anything else: `RADAR:UnderAttack`.
    Other,
}

/// What the radar's callers tell the player beside the event: the in game message, the sound and
/// the announcer's line. A log for the client, in no CRC and no save (`SimWorld::radar_feedback`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RadarFeedback {
    /// `tryUnderAttackEvent` made an event: its message and sound, `EVA` for a base.
    UnderAttack { pos: Coord3D, kind: UnderAttackKind },
    /// `tryInfiltrationEvent` made an event: `RADAR:Infiltration` and the infiltration sound.
    Infiltration { pos: Coord3D },
    /// `TheEva->setShouldPlay(message)` of a caller of the radar (`BUILDINGLOST`, `UNITLOST`,
    /// `BUILDINGSABOTAGED`, `VEHICLESTOLEN`), the `Eva.ini` event name.
    Eva { message: &'static str },
    /// `ProductionUpdate` completed an upgrade of the local player's object: the message
    /// `UPGRADE:UpgradeComplete` with the upgrade's display name, the upgrade's research
    /// complete sound or else `EVA_UpgradeComplete`, and its unit specific sound at the object.
    UpgradeComplete { upgrade: NameKeyType, object: ObjectId },
    /// A stealth detector revealed an enemy unit to the local player and the radar event
    /// was made (`StealthDetectorUpdate.cpp:225`): the stealth discovered sound, the
    /// `MESSAGE:StealthDiscovered` line and the unit's `EnemyDetectionEvaEvent`.
    StealthDiscovered { eva: Option<&'static str> },
    /// The local player's stealth unit was revealed by an enemy detector
    /// (`StealthDetectorUpdate.cpp:271`): the stealth neutralized sound, the
    /// `MESSAGE:StealthNeutralized` line and the unit's `OwnDetectionEvaEvent`.
    StealthNeutralized { eva: Option<&'static str> },
}

/// `Object::isLocallyControlled` and `isLocallyViewed`, which are one test here: the
/// object's controlling player is the local player.
pub fn is_locally_controlled(sim: &dyn SimView, object: ObjectSlot) -> bool {
    sim.object(object)
        .is_some_and(|o| sim.player_index(o.team_id) == sim.local_player_index())
}

/// `TheRadar->createEvent(object->getPosition(), kind)`.
pub fn create_event_at(sim: &mut dyn SimApi, object: ObjectSlot, kind: RadarEventType) {
    if let Some(pos) = sim.object(object).map(|o| *o.thing.get_position()) {
        sim.radar_event(RadarEventCall::Create { pos, kind });
    }
}

impl SimContext {
    /// `Radar::update`, which `GameEngine::update` runs before the frame's logic: the
    /// events past their die frame go inactive.
    pub fn radar_update(&mut self) {
        self.world.radar.set_frame(self.world.frame);
        self.world.radar.update();
    }

    /// The radar calls that raise an event. `true` when one was made.
    pub fn radar_raise(&mut self, call: RadarEventCall) -> Bool {
        self.world.radar.set_frame(self.world.frame);
        match call {
            RadarEventCall::Create { pos, kind } => {
                self.world.radar.create_event(&pos, kind, 4.0);
                TRUE
            }
            RadarEventCall::CreatePlayer { team, pos, kind } => {
                let color = self
                    .controlling_player(team)
                    .and_then(|p| usize::try_from(p).ok())
                    .and_then(|p| self.world.players.player(p as _))
                    .map(|p| p.color);
                // `createPlayerEvent` does nothing without a player.
                let Some(color) = color else {
                    return FALSE;
                };
                self.world.radar.create_player_event(color, &pos, kind, 4.0);
                TRUE
            }
            RadarEventCall::Try { pos, kind } => self.world.radar.try_event(kind, &pos),
            RadarEventCall::UnderAttack(object) => {
                let Some(pos) = self
                    .world
                    .objects
                    .get(object)
                    .map(|o| *o.thing.get_position())
                else {
                    return FALSE;
                };
                if self.world.radar.try_event(RadarEventType::UnderAttack, &pos) == FALSE {
                    return FALSE;
                }
                let kind = self.under_attack_kind(object);
                self.world
                    .radar_feedback
                    .push(RadarFeedback::UnderAttack { pos, kind });
                TRUE
            }
            RadarEventCall::Infiltration(object) => {
                let Some((pos, team)) = self
                    .world
                    .objects
                    .get(object)
                    .map(|o| (*o.thing.get_position(), o.team_id))
                else {
                    return FALSE;
                };
                if self.controlling_player(team) != Some(self.world.local_player_index) {
                    return FALSE;
                }
                self.world
                    .radar
                    .create_event(&pos, RadarEventType::Infiltration, 4.0);
                self.world
                    .radar_feedback
                    .push(RadarFeedback::Infiltration { pos });
                TRUE
            }
            RadarEventCall::StealthFeedback { discovered, eva } => {
                self.world.radar_feedback.push(if discovered != FALSE {
                    RadarFeedback::StealthDiscovered { eva }
                } else {
                    RadarFeedback::StealthNeutralized { eva }
                });
                TRUE
            }
            RadarEventCall::EvaByRelation {
                team,
                own,
                ally,
                enemy,
            } => {
                let local = self.world.local_player_index;
                let message = if self.controlling_player(team) == Some(local) {
                    own
                } else if self.player_to_team_relationship(local, team) != Relationship::Enemies {
                    ally
                } else {
                    enemy
                };
                self.world.radar_feedback.push(RadarFeedback::Eva { message });
                TRUE
            }
            RadarEventCall::Eva { object, message } => {
                if !is_locally_controlled(self, object) {
                    return FALSE;
                }
                self.world.radar_feedback.push(RadarFeedback::Eva { message });
                TRUE
            }
        }
    }

    /// What `tryUnderAttackEvent` branches on for the attacked object.
    fn under_attack_kind(&self, object: ObjectSlot) -> UnderAttackKind {
        let is = |k| self.object_is_kind_of(object, k) != FALSE;
        if is(KindOfType::Infantry) || is(KindOfType::Vehicle) {
            UnderAttackKind::Unit {
                harvester: is(KindOfType::Harvester),
            }
        } else if is(KindOfType::Structure) && is(KindOfType::MpCountForVictory) {
            let local = is_locally_controlled(self, object);
            let ally = !local && self.is_ally_of_local(object);
            UnderAttackKind::Structure {
                eva_base: local,
                eva_ally: ally,
            }
        } else {
            UnderAttackKind::Other
        }
    }

    /// `player->getRelationship(obj->getTeam()) == ALLIES` for the local player.
    fn is_ally_of_local(&self, object: ObjectSlot) -> bool {
        let Some(team) = self.world.objects.get(object).map(|o| o.team_id) else {
            return false;
        };
        let local = self.world.local_player_index;
        self.team_relationship_to_player(team, local) == Relationship::Allies
    }

    /// The end of `Object::attemptDamage`: damage the local player's radar object
    /// took, from a source that is not its own player, asks `tryUnderAttackEvent`.
    pub fn radar_object_damaged(&mut self, target: ObjectSlot, dmg: &DamageInfo) {
        if !(dmg.output.actual_damage_dealt > 0.0)
            || dmg.input.damage_type == DamageType::Penalty
            || dmg.input.damage_type == DamageType::Healing
        {
            return;
        }
        let Some(team) = self.world.objects.get(target).map(|o| o.team_id) else {
            return;
        };
        let Some(player) = self.controlling_player(team) else {
            return;
        };
        let on_radar = self.radar_has_object(target);
        if dmg.input.source_player_mask & self.player_mask(team) != 0
            || !on_radar
            || player != self.world.local_player_index
            || self.object_is_kind_of(target, KindOfType::NoAttackWarning) != FALSE
        {
            return;
        }
        self.radar_raise(RadarEventCall::UnderAttack(target));
    }

    /// Whether the object has radar data (`m_radarData`): it is in one of the lists.
    fn radar_has_object(&self, object: ObjectSlot) -> bool {
        let Some(id) = self.world.objects.get(object).map(|o| o.id) else {
            return false;
        };
        self.world
            .radar
            .local_object_list()
            .iter()
            .chain(self.world.radar.object_list())
            .any(|r| r.object_id() == id.0)
    }

    /// The superweapon lines of `Player::onStructureConstructionComplete`
    /// (`Player.cpp:1669-1714`): a structure with a particle cannon, a neutron missile or a scud
    /// storm tells the local player, by whose it is, `EVA_SuperweaponDetected_*`. The lines are
    /// independent tests, so a structure with two powers says both.
    pub fn structure_superweapon_detected(&mut self, structure: ObjectSlot) {
        let Some(team) = self.world.objects.get(structure).map(|o| o.team_id) else {
            return;
        };
        use SpecialPowerType as P;
        let lines: [(&[P], [&'static str; 3]); 3] = [
            (
                &[P::ParticleUplinkCannon, P::SupwParticleUplinkCannon, P::LazrParticleUplinkCannon],
                [
                    "SUPERWEAPONDETECTED_OWN_PARTICLECANNON",
                    "SUPERWEAPONDETECTED_ALLY_PARTICLECANNON",
                    "SUPERWEAPONDETECTED_ENEMY_PARTICLECANNON",
                ],
            ),
            (
                &[P::NeutronMissile, P::NukeNeutronMissile, P::SupwNeutronMissile],
                [
                    "SUPERWEAPONDETECTED_OWN_NUKE",
                    "SUPERWEAPONDETECTED_ALLY_NUKE",
                    "SUPERWEAPONDETECTED_ENEMY_NUKE",
                ],
            ),
            (
                &[P::ScudStorm],
                [
                    "SUPERWEAPONDETECTED_OWN_SCUDSTORM",
                    "SUPERWEAPONDETECTED_ALLY_SCUDSTORM",
                    "SUPERWEAPONDETECTED_ENEMY_SCUDSTORM",
                ],
            ),
        ];
        for (types, [own, ally, enemy]) in lines {
            let has = types
                .iter()
                .any(|&t| self.find_special_power_module_of_type(structure, t).is_some());
            if has {
                self.radar_raise(RadarEventCall::EvaByRelation {
                    team,
                    own,
                    ally,
                    enemy,
                });
            }
        }
    }

    /// `Object::isHero` (`Object.cpp:2127`): a contain with a hero inside, or `KINDOF_HERO`.
    pub fn object_is_hero(&self, object: ObjectSlot) -> bool {
        let contained = self
            .world
            .objects
            .get(object)
            .and_then(|o| o.contain_slot)
            .and_then(|cs| {
                let ctx = self.world.modules.meta(cs).context(cs);
                self.world
                    .modules
                    .payload(cs)?
                    .as_contain()
                    .map(|c| c.get_hero_units_contained(self, ctx))
            })
            .unwrap_or(0);
        contained > 0 || self.object_is_kind_of(object, KindOfType::Hero) != FALSE
    }

    /// The end of `Object::onDie`: the local player's unit or vehicle that something
    /// else killed leaves a "fake" event, which the jump to the last event goes to.
    pub fn radar_object_died(&mut self, object: ObjectSlot, dmg: &DamageInfo) {
        let Some((id, pos)) = self
            .world
            .objects
            .get(object)
            .map(|o| (o.id, *o.thing.get_position()))
        else {
            return;
        };
        if dmg.input.source_id == id || !is_locally_controlled(self, object) {
            return;
        }
        let structure = self.object_is_kind_of(object, KindOfType::Structure) != FALSE
            && self.object_is_kind_of(object, KindOfType::MpCountForVictory) != FALSE;
        if structure {
            self.world.radar_feedback.push(RadarFeedback::Eva {
                message: "BUILDINGLOST",
            });
        } else if self.object_is_kind_of(object, KindOfType::Infantry) != FALSE
            || self.object_is_kind_of(object, KindOfType::Vehicle) != FALSE
        {
            self.world.radar_feedback.push(RadarFeedback::Eva {
                message: "UNITLOST",
            });
            self.radar_raise(RadarEventCall::Try {
                pos,
                kind: RadarEventType::Fake,
            });
        }
    }

    /// `Object::defect`: an object on the radar that goes over between two playable
    /// sides is an infiltration, raised before the team changes.
    pub fn radar_object_defecting(&mut self, object: ObjectSlot, old_team: TeamId, new_team: TeamId) {
        if self.radar_has_object(object)
            && self.player_is_playable_side(new_team) != FALSE
            && self.player_is_playable_side(old_team) != FALSE
        {
            self.radar_raise(RadarEventCall::Infiltration(object));
        }
    }

    /// `Object::setTeam(nullptr)` of the members a destroyed team still held, which its
    /// destructor gives each in turn: the object leaves the team and has none, and no
    /// `onCapture` runs between a team and none.
    pub fn detach_destroyed_team_members(&mut self) {
        for (id, team) in std::mem::take(&mut self.world.detached_team_members) {
            let Some(slot) = self.world.objects.slot_by_id(id) else {
                continue;
            };
            if self.world.objects.get(slot).is_some_and(|o| o.team_id == team) {
                LifecycleApi::capture_object(self, slot, TeamId::INVALID);
            }
        }
    }

    /// `Object::getRadarPriority`.
    pub fn radar_priority(&self, owner: ObjectSlot) -> RadarPriorityType {
        let Some(object) = self.world.objects.get(owner) else {
            return RadarPriorityType::Invalid;
        };
        let mut priority = self
            .object_template_id(owner)
            .and_then(|id| {
                self.rules
                    .thing_factory
                    .find_by_template_id_final(id.0 as u16)
            })
            .map_or(RadarPriorityType::Invalid, |t| {
                t.get_default_radar_priority()
            });
        if priority == RadarPriorityType::Invalid
            && (self.contain_is_garrisonable(owner) != FALSE
                || self.object_is_kind_of(owner, KindOfType::Capturable) != FALSE)
        {
            priority = RadarPriorityType::Structure;
        }
        if object.status.test(ObjectStatusType::IsCarbomb.as_i32()) != FALSE {
            priority = RadarPriorityType::Unit;
        }
        priority
    }

    /// Drops the entries of dead objects and reads every priority anew, as
    /// `linkRadarObject` asks the objects themselves.
    pub fn radar_refresh(&mut self) {
        let mut radar = std::mem::take(&mut self.world.radar);
        radar.refresh_objects(|id| {
            let slot = self.world.objects.slot_by_id(ObjectId(id))?;
            let object = self.world.objects.get(slot)?;
            (object.is_effectively_dead() == FALSE).then(|| self.radar_priority(slot))
        });
        self.world.radar = radar;
    }

    /// `Radar::assignObjectColorToRadarObject`.
    fn radar_color(&self, owner: ObjectSlot) -> i32 {
        let observer = self.world.local_player_index;
        let player = self
            .contain_apparent_controlling_player(owner, observer)
            .filter(|&p| p >= 0)
            .or_else(|| {
                let team = self.world.objects.get(owner)?.team_id;
                self.controlling_player(team)
            });
        player
            .and_then(|p| usize::try_from(p).ok())
            .and_then(|p| self.world.players.player(p as _))
            .map_or(-1, |p| p.color)
    }

    /// `Radar::addObject`.
    pub fn radar_add(&mut self, owner: ObjectSlot) {
        let Some((id, team)) = self.world.objects.get(owner).map(|o| (o.id, o.team_id)) else {
            return;
        };
        let priority = self.radar_priority(owner);
        if Radar::is_priority_visible(priority) == FALSE {
            return;
        }
        let color = self.radar_color(owner);
        let local = self.controlling_player(team) == Some(self.world.local_player_index);
        self.radar_refresh();
        self.world
            .radar
            .link_radar_object(RadarObject::new(id.0, priority, color), local);
    }

    /// `removeObject` and `addObject`, of a changed object.
    pub fn radar_readd(&mut self, owner: ObjectSlot) {
        if let Some(id) = self.world.objects.get(owner).map(|o| o.id) {
            self.world.radar.remove_radar_object(id.0);
            self.radar_add(owner);
        }
    }

    /// `Player::becomingLocalPlayer`, in the partition manager's order: every
    /// container recalculates who appears to control it (a garrisonable building
    /// records its original team here) and is removed from the radar and added
    /// again.
    pub fn radar_local_player_changed(&mut self) {
        let ids = self.world.partition.iterate_all_objects(&mut |_| true);
        for id in ids {
            let Some(slot) = self.world.objects.slot_by_id(id) else {
                continue;
            };
            if self
                .world
                .objects
                .get(slot)
                .is_some_and(|o| o.contain_slot.is_some())
            {
                self.contain_recalc_apparent_controlling_player(slot);
                self.radar_readd(slot);
            }
        }
    }
}

/// The `SimApi` calls about the radar.
pub trait RadarApi {
    /// `TheRadar->removeObject` and `addObject` of an object whose look changed.
    fn radar_readd_object(&mut self, owner: ObjectSlot);
    /// A call of `TheRadar` that raises an event (`Radar::createEvent`,
    /// `createPlayerEvent`, `tryEvent`, `tryUnderAttackEvent`,
    /// `tryInfiltrationEvent`). `true` when an event was made.
    fn radar_event(&mut self, call: RadarEventCall) -> Bool;
}

impl RadarApi for SimContext {
    fn radar_readd_object(&mut self, owner: ObjectSlot) {
        self.radar_readd(owner);
    }
    fn radar_event(&mut self, call: RadarEventCall) -> Bool {
        self.radar_raise(call)
    }
}
