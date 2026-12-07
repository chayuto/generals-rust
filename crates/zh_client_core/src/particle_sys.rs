//! `ParticleSystem`, `Particle` and `ParticleSystemManager` simulation, without a device.
//!
//! Source: `vendor/GeneralsX/Core/GameEngine/Source/GameClient/System/ParticleSys.cpp` and
//! `Include/GameClient/ParticleSys.h`. The templates come from
//! `zh_assets::client_ini::ParticleSystemTemplate`. The headless stock engine runs
//! `ParticleSystemManagerDummy`; this is the real manager's logic with the drawing removed.
//!
//! * Oracle: `tests/cpp_harness/gen_particle_sim.cpp` (`docs/golden_vectors/ParticleSim.json`).
//! * Golden test: `crates/zh_client_core/tests/golden_particle_sim.rs` (skips without retail data).
//!
//! Every random draw uses the client stream (`GameClientRandomValue*`), in the order of the
//! C++. `PRESERVE_RETAIL_PARTICLES` and `ENABLE_TERRAIN_CONFORMING_PARTICLES` are 1 in the
//! reference (`GameDefines.h` lines 91 and 193). Not ported: `crc`/`xfer`/`loadPostProcess`
//! (save games), `preloadAssets`, the smudge pass and the per-frame `drawSystems` caller
//! (`TheFramePacer`); a client calls [`ParticleSystemManager::draw`] with its own phase.
//!
//! Three C++ details are kept on purpose:
//! * `computeParticleVelocity`, `computeParticlePosition` and `computePointOnUnitSphere` return
//!   `static` objects shared by all systems, so a case that leaves a component unset keeps the
//!   previous call's value. See [`ParticleSystemManager`] `last_*`.
//! * `removeOldestParticles` returns `countToRemove - count` after the `count--` loop, which
//!   wraps when the loop ends on `count == 0`: `createParticle` then refuses the new particle
//!   even though room was made.
//! * A hollow box emits side 4 and 5 at `x = halfSize.y`.

use std::collections::BTreeMap;

use zh_assets::client_ini::particle::{
    ParticleSystemTemplate, RandomKeyframe, RgbColorKeyframe, MAX_KEYFRAMES,
};
use zh_common::ini::GameClientRandomVariable;
use zh_common::math::{
    gm_acosf, gm_cosf, gm_fabsf, gm_sinf, Coord2D, Coord3D, Matrix3D, RGBColor, PI,
};
use zh_common::random_value::{DistributionType, PrngState};
use zh_common::types::{Bool, Int, Real, UnsignedInt};

const TWO_PI: Real = PI * 2.0;
const MAX_SIZE_BONUS: Real = 50.0;
/// `PRESERVE_RETAIL_PARTICLES` (`GameDefines.h` line 91).
const PRESERVE_RETAIL_PARTICLES: bool = true;
const MINIMUM_CHANGE: Real = 0.005;

pub const INVALID_PARTICLE_SYSTEM_ID: u32 = 0;
/// `ParticlePriorityType`: `PARTICLE_PRIORITY_LOWEST` is 1 and `ALWAYS_RENDER` is 13.
pub const PARTICLE_PRIORITY_LOWEST: Int = 1;
pub const AREA_EFFECT: Int = 11;
pub const ALWAYS_RENDER: Int = 13;
pub const NUM_PARTICLE_PRIORITIES: usize = 14;

// `ParticleShaderType`, `EmissionVelocityType`, `EmissionVolumeType`, `WindMotion`.
pub const SHADER_ADDITIVE: Int = 1;
pub const SHADER_ALPHA: Int = 2;
pub const SHADER_ALPHA_TEST: Int = 3;
pub const SHADER_MULTIPLY: Int = 4;
pub const VEL_ORTHO: Int = 1;
pub const VEL_SPHERICAL: Int = 2;
pub const VEL_HEMISPHERICAL: Int = 3;
pub const VEL_CYLINDRICAL: Int = 4;
pub const VEL_OUTWARD: Int = 5;
pub const VOL_POINT: Int = 1;
pub const VOL_LINE: Int = 2;
pub const VOL_BOX: Int = 3;
pub const VOL_SPHERE: Int = 4;
pub const VOL_CYLINDER: Int = 5;
pub const WIND_MOTION_NOT_USED: Int = 1;
pub const WIND_MOTION_PING_PONG: Int = 2;
pub const WIND_MOTION_CIRCULAR: Int = 3;
pub const PARTICLE_TYPE_SMUDGE: Int = 5;

/// `GameClientRandomVariable::getValue`: a constant needs no draw, uniform draws once and the
/// other distributions are unsupported (0).
pub fn random_variable_value(rng: &mut PrngState, v: &GameClientRandomVariable) -> Real {
    match v.dist_type {
        DistributionType::Constant if v.low == v.high => v.low,
        DistributionType::Constant | DistributionType::Uniform => {
            rng.get_game_client_random_value_real(v.low, v.high)
        }
        _ => 0.0,
    }
}

/// The `cos(angle)` and `sin(angle)` of the emission code are the C library's, not `GameMath`'s
/// (`Cos`/`Sin` in the wind code are). Particles are client-only and outside the CRC, and the
/// oracle matches the platform `cosf`/`sinf` bit for bit, so these two call `std`.
pub(crate) fn platform_cosf(x: Real) -> Real {
    x.cos() // determinism-ok: client-only effect; the reference calls the platform libm here
}

pub(crate) fn platform_sinf(x: Real) -> Real {
    x.sin() // determinism-ok: client-only effect; the reference calls the platform libm here
}

/// `clamp` of `BaseAlgorithm.h`.
fn clamp(lo: Real, val: Real, hi: Real) -> Real {
    if val < lo {
        lo
    } else if val > hi {
        hi
    } else {
        val
    }
}

/// `angleBetween` of `ParticleSys.cpp` line 3814.
fn angle_between(a: &Coord2D, b: &Coord2D) -> Real {
    let length_a = a.length();
    let length_b = b.length();
    if !(length_a != 0.0 && length_b != 0.0) {
        return 0.0;
    }
    let dot = a.x * b.x + a.y * b.y;
    let cos_theta = dot / (length_a * length_b);
    if dot == 0.0 {
        return if b.x > 0.0 { PI } else { 0.0 };
    }
    let theta = gm_acosf(cos_theta);
    if b.x > 0.0 {
        theta
    } else {
        -theta
    }
}

/// `Keyframe`: an alpha value at a frame.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Keyframe {
    pub value: Real,
    pub frame: UnsignedInt,
}

/// `ParticleInfo`: everything a new particle starts with.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ParticleInfo {
    pub vel: Coord3D,
    pub pos: Coord3D,
    pub emitter_pos: Coord3D,
    pub vel_damping: Real,
    pub angle_z: Real,
    pub angular_rate_z: Real,
    pub angular_damping: Real,
    pub lifetime: UnsignedInt,
    pub size: Real,
    pub size_rate: Real,
    pub size_rate_damping: Real,
    pub alpha_key: [Keyframe; MAX_KEYFRAMES],
    pub color_key: [RgbColorKeyframe; MAX_KEYFRAMES],
    pub color_scale: Real,
    pub wind_randomness: Real,
    pub particle_up_towards_emitter: Bool,
}

/// `Particle`.
#[derive(Debug, Clone)]
pub struct Particle {
    pub system: u32,
    pub vel: Coord3D,
    pub pos: Coord3D,
    pub accel: Coord3D,
    pub emitter_pos: Coord3D,
    pub vel_damping: Real,
    pub angle_z: Real,
    pub angular_rate_z: Real,
    pub angular_damping: Real,
    pub lifetime: UnsignedInt,
    pub lifetime_left: UnsignedInt,
    pub create_timestamp: UnsignedInt,
    pub personality: UnsignedInt,
    pub size: Real,
    pub size_rate: Real,
    pub size_rate_damping: Real,
    pub alpha_key: [Keyframe; MAX_KEYFRAMES],
    pub alpha: Real,
    pub alpha_rate: Real,
    pub alpha_target_key: usize,
    pub color_key: [RgbColorKeyframe; MAX_KEYFRAMES],
    pub color: RGBColor,
    pub color_rate: RGBColor,
    pub color_target_key: usize,
    pub color_scale: Real,
    pub wind_randomness: Real,
    pub particle_up_towards_emitter: Bool,
    pub system_under_control: Option<u32>,
    /// The priority list the particle sits in, fixed when it was added (`addParticle`).
    list_priority: usize,
    seq: u64,
}

impl Particle {
    /// `Particle::computeAlphaRate`. A target past the table reads as an unset frame; the C++
    /// reads the member after the table there.
    fn compute_alpha_rate(&mut self) {
        let t = self.alpha_target_key;
        if t >= MAX_KEYFRAMES || self.alpha_key[t].frame == 0 {
            self.alpha_rate = 0.0;
            return;
        }
        let time = self.alpha_key[t]
            .frame
            .wrapping_sub(self.alpha_key[t - 1].frame);
        let delta = self.alpha_key[t].value - self.alpha_key[t - 1].value;
        self.alpha_rate = delta / (time as Real);
    }

    /// `Particle::computeColorRate`.
    fn compute_color_rate(&mut self) {
        let t = self.color_target_key;
        if t >= MAX_KEYFRAMES || self.color_key[t].frame == 0 {
            self.color_rate = RGBColor::default();
            return;
        }
        let time = self.color_key[t]
            .frame
            .wrapping_sub(self.color_key[t - 1].frame) as Real;
        let (a, b) = (self.color_key[t].color, self.color_key[t - 1].color);
        self.color_rate.red = (a.red - b.red) / time;
        self.color_rate.green = (a.green - b.green) / time;
        self.color_rate.blue = (a.blue - b.blue) / time;
    }

    fn new(system: u32, info: &ParticleInfo, frame: UnsignedInt) -> Self {
        let mut p = Particle {
            system,
            vel: info.vel,
            pos: info.pos,
            accel: Coord3D::default(),
            emitter_pos: info.emitter_pos,
            vel_damping: info.vel_damping,
            angle_z: info.angle_z,
            angular_rate_z: info.angular_rate_z,
            angular_damping: info.angular_damping,
            lifetime: info.lifetime,
            lifetime_left: info.lifetime,
            create_timestamp: frame,
            personality: 0,
            size: info.size,
            size_rate: info.size_rate,
            size_rate_damping: info.size_rate_damping,
            alpha_key: info.alpha_key,
            alpha: info.alpha_key[0].value,
            alpha_rate: 0.0,
            alpha_target_key: 0,
            color_key: info.color_key,
            color: info.color_key[0].color,
            color_rate: RGBColor::default(),
            color_target_key: 0,
            color_scale: info.color_scale,
            wind_randomness: info.wind_randomness,
            particle_up_towards_emitter: info.particle_up_towards_emitter,
            system_under_control: None,
            list_priority: 0,
            seq: 0,
        };
        if PRESERVE_RETAIL_PARTICLES {
            p.alpha_target_key = 1;
            p.compute_alpha_rate();
            p.color_target_key = 1;
            p.compute_color_rate();
        }
        p
    }

    /// `Particle::isInvisible`.
    pub fn is_invisible(&self, shader: Int) -> bool {
        match shader {
            SHADER_ADDITIVE => {
                if self.color_target_key >= MAX_KEYFRAMES
                    || self.color_key[self.color_target_key].frame == 0
                {
                    return self.color.red < 0.01
                        && self.color.green < 0.01
                        && self.color.blue < 0.01;
                }
                false
            }
            SHADER_ALPHA => {
                if self.alpha_target_key >= MAX_KEYFRAMES
                    || self.alpha_key[self.alpha_target_key].frame == 0
                {
                    return self.alpha < 0.01;
                }
                false
            }
            SHADER_ALPHA_TEST => false,
            SHADER_MULTIPLY => {
                if self.color_target_key >= MAX_KEYFRAMES
                    || self.color_key[self.color_target_key].frame == 0
                {
                    return self.color.red > 0.99
                        && self.color.green > 0.99
                        && self.color.blue > 0.99;
                }
                false
            }
            _ => true,
        }
    }

    /// `Particle::update`, the logic half. `frame` is `TheGameClient->getFrame()`.
    fn update(&mut self, shader: Int, frame: UnsignedInt) -> bool {
        if self.lifetime_left != 0 {
            self.lifetime_left -= 1;
            if self.lifetime_left == 0 {
                return false;
            }
        }
        self.vel.x += self.accel.x;
        self.vel.y += self.accel.y;
        self.vel.z += self.accel.z;
        self.vel.x *= self.vel_damping;
        self.vel.y *= self.vel_damping;
        self.vel.z *= self.vel_damping;
        self.accel = Coord3D::default();

        let frame_count = frame.wrapping_sub(self.create_timestamp);
        if frame_count == 0 {
            return true;
        }
        self.angular_rate_z *= self.angular_damping;
        self.size_rate *= self.size_rate_damping;

        if shader != SHADER_ADDITIVE {
            if PRESERVE_RETAIL_PARTICLES
                && self.alpha_target_key == 1
                && frame_count == self.alpha_key[1].frame
            {
                self.alpha = self.alpha_key[1].value;
                self.alpha_rate = 0.0;
            }
            let t = self.alpha_target_key;
            if (t < MAX_KEYFRAMES && self.alpha_key[t].frame != 0) || t == 0 {
                if frame_count > self.alpha_key[t].frame {
                    self.alpha_target_key += 1;
                    self.compute_alpha_rate();
                }
            } else {
                self.alpha_rate = 0.0;
            }
        }

        let t = self.color_target_key;
        if (t < MAX_KEYFRAMES && self.color_key[t].frame != 0) || t == 0 {
            if frame_count > self.color_key[t].frame {
                self.color_target_key += 1;
                self.compute_color_rate();
            }
        } else {
            self.color_rate = RGBColor::default();
        }

        !self.is_invisible(shader)
    }
}

/// What the host knows about an attached drawable or object.
#[derive(Debug, Clone, Copy)]
pub struct AttachedState {
    pub transform: Matrix3D,
    pub position: Coord3D,
    pub shrouded: bool,
}

/// The parts of the world a particle system reads: `TheTerrainLogic`, `TheGameLogic` and
/// `TheGameClient` lookups of the C++.
pub trait ParticleHost {
    /// `TheTerrainLogic->getGroundHeight`.
    fn ground_height(&self, _x: Real, _y: Real) -> Real {
        0.0
    }
    /// `TheGameClient->findDrawableByID`; `None` once the drawable is gone.
    fn drawable(&self, _id: u32) -> Option<AttachedState> {
        None
    }
    /// `TheGameLogic->findObjectByID`; the transform is the drawable's when it has one.
    /// `shrouded` is `getShroudedStatus(localPlayerIndex) >= OBJECTSHROUD_FOGGED`.
    fn object(&self, _id: u32, _local_player_index: Int) -> Option<AttachedState> {
        None
    }
}

/// A host with a flat ground at height 0 and no objects.
pub struct NoHost;
impl ParticleHost for NoHost {}

/// The `GlobalData` and `GameLODManager` values the particle code reads.
#[derive(Debug, Clone, Copy)]
pub struct ParticleSettings {
    pub use_fx: bool,
    pub particle_scale: Real,
    pub max_particle_count: Int,
    pub max_field_particle_count: Int,
    /// `GameLODManager::getMinDynamicParticlePriority`.
    pub min_dynamic_particle_priority: Int,
    pub min_dynamic_particle_skip_priority: Int,
    pub dynamic_particle_skip_mask: Int,
    pub num_particle_generations: Int,
}

impl Default for ParticleSettings {
    /// `GlobalData::GlobalData` and `GameLODManager::init` defaults.
    fn default() -> Self {
        Self {
            use_fx: true,
            particle_scale: 1.0,
            max_particle_count: 0,
            max_field_particle_count: 30,
            min_dynamic_particle_priority: PARTICLE_PRIORITY_LOWEST,
            min_dynamic_particle_skip_priority: PARTICLE_PRIORITY_LOWEST,
            dynamic_particle_skip_mask: 0,
            num_particle_generations: 0,
        }
    }
}

impl ParticleSettings {
    /// `GameLODManager::isParticleSkipped`.
    fn is_particle_skipped(&mut self) -> bool {
        self.num_particle_generations = self.num_particle_generations.wrapping_add(1);
        (self.num_particle_generations & self.dynamic_particle_skip_mask)
            != self.dynamic_particle_skip_mask
    }
}

/// `ParticleSystem`: one emitter and the state a template copy gives it.
#[derive(Debug, Clone)]
pub struct ParticleSystem {
    pub id: u32,
    /// The template at creation. Slave promotion rewrites some of its members.
    pub t: ParticleSystemTemplate,
    pub pos: Coord3D,
    pub last_pos: Coord3D,
    pub vel_coeff: Coord3D,
    pub count_coeff: Real,
    pub delay_coeff: Real,
    pub size_coeff: Real,
    pub attached_to_drawable: u32,
    pub attached_to_object: u32,
    pub is_local_identity: bool,
    pub local_transform: Matrix3D,
    pub is_identity: bool,
    pub transform: Matrix3D,
    pub skip_parent_xfrm: bool,
    pub is_first_pos: bool,
    pub is_stopped: bool,
    pub is_destroyed: bool,
    pub is_forever: bool,
    pub system_lifetime_left: UnsignedInt,
    pub burst_delay_left: UnsignedInt,
    pub delay_left: UnsignedInt,
    pub start_timestamp: UnsignedInt,
    pub accumulated_size_bonus: Real,
    pub color_scale: GameClientRandomVariable,
    pub wind_angle: Real,
    pub wind_angle_change: Real,
    pub wind_motion_start_angle: Real,
    pub wind_motion_end_angle: Real,
    pub wind_motion_moving_to_end_angle: bool,
    pub master: Option<u32>,
    pub slave: Option<u32>,
    pub control_particle: Option<usize>,
    pub personality_store: UnsignedInt,
}

impl ParticleSystem {
    /// The position of the local transform (`ParticleSystem::getPosition`).
    pub fn position(&self) -> Coord3D {
        self.local_transform.get_translation()
    }

    /// `ParticleSystem::setPosition`.
    pub fn set_position(&mut self, pos: &Coord3D) {
        self.local_transform.set_x_translation(pos.x);
        self.local_transform.set_y_translation(pos.y);
        self.local_transform.set_z_translation(pos.z);
        self.is_local_identity = false;
    }

    /// `ParticleSystem::setLocalTransform`.
    pub fn set_local_transform(&mut self, m: &Matrix3D) {
        self.local_transform = *m;
        self.is_local_identity = false;
    }

    /// `rotateLocalTransformX`.
    pub fn rotate_local_transform_x(&mut self, x: Real) {
        self.local_transform.rotate_x(x);
        self.is_local_identity = false;
    }

    /// `rotateLocalTransformY`.
    pub fn rotate_local_transform_y(&mut self, y: Real) {
        self.local_transform.rotate_y(y);
        self.is_local_identity = false;
    }

    /// `rotateLocalTransformZ`.
    pub fn rotate_local_transform_z(&mut self, z: Real) {
        self.local_transform.rotate_z(z);
        self.is_local_identity = false;
    }

    /// `ParticleSystemInfo::tintAllColors`: every colour key but the first is scaled by the tint.
    /// `RGBColor::setFromInt` already divides by 255 and the reference divides again, so a tint
    /// darkens the keys far more than its colour alone would; that is kept.
    pub fn tint_all_colors(&mut self, tint: Int) {
        let mut rgb = zh_common::math::RGBColor::default();
        rgb.set_from_int(tint);
        for key in self.t.color_key.iter_mut().skip(1) {
            key.color.red *= rgb.red / 255.0;
            key.color.green *= rgb.green / 255.0;
            key.color.blue *= rgb.blue / 255.0;
        }
    }

    /// `setInitialDelay`.
    pub fn set_initial_delay(&mut self, delay: UnsignedInt) {
        self.delay_left = delay;
    }

    /// `setEmissionVolumeSphereRadius`.
    pub fn set_emission_volume_sphere_radius(&mut self, radius: Real) {
        if self.t.emission_volume_type == VOL_SPHERE {
            self.t.emission_volume[0] = radius;
        }
    }

    /// `setEmissionVolumeCylinderRadius`.
    pub fn set_emission_volume_cylinder_radius(&mut self, radius: Real) {
        if self.t.emission_volume_type == VOL_CYLINDER {
            self.t.emission_volume[0] = radius;
        }
    }

    pub fn attach_to_drawable(&mut self, id: u32) {
        self.attached_to_drawable = id;
        self.attached_to_object = 0;
    }

    pub fn attach_to_object(&mut self, id: u32) {
        self.attached_to_object = id;
        self.attached_to_drawable = 0;
    }

    pub fn start(&mut self) {
        self.is_stopped = false;
    }

    pub fn stop(&mut self) {
        self.is_stopped = true;
    }

    /// `ParticleSystem::applyLocalTransform`.
    fn apply_local_transform(&mut self) {
        if !self.is_local_identity {
            self.transform = self.local_transform;
            self.is_identity = false;
        } else {
            self.is_identity = true;
        }
    }

    /// `ParticleSystem::applyParentTransform`.
    fn apply_parent_transform(&mut self, parent: &Matrix3D) {
        if self.skip_parent_xfrm {
            self.apply_local_transform();
        } else {
            self.transform = if !self.is_local_identity {
                Matrix3D::mul(parent, &self.local_transform)
            } else {
                *parent
            };
            self.is_identity = false;
        }
    }

    /// `ParticleSystem::updateWindMotion`.
    fn update_wind_motion(&mut self, rng: &mut PrngState) {
        match self.t.wind_motion {
            WIND_MOTION_PING_PONG => {
                let start_angle = self.wind_motion_start_angle;
                let end_angle = self.wind_motion_end_angle;
                let total_span = end_angle - start_angle;
                let half_span = total_span / 2.0;
                let diff_from_center = gm_fabsf(half_span - self.wind_angle + start_angle);
                let mut change = (1.0 - (diff_from_center / half_span)) * self.wind_angle_change;
                if change < MINIMUM_CHANGE {
                    change = MINIMUM_CHANGE;
                }
                let t = &self.t;
                let reroll = if self.wind_motion_moving_to_end_angle {
                    self.wind_angle += change;
                    if self.wind_angle >= end_angle {
                        self.wind_motion_moving_to_end_angle = false;
                        true
                    } else {
                        false
                    }
                } else {
                    self.wind_angle -= change;
                    if self.wind_angle <= start_angle {
                        self.wind_motion_moving_to_end_angle = true;
                        true
                    } else {
                        false
                    }
                };
                if reroll {
                    let (cmin, cmax) = (t.wind_angle_change_min, t.wind_angle_change_max);
                    let (smin, smax) =
                        (t.wind_motion_start_angle_min, t.wind_motion_start_angle_max);
                    let (emin, emax) = (t.wind_motion_end_angle_min, t.wind_motion_end_angle_max);
                    self.wind_angle_change = rng.get_game_client_random_value_real(cmin, cmax);
                    self.wind_motion_start_angle =
                        rng.get_game_client_random_value_real(smin, smax);
                    self.wind_motion_end_angle = rng.get_game_client_random_value_real(emin, emax);
                }
            }
            WIND_MOTION_CIRCULAR => {
                if self.wind_angle_change == 0.0 {
                    self.wind_angle_change = rng.get_game_client_random_value_real(
                        self.t.wind_angle_change_min,
                        self.t.wind_angle_change_max,
                    );
                }
                self.wind_angle += self.wind_angle_change;
                if self.wind_angle > TWO_PI {
                    self.wind_angle -= TWO_PI;
                } else if self.wind_angle < 0.0 {
                    self.wind_angle += TWO_PI;
                }
            }
            _ => {}
        }
    }
}

/// The state the C++ keeps in function-level `static`s and the random stream.
#[derive(Debug, Clone, Copy, Default)]
struct Statics {
    last_vel: Coord3D,
    last_pos: Coord3D,
    last_point: Coord3D,
}

/// `ParticleSystemManager`.
#[derive(Debug)]
pub struct ParticleSystemManager {
    templates: BTreeMap<String, ParticleSystemTemplate>,
    systems: BTreeMap<u32, ParticleSystem>,
    /// `m_allParticleSystemList`.
    order: Vec<u32>,
    particles: Vec<Option<Particle>>,
    free: Vec<usize>,
    /// Particles of each system, oldest first (`m_systemParticlesHead..Tail`).
    lists: BTreeMap<u32, BTreeMap<u64, usize>>,
    /// `m_allParticlesHead..Tail` per priority, oldest first.
    by_priority: Vec<BTreeMap<u64, usize>>,
    particle_count: UnsignedInt,
    next_seq: u64,
    unique_system_id: u32,
    drawn_logic_frame_phase: Real,
    local_player_index: Int,
    statics: Statics,
    /// `TheGameClient->getFrame()`.
    pub frame: UnsignedInt,
    /// The client random stream. A client that shares the stream with other code swaps its
    /// `client_seed` in and out around `update`.
    pub rng: PrngState,
    pub settings: ParticleSettings,
}

impl Default for ParticleSystemManager {
    fn default() -> Self {
        Self::new()
    }
}

impl ParticleSystemManager {
    pub fn new() -> Self {
        Self {
            templates: BTreeMap::new(),
            systems: BTreeMap::new(),
            order: Vec::new(),
            particles: Vec::new(),
            free: Vec::new(),
            lists: BTreeMap::new(),
            by_priority: vec![BTreeMap::new(); NUM_PARTICLE_PRIORITIES],
            particle_count: 0,
            next_seq: 0,
            unique_system_id: INVALID_PARTICLE_SYSTEM_ID,
            drawn_logic_frame_phase: 1.0,
            local_player_index: 0,
            statics: Statics::default(),
            frame: 0,
            rng: PrngState::new(),
            settings: ParticleSettings::default(),
        }
    }

    /// `newTemplate`: the C++ map compares names exactly.
    pub fn add_template(&mut self, name: &str, t: ParticleSystemTemplate) {
        self.templates.insert(name.to_owned(), t);
    }

    /// `ParticleSystemManager::reset`: every system and particle goes; the templates stay.
    pub fn reset(&mut self) {
        self.systems.clear();
        self.order.clear();
        self.particles.clear();
        self.free.clear();
        self.lists.clear();
        for l in &mut self.by_priority {
            l.clear();
        }
        self.particle_count = 0;
        self.unique_system_id = INVALID_PARTICLE_SYSTEM_ID;
        self.drawn_logic_frame_phase = 1.0;
    }

    pub fn find_template(&self, name: &str) -> Option<&ParticleSystemTemplate> {
        self.templates.get(name)
    }

    pub fn set_local_player_index(&mut self, index: Int) {
        self.local_player_index = index;
    }

    pub fn particle_count(&self) -> UnsignedInt {
        self.particle_count
    }

    pub fn particle_system_count(&self) -> usize {
        self.order.len()
    }

    pub fn system(&self, id: u32) -> Option<&ParticleSystem> {
        self.systems.get(&id)
    }

    pub fn system_mut(&mut self, id: u32) -> Option<&mut ParticleSystem> {
        self.systems.get_mut(&id)
    }

    /// The system IDs in `m_allParticleSystemList` order.
    pub fn system_ids(&self) -> &[u32] {
        &self.order
    }

    pub fn system_particle_count(&self, id: u32) -> usize {
        self.lists.get(&id).map_or(0, |l| l.len())
    }

    /// The particles of a system, oldest first.
    pub fn particles_of(&self, id: u32) -> impl Iterator<Item = &Particle> + '_ {
        self.lists
            .get(&id)
            .into_iter()
            .flat_map(|l| l.values())
            .filter_map(|&p| self.particles[p].as_ref())
    }

    // --- creation and removal -----------------------------------------------------------------

    /// `createParticleSystem`. The ID is taken before the constructor runs, so a slave created
    /// by it has the next ID and is listed first.
    pub fn create_particle_system(&mut self, name: &str, create_slaves: bool) -> Option<u32> {
        let t = self.find_template(name)?.clone();
        Some(self.create_from_template(&t, create_slaves))
    }

    pub fn create_from_template(&mut self, t: &ParticleSystemTemplate, create_slaves: bool) -> u32 {
        self.unique_system_id += 1;
        let id = self.unique_system_id;
        let rng = &mut self.rng;
        let mut color_scale = GameClientRandomVariable::default();
        color_scale.set_range(
            t.color_scale.low / 255.0,
            t.color_scale.high / 255.0,
            DistributionType::Uniform,
        );
        let delay_left = random_variable_value(rng, &t.initial_delay) as UnsignedInt;
        let wind_motion_start_angle = rng.get_game_client_random_value_real(
            t.wind_motion_start_angle_min,
            t.wind_motion_start_angle_max,
        );
        let wind_motion_end_angle = rng.get_game_client_random_value_real(
            t.wind_motion_end_angle_min,
            t.wind_motion_end_angle_max,
        );
        let wind_angle =
            rng.get_game_client_random_value_real(wind_motion_start_angle, wind_motion_end_angle);
        let mut sys = ParticleSystem {
            id,
            t: t.clone(),
            pos: Coord3D::default(),
            last_pos: Coord3D::default(),
            vel_coeff: Coord3D::new(1.0, 1.0, 1.0),
            count_coeff: 1.0,
            delay_coeff: 1.0,
            size_coeff: 1.0,
            attached_to_drawable: 0,
            attached_to_object: 0,
            is_local_identity: true,
            local_transform: Matrix3D::identity(),
            is_identity: true,
            transform: Matrix3D::identity(),
            skip_parent_xfrm: false,
            is_first_pos: true,
            is_stopped: false,
            is_destroyed: false,
            is_forever: t.system_lifetime == 0,
            system_lifetime_left: t.system_lifetime,
            burst_delay_left: 0,
            delay_left,
            start_timestamp: self.frame,
            accumulated_size_bonus: 0.0,
            color_scale,
            wind_angle,
            wind_angle_change: 0.15,
            wind_motion_start_angle,
            wind_motion_end_angle,
            wind_motion_moving_to_end_angle: true,
            master: None,
            slave: None,
            control_particle: None,
            personality_store: 0,
        };
        sys.t.volume_particle_depth = t.volume_particle_depth;
        if create_slaves && !t.slave_system_name.is_empty() {
            if let Some(slave_t) = self.find_template(&t.slave_system_name).cloned() {
                let slave = self.create_from_template(&slave_t, true);
                sys.slave = Some(slave);
                if let Some(s) = self.systems.get_mut(&slave) {
                    s.master = Some(id);
                }
            }
        }
        self.systems.insert(id, sys);
        self.lists.insert(id, BTreeMap::new());
        self.order.push(id);
        id
    }

    /// `ParticleSystem::destroy`: stop emitting, let the particles die, then go.
    pub fn destroy_system(&mut self, id: u32) {
        let mut next = Some(id);
        while let Some(sid) = next {
            match self.systems.get_mut(&sid) {
                Some(s) => {
                    s.is_destroyed = true;
                    next = s.slave;
                }
                None => break,
            }
        }
    }

    /// `~ParticleSystem`.
    fn delete_system(&mut self, id: u32) {
        let (slave, master, control) = match self.systems.get(&id) {
            Some(s) => (s.slave, s.master, s.control_particle),
            None => return,
        };
        if let Some(sl) = slave {
            if let Some(s) = self.systems.get_mut(&sl) {
                s.master = None;
            }
        }
        if let Some(m) = master {
            if let Some(s) = self.systems.get_mut(&m) {
                s.slave = None;
            }
        }
        while let Some(&pid) = self.lists.get(&id).and_then(|l| l.values().next()) {
            self.delete_particle(pid);
        }
        if let Some(p) = control
            .and_then(|c| self.particles.get_mut(c))
            .and_then(|p| p.as_mut())
        {
            p.system_under_control = None;
        }
        self.systems.remove(&id);
        self.lists.remove(&id);
        self.order.retain(|&s| s != id);
    }

    /// `~Particle`.
    fn delete_particle(&mut self, pid: usize) {
        let Some(p) = self.particles[pid].take() else {
            return;
        };
        self.free.push(pid);
        if let Some(l) = self.lists.get_mut(&p.system) {
            l.remove(&p.seq);
        }
        if let Some(cs) = p.system_under_control {
            if let Some(s) = self.systems.get_mut(&cs) {
                s.control_particle = None;
            }
            self.destroy_system(cs);
        }
        self.by_priority[p.list_priority].remove(&p.seq);
        self.particle_count -= 1;
    }

    /// `ParticleSystemManager::removeOldestParticles`, including its unsigned `count--` loop.
    fn remove_oldest_particles(&mut self, count: UnsignedInt, priority_cap: Int) -> Int {
        let count_to_remove = count as Int;
        let mut count = count;
        loop {
            let c = count;
            count = count.wrapping_sub(1);
            if !(c != 0 && self.particle_count != 0) {
                break;
            }
            let mut i = PARTICLE_PRIORITY_LOWEST;
            while i < priority_cap {
                if let Some((_, &pid)) = self.by_priority[i as usize].iter().next() {
                    self.delete_particle(pid);
                    break;
                }
                i += 1;
            }
        }
        (count_to_remove as UnsignedInt).wrapping_sub(count) as Int
    }

    /// `ParticleSystem::createParticle`. Returns the particle slot.
    #[allow(clippy::too_many_arguments)]
    fn create_particle(
        &mut self,
        sid: u32,
        sys_priority: Int,
        is_field: bool,
        personality_store: &mut UnsignedInt,
        info: &ParticleInfo,
        priority: Int,
        force_create: bool,
    ) -> Option<usize> {
        if !force_create {
            if !self.settings.use_fx {
                return None;
            }
            if priority < self.settings.min_dynamic_particle_priority
                || (priority < self.settings.min_dynamic_particle_skip_priority
                    && self.settings.is_particle_skipped())
            {
                return None;
            }
            if self.system_particle_count(sid) > 0
                && priority == AREA_EFFECT
                && is_field
                && 0 > self.settings.max_field_particle_count
            {
                // `getFieldParticleCount()` is never incremented, so it is 0 and never exceeds
                // the limit unless the limit is negative.
                return None;
            }
            if priority != ALWAYS_RENDER {
                let in_excess = self
                    .particle_count
                    .wrapping_sub(self.settings.max_particle_count as UnsignedInt)
                    as Int;
                if in_excess > 0
                    && self.remove_oldest_particles(in_excess as UnsignedInt, priority) != in_excess
                {
                    return None;
                }
                if self.settings.max_particle_count == 0 {
                    return None;
                }
            }
        }
        let mut p = Particle::new(sid, info, self.frame);
        p.seq = self.next_seq;
        self.next_seq += 1;
        p.list_priority = sys_priority as usize;
        let pid = match self.free.pop() {
            Some(i) => i,
            None => {
                self.particles.push(None);
                self.particles.len() - 1
            }
        };
        self.by_priority[p.list_priority].insert(p.seq, pid);
        self.particle_count += 1;
        let list = self.lists.entry(sid).or_default();
        list.insert(p.seq, pid);
        p.personality = *personality_store;
        *personality_store += 1;
        self.particles[pid] = Some(p);
        Some(pid)
    }

    // --- emission -----------------------------------------------------------------------------

    /// `computePointOnUnitSphere`.
    fn point_on_unit_sphere(&mut self) -> Coord3D {
        loop {
            let rng = &mut self.rng;
            let p = &mut self.statics.last_point;
            p.x = rng.get_game_client_random_value_real(-1.0, 1.0);
            p.y = rng.get_game_client_random_value_real(-1.0, 1.0);
            p.z = rng.get_game_client_random_value_real(-1.0, 1.0);
            if !(p.x == 0.0 && p.y == 0.0 && p.z == 0.0) {
                break;
            }
        }
        self.statics.last_point.normalize();
        self.statics.last_point
    }

    /// `computeParticlePosition`.
    fn compute_particle_position(&mut self, sys: &ParticleSystem) -> Coord3D {
        let t = &sys.t;
        let vol = &t.emission_volume;
        let scale = 0.5 + self.settings.particle_scale / 2.0;
        match t.emission_volume_type {
            VOL_CYLINDER => {
                let angle = self.rng.get_game_client_random_value_real(0.0, 2.0 * PI);
                let radius = if t.is_emission_volume_hollow != 0 {
                    vol[0]
                } else {
                    self.rng.get_game_client_random_value_real(0.0, vol[0])
                };
                self.statics.last_pos.x = radius * platform_cosf(angle);
                self.statics.last_pos.y = radius * platform_sinf(angle);
                let half_length = vol[1] / 2.0;
                self.statics.last_pos.z = self
                    .rng
                    .get_game_client_random_value_real(-half_length, half_length);
            }
            VOL_SPHERE => {
                let radius = if t.is_emission_volume_hollow != 0 {
                    vol[0]
                } else {
                    self.rng.get_game_client_random_value_real(0.0, vol[0])
                };
                let mut p = self.point_on_unit_sphere();
                p.x *= radius;
                p.y *= radius;
                p.z *= radius;
                self.statics.last_pos = p;
            }
            VOL_BOX => {
                let (hx, hy, hz) = (vol[0], vol[1], vol[2]);
                let rng = &mut self.rng;
                let np = &mut self.statics.last_pos;
                if t.is_emission_volume_hollow != 0 {
                    let side = rng.get_game_client_random_value(0, 6);
                    if side % 3 == 0 {
                        np.x = rng.get_game_client_random_value_real(-hx, hx);
                        np.y = rng.get_game_client_random_value_real(-hy, hy);
                        np.z = if side == 0 { -hz } else { hz };
                    } else if side % 3 == 1 {
                        np.y = rng.get_game_client_random_value_real(-hy, hy);
                        np.z = rng.get_game_client_random_value_real(-hz, hz);
                        np.x = if side == 1 { -hx } else { hy };
                    } else {
                        np.x = rng.get_game_client_random_value_real(-hx, hx);
                        np.z = rng.get_game_client_random_value_real(-hz, hz);
                        np.y = if side == 2 { -hy } else { hy };
                    }
                } else {
                    np.x = rng.get_game_client_random_value_real(-hx, hx);
                    np.y = rng.get_game_client_random_value_real(-hy, hy);
                    np.z = rng.get_game_client_random_value_real(-hz, hz);
                }
            }
            VOL_LINE => {
                let delta = Coord3D::new(vol[3] - vol[0], vol[4] - vol[1], vol[5] - vol[2]);
                let tt = self.rng.get_game_client_random_value_real(0.0, 1.0);
                self.statics.last_pos = Coord3D::new(
                    vol[0] + tt * delta.x,
                    vol[1] + tt * delta.y,
                    vol[2] + tt * delta.z,
                );
            }
            _ => self.statics.last_pos = Coord3D::default(),
        }
        let np = &mut self.statics.last_pos;
        np.x *= scale;
        np.y *= scale;
        np.z *= scale;
        *np
    }

    /// `computeParticleVelocity`.
    fn compute_particle_velocity(&mut self, sys: &ParticleSystem, pos: &Coord3D) -> Coord3D {
        let t = &sys.t;
        let ev = &t.emission_velocity;
        match t.emission_velocity_type {
            VEL_ORTHO => {
                let x = random_variable_value(&mut self.rng, &ev[0]);
                let y = random_variable_value(&mut self.rng, &ev[1]);
                let z = random_variable_value(&mut self.rng, &ev[2]);
                self.statics.last_vel = Coord3D::new(x, y, z);
            }
            VEL_CYLINDRICAL => {
                let radial_speed = random_variable_value(&mut self.rng, &ev[0]);
                let angle = self.rng.get_game_client_random_value_real(0.0, 2.0 * PI);
                self.statics.last_vel.x = radial_speed * platform_cosf(angle);
                self.statics.last_vel.y = radial_speed * platform_sinf(angle);
                self.statics.last_vel.z = random_variable_value(&mut self.rng, &ev[1]);
            }
            VEL_OUTWARD => {
                let speed = random_variable_value(&mut self.rng, &ev[0]);
                let other_speed = random_variable_value(&mut self.rng, &ev[1]);
                match t.emission_volume_type {
                    VOL_CYLINDER => {
                        let mut disk = Coord2D::new(pos.x - 0.0, pos.y - 0.0);
                        disk.normalize();
                        self.statics.last_vel.x = speed * disk.x;
                        self.statics.last_vel.y = speed * disk.y;
                        self.statics.last_vel.z = other_speed;
                    }
                    VOL_BOX | VOL_SPHERE => {
                        let mut v = Coord3D::new(pos.x - 0.0, pos.y - 0.0, pos.z - 0.0);
                        v.normalize();
                        v.x *= speed;
                        v.y *= speed;
                        v.z *= speed;
                        self.statics.last_vel = v;
                    }
                    VOL_LINE => {
                        let vol = &t.emission_volume;
                        let mut along =
                            Coord3D::new(vol[3] - vol[0], vol[4] - vol[1], vol[5] - vol[2]);
                        along.normalize();
                        let up0 = Coord3D::new(0.0, 0.0, 1.0);
                        let cross = |a: &Coord3D, b: &Coord3D| {
                            Coord3D::new(
                                a.y * b.z - a.z * b.y,
                                a.z * b.x - a.x * b.z,
                                a.x * b.y - a.y * b.x,
                            )
                        };
                        let perp = cross(&up0, &along);
                        let up = cross(&along, &perp);
                        self.statics.last_vel = Coord3D::new(
                            speed * perp.x + other_speed * up.x,
                            speed * perp.y + other_speed * up.y,
                            speed * perp.z + other_speed * up.z,
                        );
                    }
                    VOL_POINT => {
                        let v = self.point_on_unit_sphere();
                        self.statics.last_vel = Coord3D::new(speed * v.x, speed * v.y, speed * v.z);
                    }
                    _ => {}
                }
            }
            VEL_SPHERICAL => {
                let speed = random_variable_value(&mut self.rng, &ev[0]);
                let v = self.point_on_unit_sphere();
                self.statics.last_vel = Coord3D::new(speed * v.x, speed * v.y, speed * v.z);
            }
            VEL_HEMISPHERICAL => {
                let speed = random_variable_value(&mut self.rng, &ev[0]);
                let mut v;
                loop {
                    v = Coord3D::new(
                        self.rng.get_game_client_random_value_real(-1.0, 1.0),
                        self.rng.get_game_client_random_value_real(-1.0, 1.0),
                        self.rng.get_game_client_random_value_real(0.0, 1.0),
                    );
                    if !(v.x == 0.0 && v.y == 0.0 && v.z == 0.0) {
                        break;
                    }
                }
                v.normalize();
                self.statics.last_vel = Coord3D::new(speed * v.x, speed * v.y, speed * v.z);
            }
            _ => self.statics.last_vel = Coord3D::default(),
        }
        let k = 0.5 + self.settings.particle_scale / 2.0;
        let nv = &mut self.statics.last_vel;
        nv.x *= sys.vel_coeff.x * k;
        nv.y *= sys.vel_coeff.y * k;
        nv.z *= sys.vel_coeff.z * k;
        *nv
    }

    /// `ParticleSystem::generateParticleInfo`; `sys` is the system the particle belongs to.
    fn generate_particle_info(
        &mut self,
        sys: &mut ParticleSystem,
        particle_num: Int,
        particle_count: Int,
    ) -> ParticleInfo {
        let mut info = ParticleInfo::default();
        if particle_count == 0 {
            return info;
        }
        info.pos = self.compute_particle_position(sys);
        info.vel = self.compute_particle_velocity(sys, &info.pos);

        if !sys.is_identity {
            if sys.is_first_pos {
                sys.last_pos = sys.pos;
                sys.is_first_pos = false;
            }
            let frame_delta = Coord3D::new(
                sys.pos.x - sys.last_pos.x,
                sys.pos.y - sys.last_pos.y,
                sys.pos.z - sys.last_pos.z,
            );
            let frame_step = 1.0 - ((particle_num as Real) / (particle_count as Real));
            let adj = Coord3D::new(
                frame_step * frame_delta.x,
                frame_step * frame_delta.y,
                frame_step * frame_delta.z,
            );
            let pr = Matrix3D::transform_vector(&sys.transform, &info.pos);
            info.pos = Coord3D::new(pr.x - adj.x, pr.y - adj.y, pr.z - adj.z);
            info.vel = Matrix3D::rotate_vector(&sys.transform, &info.vel);
        }

        let rng = &mut self.rng;
        let t = &sys.t;
        info.vel_damping = random_variable_value(rng, &t.vel_damping);
        info.angular_damping = random_variable_value(rng, &t.angular_damping);
        info.angle_z = random_variable_value(rng, &t.angle_z);
        info.angular_rate_z = random_variable_value(rng, &t.angular_rate_z);
        info.lifetime = random_variable_value(rng, &t.lifetime) as UnsignedInt;
        let scale = self.settings.particle_scale;
        info.size = random_variable_value(rng, &t.start_size) * sys.size_coeff * scale;
        info.size_rate = random_variable_value(rng, &t.size_rate) * sys.size_coeff * scale;
        info.size_rate_damping = random_variable_value(rng, &t.size_rate_damping);
        info.size += sys.accumulated_size_bonus;
        sys.accumulated_size_bonus += random_variable_value(rng, &t.start_size_rate);
        if sys.accumulated_size_bonus != 0.0 {
            sys.accumulated_size_bonus = if sys.accumulated_size_bonus < MAX_SIZE_BONUS {
                sys.accumulated_size_bonus
            } else {
                MAX_SIZE_BONUS
            };
        }
        for i in 0..MAX_KEYFRAMES {
            let RandomKeyframe { var, frame } = t.alpha_key[i];
            info.alpha_key[i].value = random_variable_value(rng, &var);
            info.alpha_key[i].frame = frame;
            info.color_key[i] = t.color_key[i];
        }
        info.color_scale = random_variable_value(rng, &sys.color_scale);
        let epos = Matrix3D::transform_vector(&sys.transform, &Coord3D::default());
        info.emitter_pos = epos;
        info.particle_up_towards_emitter = t.is_particle_up_towards_emitter;
        info.wind_randomness = rng.get_game_client_random_value_real(0.7, 1.3);
        info
    }

    /// `ParticleSystem::mergeRelatedParticleSystems` with the master and slave taken out of
    /// the map by the caller.
    fn merge_related(
        &mut self,
        master: &mut ParticleSystem,
        slave: &mut ParticleSystem,
        slave_needs_full_promotion: bool,
    ) -> ParticleInfo {
        let mut merge = self.generate_particle_info(master, 1, 1);
        let info = self.generate_particle_info(slave, 1, 1);
        merge.lifetime = info.lifetime;
        merge.size *= info.size;
        merge.size_rate *= info.size_rate;
        merge.size_rate_damping *= info.size_rate_damping;
        merge.angle_z = info.angle_z;
        merge.angular_rate_z = info.angular_rate_z;
        merge.angular_damping = info.angular_damping;
        merge.alpha_key = info.alpha_key;
        merge.color_key = info.color_key;
        merge.color_scale = info.color_scale;
        let off = slave.t.slave_pos_offset;
        merge.pos.x += off.x;
        merge.pos.y += off.y;
        merge.pos.z += off.z;
        if slave_needs_full_promotion {
            let (m, s) = (&master.t, &mut slave.t);
            s.burst_count = m.burst_count;
            s.burst_delay = m.burst_delay;
            s.priority = m.priority;
            s.emission_velocity = m.emission_velocity;
            s.emission_velocity_type = m.emission_velocity_type;
            s.emission_volume = m.emission_volume;
            s.emission_volume_type = m.emission_volume_type;
            s.is_emission_volume_hollow = m.is_emission_volume_hollow;
            let product = |a: &GameClientRandomVariable, b: &GameClientRandomVariable| {
                let mut v = GameClientRandomVariable::default();
                v.set_range(a.low * b.low, a.high * b.high, a.dist_type);
                v
            };
            s.start_size = product(&m.start_size, &s.start_size);
            s.size_rate = product(&m.size_rate, &s.size_rate);
            s.size_rate_damping = product(&m.size_rate_damping, &s.size_rate_damping);
        }
        merge
    }

    // --- per-frame ----------------------------------------------------------------------------

    /// `ParticleSystemManager::update`: finish the render integration of the last logic frame,
    /// then run every system's logic.
    pub fn update(&mut self, host: &dyn ParticleHost) {
        self.complete_logic_frame_draw_update(host);
        // The C++ steps its list iterator before the update, so a system created during
        // the update of the last one is not visited until the next frame.
        let mut i = 0;
        while i < self.order.len() {
            let id = self.order[i];
            let has_next = i + 1 < self.order.len();
            if self.update_system(id, host) {
                i += 1;
            } else {
                self.delete_system(id);
            }
            if !has_next {
                break;
            }
        }
    }

    /// `ParticleSystemManager::draw` with the pacer's phase (0 to 1) of the current logic frame.
    pub fn draw(&mut self, logic_frame_phase: Real, host: &dyn ParticleHost) {
        if logic_frame_phase > self.drawn_logic_frame_phase {
            let time_scale = logic_frame_phase - self.drawn_logic_frame_phase;
            self.draw_systems(time_scale, host);
            self.drawn_logic_frame_phase = logic_frame_phase;
        }
    }

    fn complete_logic_frame_draw_update(&mut self, host: &dyn ParticleHost) {
        let time_scale = 1.0 - self.drawn_logic_frame_phase;
        if time_scale > 0.0 {
            self.draw_systems(time_scale, host);
        }
        self.drawn_logic_frame_phase = 0.0;
    }

    fn draw_systems(&mut self, time_scale: Real, host: &dyn ParticleHost) {
        let ids = self.order.clone();
        for id in ids {
            self.draw_system(id, time_scale, host);
        }
    }

    /// `ParticleSystem::draw` and `Particle::draw` for each of its particles.
    fn draw_system(&mut self, id: u32, time_scale: Real, host: &dyn ParticleHost) {
        if !self.settings.use_fx {
            return;
        }
        let Some(s) = self.systems.get(&id) else {
            return;
        };
        if s.delay_left != 0 {
            return;
        }
        let drift = s.t.drift_velocity;
        let shader = s.t.shader_type;
        let wind_motion = s.t.wind_motion;
        let wind_angle = s.wind_angle;
        let mut system_pos = s.position();
        if wind_motion != WIND_MOTION_NOT_USED {
            if s.attached_to_object != 0 {
                if let Some(o) = host.object(s.attached_to_object, self.local_player_index) {
                    system_pos.x += o.position.x;
                    system_pos.y += o.position.y;
                    system_pos.z += o.position.z;
                }
            } else if s.attached_to_drawable != 0 {
                if let Some(d) = host.drawable(s.attached_to_drawable) {
                    system_pos.x += d.position.x;
                    system_pos.y += d.position.y;
                    system_pos.z += d.position.z;
                }
            }
        }
        let Some(list) = self.lists.get(&id) else {
            return;
        };
        for &pid in list.values() {
            let Some(p) = self.particles[pid].as_mut() else {
                continue;
            };
            p.pos.x += (p.vel.x + drift.x) * time_scale;
            p.pos.y += (p.vel.y + drift.y) * time_scale;
            p.pos.z += (p.vel.z + drift.z) * time_scale;

            if wind_motion != WIND_MOTION_NOT_USED {
                // `Particle::doWindMotion`.
                let v = Coord3D::new(
                    p.pos.x - system_pos.x,
                    p.pos.y - system_pos.y,
                    p.pos.z - system_pos.z,
                );
                let full_force_distance: Real = 75.0;
                let no_force_distance: Real = 200.0;
                let dist = v.length();
                if dist < no_force_distance {
                    let mut strength = 2.0 * p.wind_randomness * time_scale;
                    if dist > full_force_distance {
                        strength *= 1.0
                            - ((dist - full_force_distance)
                                / (no_force_distance - full_force_distance));
                    }
                    p.pos.x += gm_cosf(wind_angle) * strength;
                    p.pos.y += gm_sinf(wind_angle) * strength;
                }
            }

            p.angle_z += p.angular_rate_z * time_scale;
            if p.particle_up_towards_emitter != 0 {
                let up = Coord2D::new(0.0, 1.0);
                let dir = Coord2D::new(p.pos.x - p.emitter_pos.x, p.pos.y - p.emitter_pos.y);
                p.angle_z = angle_between(&up, &dir) + PI;
            }
            p.size += p.size_rate * time_scale;
            if shader != SHADER_ADDITIVE {
                p.alpha += p.alpha_rate * time_scale;
                p.alpha = clamp(0.0, p.alpha, 1.0);
            }
            p.color.red += p.color_rate.red * time_scale;
            p.color.green += p.color_rate.green * time_scale;
            p.color.blue += p.color_rate.blue * time_scale;
            let add = p.color_scale * time_scale;
            p.color.red += add;
            p.color.green += add;
            p.color.blue += add;
            p.color.red = clamp(0.0, p.color.red, 1.0);
            p.color.green = clamp(0.0, p.color.green, 1.0);
            p.color.blue = clamp(0.0, p.color.blue, 1.0);
        }
    }

    /// `ParticleSystem::update`; false when the manager should delete the system.
    fn update_system(&mut self, id: u32, host: &dyn ParticleHost) -> bool {
        if !self.settings.use_fx {
            return false;
        }
        let Some(mut s) = self.systems.remove(&id) else {
            return true;
        };
        let keep = self.update_taken_system(&mut s, host);
        self.systems.insert(id, s);
        keep
    }

    fn update_taken_system(&mut self, s: &mut ParticleSystem, host: &dyn ParticleHost) -> bool {
        let id = s.id;
        if s.delay_left != 0 {
            s.delay_left -= 1;
            if s.delay_left == 0 {
                s.start_timestamp = self.frame;
            }
            return true;
        }
        if s.t.wind_motion != WIND_MOTION_NOT_USED {
            s.update_wind_motion(&mut self.rng);
        }

        // `updateVisibility`.
        let mut shrouded = false;
        if s.attached_to_drawable != 0 {
            match host.drawable(s.attached_to_drawable) {
                Some(d) => shrouded = d.shrouded,
                None => {
                    s.attached_to_drawable = 0;
                    s.is_destroyed = true;
                    if let Some(sl) = s.slave {
                        self.destroy_system(sl);
                    }
                }
            }
        } else if s.attached_to_object != 0 {
            match host.object(s.attached_to_object, self.local_player_index) {
                Some(o) => shrouded = o.shrouded,
                None => {
                    s.attached_to_object = 0;
                    s.is_destroyed = true;
                    if let Some(sl) = s.slave {
                        self.destroy_system(sl);
                    }
                }
            }
        }

        // `updateTransform`.
        let mut applied = false;
        if s.attached_to_drawable != 0 {
            if let Some(d) = host.drawable(s.attached_to_drawable) {
                s.apply_parent_transform(&d.transform);
                s.last_pos = s.pos;
                s.pos = d.position;
                applied = true;
            }
        } else if s.attached_to_object != 0 {
            if let Some(o) = host.object(s.attached_to_object, self.local_player_index) {
                s.apply_parent_transform(&o.transform);
                s.last_pos = s.pos;
                s.pos = o.position;
                applied = true;
            }
        }
        if !applied {
            s.apply_local_transform();
        }
        if let Some(cp) = s.control_particle {
            if let Some(Some(p)) = self.particles.get(cp) {
                let c = p.pos;
                s.transform.set_x_translation(c.x);
                s.transform.set_y_translation(c.y);
                s.transform.set_z_translation(c.z);
                s.is_identity = false;
                s.last_pos = s.pos;
                s.pos = c;
            }
        }

        // Emission.
        let emitting = !s.is_destroyed
            && (s.is_forever || s.system_lifetime_left > 0)
            && !shrouded
            && !s.is_stopped
            && s.master.is_none();
        if emitting {
            if s.burst_delay_left == 0 {
                let priority = s.t.priority;
                let mut count = random_variable_value(&mut self.rng, &s.t.burst_count) as Int;
                count = ((count as Real) * s.count_coeff) as Int;
                for i in 0..count {
                    let info = self.generate_particle_info(s, i, count);
                    if s.t.is_emit_above_ground_only == 0
                        || info.pos.z >= host.ground_height(info.pos.x, info.pos.y)
                    {
                        let is_field = s.t.particle_alignment != 0;
                        let Some(pid) = self.create_particle(
                            id,
                            s.t.priority,
                            is_field,
                            &mut s.personality_store,
                            &info,
                            priority,
                            false,
                        ) else {
                            continue;
                        };
                        if !s.t.attached_system_name.is_empty() {
                            if let Some(tmp) =
                                self.find_template(&s.t.attached_system_name).cloned()
                            {
                                let sys = self.create_from_template(&tmp, true);
                                if let Some(ns) = self.systems.get_mut(&sys) {
                                    ns.control_particle = Some(pid);
                                }
                                if let Some(p) = self.particles[pid].as_mut() {
                                    p.system_under_control = Some(sys);
                                }
                            }
                        }
                        if let Some(slave_id) = s.slave {
                            if let Some(mut slave) = self.systems.remove(&slave_id) {
                                let merge = self.merge_related(s, &mut slave, false);
                                let is_field = slave.t.particle_alignment != 0;
                                let _ = self.create_particle(
                                    slave_id,
                                    slave.t.priority,
                                    is_field,
                                    &mut slave.personality_store,
                                    &merge,
                                    priority,
                                    false,
                                );
                                self.systems.insert(slave_id, slave);
                            }
                        }
                    }
                }
                s.burst_delay_left =
                    random_variable_value(&mut self.rng, &s.t.burst_delay) as UnsignedInt;
                s.burst_delay_left = ((s.burst_delay_left as Real) * s.delay_coeff) as UnsignedInt;
            } else {
                s.burst_delay_left -= 1;
            }
        }

        // The particles.
        let shader = s.t.shader_type;
        let gravity = s.t.gravity;
        let ids: Vec<usize> = self
            .lists
            .get(&id)
            .map(|l| l.values().copied().collect())
            .unwrap_or_default();
        for pid in ids {
            let frame = self.frame;
            let Some(p) = self.particles[pid].as_mut() else {
                continue;
            };
            if gravity != 0.0 {
                p.accel.z += gravity;
            }
            if !p.update(shader, frame) {
                self.delete_particle(pid);
            }
        }

        if s.is_destroyed && self.system_particle_count(id) == 0 {
            if let Some(sl) = s.slave {
                if self.systems.get(&sl).is_some_and(|x| !x.is_forever) {
                    return true;
                }
            }
            return false;
        }
        if !s.is_forever {
            if s.system_lifetime_left != 0 {
                s.system_lifetime_left -= 1;
            }
            if self.system_particle_count(id) != 0 {
                return true;
            }
            if s.system_lifetime_left == 0 {
                let slave_finite = s
                    .slave
                    .and_then(|sl| self.systems.get(&sl))
                    .is_some_and(|x| !x.is_forever);
                if slave_finite {
                    s.is_destroyed = true;
                } else {
                    return false;
                }
            }
        }
        true
    }
}
