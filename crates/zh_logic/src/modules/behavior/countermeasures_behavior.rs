//! `PKT-266`: `CountermeasuresBehaviorModuleData` and `CountermeasuresBehavior`
//! (`CountermeasuresBehavior.h`, `CountermeasuresBehavior.cpp`).
//!
//! Packet: `packets/phase5/PKT-266_CountermeasuresBehavior.md`.
//! Golden test: `tests/updates/golden_countermeasures_behavior.rs`.
//!
//! `m_reloadFrame` is neither set by the constructor nor saved; the reference's allocator
//! zeroes it.

use std::any::Any;

use crate::arena::{DeferredSelfOp, ModuleContext, ObjectSlot};
use crate::modules::behavior::behavior_module::{xfer_module_version, UpdateScheduleTracker};
use crate::modules::module::{
    BehaviorModule, CountermeasuresFacet, ModuleData, UpdateFacet, UpgradeFacet,
};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{angle, ascii, boolean, duration, percent, real, uint};
use crate::modules::update::physics_update;
use crate::modules::upgrade::upgrade_module::{UpgradeMux, UpgradeMuxData};
use crate::rules::disabled_types::{DisabledMaskType, DisabledType};
use crate::rules::object_status_types::ObjectStatusType;
use crate::rules::upgrade::UpgradeMaskType;
use crate::sim::{SimApi, SimView};
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::math::{gm_cosf, gm_sinf, gm_sqrtf, Coord3D};
use zh_common::types::{
    Bool, Int, NameKeyType, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError};

module_data! {
    /// `CountermeasuresBehaviorModuleData`.
    CountermeasuresBehaviorModuleData = "CountermeasuresBehavior";
    part upgrade_mux: UpgradeMuxData = |_, _| UpgradeMuxData::new();
    "FlareTemplateName" => flare_template_name: String = String::new(), ascii;
    "FlareBoneBaseName" => flare_bone_base_name: String = String::new(), ascii;
    "VolleySize" => volley_size: UnsignedInt = 0, uint;
    "VolleyArcAngle" => volley_arc_angle: Real = 0.0, angle;
    "VolleyVelocityFactor" => volley_velocity_factor: Real = 1.0, real;
    "DelayBetweenVolleys" => frames_between_volleys: UnsignedInt = 0, duration;
    "NumberOfVolleys" => number_of_volleys: UnsignedInt = 0, uint;
    "ReloadTime" => reload_frames: UnsignedInt = 0, duration;
    "EvasionRate" => evasion_rate: Real = 0.0, percent;
    "MustReloadAtAirfield" => must_reload_at_airfield: Bool = FALSE, boolean;
    "MissileDecoyDelay" => missile_decoy_frames: UnsignedInt = 0, duration;
    /// The constructor does not set it; the reference's allocator zeroes it.
    "ReactionLaunchLatency" => countermeasure_reaction_frames: UnsignedInt = 0, duration;
}

/// `CountermeasuresBehavior`.
pub struct CountermeasuresBehavior {
    pub data: CountermeasuresBehaviorModuleData,
    pub schedule: UpdateScheduleTracker,
    pub upgrade: UpgradeMux,
    pub counter_measures: Vec<ObjectId>,
    pub available: UnsignedInt,
    pub active: UnsignedInt,
    pub diverted: UnsignedInt,
    pub incoming: UnsignedInt,
    pub reaction_frame: UnsignedInt,
    pub next_volley_frame: UnsignedInt,
    pub reload_frame: UnsignedInt,
}

fn wake(sim: &mut dyn SimApi, ctx: ModuleContext) {
    sim.set_wake_frame(ctx.mod_slot, UpdateSleepTime::NONE);
}

impl CountermeasuresBehavior {
    pub fn new(data: CountermeasuresBehaviorModuleData) -> Self {
        let available = data.number_of_volleys.wrapping_mul(data.volley_size);
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            upgrade: UpgradeMux::new(),
            counter_measures: Vec::new(),
            available,
            active: 0,
            diverted: 0,
            incoming: 0,
            reaction_frame: 0,
            next_volley_frame: 0,
            reload_frame: 0,
        }
    }

    /// `reloadCountermeasures`.
    pub fn reload(&mut self) {
        self.available = self
            .data
            .number_of_volleys
            .wrapping_mul(self.data.volley_size);
        self.reload_frame = 0;
    }

    /// `launchVolley`.
    fn launch_volley(&mut self, sim: &mut dyn SimApi, owner: ObjectSlot) {
        let size = self.data.volley_size;
        let volley_size = size as Real;
        for i in 0..size {
            let mut ratio: Real = 0.0;
            if volley_size != 1.0 {
                ratio = i as Real / (volley_size - 1.0) * 2.0 - 1.0;
            }
            let angle = ratio * self.data.volley_arc_angle;
            let Some(me) = sim.object(owner) else {
                return;
            };
            let dir = me.thing.get_unit_direction_vector_3d();
            let position = *me.thing.get_position();
            let orientation = me.thing.get_orientation();
            let team = me.team_id;
            // `Vector2::Normalize`, then `Vector2::Rotate`.
            let (mut x, mut y) = (dir.x, dir.y);
            let squared = x * x + y * y;
            if squared != 0.0 {
                let inverse = 1.0 / gm_sqrtf(squared);
                x *= inverse;
                y *= inverse;
            }
            let (s, c) = (gm_sinf(angle), gm_cosf(angle));
            let mut velocity = physics_update::velocity_magnitude(sim, owner);
            if velocity < 1.0 {
                velocity = -10.0;
            }
            let scale = velocity * self.data.volley_velocity_factor;
            let force = Coord3D::new(
                (x * c - y * s) * scale,
                (x * s + y * c) * scale,
                0.0 * scale,
            );
            let team = sim.player_default_team(team);
            let Some(flare) = sim.new_object_from_template(&self.data.flare_template_name, team)
            else {
                continue;
            };
            sim.set_object_position(flare, &position);
            sim.set_object_orientation(flare, orientation);
            physics_update::transfer_velocity_to(sim, owner, flare);
            sim.physics_apply_motive_force(flare, &force);
            self.active = self.active.wrapping_add(1);
            self.available = self.available.wrapping_sub(1);
            let id = sim.object(flare).map_or(ObjectId::INVALID, |o| o.id);
            self.counter_measures.push(id);
        }
    }
}

pub fn create_countermeasures_behavior(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<CountermeasuresBehaviorModuleData>()
        .expect("CountermeasuresBehavior data type mismatch")
        .clone();
    Box::new(CountermeasuresBehavior::new(typed))
}

impl BehaviorModule for CountermeasuresBehavior {
    fn module_name_key(&self) -> NameKeyType {
        ModuleData::module_name_key(&self.data)
    }

    fn on_object_created(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
        wake(sim, ctx);
    }

    fn apply_deferred_op(&mut self, op: DeferredSelfOp, sim: &mut dyn SimApi, ctx: ModuleContext) {
        if let DeferredSelfOp::UpgradeResetKey(key) = op {
            if let Some(mask) = sim
                .rules()
                .upgrade_center
                .find_upgrade_by_key(key)
                .map(|t| t.upgrade_mask().clone())
            {
                let _ = UpgradeFacet::reset_upgrade(self, sim, ctx, &mask);
            }
        }
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
        self.upgrade.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let version = xfer_module_version(xfer, 2)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        self.upgrade.xfer(xfer)?;
        if version >= 2 {
            xfer.xfer_stl_object_id_vec(&mut self.counter_measures)?;
            xfer.xfer_unsigned_int(&mut self.available)?;
            xfer.xfer_unsigned_int(&mut self.active)?;
            xfer.xfer_unsigned_int(&mut self.diverted)?;
            xfer.xfer_unsigned_int(&mut self.incoming)?;
            xfer.xfer_unsigned_int(&mut self.reaction_frame)?;
            xfer.xfer_unsigned_int(&mut self.next_volley_frame)?;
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

    fn as_countermeasures(&self) -> Option<&dyn CountermeasuresFacet> {
        Some(self)
    }

    fn as_countermeasures_mut(&mut self) -> Option<&mut dyn CountermeasuresFacet> {
        Some(self)
    }

    fn as_upgrade(&self) -> Option<&dyn UpgradeFacet> {
        Some(self)
    }

    fn as_upgrade_mut(&mut self) -> Option<&mut dyn UpgradeFacet> {
        Some(self)
    }
}

impl CountermeasuresFacet for CountermeasuresBehavior {
    fn report_missile_for_countermeasures(
        &mut self,
        sim: &mut dyn SimApi,
        _ctx: ModuleContext,
        missile: ObjectSlot,
    ) {
        let Some(projectile) = sim.object(missile).map(|o| o.projectile_slot.is_some()) else {
            return;
        };
        self.incoming = self.incoming.wrapping_add(1);
        if self.available.wrapping_add(self.active) > 0
            && sim.rng_logic_real(0.0, 1.0) < self.data.evasion_rate
            && projectile
        {
            sim.divert_projectile_to_target(missile, self.data.missile_decoy_frames);
            self.diverted = self.diverted.wrapping_add(1);
            if self.active == 0 && self.reaction_frame == 0 {
                self.reaction_frame = sim
                    .frame()
                    .wrapping_add(self.data.countermeasure_reaction_frames);
            }
        }
    }

    /// The closest flare of the last volley to the object; the victim is not read.
    fn calculate_countermeasure_to_divert_to(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        _victim: ObjectSlot,
    ) -> ObjectId {
        let mut closest_distance: Real = 1e15;
        let mut closest = ObjectId::INVALID;
        let volley_size = self.data.volley_size.max(1);
        let mut counted: UnsignedInt = 0;
        for &id in self.counter_measures.iter().rev() {
            if counted >= volley_size {
                break;
            }
            if let Some(flare) = sim.find_object(id) {
                let distance = sim.partition_distance_squared(
                    flare,
                    Some(ctx.owner_slot),
                    &Coord3D::default(),
                    DistanceCalculationType::FromCenter2d,
                );
                if distance < closest_distance {
                    closest_distance = distance;
                    closest = id;
                }
                // The retail code stops at the first flare it finds.
                if cfg!(feature = "retail-crc") {
                    break;
                }
                counted += 1;
            }
            if cfg!(feature = "retail-crc") {
                counted += 1;
            }
        }
        closest
    }

    fn reload_countermeasures(&mut self, _sim: &mut dyn SimApi, _ctx: ModuleContext) {
        self.reload();
    }

    fn is_active(&self) -> Bool {
        self.upgrade.is_already_upgraded()
    }
}

impl UpdateFacet for CountermeasuresBehavior {
    fn disabled_types_to_process(&self) -> DisabledMaskType {
        let mut mask = DisabledMaskType::new();
        mask.set(DisabledType::Held as Int, TRUE as Int);
        mask
    }

    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let now = sim.frame();
        let owner = ctx.owner_slot;
        let dead = sim
            .object(owner)
            .is_none_or(|o| o.is_effectively_dead() != FALSE);
        if dead || self.upgrade.is_already_upgraded() == FALSE {
            return UpdateSleepTime::FOREVER;
        }
        let mut i = 0;
        while i < self.counter_measures.len() {
            if sim.find_object(self.counter_measures[i]).is_none() {
                self.counter_measures.remove(i);
                self.active = self.active.wrapping_sub(1);
            } else {
                i += 1;
            }
        }
        let airborne = sim
            .object(owner)
            .is_some_and(|o| o.status.test(ObjectStatusType::AirborneTarget.as_i32()) != FALSE);
        if airborne && self.available != 0 {
            if self.reaction_frame != 0 && self.reaction_frame == now {
                self.launch_volley(sim, owner);
                self.next_volley_frame = now.wrapping_add(self.data.frames_between_volleys);
                self.reaction_frame = 0;
            }
            // With no delay between volleys this launches a second one at once.
            if self.next_volley_frame == now {
                self.launch_volley(sim, owner);
                self.next_volley_frame = now.wrapping_add(self.data.frames_between_volleys);
            }
        }
        if self.available == 0 && self.data.reload_frames != 0 {
            if self.reload_frame != 0 {
                if self.reload_frame <= now {
                    self.reload();
                }
            } else {
                self.reload_frame = now.wrapping_add(self.data.reload_frames);
            }
        }
        UpdateSleepTime::NONE
    }
}

impl UpgradeFacet for CountermeasuresBehavior {
    fn is_already_upgraded(&self) -> Bool {
        self.upgrade.is_already_upgraded()
    }

    fn attempt_upgrade(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        key_mask: &UpgradeMaskType,
    ) -> Bool {
        let mux = &self.data.upgrade_mux;
        self.upgrade.attempt_upgrade(sim, ctx, mux, key_mask, wake)
    }

    fn would_upgrade(
        &self,
        sim: &dyn SimView,
        _ctx: ModuleContext,
        key_mask: &UpgradeMaskType,
    ) -> Bool {
        self.upgrade
            .would_upgrade(sim.rules(), &self.data.upgrade_mux, key_mask)
    }

    fn reset_upgrade(
        &mut self,
        sim: &mut dyn SimApi,
        _ctx: ModuleContext,
        key_mask: &UpgradeMaskType,
    ) -> Bool {
        self.upgrade
            .reset_upgrade(sim.rules(), &self.data.upgrade_mux, key_mask)
    }

    fn test_upgrade_conditions(
        &self,
        sim: &dyn SimView,
        _ctx: ModuleContext,
        key_mask: &UpgradeMaskType,
    ) -> Bool {
        self.upgrade
            .test_upgrade_conditions(sim.rules(), &self.data.upgrade_mux, key_mask)
    }

    fn get_upgrade_activation_masks(
        &self,
        sim: &dyn SimView,
        _ctx: ModuleContext,
        activation: &mut UpgradeMaskType,
        conflicting: &mut UpgradeMaskType,
    ) {
        self.data
            .upgrade_mux
            .get_upgrade_activation_masks(sim.rules(), activation, conflicting);
    }

    fn perform_upgrade_fx(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.data
            .upgrade_mux
            .perform_upgrade_fx(sim, ctx.owner_slot);
    }

    fn is_sub_objects_upgrade(&self) -> Bool {
        FALSE
    }

    fn give_self_upgrade(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let mux = &self.data.upgrade_mux;
        self.upgrade.give_self_upgrade(sim, ctx, mux, wake);
    }

    fn force_refresh_upgrade(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.upgrade.force_refresh_upgrade(sim, ctx, wake);
    }
}
