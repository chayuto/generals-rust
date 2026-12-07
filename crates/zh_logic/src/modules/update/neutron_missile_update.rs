//! `PKT-345`: `NeutronMissileUpdate` (`NeutronMissileUpdate.h`, `NeutronMissileUpdate.cpp`):
//! the nuke silo's missile, which climbs, turns over its target and comes down on it.
//!
//! Packet: `packets/phase5/PKT-345_NeutronMissileUpdate.md`.
//! Golden test: `crates/zh_logic/tests/ai/golden_s17_neutron_missile.rs`.
//!
//! Left out because nothing in the simulation reads them: the delivery decal (its
//! `xfer` writes nothing), the drawable's hiding and jitter matrix (the jitter's two
//! logic draws are kept) and the exhaust particle system.

use crate::arena::{FacetMask, ModuleContext, ObjectSlot};
use crate::modules::behavior::behavior_module::{xfer_module_version, UpdateScheduleTracker};
use crate::modules::behavior::dumb_projectile_behavior::build_transform_matrix;
use crate::modules::contain::open_contain::kill_object;
use crate::modules::module::{BehaviorModule, DieFacet, ModuleData, ProjectileFacet, UpdateFacet};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{angular_velocity, duration, fx_list, real};
use crate::modules::module_data::{radius_decal, RadiusDecalTemplate};
use crate::modules::update::physics_update;
use crate::object::weapon_set::WeaponSlotType;
use crate::rules::combat_types::{DamageType, DeathType};
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{SimApi, SimView};
use crate::spatial::partition_query::DistanceCalculationType;
use std::any::Any;
use zh_common::math::{gm_acosf, gm_cosf, gm_sinf, gm_sqrtf, Coord3D, Matrix3D};
use zh_common::types::{
    Bool, Int, NameKeyType, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError, XferMode};

const STRAIGHT_DOWN_SLOW_FACTOR: Real = 0.5;

/// `MissileStateType`.
pub mod state {
    use zh_common::types::Int;
    pub const PRELAUNCH: Int = 0;
    pub const LAUNCH: Int = 1;
    pub const ATTACK: Int = 2;
    pub const DEAD: Int = 3;
}

module_data! {
    /// `NeutronMissileUpdateModuleData`.
    NeutronMissileUpdateModuleData = "NeutronMissileUpdate";
    "DistanceToTravelBeforeTurning" => initial_dist: Real = 0.0, real;
    "MaxTurnRate" => max_turn_rate: Real = 999.0, angular_velocity;
    "ForwardDamping" => forward_damping: Real = 0.0, real;
    "RelativeSpeed" => relative_speed: Real = 1.0, real;
    "TargetFromDirectlyAbove" => target_from_directly_above: Real = 0.0, real;
    "LaunchFX" => launch_fx: Option<String> = None, fx_list;
    "SpecialSpeedTime" => special_speed_time: UnsignedInt = 0, duration;
    "SpecialSpeedHeight" => special_speed_height: Real = 0.0, real;
    "SpecialAccelFactor" => special_accel_factor: Real = 1.0, real;
    "SpecialJitterDistance" => special_jitter_distance: Real = 0.0, real;
    "IgnitionFX" => ignition_fx: Option<String> = None, fx_list;
    "DeliveryDecal" => delivery_decal: RadiusDecalTemplate = RadiusDecalTemplate::default(),
        radius_decal;
    "DeliveryDecalRadius" => delivery_decal_radius: Real = 0.0, real;
}

/// `NeutronMissileUpdate`.
pub struct NeutronMissileUpdate {
    pub data: NeutronMissileUpdateModuleData,
    pub schedule: UpdateScheduleTracker,
    pub state: Int,
    pub target_pos: Coord3D,
    pub intermed_pos: Coord3D,
    pub launcher_id: ObjectId,
    pub attach_wslot: Int,
    pub attach_specific_barrel: Int,
    pub accel: Coord3D,
    pub vel: Coord3D,
    pub state_timestamp: UnsignedInt,
    pub is_launched: Bool,
    pub is_armed: Bool,
    pub no_turn_dist_left: Real,
    pub reached_intermediate_pos: Bool,
    pub frame_at_launch: UnsignedInt,
    pub height_at_launch: Real,
    /// The name of `m_exhaustSysTmpl`.
    pub exhaust_name: String,
}

impl NeutronMissileUpdate {
    pub fn new(data: NeutronMissileUpdateModuleData) -> Self {
        let no_turn_dist_left = data.initial_dist;
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            state: state::PRELAUNCH,
            target_pos: Coord3D::default(),
            intermed_pos: Coord3D::default(),
            launcher_id: ObjectId::INVALID,
            attach_wslot: WeaponSlotType::Primary.as_i32(),
            attach_specific_barrel: 0,
            accel: Coord3D::default(),
            vel: Coord3D::default(),
            state_timestamp: 0,
            is_launched: FALSE,
            is_armed: FALSE,
            no_turn_dist_left,
            reached_intermediate_pos: TRUE,
            frame_at_launch: 0,
            height_at_launch: 0.0,
            exhaust_name: String::new(),
        }
    }

    /// `projectileFireAtObjectOrPosition`.
    fn fire_at(
        &mut self,
        sim: &mut dyn SimApi,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        exhaust: Option<&str>,
    ) {
        self.exhaust_name = exhaust.unwrap_or_default().to_owned();
        self.state = state::LAUNCH;
        self.state_timestamp = sim.frame();
        self.target_pos = victim
            .and_then(|v| sim.object(v))
            .map_or(*victim_pos, |o| *o.thing.get_position());
        self.intermed_pos = self.target_pos;
        self.intermed_pos.z += self.data.target_from_directly_above;
    }

    /// `doLaunch`.
    fn do_launch(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let us = ctx.owner_slot;
        if self.is_launched == FALSE {
            let Some(launcher) = sim.find_object(self.launcher_id) else {
                self.launcher_id = ObjectId::INVALID;
                sim.destroy_object(us);
                return;
            };
            // `Drawable::getProjectileLaunchOffset` with `TURRET_INVALID`, identity
            // when it fails; then `convertBonePosToWorldPos`.
            let attach = sim
                .projectile_launch_offset(
                    launcher,
                    WeaponSlotType::from_i32(self.attach_wslot).unwrap_or_default(),
                    self.attach_specific_barrel,
                    crate::combat::WhichTurretType::Invalid,
                )
                .and_then(|offset| offset.launch)
                .unwrap_or_else(Matrix3D::identity);
            let Some(launcher_mtx) = sim
                .object(launcher)
                .map(|o| *o.thing.get_transform_matrix())
            else {
                return;
            };
            let mut world = Matrix3D::mul(&launcher_mtx, &attach);
            let world_pos = Coord3D::new(world.rows[0][3], world.rows[1][3], world.rows[2][3]);
            world.rotate_x(std::f32::consts::PI / 2.0);
            sim.set_object_transform_matrix(us, &world);
            sim.set_object_position(us, &world_pos);
            if let Some(missile) = sim.object_mut(us) {
                missile.experience_tracker.experience_sink = self.launcher_id;
            }
            self.is_launched = TRUE;
            if self.data.target_from_directly_above != 0.0 {
                self.reached_intermediate_pos = FALSE;
            }
            let here = position_of(sim, us);
            if let Some(fx) = &self.data.launch_fx {
                sim.trigger_fx_list(fx, &here);
            }
            self.height_at_launch = here.z;
            self.frame_at_launch = sim.frame();
        }

        let mut pos = position_of(sim, us);
        pos.x += self.vel.x;
        pos.y += self.vel.y;
        pos.z += self.vel.z;
        sim.set_object_position(us, &pos);

        if let Some(fx) = &self.data.ignition_fx {
            let here = position_of(sim, us);
            sim.trigger_fx_list(fx, &here);
        }

        self.state = state::ATTACK;
        self.state_timestamp = sim.frame();
        self.is_armed = TRUE;
    }

    /// `doAttack`.
    fn do_attack(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let us = ctx.owner_slot;
        let mut speed = self.data.relative_speed;
        if self.data.target_from_directly_above != 0.0 && self.reached_intermediate_pos != FALSE {
            speed *= STRAIGHT_DOWN_SLOW_FACTOR;
        }

        let Some((obj_pos, current)) = sim
            .object(us)
            .map(|o| (*o.thing.get_position(), *o.thing.get_transform_matrix()))
        else {
            return;
        };
        let mx = if self.no_turn_dist_left > 0.0 {
            current
        } else {
            let goal = if self.reached_intermediate_pos != FALSE {
                self.target_pos
            } else {
                self.intermed_pos
            };
            calc_transform(&obj_pos, &current, &goal, self.data.max_turn_rate)
        };

        let mut true_dir = mx.get_x_vector();
        true_dir.normalize_ww_vector3();

        let damping = self.data.forward_damping;
        self.accel.x = speed * true_dir.x - damping * self.vel.x;
        self.accel.y = speed * true_dir.y - damping * self.vel.y;
        self.accel.z = speed * true_dir.z - damping * self.vel.z;

        self.vel.x += self.accel.x;
        self.vel.y += self.accel.y;
        self.vel.z += self.accel.z;

        let mut pos = obj_pos;

        // The early part of the flight climbs on its own curve and shakes.
        let now = sim.frame();
        let time = self.data.special_speed_time;
        if time > 0 && now <= self.frame_at_launch.wrapping_add(time) {
            let elapsed = now.wrapping_sub(self.frame_at_launch);
            if elapsed < time {
                let time_frac = elapsed as Real / time as Real;
                let mut accel_factor = self.data.special_accel_factor;
                if accel_factor < 0.01 {
                    accel_factor = 0.01;
                }
                let mut new_pos = pos;
                let curve = accel_factor * time_frac;
                new_pos.z = self.height_at_launch
                    + ((curve * curve) / accel_factor) * self.data.special_speed_height;

                self.vel.x = new_pos.x - pos.x;
                self.vel.y = new_pos.y - pos.y;
                self.vel.z = new_pos.z - pos.z;

                if self.data.special_jitter_distance > 0.0 {
                    // Only the drawable shakes; the draws are the logic generator's.
                    sim.rng_logic_real(-1.0, 1.0);
                    sim.rng_logic_real(-1.0, 1.0);
                }
            }
        }

        pos.x += self.vel.x;
        pos.y += self.vel.y;
        pos.z += self.vel.z;

        sim.set_object_transform_matrix(us, &mx);
        sim.set_object_position(us, &pos);
    }

    /// `projectileHandleCollision`.
    fn handle_collision(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        other: Option<ObjectSlot>,
    ) -> Bool {
        if self.is_armed == FALSE {
            return TRUE;
        }
        let other_id = other.and_then(|o| sim.object(o)).map(|o| o.id);
        if other_id == Some(self.launcher_id) {
            return TRUE;
        }
        self.detonate(sim, ctx);
        sim.set_status(ctx.owner_slot, ObjectStatusType::NoCollisions);
        TRUE
    }

    /// `detonate`.
    fn detonate(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        kill_object(
            sim,
            ctx.owner_slot,
            DamageType::Unresistable,
            DeathType::Normal,
        );
        self.state = state::DEAD;
    }

    /// `Object::onCollide(nullptr, ...)` from inside this update. The collide module
    /// of a missile is `PhysicsBehavior`, which asks the projectile interface first;
    /// this module is that interface and always answers `TRUE`. A dispatch cannot
    /// reenter the running module, so the answer is given here.
    fn hit_ground(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let us = ctx.owner_slot;
        let no_collisions = sim
            .object(us)
            .is_none_or(|o| o.status.test(ObjectStatusType::NoCollisions.as_i32()) != FALSE);
        if no_collisions {
            return;
        }
        if physics_update::physics(sim, us).is_some_and(|p| p.has_projectile_update != FALSE) {
            self.handle_collision(sim, ctx, None);
        }
    }

    /// `update`.
    fn tick(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let us = ctx.owner_slot;
        if self.reached_intermediate_pos == FALSE {
            let dist_sqr = sim.partition_distance_squared(
                us,
                None,
                &self.intermed_pos,
                DistanceCalculationType::FromCenter3d,
            );
            let radius = sim
                .object(us)
                .map_or(0.0, |o| o.geometry.get_bounding_sphere_radius());
            if dist_sqr <= radius * radius {
                self.reached_intermediate_pos = TRUE;
                sim.set_object_position(us, &self.intermed_pos);
                let speed = self.vel.length();
                self.vel.x = 0.0;
                self.vel.y = 0.0;
                self.vel.z = -speed * STRAIGHT_DOWN_SLOW_FACTOR;
            }
        }

        let old_pos = position_of(sim, us);
        // Not valid until after the launch.
        let old_pos_valid = self.state == state::ATTACK;

        match self.state {
            state::LAUNCH => self.do_launch(sim, ctx),
            state::ATTACK => self.do_attack(sim, ctx),
            _ => {}
        }

        if self.no_turn_dist_left > 0.0 && old_pos_valid {
            let new_pos = position_of(sim, us);
            let dx = new_pos.x - old_pos.x;
            let dy = new_pos.y - old_pos.y;
            let dz = new_pos.z - old_pos.z;
            self.no_turn_dist_left -= gm_sqrtf(dx * dx + dy * dy + dz * dz);
        }

        if self.state != state::PRELAUNCH
            && self.state != state::DEAD
            && sim.object_is_above_terrain(us) == FALSE
        {
            self.hit_ground(sim, ctx);
        }

        UpdateSleepTime::NONE
    }
}

fn position_of(sim: &dyn SimApi, owner: ObjectSlot) -> Coord3D {
    sim.object(owner)
        .map(|o| *o.thing.get_position())
        .unwrap_or_default()
}

/// `calcTransform`: the transform at `obj_pos` turned toward `goal`, by no more than
/// `max_turn_rate`.
fn calc_transform(
    obj_pos: &Coord3D,
    current: &Matrix3D,
    goal: &Coord3D,
    max_turn_rate: Real,
) -> Matrix3D {
    let obj_dir = Matrix3D::rotate_vector(current, &Coord3D::new(1.0, 0.0, 0.0));
    let mut other_dir = Coord3D::new(goal.x - obj_pos.x, goal.y - obj_pos.y, goal.z - obj_pos.z);
    other_dir.normalize_ww_vector3();

    let mut c = obj_dir.x * other_dir.x + obj_dir.y * other_dir.y + obj_dir.z * other_dir.z;
    if c < -1.0 {
        c = -1.0;
    } else if c > 1.0 {
        c = 1.0;
    }

    let angle = gm_acosf(c);
    let new_dir = if angle.abs() < max_turn_rate {
        other_dir
    } else {
        let mut axis = Coord3D::default();
        Coord3D::cross_product(&obj_dir, &other_dir, &mut axis);
        axis.normalize_ww_vector3();
        Matrix3D::rotate_vector(&axis_rotation(&axis, max_turn_rate), &obj_dir)
    };

    build_transform_matrix(obj_pos, &new_dir)
}

/// `Matrix3D::Set(axis, angle)`.
fn axis_rotation(axis: &Coord3D, angle: Real) -> Matrix3D {
    let c = gm_cosf(angle);
    let s = gm_sinf(angle);
    let a = [axis.x, axis.y, axis.z];
    let mut m = Matrix3D::identity();
    m.rows[0] = [
        a[0] * a[0] + c * (1.0 - a[0] * a[0]),
        a[0] * a[1] * (1.0 - c) - a[2] * s,
        a[2] * a[0] * (1.0 - c) + a[1] * s,
        0.0,
    ];
    m.rows[1] = [
        a[0] * a[1] * (1.0 - c) + a[2] * s,
        a[1] * a[1] + c * (1.0 - a[1] * a[1]),
        a[1] * a[2] * (1.0 - c) - a[0] * s,
        0.0,
    ];
    m.rows[2] = [
        a[2] * a[0] * (1.0 - c) - a[1] * s,
        a[1] * a[2] * (1.0 - c) + a[0] * s,
        a[2] * a[2] + c * (1.0 - a[2] * a[2]),
        0.0,
    ];
    m
}

/// `xferUser` of a four byte enum.
fn xfer_enum(xfer: &mut dyn Xfer, value: &mut Int) -> Result<(), XferError> {
    let mut bytes = value.to_le_bytes();
    xfer.xfer_user(&mut bytes)?;
    *value = Int::from_le_bytes(bytes);
    Ok(())
}

impl BehaviorModule for NeutronMissileUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_construct(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
        self.state_timestamp = sim.frame();
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        xfer_module_version(xfer, 1)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        xfer_enum(xfer, &mut self.state)?;
        xfer.xfer_coord3d(&mut self.target_pos)?;
        xfer.xfer_coord3d(&mut self.intermed_pos)?;
        xfer.xfer_object_id(&mut self.launcher_id)?;
        xfer_enum(xfer, &mut self.attach_wslot)?;
        xfer.xfer_int(&mut self.attach_specific_barrel)?;
        xfer.xfer_coord3d(&mut self.accel)?;
        xfer.xfer_coord3d(&mut self.vel)?;
        xfer.xfer_unsigned_int(&mut self.state_timestamp)?;
        xfer.xfer_bool(&mut self.is_launched)?;
        xfer.xfer_bool(&mut self.is_armed)?;
        xfer.xfer_real(&mut self.no_turn_dist_left)?;
        xfer.xfer_bool(&mut self.reached_intermediate_pos)?;
        xfer.xfer_unsigned_int(&mut self.frame_at_launch)?;
        xfer.xfer_real(&mut self.height_at_launch)?;
        // `RadiusDecal::xferRadiusDecal` writes nothing.
        let mut name = self.exhaust_name.clone();
        xfer.xfer_ascii_string(&mut name)?;
        if xfer.mode() == XferMode::Load {
            self.exhaust_name = name;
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

    fn as_projectile(&self) -> Option<&dyn ProjectileFacet> {
        Some(self)
    }

    fn as_projectile_mut(&mut self) -> Option<&mut dyn ProjectileFacet> {
        Some(self)
    }
}

impl UpdateFacet for NeutronMissileUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        self.tick(sim, ctx)
    }
}

impl DieFacet for NeutronMissileUpdate {
    /// `onDie` only clears the delivery decal.
    fn on_die(
        &mut self,
        _sim: &mut dyn SimApi,
        _ctx: ModuleContext,
        _dmg: &crate::combat::damage::DamageInfo,
    ) {
    }
}

impl ProjectileFacet for NeutronMissileUpdate {
    fn projectile_launch_at_object_or_position(
        &mut self,
        sim: &mut dyn SimApi,
        _ctx: ModuleContext,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        launcher: Option<ObjectSlot>,
        weapon_slot: WeaponSlotType,
        specific_barrel_to_use: Int,
        _detonate_weapon_name: Option<&str>,
        exhaust_sys_name: Option<&str>,
    ) {
        self.launcher_id = launcher
            .and_then(|l| sim.object(l))
            .map_or(ObjectId::INVALID, |o| o.id);
        self.attach_wslot = weapon_slot.as_i32();
        self.attach_specific_barrel = specific_barrel_to_use;
        self.vel = launcher
            .and_then(|l| physics_update::physics(sim, l))
            .map(|p| p.vel)
            .unwrap_or_default();
        self.fire_at(sim, victim, victim_pos, exhaust_sys_name);
    }

    fn projectile_fire_at_object_or_position(
        &mut self,
        sim: &mut dyn SimApi,
        _ctx: ModuleContext,
        victim: Option<ObjectSlot>,
        victim_pos: &Coord3D,
        _detonate_weapon_name: Option<&str>,
        exhaust_sys_name: Option<&str>,
    ) {
        self.fire_at(sim, victim, victim_pos, exhaust_sys_name);
    }

    fn projectile_is_armed(&self) -> Bool {
        self.is_armed
    }

    fn projectile_get_launcher_id(&self) -> ObjectId {
        self.launcher_id
    }

    fn projectile_handle_collision(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        other: Option<ObjectSlot>,
    ) -> Bool {
        self.handle_collision(sim, ctx, other)
    }
}

pub fn create_neutron_missile_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<NeutronMissileUpdateModuleData>()
        .expect("NeutronMissileUpdate data type mismatch")
        .clone();
    Box::new(NeutronMissileUpdate::new(typed))
}

/// The facets of the interfaces `NeutronMissileUpdate` answers.
pub const NEUTRON_MISSILE_FACETS: FacetMask = FacetMask(0x003 | FacetMask::PROJECTILE_UPDATE.0);
