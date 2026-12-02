//! `ParticleSystem` blocks: `ParticleSystemTemplate::m_fieldParseTable`
//! (`vendor/GeneralsX/Core/GameEngine/Source/GameClient/System/ParticleSys.cpp`, line 2912)
//! and `INI::parseParticleSystemDefinition` (`Core/.../Common/INI/INIParticleSys.cpp`).
//!
//! `PARTICLE_USE_XY_ROTATION` is 0 in the reference, so `AngleX/Y` and `AngularRateX/Y`
//! are not tokens. The emission velocity and volume are unions in C++; they are kept as
//! the union's slots so a later token overwrites an earlier one exactly as there.

use zh_common::ini::{GameClientRandomVariable, IniError, IniReader, SEPS_DEFAULT};
use zh_common::math::{Coord3D, RGBColor, PI};
use zh_common::random_value::DistributionType;
use zh_common::types::{Bool, Int, Real, UnsignedInt};

pub const MAX_KEYFRAMES: usize = 8;
const TWO_PI: Real = PI * 2.0;

pub const PARTICLE_PRIORITY_NAMES: [&str; 14] = [
    "NONE",
    "WEAPON_EXPLOSION",
    "SCORCHMARK",
    "DUST_TRAIL",
    "BUILDUP",
    "DEBRIS_TRAIL",
    "UNIT_DAMAGE_FX",
    "DEATH_EXPLOSION",
    "SEMI_CONSTANT",
    "CONSTANT",
    "WEAPON_TRAIL",
    "AREA_EFFECT",
    "CRITICAL",
    "ALWAYS_RENDER",
];
pub const PARTICLE_SHADER_TYPE_NAMES: [&str; 5] =
    ["NONE", "ADDITIVE", "ALPHA", "ALPHA_TEST", "MULTIPLY"];
pub const PARTICLE_TYPE_NAMES: [&str; 6] = [
    "NONE",
    "PARTICLE",
    "DRAWABLE",
    "STREAK",
    "VOLUME_PARTICLE",
    "SMUDGE",
];
pub const EMISSION_VELOCITY_TYPE_NAMES: [&str; 6] = [
    "NONE",
    "ORTHO",
    "SPHERICAL",
    "HEMISPHERICAL",
    "CYLINDRICAL",
    "OUTWARD",
];
pub const EMISSION_VOLUME_TYPE_NAMES: [&str; 6] =
    ["NONE", "POINT", "LINE", "BOX", "SPHERE", "CYLINDER"];
pub const GROUND_ALIGNMENT_TYPE_NAMES: [&str; 3] = ["No", "Yes", "Conforming"];
pub const WIND_MOTION_NAMES: [&str; 4] = ["NONE", "Unused", "PingPong", "Circular"];

/// `ParticleSystemTemplate::RandomKeyframe`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RandomKeyframe {
    pub var: GameClientRandomVariable,
    pub frame: UnsignedInt,
}

/// `RGBColorKeyframe`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RgbColorKeyframe {
    pub color: RGBColor,
    pub frame: UnsignedInt,
}

ini_block! {
    /// `ParticleSystemTemplate`, with the `ParticleSystemInfo` members it fills.
    pub struct ParticleSystemTemplate {
        "Priority" => priority: Int = index(PARTICLE_PRIORITY_NAMES),
        "IsOneShot" => is_one_shot: Bool = bool,
        "Shader" => shader_type: Int = index(PARTICLE_SHADER_TYPE_NAMES),
        "Type" => particle_type: Int = index(PARTICLE_TYPE_NAMES),
        "ParticleName" => particle_type_name: String = string,
        "AngleZ" => angle_z: GameClientRandomVariable = random,
        "AngularRateZ" => angular_rate_z: GameClientRandomVariable = random,
        "AngularDamping" => angular_damping: GameClientRandomVariable = random,
        "VelocityDamping" => vel_damping: GameClientRandomVariable = random,
        "Gravity" => gravity: Real = real,
        "SlaveSystem" => slave_system_name: String = string,
        "SlavePosOffset" => slave_pos_offset: Coord3D = coord3d,
        "PerParticleAttachedSystem" => attached_system_name: String = string,
        "Lifetime" => lifetime: GameClientRandomVariable = random,
        "SystemLifetime" => system_lifetime: UnsignedInt = uint,
        "Size" => start_size: GameClientRandomVariable = random,
        "StartSizeRate" => start_size_rate: GameClientRandomVariable = random,
        "SizeRate" => size_rate: GameClientRandomVariable = random,
        "SizeRateDamping" => size_rate_damping: GameClientRandomVariable = random,
        "VolParticleDepth" => volume_particle_depth: UnsignedInt = uint,
        "ColorScale" => color_scale: GameClientRandomVariable = random,
        "BurstDelay" => burst_delay: GameClientRandomVariable = random,
        "BurstCount" => burst_count: GameClientRandomVariable = random,
        "InitialDelay" => initial_delay: GameClientRandomVariable = random,
        "DriftVelocity" => drift_velocity: Coord3D = coord3d,
        "VelocityType" => emission_velocity_type: Int = index(EMISSION_VELOCITY_TYPE_NAMES),
        "VolumeType" => emission_volume_type: Int = index(EMISSION_VOLUME_TYPE_NAMES),
        "IsHollow" => is_emission_volume_hollow: Bool = bool,
        "IsGroundAligned" => particle_alignment: Int = index(GROUND_ALIGNMENT_TYPE_NAMES),
        "IsEmitAboveGroundOnly" => is_emit_above_ground_only: Bool = bool,
        "IsParticleUpTowardsEmitter" => is_particle_up_towards_emitter: Bool = bool,
        "WindMotion" => wind_motion: Int = index(WIND_MOTION_NAMES),
        "WindAngleChangeMin" => wind_angle_change_min: Real = real,
        "WindAngleChangeMax" => wind_angle_change_max: Real = real,
        "WindPingPongStartAngleMin" => wind_motion_start_angle_min: Real = real,
        "WindPingPongStartAngleMax" => wind_motion_start_angle_max: Real = real,
        "WindPingPongEndAngleMin" => wind_motion_end_angle_min: Real = real,
        "WindPingPongEndAngleMax" => wind_motion_end_angle_max: Real = real;
        alpha_key: [RandomKeyframe; MAX_KEYFRAMES],
        color_key: [RgbColorKeyframe; MAX_KEYFRAMES],
        // `m_emissionVelocity` union: ortho `x,y,z` / spherical `speed` / hemispherical
        // `speed` / cylindrical `radial,normal` / outward `speed,otherSpeed` are slots
        // `[0..3]`, `[0]`, `[0]`, `[0,1]`, `[0,1]`.
        emission_velocity: [GameClientRandomVariable; 3],
        // `m_emissionVolume` union as raw reals: line `start`/`end` are `[0..3]`/`[3..6]`,
        // box `halfSize` `[0..3]`, sphere `radius` `[0]`, cylinder `radius,length` `[0,1]`.
        emission_volume: [Real; 6]
    }
}

impl ParticleSystemTemplate {
    /// `ParticleSystemInfo::ParticleSystemInfo` defaults, which the INI fields overwrite.
    pub fn new() -> Self {
        let mut alpha_key = [RandomKeyframe::default(); MAX_KEYFRAMES];
        for key in &mut alpha_key {
            // `setRange(0, 0)` with its default, uniform, distribution.
            key.var.set_range(0.0, 0.0, DistributionType::Uniform);
        }
        Self {
            alpha_key,
            priority: 1,
            // `ParticleSystemInfo::ParticleSystemInfo`: WIND_MOTION_NOT_USED.
            wind_motion: 1,
            wind_angle_change_min: 0.15,
            wind_angle_change_max: 0.45,
            wind_motion_start_angle_max: PI / 4.0,
            wind_motion_end_angle_min: TWO_PI - (PI / 4.0),
            wind_motion_end_angle_max: TWO_PI,
            ..Self::default()
        }
    }

    /// The tokens outside the `FieldParse` macro table: keyframes and the union members.
    fn parse_special(&mut self, field: &str, ini: &mut IniReader<'_>) -> Result<bool, IniError> {
        let eq = |name: &str| field.eq_ignore_ascii_case(name);
        for i in 0..MAX_KEYFRAMES {
            if eq(&format!("Alpha{}", i + 1)) {
                let low = IniReader::scan_real(ini.next_token(SEPS_DEFAULT)?)?;
                let high = IniReader::scan_real(ini.next_token(SEPS_DEFAULT)?)?;
                let key = &mut self.alpha_key[i];
                key.frame = IniReader::scan_unsigned_int(ini.next_token(SEPS_DEFAULT)?)?;
                key.var.set_range(low, high, DistributionType::Uniform);
                return Ok(true);
            }
            if eq(&format!("Color{}", i + 1)) {
                let key = &mut self.color_key[i];
                ini.parse_rgb_color(&mut key.color)?;
                ini.parse_unsigned_int(&mut key.frame)?;
                return Ok(true);
            }
        }
        let vel = &mut self.emission_velocity;
        let vol = &mut self.emission_volume;
        match () {
            _ if eq("VelOrthoX") => ini.parse_game_client_random_variable(&mut vel[0])?,
            _ if eq("VelOrthoY") => ini.parse_game_client_random_variable(&mut vel[1])?,
            _ if eq("VelOrthoZ") => ini.parse_game_client_random_variable(&mut vel[2])?,
            _ if eq("VelSpherical")
                || eq("VelHemispherical")
                || eq("VelCylindricalRadial")
                || eq("VelOutward") =>
            {
                ini.parse_game_client_random_variable(&mut vel[0])?
            }
            _ if eq("VelCylindricalNormal") || eq("VelOutwardOther") => {
                ini.parse_game_client_random_variable(&mut vel[1])?
            }
            _ if eq("VolLineStart") || eq("VolBoxHalfSize") => {
                let mut c = Coord3D::default();
                ini.parse_coord3d(&mut c)?;
                vol[..3].copy_from_slice(&[c.x, c.y, c.z]);
            }
            _ if eq("VolLineEnd") => {
                let mut c = Coord3D::default();
                ini.parse_coord3d(&mut c)?;
                vol[3..].copy_from_slice(&[c.x, c.y, c.z]);
            }
            _ if eq("VolSphereRadius") || eq("VolCylinderRadius") => ini.parse_real(&mut vol[0])?,
            _ if eq("VolCylinderLength") => ini.parse_real(&mut vol[1])?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The whole block, through its `End`, then `ParticleSystemTemplate::validate`.
    pub fn parse_block(&mut self, ini: &mut IniReader<'_>) -> Result<(), IniError> {
        ini.read_block_fields(|field, ini| {
            if self.parse_special(field, ini)? || self.parse_field(field, ini)? {
                Ok(())
            } else {
                Err(IniError::UnknownToken)
            }
        })?;
        self.validate();
        Ok(())
    }

    /// `ParticleSystemInfo::validate` (`ParticleSys.cpp` line 1190), with
    /// `PRESERVE_RETAIL_PARTICLES` and `ENABLE_TERRAIN_CONFORMING_PARTICLES` both 1.
    pub fn validate(&mut self) {
        const VOLUME_PARTICLE: Int = 4;
        const SMUDGE: Int = 5;
        if self.particle_type == VOLUME_PARTICLE {
            if self.volume_particle_depth == 0 {
                self.volume_particle_depth = 6;
            }
        } else {
            self.volume_particle_depth = 1;
        }
        let smudge_name = self
            .particle_type_name
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case("SMUDGE."));
        if self.particle_type != SMUDGE && smudge_name {
            self.particle_type = SMUDGE;
        }
        // `validateAlphaKeyframes`: a frame must follow its predecessor; the first frame
        // of zero after the first key ends the sequence.
        for i in 1..MAX_KEYFRAMES {
            let curr = self.alpha_key[i].frame;
            if curr == 0 {
                break;
            }
            let prev = self.alpha_key[i - 1].frame;
            if curr <= prev {
                self.alpha_key[i].frame = prev + 1;
            }
        }
    }

    /// Every C++ token, for the corpus report.
    pub fn all_tokens() -> Vec<String> {
        let mut t: Vec<String> = Self::TOKENS.iter().map(|s| (*s).to_owned()).collect();
        for i in 1..=MAX_KEYFRAMES {
            t.push(format!("Alpha{i}"));
            t.push(format!("Color{i}"));
        }
        t
    }
}
