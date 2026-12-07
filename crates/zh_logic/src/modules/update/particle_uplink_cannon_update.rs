//! `PKT-347`: `ParticleUplinkCannonUpdateModuleData` and `ParticleUplinkCannonUpdate`
//! (`ParticleUplinkCannonUpdate.h`, `ParticleUplinkCannonUpdate.cpp`), with the
//! `LaserRadiusUpdate` it keeps a copy of (`LaserUpdate.cpp`).
//!
//! Packet: `packets/phase5/PKT-347_ParticleUplinkCannonUpdate.md`.
//! Golden test: `crates/zh_logic/tests/updates/golden_particle_uplink_cannon_update.rs`.
//!
//! The beams are client drawables. Only whether one exists reaches the logic, so a beam
//! that exists is kept as the id 1; particle system ids stay 0. Sounds are the client's.
//!
//! Not ported: a launch along a waypoint path (the facet passes no waypoint), and so the
//! waypoint advance of the beam; the client bone positions of the connector and the fire
//! bone, which only the save and the launch effect read; the radius taken from the
//! drawable when a save older than version 4 is loaded.

use std::any::Any;

use crate::arena::{ModuleContext, ModuleSlot, ObjectSlot};
use crate::combat::damage::DamageInfo;
use crate::rules::combat_types::{DamageType, DeathType};
use crate::modules::behavior::behavior_module::UpdateScheduleTracker;
use crate::modules::module::{
    BehaviorModule, ModuleData, SpecialPowerCaller, SpecialPowerUpdateFacet, UpdateFacet,
};
use crate::modules::module_data::module_data;
use crate::modules::module_data::parse::{ascii, duration, fx_list, real, special_power, uint};
use crate::modules::module_factory::{LaserDrawModuleData, ModuleParseContext};
use crate::modules::update::spectre_gunship_deployment_update::COMMAND_FIRED_BY_SCRIPT;
use crate::rules::disabled_types::{DisabledMaskType, DisabledType};
use crate::rules::model_state::{ModelConditionFlagType, ModelConditionFlags};
use crate::rules::object_status_types::ObjectStatusType;
use crate::sim::{ObjectShroud, SimApi, SimView};
use zh_common::ini::{IniError, IniReader, DAMAGE_TYPE_NAMES, DEATH_TYPE_NAMES};
use zh_common::math::gamemath::{gm_acosf, gm_sinf, PI, TWO_PI};
use zh_common::math::{gm_sqrtf, Coord3D, Matrix3D};
use zh_common::types::{
    Bool, Int, NameKeyType, Real, UnsignedInt, UpdateSleepTime, XferVersion, FALSE, TRUE,
};
use zh_common::xfer::{Xfer, XferError};

/// `DamageTypeFlags::parseSingleBitFromINI`.
fn damage_type_index(
    v: &mut Int,
    r: &mut IniReader<'_>,
    _: &ModuleParseContext<'_>,
) -> Result<(), IniError> {
    r.parse_index_list(v, &DAMAGE_TYPE_NAMES)
}

fn death_type_index(
    v: &mut Int,
    r: &mut IniReader<'_>,
    _: &ModuleParseContext<'_>,
) -> Result<(), IniError> {
    r.parse_index_list(v, &DEATH_TYPE_NAMES)
}

module_data! {
    /// `ParticleUplinkCannonUpdateModuleData`.
    ParticleUplinkCannonUpdateModuleData = "ParticleUplinkCannonUpdate";
    "SpecialPowerTemplate" => special_power_template: Option<String> = None, special_power;
    "BeginChargeTime" => begin_charge_frames: UnsignedInt = 0, duration;
    "RaiseAntennaTime" => raise_antenna_frames: UnsignedInt = 0, duration;
    "ReadyDelayTime" => ready_delay_frames: UnsignedInt = 0, duration;
    "WidthGrowTime" => width_grow_frames: UnsignedInt = 0, duration;
    "BeamTravelTime" => beam_travel_frames: UnsignedInt = 0, duration;
    "TotalFiringTime" => total_firing_frames: UnsignedInt = 0, duration;
    "RevealRange" => reveal_range: Real = 0.0, real;
    "OuterEffectBoneName" => outer_effect_base_bone_name: String = String::new(), ascii;
    "OuterEffectNumBones" => outer_effect_num_bones: UnsignedInt = 0, uint;
    "OuterNodesLightFlareParticleSystem" =>
        outer_nodes_light_flare: String = String::new(), ascii;
    "OuterNodesMediumFlareParticleSystem" =>
        outer_nodes_medium_flare: String = String::new(), ascii;
    "OuterNodesIntenseFlareParticleSystem" =>
        outer_nodes_intense_flare: String = String::new(), ascii;
    "ConnectorBoneName" => connector_bone_name: String = String::new(), ascii;
    "ConnectorMediumLaserName" => connector_medium_laser_name: String = String::new(), ascii;
    "ConnectorIntenseLaserName" => connector_intense_laser_name: String = String::new(), ascii;
    "ConnectorMediumFlare" => connector_medium_flare: String = String::new(), ascii;
    "ConnectorIntenseFlare" => connector_intense_flare: String = String::new(), ascii;
    "FireBoneName" => fire_bone_name: String = String::new(), ascii;
    "LaserBaseLightFlareParticleSystemName" =>
        laser_base_light_flare: String = String::new(), ascii;
    "LaserBaseMediumFlareParticleSystemName" =>
        laser_base_medium_flare: String = String::new(), ascii;
    "LaserBaseIntenseFlareParticleSystemName" =>
        laser_base_intense_flare: String = String::new(), ascii;
    "ParticleBeamLaserName" => particle_beam_laser_name: String = String::new(), ascii;
    "SwathOfDeathDistance" => swath_of_death_distance: Real = 0.0, real;
    "SwathOfDeathAmplitude" => swath_of_death_amplitude: Real = 0.0, real;
    "TotalScorchMarks" => total_scorch_marks: UnsignedInt = 0, uint;
    "ScorchMarkScalar" => scorch_mark_scalar: Real = 1.0, real;
    "BeamLaunchFX" => beam_launch_fx: Option<String> = None, fx_list;
    "DelayBetweenLaunchFX" => frames_between_launch_fx_refresh: UnsignedInt = 30, duration;
    "GroundHitFX" => ground_hit_fx: Option<String> = None, fx_list;
    "DamagePerSecond" => damage_per_second: Real = 0.0, real;
    "TotalDamagePulses" => total_damage_pulses: UnsignedInt = 0, uint;
    /// `DAMAGE_LASER`.
    "DamageType" => damage_type: Int = 7, damage_type_index;
    /// `DEATH_LASERED`.
    "DeathType" => death_type: Int = 9, death_type_index;
    "DamageRadiusScalar" => damage_radius_scalar: Real = 1.0, real;
    "PoweringUpSoundLoop" => powerup_sound_name: String = String::new(), ascii;
    "UnpackToIdleSoundLoop" => unpack_to_ready_sound_name: String = String::new(), ascii;
    "FiringToPackSoundLoop" => firing_to_idle_sound_name: String = String::new(), ascii;
    "GroundAnnihilationSoundLoop" => annihilation_sound_name: String = String::new(), ascii;
    "DamagePulseRemnantObjectName" =>
        damage_pulse_remnant_object_name: String = String::new(), ascii;
    "ManualDrivingSpeed" => manual_driving_speed: Real = 0.0, real;
    "ManualFastDrivingSpeed" => manual_fast_driving_speed: Real = 0.0, real;
    "DoubleClickToFastDriveDelay" => double_click_to_fast_drive_delay: UnsignedInt = 500,
        duration;
}

/// `MAX_OUTER_NODES`.
pub const MAX_OUTER_NODES: usize = 16;

/// `PUCStatus`.
pub const STATUS_IDLE: Int = 0;
pub const STATUS_CHARGING: Int = 1;
pub const STATUS_PREPARING: Int = 2;
pub const STATUS_ALMOST_READY: Int = 3;
pub const STATUS_READY_TO_FIRE: Int = 4;
pub const STATUS_PREFIRE: Int = 5;
pub const STATUS_FIRING: Int = 6;
pub const STATUS_POSTFIRE: Int = 7;
pub const STATUS_PACKING: Int = 8;

/// `LaserStatus`.
pub const LASERSTATUS_NONE: Int = 0;
pub const LASERSTATUS_BORN: Int = 1;
pub const LASERSTATUS_DECAYING: Int = 2;
pub const LASERSTATUS_DEAD: Int = 3;

/// The radius used while there is no beam to ask.
const DEFAULT_TEMPLATE_LASER_RADIUS: Real = 13.0;
const SCORCH_1: Int = 0;
const SCORCH_4: Int = 3;
const LOGIC_FRAMES_REAL: Real = 30.0;

/// `LaserRadiusUpdate`: how wide a beam is as a fraction of its full width.
#[derive(Clone, Copy, Debug)]
pub struct LaserRadiusUpdate {
    pub widening: Bool,
    pub decaying: Bool,
    pub widen_start_frame: UnsignedInt,
    pub widen_finish_frame: UnsignedInt,
    pub current_width_scalar: Real,
    pub decay_start_frame: UnsignedInt,
    pub decay_finish_frame: UnsignedInt,
}

impl Default for LaserRadiusUpdate {
    fn default() -> Self {
        Self {
            widening: FALSE,
            decaying: FALSE,
            widen_start_frame: 0,
            widen_finish_frame: 0,
            current_width_scalar: 1.0,
            decay_start_frame: 0,
            decay_finish_frame: 0,
        }
    }
}

impl LaserRadiusUpdate {
    /// `initRadius`.
    pub fn init_radius(&mut self, now: UnsignedInt, size_delta_frames: Int) {
        if size_delta_frames > 0 {
            self.widening = TRUE;
            self.widen_start_frame = now;
            self.widen_finish_frame = now.wrapping_add(size_delta_frames as UnsignedInt);
            self.current_width_scalar = 0.0;
        } else if size_delta_frames < 0 {
            self.decaying = TRUE;
            self.decay_start_frame = now;
            self.decay_finish_frame = now.wrapping_sub(size_delta_frames as UnsignedInt);
            self.current_width_scalar = 1.0;
        }
    }

    /// `setDecayFrames`.
    pub fn set_decay_frames(&mut self, now: UnsignedInt, decay_frames: UnsignedInt) {
        if decay_frames > 0 {
            self.decaying = TRUE;
            self.decay_start_frame = now;
            self.decay_finish_frame = now.wrapping_add(decay_frames);
            self.current_width_scalar = 1.0;
        }
    }

    /// `updateRadius`.
    pub fn update_radius(&mut self, now: UnsignedInt) {
        if self.decaying != FALSE {
            let done = now.wrapping_sub(self.decay_start_frame) as Real;
            let span = self.decay_finish_frame.wrapping_sub(self.decay_start_frame) as Real;
            self.current_width_scalar = 1.0 - done / span;
            if self.current_width_scalar <= 0.0 {
                self.current_width_scalar = 0.0;
            }
        } else if self.widening != FALSE {
            let done = now.wrapping_sub(self.widen_start_frame) as Real;
            let span = self.widen_finish_frame.wrapping_sub(self.widen_start_frame) as Real;
            self.current_width_scalar = done / span;
            if self.current_width_scalar >= 1.0 {
                self.current_width_scalar = 1.0;
                self.widening = FALSE;
            }
        }
    }

    pub fn xfer(&mut self, xfer: &mut dyn Xfer) -> Result<(), XferError> {
        xfer.xfer_bool(&mut self.widening)?;
        xfer.xfer_bool(&mut self.decaying)?;
        xfer.xfer_unsigned_int(&mut self.widen_start_frame)?;
        xfer.xfer_unsigned_int(&mut self.widen_finish_frame)?;
        xfer.xfer_real(&mut self.current_width_scalar)?;
        xfer.xfer_unsigned_int(&mut self.decay_start_frame)?;
        xfer.xfer_unsigned_int(&mut self.decay_finish_frame)
    }
}

/// `ParticleUplinkCannonUpdate`.
#[derive(Clone)]
pub struct ParticleUplinkCannonUpdate {
    pub data: ParticleUplinkCannonUpdateModuleData,
    pub schedule: UpdateScheduleTracker,
    /// `m_specialPowerModule`, found when the object is made.
    pub special_power_module: Option<ModuleSlot>,
    pub status: Int,
    pub laser_status: Int,
    pub frames: UnsignedInt,
    pub outer_system_ids: [UnsignedInt; MAX_OUTER_NODES],
    pub laser_beam_ids: [UnsignedInt; MAX_OUTER_NODES],
    pub ground_to_orbit_beam_id: UnsignedInt,
    pub orbit_to_target_beam_id: UnsignedInt,
    pub connector_system_id: UnsignedInt,
    pub laser_base_system_id: UnsignedInt,
    pub outer_node_positions: [Coord3D; MAX_OUTER_NODES],
    pub outer_node_orientations: [Matrix3D; MAX_OUTER_NODES],
    pub connector_node_position: Coord3D,
    pub laser_origin_position: Coord3D,
    pub override_target_destination: Coord3D,
    pub up_bones_cached: Bool,
    pub default_info_cached: Bool,
    pub invalid_settings: Bool,
    pub initial_target_position: Coord3D,
    pub current_target_position: Coord3D,
    pub scorch_marks_made: UnsignedInt,
    pub next_scorch_mark_frame: UnsignedInt,
    pub next_launch_fx_frame: UnsignedInt,
    pub damage_pulses_made: UnsignedInt,
    pub next_damage_pulse_frame: UnsignedInt,
    pub start_attack_frame: UnsignedInt,
    pub start_decay_frame: UnsignedInt,
    pub last_driving_click_frame: UnsignedInt,
    pub second_last_driving_click_frame: UnsignedInt,
    pub manual_target_mode: Bool,
    pub scripted_waypoint_mode: Bool,
    pub next_dest_waypoint_id: UnsignedInt,
    pub orbit_to_target_laser_radius: LaserRadiusUpdate,
    /// Not saved.
    pub client_shrouded_last_frame: Bool,
}

fn zero() -> Coord3D {
    Coord3D::new(0.0, 0.0, 0.0)
}

fn position(sim: &dyn SimView, object: ObjectSlot) -> Coord3D {
    sim.object(object)
        .map_or_else(zero, |o| *o.thing.get_position())
}

/// `Coord3D::normalize`.
fn normalize_3d(v: &mut Coord3D) {
    let length = v.length();
    if length != 0.0 {
        v.x /= length;
        v.y /= length;
        v.z /= length;
    }
}

/// `Vector2::Normalize`.
fn normalize_2d(x: Real, y: Real) -> (Real, Real) {
    let squared = x * x + y * y;
    if squared != 0.0 {
        let inverse = 1.0 / gm_sqrtf(squared);
        (x * inverse, y * inverse)
    } else {
        (x, y)
    }
}

fn flags(of: &[ModelConditionFlagType]) -> ModelConditionFlags {
    let mut mask = ModelConditionFlags::new();
    for kind in of {
        mask.set(kind.as_i32(), 1);
    }
    mask
}

/// Whether `newDrawable` would make a drawable of this name.
fn can_draw(sim: &dyn SimView, name: &str) -> bool {
    !name.is_empty() && sim.rules().thing_factory.find_template(name).is_some()
}

/// `LaserUpdate::getTemplateLaserRadius` of a drawable of this template; `None` when
/// such a drawable has no `LaserUpdate`.
pub fn template_laser_radius(sim: &dyn SimView, name: &str) -> Option<Real> {
    let rules = sim.rules();
    let template = rules.thing_factory.find_template(name)?;
    template
        .get_client_update_module_info()
        .nuggets()
        .iter()
        .find(|n| n.name == "LaserUpdate")?;
    let width = template
        .get_draw_module_info()
        .nuggets()
        .iter()
        .find_map(|n| {
            rules
                .module_data_store
                .get(n.data_id)?
                .as_any()
                .downcast_ref::<LaserDrawModuleData>()
                .map(|d| d.outer_beam_width)
        });
    Some(width.map_or(0.0, |w| w * 0.5))
}

impl ParticleUplinkCannonUpdate {
    pub fn new(data: ParticleUplinkCannonUpdateModuleData) -> Self {
        Self {
            data,
            schedule: UpdateScheduleTracker::new(),
            special_power_module: None,
            status: STATUS_IDLE,
            laser_status: LASERSTATUS_NONE,
            frames: 0,
            outer_system_ids: [0; MAX_OUTER_NODES],
            laser_beam_ids: [0; MAX_OUTER_NODES],
            ground_to_orbit_beam_id: 0,
            orbit_to_target_beam_id: 0,
            connector_system_id: 0,
            laser_base_system_id: 0,
            outer_node_positions: [zero(); MAX_OUTER_NODES],
            outer_node_orientations: [Matrix3D::identity(); MAX_OUTER_NODES],
            connector_node_position: zero(),
            laser_origin_position: zero(),
            override_target_destination: zero(),
            up_bones_cached: FALSE,
            default_info_cached: FALSE,
            invalid_settings: FALSE,
            initial_target_position: zero(),
            current_target_position: zero(),
            scorch_marks_made: 0,
            next_scorch_mark_frame: 0,
            next_launch_fx_frame: 0,
            damage_pulses_made: 0,
            next_damage_pulse_frame: 0,
            start_attack_frame: 0,
            start_decay_frame: 0,
            last_driving_click_frame: 0,
            second_last_driving_click_frame: 0,
            manual_target_mode: FALSE,
            scripted_waypoint_mode: FALSE,
            next_dest_waypoint_id: 0,
            orbit_to_target_laser_radius: LaserRadiusUpdate::default(),
            client_shrouded_last_frame: FALSE,
        }
    }

    fn outer_nodes(&self) -> usize {
        (self.data.outer_effect_num_bones as usize).min(MAX_OUTER_NODES)
    }

    /// `removeAllEffects`: every effect but the beam on the target.
    fn remove_all_effects(&mut self) {
        for i in 0..self.outer_nodes() {
            self.outer_system_ids[i] = 0;
            self.laser_beam_ids[i] = 0;
        }
        self.connector_system_id = 0;
        self.laser_base_system_id = 0;
        self.ground_to_orbit_beam_id = 0;
    }

    /// `killEverything`, less the sounds.
    fn kill_everything(&mut self) {
        self.remove_all_effects();
        self.orbit_to_target_beam_id = 0;
        self.orbit_to_target_laser_radius = LaserRadiusUpdate::default();
    }

    /// `calculateDefaultInformation`: where the outer nodes are.
    fn calculate_default_information(&mut self, sim: &dyn SimView, owner: ObjectSlot) -> bool {
        let wanted = self.data.outer_effect_num_bones;
        let bones = if wanted > 0 && wanted as usize <= MAX_OUTER_NODES {
            sim.pristine_bone_transforms_indexed(
                owner,
                &self.data.outer_effect_base_bone_name,
                1,
                wanted as usize,
            )
        } else {
            Vec::new()
        };
        if bones.len() != wanted as usize {
            self.invalid_settings = TRUE;
            return false;
        }
        let Some(object) = sim.object(owner) else {
            return true;
        };
        for (i, bone) in bones.iter().enumerate() {
            self.laser_beam_ids[i] = 0;
            self.outer_system_ids[i] = 0;
            let at = Coord3D::new(bone.rows[0][3], bone.rows[1][3], bone.rows[2][3]);
            object.thing.convert_bone_pos_to_world_pos(
                Some(&at),
                Some(bone),
                Some(&mut self.outer_node_positions[i]),
                Some(&mut self.outer_node_orientations[i]),
            );
        }
        true
    }

    /// `createConnectorLasers`.
    fn create_connector_lasers(&mut self, sim: &dyn SimView, intense: bool) {
        self.up_bones_cached = TRUE;
        let name = if intense {
            &self.data.connector_intense_laser_name
        } else {
            &self.data.connector_medium_laser_name
        };
        if can_draw(sim, name) {
            for i in 0..self.outer_nodes() {
                self.laser_beam_ids[i] = 1;
            }
        }
    }

    /// `createGroundToOrbitLaser`.
    fn create_ground_to_orbit_laser(&mut self, sim: &dyn SimView) {
        self.ground_to_orbit_beam_id =
            UnsignedInt::from(can_draw(sim, &self.data.particle_beam_laser_name));
    }

    /// `createOrbitToTargetLaser`.
    fn create_orbit_to_target_laser(&mut self, sim: &dyn SimView, growth_frames: UnsignedInt) {
        self.orbit_to_target_beam_id =
            UnsignedInt::from(can_draw(sim, &self.data.particle_beam_laser_name));
        self.orbit_to_target_laser_radius = LaserRadiusUpdate::default();
        self.orbit_to_target_laser_radius
            .init_radius(sim.frame(), growth_frames as Int);
    }

    /// `setLogicalStatus`.
    fn set_logical_status(&mut self, sim: &mut dyn SimApi, owner: ObjectSlot, status: Int) {
        use ModelConditionFlagType as Flag;
        if self.status == status {
            return;
        }
        let change = match status {
            STATUS_IDLE => Some((
                flags(&[Flag::Packing, Flag::Unpacking, Flag::Deployed]),
                flags(&[]),
            )),
            STATUS_PREPARING => Some((
                flags(&[Flag::Packing, Flag::Deployed]),
                flags(&[Flag::Unpacking]),
            )),
            STATUS_ALMOST_READY | STATUS_READY_TO_FIRE | STATUS_FIRING => Some((
                flags(&[Flag::Packing, Flag::Unpacking]),
                flags(&[Flag::Deployed]),
            )),
            STATUS_PACKING => Some((
                flags(&[Flag::Unpacking, Flag::Deployed]),
                flags(&[Flag::Packing]),
            )),
            _ => None,
        };
        if let Some((clear, set)) = change {
            sim.clear_and_set_model_condition_flags(owner, &clear, &set);
        }
        match status {
            STATUS_CHARGING | STATUS_PREPARING | STATUS_ALMOST_READY | STATUS_READY_TO_FIRE => {
                self.laser_status = LASERSTATUS_NONE;
            }
            STATUS_FIRING => self.next_launch_fx_frame = 0,
            _ => {}
        }
        self.status = status;
        self.set_client_status(sim, owner, status);
    }

    /// `setClientStatus`: the effects of a status. The particle systems keep id 0.
    fn set_client_status(&mut self, sim: &dyn SimView, owner: ObjectSlot, status: Int) {
        if self.default_info_cached == FALSE {
            if !self.calculate_default_information(sim, owner) {
                return;
            }
            self.default_info_cached = TRUE;
        }
        self.remove_all_effects();
        match status {
            STATUS_ALMOST_READY | STATUS_READY_TO_FIRE => {
                self.create_connector_lasers(sim, false);
            }
            STATUS_FIRING => {
                self.create_ground_to_orbit_laser(sim);
                self.create_connector_lasers(sim, true);
            }
            STATUS_POSTFIRE => {
                self.create_connector_lasers(sim, false);
                self.create_ground_to_orbit_laser(sim);
            }
            _ => {}
        }
    }

    /// The automatic beam's "S" curve through the target.
    fn swath_position(&mut self, factor: Real, me: &Coord3D) {
        let radians = (factor * TWO_PI) - PI;
        let cx = (factor * self.data.swath_of_death_distance)
            - (self.data.swath_of_death_distance * 0.5);
        let height = gm_sinf(radians);
        let cy = height * self.data.swath_of_death_amplitude;

        let mut to_target = self.initial_target_position;
        to_target.sub(me);
        let mut distance = to_target.length();

        self.current_target_position = Coord3D::new(cx + distance, cy, 0.0);
        distance = self.current_target_position.length();

        let a = normalize_2d(
            self.initial_target_position.x - me.x,
            self.initial_target_position.y - me.y,
        );
        let b = normalize_2d(self.current_target_position.x, self.current_target_position.y);
        let mut dot = a.0 * b.0 + a.1 * b.1;
        dot = if -0.99999 > dot { -0.99999 } else { dot };
        dot = if 0.99999 < dot { 0.99999 } else { dot };
        let mut angle = gm_acosf(dot);
        if a.1 >= 0.0 {
            angle = -angle;
        }

        let mut mtx = Matrix3D::identity();
        mtx.scale(distance);
        mtx.rotate_z(-angle);
        let v = mtx.get_x_vector();
        self.current_target_position.x = me.x + v.x;
        self.current_target_position.y = me.y + v.y;
    }

    /// The driven beam moving towards the clicked spot.
    fn drive_towards_destination(&mut self) {
        let double_click = self
            .last_driving_click_frame
            .wrapping_sub(self.second_last_driving_click_frame)
            < self.data.double_click_to_fast_drive_delay;
        let mut speed = if self.scripted_waypoint_mode != FALSE || double_click {
            self.data.manual_fast_driving_speed
        } else {
            self.data.manual_driving_speed
        };
        speed /= LOGIC_FRAMES_REAL;
        let mut vector = self.override_target_destination;
        vector.sub(&self.current_target_position);
        let distance = vector.length();
        if distance < speed {
            speed = distance;
        }
        normalize_3d(&mut vector);
        vector.scale(speed);
        self.current_target_position.x += vector.x;
        self.current_target_position.y += vector.y;
    }

    /// One frame of the beam on the ground: it moves, scorches, reveals and damages.
    fn fire(
        &mut self,
        sim: &mut dyn SimApi,
        owner: ObjectSlot,
        now: UnsignedInt,
        birth: UnsignedInt,
        death: UnsignedInt,
    ) {
        let me = position(sim, owner);
        if self.manual_target_mode == FALSE && self.scripted_waypoint_mode == FALSE {
            let factor = now.wrapping_sub(birth) as Real / death.wrapping_sub(birth) as Real;
            self.swath_position(factor, &me);
        } else {
            self.drive_towards_destination();
        }
        self.current_target_position.z = sim.terrain().get_ground_height(
            self.current_target_position.x,
            self.current_target_position.y,
            None,
        );

        let mut template_radius = DEFAULT_TEMPLATE_LASER_RADIUS;
        if self.orbit_to_target_beam_id != 0 {
            if let Some(radius) = template_laser_radius(sim, &self.data.particle_beam_laser_name) {
                template_radius = radius;
            }
        }
        self.orbit_to_target_laser_radius.update_radius(now);
        let radius = template_radius * self.orbit_to_target_laser_radius.current_width_scalar;
        let damage_radius = radius * self.data.damage_radius_scalar;
        let scorch_radius = radius * self.data.scorch_mark_scalar;
        let at = self.current_target_position;

        if self.next_scorch_mark_frame <= now {
            self.scorch_marks_made = self.scorch_marks_made.wrapping_add(1);
            let _ = sim.rng_client_int(SCORCH_1, SCORCH_4);
            sim.add_scorch(&at, scorch_radius);
            let factor = self.scorch_marks_made as Real / self.data.total_scorch_marks as Real;
            self.next_scorch_mark_frame =
                (birth as Real + factor * death.wrapping_sub(birth) as Real) as UnsignedInt;
            if let Some(fx) = &self.data.ground_hit_fx {
                sim.trigger_fx_list(fx, &at);
            }
            if let Some(team) = sim.object(owner).map(|o| o.team_id) {
                let mask = sim.player_mask(team);
                sim.temporary_shroud_reveal(&at, self.data.reveal_range, mask);
            }
        }

        if self.next_damage_pulse_frame <= now {
            self.damage_pulses_made = self.damage_pulses_made.wrapping_add(1);
            let seconds = self.data.total_firing_frames as Real / LOGIC_FRAMES_REAL;
            let per_pulse =
                (seconds * self.data.damage_per_second) / self.data.total_damage_pulses as Real;
            let mut damage = DamageInfo::default();
            damage.input.amount = per_pulse;
            damage.input.source_id = sim.object(owner).map(|o| o.id).unwrap_or_default();
            if let Some(kind) = DamageType::from_i32(self.data.damage_type) {
                damage.input.damage_type = kind;
            }
            if let Some(kind) = DeathType::from_i32(self.data.death_type) {
                damage.input.death_type = kind;
            }

            for victim in sim.find_objects_in_range(&at, damage_radius) {
                let alive = sim
                    .object(victim)
                    .is_some_and(|o| o.is_effectively_dead() == FALSE);
                if alive && sim.object(victim).is_some_and(|o| o.body_slot.is_some()) {
                    sim.attempt_damage(victim, &mut damage);
                }
            }

            let remnant = &self.data.damage_pulse_remnant_object_name;
            if !remnant.is_empty() {
                if let Some(team) = sim.object(owner).map(|o| o.team_id) {
                    if let Some(made) = sim.new_object_from_template(remnant, team) {
                        sim.set_object_position(made, &at);
                    }
                }
            }

            let factor = self.damage_pulses_made as Real / self.data.total_damage_pulses as Real;
            self.next_damage_pulse_frame =
                (birth as Real + factor * death.wrapping_sub(birth) as Real) as UnsignedInt;
        }
    }

    /// The part of `update` run while an attack is under way.
    fn run_attack(&mut self, sim: &mut dyn SimApi, owner: ObjectSlot, now: UnsignedInt) {
        if self.start_decay_frame > now {
            let aborted = sim.object(owner).is_some_and(|o| {
                [
                    DisabledType::Underpowered,
                    DisabledType::Emp,
                    DisabledType::Subdued,
                    DisabledType::Hacked,
                ]
                .iter()
                .any(|&kind| o.is_disabled_by_type(kind) != FALSE)
            });
            if aborted {
                self.start_decay_frame = now;
            }
        }
        let grow = self.data.width_grow_frames;
        let travel = self.data.beam_travel_frames;
        let end_decay = self.start_decay_frame.wrapping_add(grow);
        let birth = self.start_attack_frame.wrapping_add(travel);
        let decay_start = self.start_decay_frame.wrapping_add(travel);
        let death = decay_start.wrapping_add(grow);
        match self.laser_status {
            LASERSTATUS_NONE => {
                if birth <= now {
                    self.create_orbit_to_target_laser(sim, grow);
                    self.laser_status = LASERSTATUS_BORN;
                    self.scorch_marks_made = 0;
                    self.next_scorch_mark_frame = now;
                    self.damage_pulses_made = 0;
                    self.next_damage_pulse_frame = now;
                }
            }
            LASERSTATUS_BORN => {
                if decay_start <= now {
                    self.orbit_to_target_laser_radius
                        .set_decay_frames(now, grow);
                    self.laser_status = LASERSTATUS_DECAYING;
                }
            }
            LASERSTATUS_DECAYING => {
                if death <= now {
                    self.orbit_to_target_beam_id = 0;
                    self.orbit_to_target_laser_radius = LaserRadiusUpdate::default();
                    self.laser_status = LASERSTATUS_DEAD;
                    self.start_attack_frame = 0;
                    self.set_logical_status(sim, owner, STATUS_IDLE);
                }
            }
            _ => {}
        }

        if birth <= now && now < death {
            self.fire(sim, owner, now, birth, death);
        }

        let status = if end_decay <= now {
            STATUS_PACKING
        } else if self.start_decay_frame <= now {
            STATUS_POSTFIRE
        } else {
            STATUS_FIRING
        };
        self.set_logical_status(sim, owner, status);
    }

    fn run_update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        if self.invalid_settings != FALSE {
            return;
        }
        let owner = ctx.owner_slot;
        let Some((sold, building, dead)) = sim.object(owner).map(|o| {
            (
                o.status.test(ObjectStatusType::Sold.as_i32()) != FALSE,
                o.status.test(ObjectStatusType::UnderConstruction.as_i32()) != FALSE,
                o.is_effectively_dead() != FALSE,
            )
        }) else {
            return;
        };
        if sold {
            if self.status != STATUS_IDLE {
                self.set_logical_status(sim, owner, STATUS_IDLE);
                self.kill_everything();
            }
            return;
        }
        if building || dead {
            return;
        }
        let now = sim.frame();
        let template = self.template_id(sim);
        let Some((ready, ready_frame)) =
            template.and_then(|t| sim.special_power_module_ready(owner, t))
        else {
            return;
        };
        let ready_at = if ready != FALSE { now } else { ready_frame };
        let almost = ready_at.wrapping_sub(self.data.ready_delay_frames);
        let raise = almost.wrapping_sub(self.data.raise_antenna_frames);
        let charge = raise.wrapping_sub(self.data.begin_charge_frames);

        if self.start_attack_frame != 0 && self.start_attack_frame <= now {
            self.run_attack(sim, owner, now);
        } else if ready_at <= now {
            self.set_logical_status(sim, owner, STATUS_READY_TO_FIRE);
        } else if almost <= now {
            self.set_logical_status(sim, owner, STATUS_ALMOST_READY);
        } else if raise <= now {
            self.set_logical_status(sim, owner, STATUS_PREPARING);
        } else if charge <= now {
            self.set_logical_status(sim, owner, STATUS_CHARGING);
        } else if self.status == STATUS_READY_TO_FIRE {
            // The timer was reset: pack up again.
            self.set_logical_status(sim, owner, STATUS_PACKING);
        }

        if self.status == STATUS_FIRING && self.next_launch_fx_frame <= now {
            if let Some(fx) = &self.data.beam_launch_fx {
                sim.trigger_fx_list(fx, &self.laser_origin_position);
            }
            self.next_launch_fx_frame =
                now.wrapping_add(self.data.frames_between_launch_fx_refresh);
        }

        // A viewer who cannot see the cannon has no effects of it.
        let viewer = sim.local_player_index();
        if viewer >= 0 {
            let shrouded =
                Bool::from(sim.object_shroud_status(owner, viewer) != ObjectShroud::Clear);
            if shrouded != FALSE {
                self.remove_all_effects();
            } else if self.client_shrouded_last_frame != shrouded {
                self.set_client_status(sim, owner, self.status);
            }
            self.client_shrouded_last_frame = shrouded;
        }
    }

    fn template_id(&self, sim: &dyn SimView) -> Option<UnsignedInt> {
        let name = self.data.special_power_template.as_deref()?;
        sim.rules()
            .special_power_store
            .find_special_power_template(name)
            .map(|t| t.id())
    }
}

impl UpdateFacet for ParticleUplinkCannonUpdate {
    fn update(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) -> UpdateSleepTime {
        self.run_update(sim, ctx);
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
            mask.set(kind.as_i32(), 1);
        }
        mask
    }
}

impl SpecialPowerUpdateFacet for ParticleUplinkCannonUpdate {
    fn initiate_intent_to_do_special_power(
        &mut self,
        sim: &mut dyn SimApi,
        ctx: ModuleContext,
        mut caller: SpecialPowerCaller<'_>,
        template_id: UnsignedInt,
        target_obj: Option<ObjectSlot>,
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
        let owner = ctx.owner_slot;

        if command_options & COMMAND_FIRED_BY_SCRIPT == 0 {
            // A player drives the beam.
            let Some(target) = target_pos.copied() else {
                return FALSE;
            };
            self.start_attack_frame = sim.frame();
            self.laser_status = LASERSTATUS_NONE;
            self.manual_target_mode = TRUE;
            if !cfg!(feature = "retail-crc") {
                self.scripted_waypoint_mode = FALSE;
            }
            self.initial_target_position = target;
            self.override_target_destination = target;
            self.current_target_position = target;
        } else {
            // The beam swathes on its own.
            let target = target_pos
                .copied()
                .or_else(|| target_obj.map(|t| position(sim, t)));
            let Some(target) = target else {
                return FALSE;
            };
            if !cfg!(feature = "retail-crc") {
                self.manual_target_mode = FALSE;
                self.scripted_waypoint_mode = FALSE;
            }
            let now = sim.frame();
            self.initial_target_position = target;
            self.start_attack_frame = now.max(1);
            self.laser_status = LASERSTATUS_NONE;
            self.set_logical_status(sim, owner, STATUS_READY_TO_FIRE);
            caller.with(sim, own_module, &mut |spm, sim, spm_ctx| {
                spm.set_ready_frame(sim, spm_ctx, now);
            });
        }

        self.start_decay_frame = self
            .start_attack_frame
            .wrapping_add(self.data.total_firing_frames);

        if let Some(module) = sim.find_special_power_module(owner, template_id) {
            let at = self.initial_target_position;
            caller.with(sim, module, &mut |spm, sim, spm_ctx| {
                spm.mark_special_power_triggered(sim, spm_ctx, Some(&at));
            });
        }
        TRUE
    }

    fn is_active(&self) -> Bool {
        Bool::from(self.status != STATUS_IDLE)
    }

    fn is_power_currently_in_use(
        &self,
        sim: &dyn SimView,
        _command: Option<&crate::rules::command_button::CommandButton>,
    ) -> Bool {
        Bool::from(self.start_attack_frame != 0 && self.start_attack_frame <= sim.frame())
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
            self.manual_target_mode = TRUE;
            self.second_last_driving_click_frame = self.last_driving_click_frame;
            self.last_driving_click_frame = sim.frame();
        }
    }

    fn has_overridable_destination_active(&self) -> Bool {
        Bool::from(matches!(
            self.status,
            STATUS_PREFIRE | STATUS_FIRING | STATUS_POSTFIRE
        ))
    }
}

impl BehaviorModule for ParticleUplinkCannonUpdate {
    fn module_name_key(&self) -> NameKeyType {
        self.data.module_name_key
    }

    fn on_construct(&mut self, _sim: &mut dyn SimApi, ctx: ModuleContext) {
        self.schedule.bind(ctx);
    }

    fn on_object_created(&mut self, sim: &mut dyn SimApi, ctx: ModuleContext) {
        let Some(template_id) = self.template_id(sim) else {
            self.invalid_settings = TRUE;
            return;
        };
        self.special_power_module = sim.find_special_power_module(ctx.owner_slot, template_id);
        self.connector_node_position = position(sim, ctx.owner_slot);
        self.laser_origin_position = position(sim, ctx.owner_slot);
    }

    fn crc(&self, xfer: &mut dyn Xfer) {
        self.schedule.crc(xfer);
    }

    fn xfer(&mut self, xfer: &mut dyn Xfer, sim: &dyn SimView) -> Result<(), XferError> {
        let current: XferVersion = if cfg!(feature = "retail-xfer-save") {
            3
        } else {
            4
        };
        let mut version = current;
        xfer.xfer_version(&mut version, current)?;
        self.schedule.xfer_update_header(xfer, sim)?;
        xfer.xfer_int(&mut self.status)?;
        xfer.xfer_int(&mut self.laser_status)?;
        xfer.xfer_unsigned_int(&mut self.frames)?;
        for id in self
            .outer_system_ids
            .iter_mut()
            .chain(self.laser_beam_ids.iter_mut())
        {
            xfer.xfer_unsigned_int(id)?;
        }
        xfer.xfer_unsigned_int(&mut self.ground_to_orbit_beam_id)?;
        xfer.xfer_unsigned_int(&mut self.orbit_to_target_beam_id)?;
        xfer.xfer_unsigned_int(&mut self.connector_system_id)?;
        xfer.xfer_unsigned_int(&mut self.laser_base_system_id)?;
        for pos in &mut self.outer_node_positions {
            xfer.xfer_coord3d(pos)?;
        }
        for matrix in &mut self.outer_node_orientations {
            for value in matrix.rows.iter_mut().flatten() {
                xfer.xfer_real(value)?;
            }
        }
        xfer.xfer_coord3d(&mut self.connector_node_position)?;
        xfer.xfer_coord3d(&mut self.laser_origin_position)?;
        xfer.xfer_coord3d(&mut self.override_target_destination)?;
        xfer.xfer_bool(&mut self.up_bones_cached)?;
        xfer.xfer_bool(&mut self.default_info_cached)?;
        xfer.xfer_bool(&mut self.invalid_settings)?;
        xfer.xfer_coord3d(&mut self.initial_target_position)?;
        xfer.xfer_coord3d(&mut self.current_target_position)?;
        xfer.xfer_unsigned_int(&mut self.scorch_marks_made)?;
        xfer.xfer_unsigned_int(&mut self.next_scorch_mark_frame)?;
        xfer.xfer_unsigned_int(&mut self.next_launch_fx_frame)?;
        xfer.xfer_unsigned_int(&mut self.damage_pulses_made)?;
        xfer.xfer_unsigned_int(&mut self.next_damage_pulse_frame)?;
        xfer.xfer_unsigned_int(&mut self.start_attack_frame)?;
        if version >= 2 {
            xfer.xfer_unsigned_int(&mut self.start_decay_frame)?;
        } else {
            self.start_decay_frame = self
                .start_attack_frame
                .wrapping_add(self.data.total_firing_frames);
        }
        xfer.xfer_unsigned_int(&mut self.last_driving_click_frame)?;
        xfer.xfer_unsigned_int(&mut self.second_last_driving_click_frame)?;
        if version >= 3 {
            xfer.xfer_bool(&mut self.manual_target_mode)?;
            xfer.xfer_bool(&mut self.scripted_waypoint_mode)?;
            xfer.xfer_unsigned_int(&mut self.next_dest_waypoint_id)?;
        }
        if version >= 4 {
            self.orbit_to_target_laser_radius.xfer(xfer)?;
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

    fn as_special_power_update(&self) -> Option<&dyn SpecialPowerUpdateFacet> {
        Some(self)
    }

    fn as_special_power_update_mut(&mut self) -> Option<&mut dyn SpecialPowerUpdateFacet> {
        Some(self)
    }
}

pub fn create_particle_uplink_cannon_update(
    data: &dyn ModuleData,
    _ctx: ModuleContext,
) -> Box<dyn BehaviorModule> {
    let typed = data
        .as_any()
        .downcast_ref::<ParticleUplinkCannonUpdateModuleData>()
        .expect("ParticleUplinkCannonUpdate data type mismatch")
        .clone();
    Box::new(ParticleUplinkCannonUpdate::new(typed))
}
