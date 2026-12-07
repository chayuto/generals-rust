//! `PKT-371`: `SpectreGunshipUpdateModuleData` and `SpectreGunshipUpdate`
//! (`SpectreGunshipUpdate.h`, `SpectreGunshipUpdate.cpp`).
//!
//! Packet: `packets/phase5/PKT-371_SpectreGunshipUpdate.md`.
//! Golden test: `crates/zh_logic/tests/updates/golden_spectre_gunship_update.rs`.
//!
//! The radius decals, the sounds and the strafing particles are the client's. A call
//! that would dereference null in the reference (no special power module, no target
//! position) is refused.

use std::any::Any;

use crate::ai::ai::{allow_live_map_enemy, allow_not_stealthed, ATTACK_NEW_TARGET};
use crate::arena::{ModuleContext, ModuleSlot, ObjectSlot};
use crate::combat::locomotor_set::LocomotorSetType;
use crate::modules::behavior::behavior_module::UpdateScheduleTracker;
use crate::modules::module::{
    BehaviorModule, CommandSourceType, ModuleData, SpecialPowerCaller, SpecialPowerUpdateFacet,
    UpdateFacet,
};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{
    ascii, duration, particle_system, real, special_power, weapon,
};
use crate::modules::module_data::{radius_decal, RadiusDecalTemplate};
use crate::modules::update::spectre_gunship_deployment_update::COMMAND_FIRED_BY_SCRIPT;
use crate::object::weapon_fire::create_and_fire_temp_weapon;
use crate::object::weapon_set::CanAttackResult;
use crate::rules::disabled_types::{DisabledMaskType, DisabledType};
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{ObjectShroud, SimApi, SimView};
use crate::spatial::partition_query::DistanceCalculationType;
use zh_common::math::{Coord2D, Coord3D};
use zh_common::types::{
    Bool, Int, NameKeyType, ObjectId, Real, UnsignedInt, UpdateSleepTime, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError};

module_data! {
    /// `SpectreGunshipUpdateModuleData`.
    SpectreGunshipUpdateModuleData = "SpectreGunshipUpdate";
    "SpecialPowerTemplate" => special_power_template: Option<String> = None, special_power;
    "GattlingTemplateName" => gattling_template_name: String = String::new(), ascii;
    "HowitzerFiringRate" => howitzer_firing_rate: UnsignedInt = 10, duration;
    "OrbitTime" => orbit_frames: UnsignedInt = 0, duration;
    "HowitzerFollowLag" => howitzer_follow_lag: UnsignedInt = 0, duration;
    "AttackAreaRadius" => attack_area_radius: Real = 200.0, real;
    "StrafingIncrement" => strafing_increment: Real = 20.0, real;
    "OrbitInsertionSlope" => orbit_insertion_slope: Real = 0.7, real;
    "RandomOffsetForHowitzer" => random_offset_for_howitzer: Real = 20.0, real;
    "TargetingReticleRadius" => targeting_reticle_radius: Real = 25.0, real;
    "GunshipOrbitRadius" => gunship_orbit_radius: Real = 250.0, real;
    "HowitzerWeaponTemplate" => howitzer_weapon: Option<String> = None, weapon;
    "GattlingStrafeFXParticleSystem" => gattling_strafe_fx: Option<String> = None,
        particle_system;
    "AttackAreaDecal" => attack_area_decal: RadiusDecalTemplate = RadiusDecalTemplate::default(),
        radius_decal;
    "TargetingReticleDecal" =>
        targeting_reticle_decal: RadiusDecalTemplate = RadiusDecalTemplate::default(),
        radius_decal;
}

/// `GunshipStatus`.
pub const GUNSHIP_STATUS_INSERTING: Int = 0;
pub const GUNSHIP_STATUS_ORBITING: Int = 1;
pub const GUNSHIP_STATUS_DEPARTING: Int = 2;
pub const GUNSHIP_STATUS_IDLE: Int = 3;

const ORBIT_INSERTION_SLOPE_MAX: Real = 0.8;
const ORBIT_INSERTION_SLOPE_MIN: Real = 0.5;
const LOTS_OF_SHOTS: Int = 9999;

/// `SpectreGunshipUpdate`: the update of the gunship itself.
#[derive(Clone)]
pub struct SpectreGunshipUpdate {
    pub data: SpectreGunshipUpdateModuleData,
    pub schedule: UpdateScheduleTracker,
    /// `m_specialPowerModule`, found when the object is made.
    pub special_power_module: Option<ModuleSlot>,
    pub initial_target_position: Coord3D,
    pub override_target_destination: Coord3D,
    pub satellite_position: Coord3D,
    pub gattling_target_position: Coord3D,
    pub position_to_shoot_at: Coord3D,
    pub status: Int,
    pub ok_to_fire_howitzer_counter: UnsignedInt,
    pub orbit_escape_frame: UnsignedInt,
    pub gattling_id: ObjectId,
}

fn zero() -> Coord3D {
    Coord3D::new(0.0, 0.0, 0.0)
}

fn position(sim: &dyn SimView, object: ObjectSlot) -> Coord3D {
    sim.object(object)
        .map_or_else(zero, |o| *o.thing.get_position())
}

fn has_ai(sim: &dyn SimView, object: ObjectSlot) -> bool {
    sim.object(object).is_some_and(|o| o.ai_slot.is_some())
}

/// The drawable's `clearAndSetModelConditionState` with one flag each.
fn doors(
    sim: &mut dyn SimApi,
    owner: ObjectSlot,
    clear: ModelConditionFlagType,
    set: ModelConditionFlagType,
) {
    let mut clear_mask = ModelConditionFlags::new();
    clear_mask.set(clear.as_i32(), 1);
    let mut set_mask = ModelConditionFlags::new();
    set_mask.set(set.as_i32(), 1);
    sim.clear_and_set_model_condition_flags(owner, &clear_mask, &set_mask);
}

/// A locomotor set the order is flown on, with the tweaks that let the ship leave the map.
fn fly_with(sim: &mut dyn SimApi, owner: ObjectSlot, set: LocomotorSetType) {
    sim.ai_choose_locomotor_set(owner, set);
    sim.set_locomotor_allow_invalid_position(owner, TRUE);
    sim.set_locomotor_ultra_accurate(owner, TRUE);
}

/// `friend_enableAfterburners`, less the sound.
fn enable_afterburners(sim: &mut dyn SimApi, owner: ObjectSlot, enable: bool) {
    if enable {
        sim.set_model_condition_state(owner, ModelConditionFlagType::JetAfterburner);
    } else {
        sim.clear_model_condition_state(owner, ModelConditionFlagType::JetAfterburner);
    }
}

impl SpectreGunshipUpdate {
    pub fn new(data: SpectreGunshipUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            special_power_module: None,
            initial_target_position: zero(),
            override_target_destination: zero(),
            satellite_position: zero(),
            gattling_target_position: zero(),
            position_to_shoot_at: zero(),
            status: GUNSHIP_STATUS_IDLE,
            ok_to_fire_howitzer_counter: 0,
            orbit_escape_frame: 0,
            gattling_id: ObjectId::INVALID,
        }
    }

    /// `cleanUp`: the gattling goes; its id is kept.
    fn clean_up(&self, sim: &mut dyn SimApi) {
        if let Some(gattling) = sim.find_object(self.gattling_id) {
            sim.destroy_object(gattling);
        }
    }

    /// `disengageAndDepartAO`: off the map the way the ship is facing.
    fn disengage_and_depart(&mut self, sim: &mut dyn SimApi, gunship: ObjectSlot) {
        let ai = has_ai(sim, gunship);
        if ai {
            let mut exit = sim
                .object(gunship)
                .map_or_else(zero, |o| o.thing.get_unit_direction_vector_3d());
            let map_size: Real = 99999.0;
            exit.x *= map_size;
            exit.y *= map_size;
            exit.add(&position(sim, gunship));
            sim.ai_move_to_position(gunship, &exit, CommandSourceType::FromAi);
        }
        if let Some(gattling) = sim.find_object(self.gattling_id) {
            sim.set_disabled(gattling, DisabledType::Paralyzed);
        }
        if ai {
            fly_with(sim, gunship, LocomotorSetType::Panic);
        }
        doors(
            sim,
            gunship,
            ModelConditionFlagType::Door1Opening,
            ModelConditionFlagType::Door1Closing,
        );
        enable_afterburners(sim, gunship, true);
        self.clean_up(sim);
    }

    /// `isFairDistanceFromShip`.
    fn is_fair_distance(&self, from: &Coord3D, target: &Coord3D) -> bool {
        let delta = Coord3D::new(from.x - target.x, from.y - target.y, 0.0);
        delta.length() > self.data.gunship_orbit_radius * 0.75
    }

    /// The nearest enemy in the circle that the ship may shoot, sees and is far enough
    /// from.
    fn find_target(
        &self,
        sim: &dyn SimView,
        gunship: ObjectSlot,
        center: &Coord3D,
        radius: Real,
    ) -> Option<ObjectSlot> {
        let player = sim
            .object(gunship)
            .map_or(0, |o| sim.player_index(o.team_id));
        let from = position(sim, gunship);
        let mut filter = |other: ObjectSlot| {
            allow_live_map_enemy(sim, gunship, other)
                && allow_not_stealthed(sim, gunship, other)
                && matches!(
                    sim.able_to_attack_specific_object(
                        gunship,
                        ATTACK_NEW_TARGET,
                        other,
                        CommandSourceType::FromAi,
                    ),
                    CanAttackResult::Possible | CanAttackResult::PossibleAfterMoving
                )
                && sim.object_shroud_status(other, player) == ObjectShroud::Clear
        };
        sim.objects_near_to_far_at(
            center,
            radius,
            DistanceCalculationType::FromBoundingSphere2d,
            &mut filter,
        )
        .into_iter()
        .find(|&other| self.is_fair_distance(&from, &position(sim, other)))
    }

    /// Inserting and orbiting: fly to the next point of the orbit and keep the manual
    /// target inside the attack area.
    fn fly_orbit(&mut self, sim: &mut dyn SimApi, gunship: ObjectSlot) {
        let mut perigee = position(sim, gunship);
        perigee.sub(&self.initial_target_position);
        perigee.z = 0.0;
        let distance_to_target = perigee.length();
        perigee.normalize();

        let apogee = Coord3D::new(-perigee.y, perigee.x, 0.0);

        let slope = self.data.orbit_insertion_slope;
        let floor = if ORBIT_INSERTION_SLOPE_MIN > slope {
            ORBIT_INSERTION_SLOPE_MIN
        } else {
            slope
        };
        let n1 = if ORBIT_INSERTION_SLOPE_MAX < floor {
            ORBIT_INSERTION_SLOPE_MAX
        } else {
            floor
        };
        let n2 = 1.0 - n1;
        let mut declination = Coord3D::new(
            (perigee.x * n1) + (apogee.x * n2),
            (perigee.y * n1) + (apogee.y * n2),
            0.0,
        );
        let orbital_radius = self.data.gunship_orbit_radius;
        declination.x *= orbital_radius;
        declination.y *= orbital_radius;

        self.satellite_position.x = self.initial_target_position.x + declination.x;
        self.satellite_position.y = self.initial_target_position.y + declination.y;

        if has_ai(sim, gunship) {
            let to = self.satellite_position;
            sim.ai_move_to_position(gunship, &to, CommandSourceType::FromAi);
        }

        let constraint = self.data.attack_area_radius - self.data.targeting_reticle_radius;
        let mut delta = self.initial_target_position;
        delta.sub(&self.override_target_destination);
        if delta.length() > constraint {
            delta.normalize();
            delta.x *= constraint;
            delta.y *= constraint;
            self.override_target_destination.x = self.initial_target_position.x - delta.x;
            self.override_target_destination.y = self.initial_target_position.y - delta.y;
        }

        if self.status == GUNSHIP_STATUS_INSERTING && distance_to_target < orbital_radius {
            self.status = GUNSHIP_STATUS_ORBITING;
            self.orbit_escape_frame = sim.frame().wrapping_add(self.data.orbit_frames);
            if let Some(gattling) = sim.find_object(self.gattling_id) {
                sim.clear_disabled(gattling, DisabledType::Paralyzed);
            }
            if has_ai(sim, gunship) {
                fly_with(sim, gunship, LocomotorSetType::Normal);
            }
            doors(
                sim,
                gunship,
                ModelConditionFlagType::Door1Closing,
                ModelConditionFlagType::Door1Opening,
            );
            enable_afterburners(sim, gunship, false);
        }
    }

    /// Choose what to shoot, order the gattling and follow up with the howitzer.
    fn evaluate_targets(
        &mut self,
        sim: &mut dyn SimApi,
        gunship: ObjectSlot,
        gattling: Option<ObjectSlot>,
    ) {
        self.position_to_shoot_at = self.override_target_destination;

        let mut target = self.find_target(
            sim,
            gunship,
            &self.override_target_destination,
            self.data.targeting_reticle_radius,
        );

        // Only a computer player's ship looks over the whole attack area.
        let human = sim
            .object(gunship)
            .is_some_and(|o| sim.player_is_human(o.team_id) != FALSE);
        if !human && target.is_none() {
            target = self.find_target(
                sim,
                gunship,
                &self.initial_target_position,
                self.data.attack_area_radius,
            );
            if let Some(found) = target {
                self.position_to_shoot_at = position(sim, found);
            }
        }

        if let Some(gattling) = gattling.filter(|&g| has_ai(sim, g)) {
            if let Some(victim) = target {
                sim.ai_attack_object(gattling, victim, LOTS_OF_SHOTS, CommandSourceType::FromAi);
            } else {
                let at = self.gattling_target_position;
                sim.ai_attack_position(gattling, &at, LOTS_OF_SHOTS, CommandSourceType::FromAi);
            }
        }

        if self.ok_to_fire_howitzer_counter > self.data.howitzer_follow_lag {
            let weapon = self.data.howitzer_weapon.clone().filter(|name| {
                sim.rules()
                    .weapon_store
                    .find_weapon_template(name)
                    .is_some()
            });
            if let Some(weapon) = weapon {
                // `GameLogicRandomValue` is the integer draw.
                let offset = self.data.random_offset_for_howitzer;
                let (lo, hi) = ((-offset) as Int, offset as Int);
                let base = self.gattling_target_position;
                let x = base.x + sim.rng_logic_int(lo, hi) as Real;
                let y = base.y + sim.rng_logic_int(lo, hi) as Real;
                create_and_fire_temp_weapon(sim, gunship, &weapon, &Coord3D::new(x, y, base.z));
            }
        }
    }

    /// Walk the gattling's aim toward the shooting position while it fires.
    fn strafe(&mut self) {
        let mut delta = self.position_to_shoot_at;
        delta.sub(&self.gattling_target_position);
        let distance = delta.length();
        if distance < self.data.strafing_increment {
            self.gattling_target_position = self.position_to_shoot_at;
            self.ok_to_fire_howitzer_counter = self.ok_to_fire_howitzer_counter.wrapping_add(1);
        } else {
            self.ok_to_fire_howitzer_counter = 0;
            delta.normalize();
            delta.scale(self.data.strafing_increment);
            self.gattling_target_position.add(&delta);
        }
    }

    /// Whether the strafing follows `gattling`. A retail build also wants the strafing
    /// particle system, which the later fix took out of the logic.
    fn gattling_is_firing(&self, sim: &dyn SimView, gattling: Option<ObjectSlot>) -> bool {
        #[cfg(feature = "retail-crc")]
        if self.data.gattling_strafe_fx.is_none() {
            return false;
        }
        gattling
            .and_then(|g| sim.object(g))
            .is_some_and(|o| o.status.test(ObjectStatusType::IsFiringWeapon.as_i32()) != FALSE)
    }
}

/// `TerrainLogic::getExtentIncludingBorder` does not hold the point.
fn is_point_off_map(sim: &dyn SimView, point: &Coord3D) -> bool {
    let region = sim
        .terrain()
        .terrain_logic()
        .map(|t| t.extent_including_border())
        .unwrap_or_else(|| sim.terrain_extent());
    region.contains_within_coord2d(&Coord2D {
        x: point.x,
        y: point.y,
    }) == FALSE
}

impl UpdateFacet for SpectreGunshipUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        let gunship = ctx.owner_slot;
        if sim
            .object(gunship)
            .is_none_or(|o| o.is_effectively_dead() != FALSE)
        {
            return UpdateSleepTime::FOREVER;
        }

        let gattling = sim.find_object(self.gattling_id);

        if self.status == GUNSHIP_STATUS_INSERTING || self.status == GUNSHIP_STATUS_ORBITING {
            self.fly_orbit(sim, gunship);
        }

        if self.status == GUNSHIP_STATUS_ORBITING {
            if sim.frame() >= self.orbit_escape_frame {
                self.clean_up(sim);
                self.status = GUNSHIP_STATUS_DEPARTING;
                self.disengage_and_depart(sim, gunship);
            } else {
                // A zero rate divides as the machine does: the remainder is the frame.
                let frame = sim.frame();
                let remainder = frame
                    .checked_rem(self.data.howitzer_firing_rate)
                    .unwrap_or(frame);
                if (remainder as Real) < 1.0 {
                    self.evaluate_targets(sim, gunship, gattling);
                }
                if self.gattling_is_firing(sim, gattling) {
                    self.strafe();
                }
            }
        } else if self.status == GUNSHIP_STATUS_DEPARTING
            && is_point_off_map(sim, &position(sim, gunship))
        {
            sim.destroy_object(gunship);
            self.status = GUNSHIP_STATUS_IDLE;
            self.clean_up(sim);
        }

        UpdateSleepTime::NONE
    }

    fn disabled_types_to_process(&self) -> DisabledMaskType {
        let mut mask = DisabledMaskType::default();
        for kind in [
            DisabledType::Subdued,
            DisabledType::Underpowered,
            DisabledType::Emp,
            DisabledType::Hacked,
        ] {
            mask.set(kind as i32, 1);
        }
        mask
    }
}

impl SpecialPowerUpdateFacet for SpectreGunshipUpdate {
    fn initiate_intent_to_do_special_power(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        mut caller: SpecialPowerCaller<'_>,
        template_id: UnsignedInt,
        _target_obj: Option<ObjectSlot>,
        target_pos: Option<&Coord3D>,
        command_options: UnsignedInt,
    ) -> Bool {
        let Some(own_module) = self.special_power_module else {
            return FALSE;
        };
        let mut own_template = None;
        caller.with(sim, own_module, &mut |spm, sim, spm_ctx| {
            own_template = Some(spm.get_special_power_id(&*sim, spm_ctx));
        });
        if own_template != Some(template_id) {
            return FALSE;
        }
        let Some(target) = target_pos.copied() else {
            return FALSE;
        };

        if command_options & COMMAND_FIRED_BY_SCRIPT == 0 {
            self.initial_target_position = target;
            self.override_target_destination = target;
            self.gattling_target_position = target;
        } else {
            let now = sim.frame();
            caller.with(sim, own_module, &mut |spm, sim, spm_ctx| {
                spm.set_ready_frame(sim, spm_ctx, now);
            });
            self.initial_target_position = target;
            self.status = GUNSHIP_STATUS_INSERTING;
        }

        let gunship = ctx.owner_slot;
        if has_ai(sim, gunship) {
            fly_with(sim, gunship, LocomotorSetType::Panic);
        }
        doors(
            sim,
            gunship,
            ModelConditionFlagType::Door1Opening,
            ModelConditionFlagType::Door1Closing,
        );
        enable_afterburners(sim, gunship, true);
        self.status = GUNSHIP_STATUS_INSERTING;

        // The gunners aboard hold their fire until the orbit is reached.
        if sim.object_has_contain(gunship) != FALSE {
            let template = sim
                .rules()
                .thing_factory
                .find_template_id(&self.data.gattling_template_name);
            if sim.find_object(self.gattling_id).is_some() {
                self.gattling_id = ObjectId::INVALID;
            }
            let team = sim.object(gunship).map(|o| o.team_id);
            if let (Some(template), Some(team)) = (template, team) {
                let gattling = sim.spawn_object(template, team, zero(), 0.0);
                sim.contain_add(gunship, gattling);
                if let Some(id) = sim.object(gattling).map(|o| o.id) {
                    self.gattling_id = id;
                }
            }
            if let Some(gattling) = sim.find_object(self.gattling_id) {
                sim.set_disabled(gattling, DisabledType::Paralyzed);
            }
        }

        if let Some(module) = sim.find_special_power_module(gunship, template_id) {
            let at = self.initial_target_position;
            caller.with(sim, module, &mut |spm, sim, spm_ctx| {
                spm.mark_special_power_triggered(sim, spm_ctx, Some(&at));
            });
        }
        TRUE
    }

    fn is_active(&self) -> Bool {
        Bool::from(self.status < GUNSHIP_STATUS_DEPARTING)
    }

    fn set_special_power_overridable_destination(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        loc: &Coord3D,
    ) {
        if sim
            .object(ctx.owner_slot)
            .is_some_and(|o| o.is_disabled() == FALSE)
        {
            self.override_target_destination = *loc;
        }
    }

    fn has_overridable_destination_active(&self) -> Bool {
        Bool::from(self.status < GUNSHIP_STATUS_DEPARTING)
    }
}

impl BehaviorModule for SpectreGunshipUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_construct(&mut self, _sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
    }

    fn on_object_created(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let template_id = self
            .data
            .special_power_template
            .as_deref()
            .and_then(|name| {
                sim.rules()
                    .special_power_store
                    .find_special_power_template(name)
                    .map(|t| t.id())
            });
        let Some(template_id) = template_id else {
            return;
        };
        self.special_power_module = sim.find_special_power_module(ctx.owner_slot, template_id);
        self.satellite_position = position(sim, ctx.owner_slot);
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
    }

    /// The `SpecialPowerUpdateModule` version byte is skipped: the reference calls
    /// `UpdateModule::xfer` directly. A version 1 stream, which holds the decals as raw
    /// memory, is refused.
    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let mut version: u8 = 2;
        xfer.xfer_version(&mut version, 2)?;
        if version < 2 {
            return Err(XferError::InvalidData);
        }
        self.schedule.xfer_update_header(xfer, sim)?;
        xfer.xfer_coord3d(&mut self.initial_target_position)?;
        xfer.xfer_coord3d(&mut self.override_target_destination)?;
        xfer.xfer_coord3d(&mut self.satellite_position)?;
        xfer.xfer_int(&mut self.status)?;
        xfer.xfer_unsigned_int(&mut self.orbit_escape_frame)?;
        xfer.xfer_coord3d(&mut self.gattling_target_position)?;
        xfer.xfer_coord3d(&mut self.position_to_shoot_at)?;
        xfer.xfer_unsigned_int(&mut self.ok_to_fire_howitzer_counter)?;
        xfer.xfer_object_id(&mut self.gattling_id)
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

    fn as_special_power_update_mut(&mut self) -> Option<&mut dyn SpecialPowerUpdateFacet> {
        Some(self)
    }
}

pub fn create_spectre_gunship_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<SpectreGunshipUpdateModuleData>()
        .expect("SpectreGunshipUpdate data type mismatch")
        .clone();
    Box::new(SpectreGunshipUpdate::new(typed))
}
