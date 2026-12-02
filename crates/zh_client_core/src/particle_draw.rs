//! What the renderer needs from the particle state: the per-system point buffers that
//! `W3DParticleSystemManager::doParticles` fills
//! (`vendor/GeneralsX/Core/GameEngineDevice/Source/W3DDevice/GameClient/W3DParticleSys.cpp`
//! line 114), without the camera culling, the terrain bounding box or the batching by texture.
//!
//! A system that uses drawables is skipped (its particles are `Drawable`s of the host) and so
//! is one without particles. Each point is the particle's position, size, colour and alpha,
//! and its angle as the byte `(uint8)(angle * 255 / 2pi)` (a negative angle saturates to 0,
//! where the C++ cast is undefined). The shader is the template's `ParticleShaderType`; the
//! host maps it to a blend mode with [`blend_for_shader`].
//!
//! This has unit tests only: it is a copy of state into arrays. The drawing it feeds is
//! `zh_render::particles`, with an image regression test.

use zh_common::math::{Coord3D, PI};
use zh_common::types::{Int, Real, UnsignedInt};

use crate::particle_sys::{
    ParticleSystemManager, SHADER_ADDITIVE, SHADER_ALPHA, SHADER_ALPHA_TEST, SHADER_MULTIPLY,
};

/// `ParticleType`: `PARTICLE` 1, `DRAWABLE` 2, `STREAK` 3, `VOLUME_PARTICLE` 4, `SMUDGE` 5.
pub const PARTICLE_TYPE_DRAWABLE: Int = 2;
pub const PARTICLE_TYPE_STREAK: Int = 3;
pub const PARTICLE_TYPE_VOLUME: Int = 4;
pub const PARTICLE_TYPE_SMUDGE: Int = 5;

/// The blend the shader presets give: `_PresetAdditiveSpriteShader`, `_PresetAlphaSpriteShader`,
/// `_PresetATestSpriteShader` and `_PresetMultiplicativeSpriteShader`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticleBlend {
    /// `src + dest`; the particle's alpha is not applied (its colour carries the fade).
    Additive,
    /// `src * alpha + dest * (1 - alpha)`.
    Alpha,
    /// Alpha blended with a test that discards low alpha.
    AlphaTest,
    /// `src * dest`.
    Multiply,
}

/// `ParticleShaderType` to a blend; `None` for an invalid shader, which the C++ does not draw.
pub fn blend_for_shader(shader: Int) -> Option<ParticleBlend> {
    match shader {
        SHADER_ADDITIVE => Some(ParticleBlend::Additive),
        SHADER_ALPHA => Some(ParticleBlend::Alpha),
        SHADER_ALPHA_TEST => Some(ParticleBlend::AlphaTest),
        SHADER_MULTIPLY => Some(ParticleBlend::Multiply),
        _ => None,
    }
}

/// One entry of the position, size, RGBA, angle and personality arrays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticlePoint {
    pub pos: Coord3D,
    pub size: Real,
    pub rgba: [Real; 4],
    pub angle: u8,
    pub personality: UnsignedInt,
}

/// The points of one system with how to draw them.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleBatch {
    pub system: u32,
    pub shader: Int,
    pub blend: Option<ParticleBlend>,
    /// `getParticleTypeName`: the texture file.
    pub texture: String,
    /// `ParticleAlignmentType`: 0 billboard, 1 XY plane, 2 conforming to the terrain.
    pub alignment: Int,
    pub is_streak: bool,
    pub is_smudge: bool,
    /// `getVolumeParticleDepth`: 1 unless a volume particle.
    pub volume_depth: UnsignedInt,
    pub points: Vec<ParticlePoint>,
}

/// The batches of every drawable-free system with particles, in system order.
pub fn gather_batches(mgr: &ParticleSystemManager) -> Vec<ParticleBatch> {
    let mut out = Vec::new();
    for &id in mgr.system_ids() {
        let Some(sys) = mgr.system(id) else {
            continue;
        };
        if sys.t.particle_type == PARTICLE_TYPE_DRAWABLE {
            continue;
        }
        let points: Vec<ParticlePoint> = mgr
            .particles_of(id)
            .map(|p| ParticlePoint {
                pos: p.pos,
                size: p.size,
                rgba: [p.color.red, p.color.green, p.color.blue, p.alpha],
                angle: (p.angle_z * 255.0 / (2.0 * PI)) as u8,
                personality: p.personality,
            })
            .collect();
        if points.is_empty() {
            continue;
        }
        out.push(ParticleBatch {
            system: id,
            shader: sys.t.shader_type,
            blend: blend_for_shader(sys.t.shader_type),
            texture: sys.t.particle_type_name.clone(),
            alignment: sys.t.particle_alignment,
            is_streak: sys.t.particle_type == PARTICLE_TYPE_STREAK,
            is_smudge: sys.t.particle_type == PARTICLE_TYPE_SMUDGE,
            volume_depth: sys.t.volume_particle_depth,
            points,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particle_sys::NoHost;
    use zh_assets::client_ini::particle::ParticleSystemTemplate;
    use zh_common::ini::GameClientRandomVariable;
    use zh_common::random_value::DistributionType;

    fn constant(v: Real) -> GameClientRandomVariable {
        let mut r = GameClientRandomVariable::default();
        r.set_range(v, v, DistributionType::Uniform);
        r
    }

    fn template(particle_type: Int) -> ParticleSystemTemplate {
        let mut t = ParticleSystemTemplate::new();
        t.shader_type = SHADER_ALPHA;
        t.particle_type = particle_type;
        t.particle_type_name = "Dot.tga".into();
        t.burst_count = constant(2.0);
        t.burst_delay = constant(99999.0);
        t.lifetime = constant(10.0);
        t.vel_damping = constant(1.0);
        t.size_rate_damping = constant(1.0);
        t.start_size = constant(4.0);
        t.angle_z = constant(PI);
        t.volume_particle_depth = 1;
        t.alpha_key[0].var = constant(0.5);
        t
    }

    #[test]
    fn a_system_becomes_a_batch_of_points() {
        let mut m = ParticleSystemManager::new();
        m.settings.max_particle_count = 100;
        m.add_template("A", template(1));
        m.add_template("D", template(PARTICLE_TYPE_DRAWABLE));
        m.create_particle_system("A", true).unwrap();
        m.create_particle_system("D", true).unwrap();
        m.frame = 1;
        m.update(&NoHost);
        let batches = gather_batches(&m);
        assert_eq!(batches.len(), 1, "drawable systems are the host's");
        let b = &batches[0];
        assert_eq!(b.blend, Some(ParticleBlend::Alpha));
        assert_eq!(b.texture, "Dot.tga");
        assert_eq!(b.points.len(), 2);
        assert_eq!(b.points[0].size, 4.0);
        assert_eq!(b.points[0].rgba[3], 0.5);
        // pi of 2pi: half of 255, truncated.
        assert_eq!(b.points[0].angle, 127);
    }

    #[test]
    fn shaders_map_to_blends() {
        assert_eq!(
            blend_for_shader(SHADER_ADDITIVE),
            Some(ParticleBlend::Additive)
        );
        assert_eq!(
            blend_for_shader(SHADER_MULTIPLY),
            Some(ParticleBlend::Multiply)
        );
        assert_eq!(blend_for_shader(0), None);
    }
}
