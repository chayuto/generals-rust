//! `PKT-293`: `RebuildHoleBehaviorModuleData` and `RebuildHoleBehavior`
//! (`RebuildHoleBehavior.h`, `RebuildHoleBehavior.cpp`).
//!
//! Packet: `packets/phase5/PKT-293_RebuildHoleBehavior.md`.
//! Golden test: `crates/zh_logic/tests/updates/golden_rebuild_hole_behavior.rs`.

use std::any::Any;

use zh_common::types::{
    Bool, NameKeyType, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError, XferMode};

use crate::arena::{ModuleContext, ObjectSlot, ThingTemplateId};
use crate::combat::damage::DamageInfo;
use crate::modules::behavior::behavior_module::UpdateScheduleTracker;
use crate::modules::module::{BehaviorModule, DieFacet, RebuildHoleFacet, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{ascii, duration_real, percent};
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView};

module_data! {
    /// `RebuildHoleBehaviorModuleData`.
    RebuildHoleBehaviorModuleData = "RebuildHoleBehavior";
    "WorkerObjectName" => worker_template_name: String = String::new(), ascii;
    "WorkerRespawnDelay" => worker_respawn_delay: Real = 0.0, duration_real;
    "HoleHealthRegen%PerSecond" =>
        hole_health_regen_percent_per_second: Real = 0.1, percent;
}

/// `LOGICFRAMES_PER_SECOND`.
const FRAMES_PER_SECOND: Real = 30.0;

/// `RebuildHoleBehavior`.
pub struct RebuildHoleBehavior {
    pub data: RebuildHoleBehaviorModuleData,
    pub schedule: UpdateScheduleTracker,
    pub worker_id: ObjectId,
    pub reconstructing_id: ObjectId,
    pub spawner_id: ObjectId,
    pub worker_wait_counter: UnsignedInt,
    pub worker_template: Option<ThingTemplateId>,
    pub rebuild_template: Option<ThingTemplateId>,
}

/// `Object::maskObject`.
fn mask_object(sim: &mut dyn SimApi, owner: ObjectSlot, mask: Bool) {
    let bits = ObjectStatusType::Masked;
    if mask != FALSE {
        sim.set_status(owner, bits);
        // `~getControllingPlayer()->getPlayerMask()`: every player but the owner's,
        // so one group fewer than `PLAYERMASK_ALL` makes.
        let owner_mask = sim
            .object(owner)
            .map_or(0, |o| sim.player_mask(o.team_id));
        sim.deselect_object(owner, !owner_mask, TRUE);
    } else {
        sim.clear_status(owner, bits);
    }
}

fn template_name(sim: &dyn SimView, id: Option<ThingTemplateId>) -> String {
    id.and_then(|id| {
        sim.rules()
            .thing_factory
            .find_by_template_id_final(id.0 as u16)
    })
    .map_or_else(String::new, |t| t.get_name().to_owned())
}

impl RebuildHoleBehavior {
    pub fn new(data: RebuildHoleBehaviorModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            worker_id: ObjectId::INVALID,
            reconstructing_id: ObjectId::INVALID,
            spawner_id: ObjectId::INVALID,
            worker_wait_counter: 0,
            worker_template: None,
            rebuild_template: None,
        }
    }

    /// `newWorkerRespawnProcess`.
    fn new_worker_respawn_process(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        existing: Option<ObjectSlot>,
    ) {
        if let Some(worker) = existing {
            sim.destroy_object(worker);
        }
        self.worker_id = ObjectId::INVALID;
        self.worker_wait_counter = self.data.worker_respawn_delay as UnsignedInt;
        mask_object(sim, ctx.owner_slot, FALSE);
    }

    /// The destroy of the worker in the destructor and `onDie`.
    fn destroy_worker(&mut self, sim: &mut dyn SimApi) {
        if self.worker_id == ObjectId::INVALID {
            return;
        }
        if let Some(worker) = sim.find_object(self.worker_id) {
            sim.destroy_object(worker);
            self.worker_id = ObjectId::INVALID;
        }
    }

    /// The countdown has run out: make a worker and set it to work. Returns the
    /// worker and the building it works on.
    fn send_worker(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        reconstructing: Option<ObjectSlot>,
    ) -> Option<(ObjectSlot, Option<ObjectSlot>)> {
        let hole = ctx.owner_slot;
        let (team, pos, angle) = sim.object(hole).map(|o| {
            (
                o.team_id,
                *o.thing.get_position(),
                o.thing.get_orientation(),
            )
        })?;
        if self.worker_template.is_none() {
            self.worker_template = sim
                .rules()
                .thing_factory
                .find_template_id(&self.data.worker_template_name);
        }
        let worker = sim.factory_new_object(self.worker_template?, team);
        sim.object(worker)?;
        sim.set_object_position(worker, &pos);
        self.worker_id = sim.object(worker)?.id;
        if sim.object_has_ai(worker) == FALSE {
            return Some((worker, reconstructing));
        }
        let building = match reconstructing {
            None => {
                let owner_team = sim.player_default_team(team);
                self.rebuild_template.and_then(|what| {
                    sim.rebuild_hole_construct(worker, what, &pos, angle, owner_team)
                })
            }
            Some(target) => {
                sim.ai_resume_construction(worker, target);
                Some(target)
            }
        };
        // The reference dereferences a failed construction here.
        let Some(target) = building else {
            return Some((worker, None));
        };
        let building_id = sim.object(target)?.id;
        for slot in sim.world_object_slots() {
            if sim.object_has_ai(slot) != FALSE {
                sim.ai_transfer_attack(slot, ctx.owner_id, building_id);
            }
        }
        self.reconstructing_id = building_id;
        if let Some(o) = sim.object_mut(target) {
            o.producer_id = ctx.owner_id;
        }
        sim.set_status(worker, ObjectStatusType::Unselectable);
        mask_object(sim, hole, TRUE);
        sim.transfer_sticky_bombs(ctx.owner_id, building_id);
        Some((worker, building))
    }
}

impl UpdateFacet for RebuildHoleBehavior {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let hole = ctx.owner_slot;
        let mut worker = None;
        let mut reconstructing = None;

        if self.worker_id != ObjectId::INVALID {
            worker = sim.find_object(self.worker_id);
            if worker.is_none() {
                self.new_worker_respawn_process(sim, ctx, None);
            }
        }
        if self.reconstructing_id != ObjectId::INVALID {
            reconstructing = sim.find_object(self.reconstructing_id);
            if reconstructing.is_none() {
                // `worker` stays set for this update although it is destroyed.
                self.new_worker_respawn_process(sim, ctx, worker);
                self.reconstructing_id = ObjectId::INVALID;
            }
        }
        if worker.is_none() && self.worker_wait_counter > 0 {
            self.worker_wait_counter -= 1;
            if self.worker_wait_counter == 0 {
                if let Some((made, building)) = self.send_worker(sim, ctx, reconstructing) {
                    worker = Some(made);
                    reconstructing = building;
                }
            }
        }

        let health = sim.object_health(hole);
        let max_health = sim.object_max_health(hole);
        if health < max_health {
            let mut healing = DamageInfo::default();
            healing.input.amount =
                (self.data.hole_health_regen_percent_per_second / FRAMES_PER_SECOND) * max_health;
            healing.input.source_id = ctx.owner_id;
            healing.input.damage_type = DamageType::Healing;
            healing.input.death_type = DeathType::NoneType;
            sim.attempt_healing(hole, &mut healing);
        }

        let finished = reconstructing.is_some_and(|slot| {
            sim.object(slot)
                .is_some_and(|o| o.status.test(ObjectStatusType::UnderConstruction.as_i32()) == 0)
        });
        if finished {
            // The hole's name passes to the new building.
            if let Some(building) = reconstructing {
                sim.transfer_object_name(hole, building);
            }
            if let Some(worker) = worker {
                sim.destroy_object(worker);
            }
            sim.destroy_object(hole);
        }
        UpdateSleepTime::NONE
    }
}

impl DieFacet for RebuildHoleBehavior {
    fn on_die(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext, _dmg: &DamageInfo) {
        self.destroy_worker(sim);
        sim.destroy_object(ctx.owner_slot);
    }
}

impl RebuildHoleFacet for RebuildHoleBehavior {
    fn start_rebuild_process(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        rebuild_tmpl: ThingTemplateId,
        spawner_id: ObjectId,
    ) {
        self.rebuild_template = Some(rebuild_tmpl);
        self.spawner_id = spawner_id;
        let worker = sim.find_object(self.worker_id);
        self.new_worker_respawn_process(sim, ctx, worker);
    }

    fn get_spawner_id(&self) -> ObjectId {
        self.spawner_id
    }

    fn get_reconstructed_building_id(&self) -> ObjectId {
        self.reconstructing_id
    }

    fn get_rebuild_template_id(&self) -> ThingTemplateId {
        self.rebuild_template.unwrap_or(ThingTemplateId(0))
    }
}

impl BehaviorModule for RebuildHoleBehavior {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_object_created(&mut self, _sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
    }

    fn on_destruct(&mut self, sim: &mut dyn SimApi, _ctx: ModuleContext) {
        self.destroy_worker(sim);
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let mut version: u8 = 2;
        xfer.xfer_version(&mut version, 2)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        xfer.xfer_object_id(&mut self.worker_id)?;
        xfer.xfer_object_id(&mut self.reconstructing_id)?;
        if version >= 2 {
            xfer.xfer_object_id(&mut self.spawner_id)?;
        }
        xfer.xfer_unsigned_int(&mut self.worker_wait_counter)?;
        for template in [&mut self.worker_template, &mut self.rebuild_template] {
            let mut name = template_name(sim, *template);
            xfer.xfer_ascii_string(&mut name)?;
            if xfer.mode() == XferMode::Load {
                *template = if name.is_empty() {
                    None
                } else {
                    let found = sim.rules().thing_factory.find_template_id(&name);
                    Some(found.ok_or(XferError::InvalidData)?)
                };
            }
        }
        Ok(())
    }

    fn load_post_process(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.load_post_process(sim, ctx);
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }

    fn as_any_mut(&mut self) -> Option<&mut dyn Any> {
        Some(self)
    }

    fn as_update(&self) -> Option<&dyn UpdateFacet> {
        Some(self)
    }

    fn as_update_mut(&mut self) -> Option<&mut dyn UpdateFacet> {
        Some(self)
    }

    fn as_die(&self) -> Option<&dyn DieFacet> {
        Some(self)
    }

    fn as_die_mut(&mut self) -> Option<&mut dyn DieFacet> {
        Some(self)
    }

    fn as_rebuild_hole(&self) -> Option<&dyn RebuildHoleFacet> {
        Some(self)
    }

    fn as_rebuild_hole_mut(&mut self) -> Option<&mut dyn RebuildHoleFacet> {
        Some(self)
    }
}

pub fn create_rebuild_hole_behavior(
    data: &dyn crate::modules::module::ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<RebuildHoleBehaviorModuleData>()
        .expect("RebuildHoleBehavior data type mismatch")
        .clone();
    Box::new(RebuildHoleBehavior::new(typed))
}
