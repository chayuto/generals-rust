//! Which objects are on the radar, in the order `Radar` keeps them (`PKT-406`;
//! golden test `crates/zh_logic/tests/golden_save_game.rs`). The lists are saved in
//! `CHUNK_Radar` and are not part of the game CRC.
//!
//! `Object` adds itself when it is built and again when its team changes; the local
//! player becoming another re-adds the containers. The reference removes an entry
//! as its object dies or is deleted; here such entries are dropped before the lists
//! are next read, which leaves the same lists.
//!
//! A car bomb conversion and a disguise change link the object again
//! ([`SimApi::radar_readd_object`], `tests/academy_records_sim.rs`).
//!
//! Not ported: the re-adds of a map boundary change and a script's own indicator
//! color, and the events the simulation raises.

use zh_common::types::{ObjectId, FALSE};

use crate::arena::ObjectSlot;
use crate::player::radar::{Radar, RadarObject, RadarPriorityType};
use crate::rules::kind_of::KindOfType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimContext, SimView};

impl SimContext {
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
