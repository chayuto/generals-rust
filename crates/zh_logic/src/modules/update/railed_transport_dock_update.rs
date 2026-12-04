//! `PKT-361`: `RailedTransportDockUpdate`, the dock of a train. Units that dock are
//! pulled inside and contained; unloading pushes them out one at a time.
//! Reference: `RailedTransportDockUpdate.cpp`
//! (`vendor/GeneralsX/GeneralsMD/Code/GameEngine/Source/GameLogic/Object/Update/DockUpdate/`).
//! Packet: `packets/phase5/PKT-361_RailedTransportDockUpdate.md`. Tests: this module.
//!
//! The unload walk to the `DOCKWAITING07` bone is skipped when the art has none; the
//! reference then moves to an uninitialised point.

use super::dock_update::{dock_behavior_common, DockUpdateState};
use crate::arena::{ModuleContext, ObjectSlot};
use crate::combat::damage::PLAYERMASK_ALL;
use crate::modules::behavior::behavior_module::xfer_module_version;
use crate::modules::module::{BehaviorModule, CommandSourceType, DockFacet, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{duration, real};
use crate::modules::update::dock_update::DockUpdateModuleData;
use crate::rules::disabled_types::DisabledType;
use crate::rules::model_state::ModelConditionFlagType;
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView};
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::math::{reference_div_f32, Coord2D, Coord3D};
use zh_common::types::{Bool, Int, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE};
use zh_common::xfer::{Xfer, XferError};

module_data! {
    /// `RailedTransportDockUpdateModuleData`.
    RailedTransportDockUpdateModuleData = "RailedTransportDockUpdate";
    part dock: DockUpdateModuleData = DockUpdateModuleData::new;
    "PullInsideDuration" => pull_inside_duration_frames: UnsignedInt = 0, duration;
    "PushOutsideDuration" => push_outside_duration_frames: UnsignedInt = 0, duration;
    "ToleranceDistance" => tolerance_distance: Real = 50.0, real;
}

/// `UNLOAD_ALL`.
const UNLOAD_ALL: Int = -1;

pub struct RailedTransportDockUpdate {
    pub state: DockUpdateState,
    pub data: RailedTransportDockUpdateModuleData,
    /// `m_dockingObjectID`.
    pub docking_object_id: ObjectId,
    /// `m_pullInsideDistancePerFrame`.
    pub pull_inside_distance_per_frame: Real,
    /// `m_unloadingObjectID`.
    pub unloading_object_id: ObjectId,
    /// `m_pushOutsideDistancePerFrame`.
    pub push_outside_distance_per_frame: Real,
    /// `m_unloadCount`.
    pub unload_count: Int,
}

fn position(sim: &dyn SimView, slot: ObjectSlot) -> Coord3D {
    sim.object(slot)
        .map_or_else(Coord3D::default, |o| *o.thing.get_position())
}

impl RailedTransportDockUpdate {
    pub fn new(data: RailedTransportDockUpdateModuleData) -> Self {
        Self {
            state: DockUpdateState::new(data.dock.clone()),
            data,
            docking_object_id: ObjectId::INVALID,
            pull_inside_distance_per_frame: 0.0,
            unloading_object_id: ObjectId::INVALID,
            push_outside_distance_per_frame: 0.0,
            unload_count: UNLOAD_ALL,
        }
    }

    /// `isLoadingOrUnloading`.
    pub fn is_loading_or_unloading(&self) -> Bool {
        Bool::from(
            self.unloading_object_id != ObjectId::INVALID
                || self.docking_object_id != ObjectId::INVALID,
        )
    }

    /// `unloadAll`: a started unload runs to its end.
    pub fn unload_all(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        if self.unloading_object_id != ObjectId::INVALID {
            return;
        }
        self.unload_count = UNLOAD_ALL;
        self.unload_next(sim, ctx);
    }

    /// `unloadSingleObject`. Only `RailedTransportContain::exitObjectViaDoor` calls
    /// it, and that returns before it gets here.
    pub fn unload_single_object(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.unload_count = 1;
        self.unload_next(sim, ctx);
    }

    /// `doPullInDocking`: pulls the docking object to the middle and contains it.
    fn do_pull_in_docking(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        if self.docking_object_id == ObjectId::INVALID {
            return;
        }
        let owner = ctx.owner_slot;
        let Some(docker) = sim.find_object(self.docking_object_id) else {
            self.docking_object_id = ObjectId::INVALID;
            return;
        };
        let docker_pos = position(sim, docker);
        let dock_pos = position(sim, owner);
        let mut v = Coord3D {
            x: dock_pos.x - docker_pos.x,
            y: dock_pos.y - docker_pos.y,
            z: dock_pos.z - docker_pos.z,
        };
        v.normalize();
        v.x *= self.pull_inside_distance_per_frame;
        v.y *= self.pull_inside_distance_per_frame;
        v.x += docker_pos.x;
        v.y += docker_pos.y;
        // Along the ground: the height stays.
        v.z = docker_pos.z;
        sim.set_object_position(docker, &v);

        // "Moving" so that it does not slide into the transport.
        sim.set_model_condition_state(docker, ModelConditionFlagType::Moving);

        let dist_sq = sim.partition_distance_squared(
            docker,
            Some(owner),
            &Coord3D::default(),
            DistanceCalculationType::FromCenter2d,
        );
        let close_enough_distance: Real = 6.0;
        if dist_sq <= close_enough_distance * close_enough_distance {
            sim.clear_model_condition_state(docker, ModelConditionFlagType::Moving);
            self.state.cancel_dock(sim, ctx, docker);
            sim.ai_idle(docker, CommandSourceType::FromAi);
            if sim.object_has_contain(owner) != FALSE {
                sim.contain_add(owner, docker);
            }
            self.docking_object_id = ObjectId::INVALID;
        }
    }

    /// `doPushOutDocking`: moves the unloading object to the dock's exit.
    fn do_push_out_docking(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        if self.unloading_object_id == ObjectId::INVALID {
            return;
        }
        let owner = ctx.owner_slot;
        let Some(unloader) = sim.find_object(self.unloading_object_id) else {
            // Gone: the next one inside comes out.
            self.unload_next(sim, ctx);
            return;
        };
        let unloader_pos = position(sim, unloader);

        let mut dest = self.state.get_exit_position(&*sim, ctx, unloader);
        dest.z = sim.terrain().get_ground_height(dest.x, dest.y, None);

        let mut v = Coord3D {
            x: dest.x - unloader_pos.x,
            y: dest.y - unloader_pos.y,
            z: dest.z - unloader_pos.z,
        };
        v.normalize();
        v.x *= self.push_outside_distance_per_frame;
        v.y *= self.push_outside_distance_per_frame;
        v.x += unloader_pos.x;
        v.y += unloader_pos.y;
        v.z = dest.z;
        sim.set_object_position(unloader, &v);
        sim.set_model_condition_state(unloader, ModelConditionFlagType::Moving);

        let dx = dest.x - v.x;
        let dy = dest.y - v.y;
        let dz = dest.z - v.z;
        let dist_sq = dx * dx + dy * dy + dz * dz;
        let close_enough_distance: Real = 3.0;
        if dist_sq <= close_enough_distance * close_enough_distance {
            sim.clear_model_condition_state(unloader, ModelConditionFlagType::Moving);
            sim.ai_idle(unloader, CommandSourceType::FromAi);
            // It is free, and the player may pick it again.
            sim.clear_disabled(unloader, DisabledType::Held);
            sim.clear_status(unloader, ObjectStatusType::Unselectable);

            // Out of the way, to a waiting place.
            let has_ai = sim.object(unloader).is_some_and(|o| o.ai_slot.is_some());
            if has_ai && sim.object_has_drawable(owner) != FALSE {
                let bones = sim.pristine_bone_transforms_indexed(owner, "DOCKWAITING07", 0, 1);
                if let Some(bone) = bones.first() {
                    let local = bone.get_translation();
                    let mut world = local;
                    if let Some(us) = sim.object(owner) {
                        us.thing.convert_bone_pos_to_world_pos(
                            Some(&local),
                            None,
                            Some(&mut world),
                            None,
                        );
                    }
                    sim.ai_move_to_position(unloader, &world, CommandSourceType::FromAi);
                }
            }
            self.unload_next(sim, ctx);
        }
    }

    /// `unloadNext`: the first contained object starts to come out.
    fn unload_next(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let owner = ctx.owner_slot;
        self.unloading_object_id = ObjectId::INVALID;
        // Nothing more comes out until another order.
        if self.unload_count == 0 {
            return;
        }
        let first = sim
            .contain_items(owner)
            .first()
            .copied()
            .and_then(|id| sim.find_object(id));
        let Some(unloader) = first else {
            return;
        };
        sim.contain_remove(owner, unloader, FALSE);

        // At our position and angle, so it drives out the front.
        let our_pos = position(sim, owner);
        sim.set_object_position(unloader, &our_pos);
        if let Some(angle) = sim.object(owner).map(|o| o.thing.get_orientation()) {
            sim.set_object_orientation(unloader, angle);
        }
        // Held, so that nothing else moves it.
        sim.set_disabled(unloader, DisabledType::Held);

        let dock_position = self.state.get_exit_position(&*sim, ctx, unloader);
        let unloader_pos = position(sim, unloader);
        let mag = Coord3D {
            x: dock_position.x - unloader_pos.x,
            y: dock_position.y - unloader_pos.y,
            z: dock_position.z - unloader_pos.z,
        }
        .length();
        self.push_outside_distance_per_frame =
            reference_div_f32(mag, self.data.push_outside_duration_frames as Real);

        self.unloading_object_id = sim.object(unloader).map_or(ObjectId::INVALID, |o| o.id);
        if self.unload_count != UNLOAD_ALL {
            self.unload_count -= 1;
        }
    }
}

impl DockFacet for RailedTransportDockUpdate {
    fn dock_state(&self) -> &DockUpdateState {
        &self.state
    }

    fn dock_state_mut(&mut self) -> &mut DockUpdateState {
        &mut self.state
    }

    /// `action`: the docker is held and turned toward the transport when it is near
    /// enough; `doPullInDocking` then moves it in.
    fn action(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        docker: ObjectSlot,
        _drone: Option<ObjectSlot>,
    ) -> Bool {
        let Some(docker_id) = sim.object(docker).map(|o| o.id) else {
            return FALSE;
        };
        if self.docking_object_id != docker_id {
            let docker_pos = position(sim, docker);
            let dock_pos = position(sim, ctx.owner_slot);
            let mag = Coord3D {
                x: dock_pos.x - docker_pos.x,
                y: dock_pos.y - docker_pos.y,
                z: dock_pos.z - docker_pos.z,
            }
            .length();
            // Close enough to be sucked in?
            if mag <= self.data.tolerance_distance {
                self.docking_object_id = docker_id;
                // The player cannot touch it any more, and physics must not.
                sim.deselect_object(docker, PLAYERMASK_ALL, TRUE);
                sim.set_status(docker, ObjectStatusType::Unselectable);
                sim.set_disabled(docker, DisabledType::Held);
                self.pull_inside_distance_per_frame =
                    reference_div_f32(mag, self.data.pull_inside_duration_frames as Real);
                let angle = Coord2D {
                    x: dock_pos.x - docker_pos.x,
                    y: dock_pos.y - docker_pos.y,
                }
                .to_angle();
                sim.set_object_orientation(docker, angle);
            }
        }
        TRUE
    }

    /// `isClearToEnter`: the base rule, and the transport must have room.
    fn is_clear_to_enter(&self, sim: &dyn SimView, ctx: ModuleContext, docker: ObjectId) -> Bool {
        if self.state.is_clear_to_enter(docker) == FALSE {
            return FALSE;
        }
        if sim.object_has_contain(ctx.owner_slot) != FALSE {
            if let Some(slot) = sim.find_object(docker) {
                if sim.is_valid_container_for(ctx.owner_slot, slot, TRUE) == FALSE {
                    return FALSE;
                }
            }
        }
        TRUE
    }

    fn railed_is_loading_or_unloading(&self) -> Option<Bool> {
        Some(self.is_loading_or_unloading())
    }

    fn railed_unload_all(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.unload_all(sim, ctx);
    }
}

impl UpdateFacet for RailedTransportDockUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let _ = self.state.update(sim, ctx);
        self.do_pull_in_docking(sim, ctx);
        self.do_push_out_docking(sim, ctx);
        UpdateSleepTime::NONE
    }
}

impl BehaviorModule for RailedTransportDockUpdate {
    dock_behavior_common!(state);

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let _ = xfer_module_version(xfer, 1)?;
        self.state.xfer(xfer, sim)?;
        xfer.xfer_object_id(&mut self.docking_object_id)?;
        xfer.xfer_real(&mut self.pull_inside_distance_per_frame)?;
        xfer.xfer_object_id(&mut self.unloading_object_id)?;
        xfer.xfer_real(&mut self.push_outside_distance_per_frame)?;
        xfer.xfer_int(&mut self.unload_count)
    }
}

pub fn create_railed_transport_dock_update(
    data: &dyn crate::modules::module::ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<RailedTransportDockUpdateModuleData>()
        .expect("RailedTransportDockUpdate data type mismatch")
        .clone();
    Box::new(RailedTransportDockUpdate::new(typed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arena::{ModuleDataId, ModuleSlot};
    use crate::modules::module_data::DataOnly;
    use crate::sim::SimContext;
    use zh_common::types::NameKeyType;
    use zh_common::xfer::{XferLoad, XferSave};

    fn data() -> RailedTransportDockUpdateModuleData {
        RailedTransportDockUpdateModuleData::new(NameKeyType(0), NameKeyType(0))
    }

    fn context() -> ModuleContext {
        ModuleContext {
            mod_slot: ModuleSlot(0),
            owner_slot: ObjectSlot(0),
            owner_id: ObjectId(1),
            tag_key: NameKeyType(0),
            template_data_id: ModuleDataId(0),
        }
    }

    #[test]
    fn the_data_defaults_are_those_of_the_reference() {
        let d = data();
        assert_eq!(d.pull_inside_duration_frames, 0);
        assert_eq!(d.push_outside_duration_frames, 0);
        assert_eq!(d.tolerance_distance, 50.0);
    }

    #[test]
    fn a_new_dock_is_idle_and_unloads_all() {
        let dock = RailedTransportDockUpdate::new(data());
        assert_eq!(dock.is_loading_or_unloading(), FALSE);
        assert_eq!(dock.unload_count, UNLOAD_ALL);
        assert_eq!(dock.railed_is_loading_or_unloading(), Some(FALSE));
    }

    #[test]
    fn a_docking_or_unloading_object_makes_it_busy() {
        let mut dock = RailedTransportDockUpdate::new(data());
        dock.docking_object_id = ObjectId(5);
        assert_eq!(dock.is_loading_or_unloading(), TRUE);
        dock.docking_object_id = ObjectId::INVALID;
        dock.unloading_object_id = ObjectId(6);
        assert_eq!(dock.is_loading_or_unloading(), TRUE);
    }

    #[test]
    fn unloading_an_empty_dock_starts_nothing() {
        let mut sim = SimContext::new();
        let mut dock = RailedTransportDockUpdate::new(data());
        dock.unload_count = 3;
        dock.unload_all(&mut sim, context());
        assert_eq!(dock.unload_count, UNLOAD_ALL);
        assert_eq!(dock.unloading_object_id, ObjectId::INVALID);
        // A zero count holds the unload.
        dock.unload_count = 0;
        dock.unload_next(&mut sim, context());
        assert_eq!(dock.unloading_object_id, ObjectId::INVALID);
    }

    #[test]
    fn xfer_round_trips_every_field() {
        let sim = SimContext::new();
        let mut dock = RailedTransportDockUpdate::new(data());
        dock.docking_object_id = ObjectId(12);
        dock.pull_inside_distance_per_frame = 2.5;
        dock.unloading_object_id = ObjectId(13);
        dock.push_outside_distance_per_frame = 4.25;
        dock.unload_count = 2;

        let mut save = XferSave::new();
        dock.xfer(&mut save, &sim).unwrap();
        let mut load = XferLoad::new(save.as_bytes());
        let mut back = RailedTransportDockUpdate::new(data());
        back.xfer(&mut load, &sim).unwrap();
        assert_eq!(back.docking_object_id, ObjectId(12));
        assert_eq!(back.pull_inside_distance_per_frame, 2.5);
        assert_eq!(back.unloading_object_id, ObjectId(13));
        assert_eq!(back.push_outside_distance_per_frame, 4.25);
        assert_eq!(back.unload_count, 2);
    }
}
