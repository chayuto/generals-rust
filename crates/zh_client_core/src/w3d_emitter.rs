//! W3D particle-emitter render objects: the `W3D_CHUNK_EMITTER` of a model, drawn through the
//! particle pass.
//!
//! Reference: `ParticleEmitterDefClass::Load_W3D` and its V1 conversion
//! (`vendor/GeneralsX/Core/Libraries/Source/WWVegas/WW3D2/part_ldr.cpp`),
//! `ParticleEmitterClass` (`part_emt.cpp`: `Create_New_Particles`, `Initialize_Particle`) and
//! `ParticleBufferClass::Update_Visual_Particle_State`
//! (`vendor/GeneralsX/GeneralsMD/Code/Libraries/Source/WWVegas/WW3D2/part_buf.cpp`).
//!
//! What follows the reference:
//! * One burst of `BurstSize` particles every `(uint)(1000 / EmissionRate)` ms, each living
//!   `Lifetime` seconds (1 when not positive).
//! * A particle starts at a random point of the creation volume (solid box, solid sphere,
//!   hollow sphere or solid cylinder, `v3_rnd.cpp`) rotated by the emitter's transform, moves at
//!   `rotate(velocity random + outward velocity + base velocity)` and is accelerated by the
//!   world-space acceleration: `p = p0 + v t + a t^2 / 2`.
//! * Colour, opacity and size are piecewise linear in the particle's age through the key
//!   lists, plus a per-particle random offset of up to the `*Random` of the properties chunk;
//!   colour and opacity clamp to 0..1, size to 0 or more (`Update_Visual_Particle_State`).
//! * A V1 emitter (no `INFOV2` chunk) is converted as `part_ldr.cpp` does: start to end colour
//!   and opacity over the fade time, a constant start size, additive blending.
//! * The blend comes from the chunk's `W3dShaderStruct`: an alpha test, additive (`dest` one),
//!   multiplicative (`dest` source colour) or alpha.
//!
//! What does not:
//! * The state is a function of the time, not a particle buffer: the particles that are alive
//!   at `t` are those born at the multiples of the interval in `(t - lifetime, t]`, with the
//!   random draws taken from a hash of the emitter's seed and the particle's number. An emitter
//!   has been running since time zero, so a `MaxEmissions` limit and `FutureStartTime` are not
//!   applied, and particles ride the emitter's current transform instead of staying where
//!   they were born.
//! * No rotation, frame or blur keys, and line mode emitters draw nothing.
//!
//! Tests: the unit tests below, and `tests/w3d_emitter_retail.rs` (the two retail models that
//! have emitters; skips without the game).

use std::sync::Arc;

use zh_assets::w3d::objects::{Emitter, VolumeRandomizer};
use zh_assets::wwmath::Matrix3D;

use crate::particle_draw::{ParticleBatch, ParticleBlend, ParticlePoint};
use crate::particle_sys::{SHADER_ADDITIVE, SHADER_ALPHA, SHADER_ALPHA_TEST, SHADER_MULTIPLY};
use zh_common::math::{gm_floorf, gm_sqrtf, Coord3D};

/// The most particles one emitter draws at once (the reference's buffer is sized by
/// `BurstSize * EmitRate * (MaxAge + 1)`).
const MAX_ALIVE: usize = 4096;

/// `Vector3Randomizer::CLASSID_*`.
const VOLUME_BOX: u32 = 0;
const VOLUME_SPHERE: u32 = 1;
const VOLUME_HOLLOW_SPHERE: u32 = 2;
const VOLUME_CYLINDER: u32 = 3;

/// A creation or velocity volume.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Volume {
    pub class_id: u32,
    pub values: [f32; 3],
}

impl Volume {
    fn from_w3d(v: &VolumeRandomizer) -> Self {
        Self {
            class_id: v.class_id,
            values: v.values,
        }
    }

    /// `Vector3Randomizer::Get_Vector`, the random draws from `rng`.
    fn sample(&self, rng: &mut Rng) -> [f32; 3] {
        let [a, b, c] = self.values;
        match self.class_id {
            VOLUME_SPHERE => loop {
                let v = [rng.signed() * a, rng.signed() * a, rng.signed() * a];
                if v[0] * v[0] + v[1] * v[1] + v[2] * v[2] <= a * a {
                    return v;
                }
            },
            VOLUME_HOLLOW_SPHERE => loop {
                let v = [rng.signed(), rng.signed(), rng.signed()];
                let l2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
                if l2 <= 1.0 && l2 > 0.0 {
                    let s = a / gm_sqrtf(l2);
                    return [v[0] * s, v[1] * s, v[2] * s];
                }
            },
            VOLUME_CYLINDER => {
                // `Vector3SolidCylinderRandomizer`: the axis is x, the extent `a`, the radius `b`.
                let x = rng.signed() * a;
                loop {
                    let (y, z) = (rng.signed() * b, rng.signed() * b);
                    if y * y + z * z <= b * b {
                        return [x, y, z];
                    }
                }
            }
            VOLUME_BOX => [rng.signed() * a, rng.signed() * b, rng.signed() * c],
            _ => [0.0; 3],
        }
    }
}

/// An emitter as the model file defines it.
#[derive(Clone, Debug)]
pub struct EmitterDef {
    pub name: String,
    pub texture: String,
    pub blend: ParticleBlend,
    /// `W3D_EMITTER_RENDER_MODE_*`: 0 triangles, 1 quads, 2 line.
    pub render_mode: u32,
    /// Seconds between bursts.
    pub interval: f32,
    pub burst_size: u32,
    /// `MaxEmissions` (0 for no limit); kept, not applied (see the module comment).
    pub max_emissions: u32,
    /// Seconds.
    pub lifetime: f32,
    pub creation: Volume,
    pub velocity_random: Volume,
    /// Per second, the units the file holds.
    pub base_velocity: [f32; 3],
    pub outward_velocity: f32,
    pub acceleration: [f32; 3],
    /// `(age in seconds, value)`; the first key is at 0.
    pub colors: Vec<(f32, [f32; 3])>,
    pub opacities: Vec<(f32, f32)>,
    pub sizes: Vec<(f32, f32)>,
    pub color_random: [f32; 3],
    pub opacity_random: f32,
    pub size_random: f32,
}

fn blend_of(shader: &[u8; 16]) -> ParticleBlend {
    // `W3dShaderStruct`: DestBlend at 3, SrcBlend at 7, AlphaTest at 12.
    let (dest, src, alpha_test) = (shader[3], shader[7], shader[12]);
    if alpha_test != 0 {
        ParticleBlend::AlphaTest
    } else if dest == 1 && src != 0 {
        ParticleBlend::Additive
    } else if dest == 2 && src == 0 {
        ParticleBlend::Multiply
    } else {
        ParticleBlend::Alpha
    }
}

fn shader_id(b: ParticleBlend) -> i32 {
    match b {
        ParticleBlend::Additive => SHADER_ADDITIVE,
        ParticleBlend::Alpha => SHADER_ALPHA,
        ParticleBlend::AlphaTest => SHADER_ALPHA_TEST,
        ParticleBlend::Multiply => SHADER_MULTIPLY,
    }
}

/// The key list of a properties chunk: the first entry is the start value (its time is not
/// read), the others `(time, value)`; the time of the start is 0.
fn keys<T: Copy>(list: &[(f32, T)]) -> Vec<(f32, T)> {
    let mut out = Vec::with_capacity(list.len());
    for (i, &(t, v)) in list.iter().enumerate() {
        out.push((if i == 0 { 0.0 } else { t }, v));
    }
    out
}

fn rgb(c: [u8; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]].map(|v| f32::from(v) / 255.0)
}

impl EmitterDef {
    /// `None` for an emitter with no `INFO` chunk, which has nothing to emit.
    pub fn from_w3d(e: &Emitter) -> Option<Self> {
        let info = e.info.as_ref()?;
        let [start_size, _end, lifetime, rate, max_emissions, vel_rand, pos_rand, fade, ..] =
            info.params;
        let (burst_size, creation, velocity_random, outward, blend, render_mode) = match &e.info_v2
        {
            Some(v2) => (
                v2.burst_size.max(1),
                Volume::from_w3d(&v2.creation_volume),
                Volume::from_w3d(&v2.velocity_random),
                v2.outward_velocity,
                blend_of(&v2.shader),
                v2.render_mode,
            ),
            // The V1 conversion: solid boxes of the random amounts, additive blending.
            None => (
                1,
                Volume {
                    class_id: VOLUME_BOX,
                    values: [pos_rand / 1000.0; 3],
                },
                Volume {
                    class_id: VOLUME_BOX,
                    values: [vel_rand; 3],
                },
                0.0,
                ParticleBlend::Additive,
                1,
            ),
        };
        let (colors, opacities, sizes, color_random, opacity_random, size_random) =
            match e.props.as_ref().filter(|_| e.info_v2.is_some()) {
                Some(p) => (
                    keys(&p.colors)
                        .into_iter()
                        .map(|(t, c)| (t, rgb(c)))
                        .collect(),
                    keys(&p.opacities),
                    keys(&p.sizes),
                    rgb(p.color_random),
                    p.opacity_random,
                    p.size_random,
                ),
                None => (
                    vec![(0.0, rgb(info.start_color)), (fade, rgb(info.end_color))],
                    vec![
                        (0.0, f32::from(info.start_color[3]) / 255.0),
                        (fade, f32::from(info.end_color[3]) / 255.0),
                    ],
                    vec![(0.0, start_size)],
                    [0.0; 3],
                    0.0,
                    0.0,
                ),
            };
        Some(Self {
            name: e.name.clone(),
            texture: info.texture.clone(),
            blend,
            render_mode,
            interval: if rate > 0.0 {
                {
                    let ms = gm_floorf(1000.0 / rate);
                    (if ms > 1.0 { ms } else { 1.0 }) / 1000.0
                }
            } else {
                1.0
            },
            burst_size,
            max_emissions: if max_emissions > 0.0 {
                max_emissions as u32
            } else {
                0
            },
            lifetime: if lifetime > 0.0 { lifetime } else { 1.0 },
            creation,
            velocity_random,
            base_velocity: info.velocity,
            outward_velocity: outward,
            acceleration: info.acceleration,
            colors,
            opacities,
            sizes,
            color_random,
            opacity_random,
            size_random,
        })
    }
}

/// An emitter placed in the world.
#[derive(Clone, Debug)]
pub struct EmitterInstance {
    pub def: Arc<EmitterDef>,
    /// The emitter's transform: its bone, or the object's root.
    pub transform: Matrix3D,
    /// Varies the random draws from one emitter to the next.
    pub seed: u32,
}

/// A small deterministic generator (splitmix64) for the per-particle draws.
struct Rng(u64);

impl Rng {
    fn new(seed: u32, particle: u64) -> Self {
        Rng(u64::from(seed).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ particle.wrapping_mul(0xD1B5_4A32_D192_ED03))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// `Get_Random_Float_Minus1_To_1`.
    fn signed(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
}

/// The value of a key list at `age`: linear between keys, the last one after the end.
fn sample<T: Copy>(list: &[(f32, T)], age: f32, lerp: impl Fn(T, T, f32) -> T) -> Option<T> {
    let first = list.first()?;
    let mut prev = *first;
    for &next in &list[1..] {
        if age < next.0 {
            let span = next.0 - prev.0;
            let f = if span > 0.0 {
                (age - prev.0) / span
            } else {
                0.0
            };
            return Some(lerp(prev.1, next.1, f));
        }
        prev = next;
    }
    Some(prev.1)
}

fn lerp1(a: f32, b: f32, f: f32) -> f32 {
    a + (b - a) * f
}

fn lerp3(a: [f32; 3], b: [f32; 3], f: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| lerp1(a[i], b[i], f))
}

fn rotate(m: &Matrix3D, v: [f32; 3]) -> [f32; 3] {
    let r = &m.0;
    [0, 1, 2].map(|i| r[i][0] * v[0] + r[i][1] * v[1] + r[i][2] * v[2])
}

impl EmitterInstance {
    /// The particles alive at `time` seconds as one batch, `None` when there are none or the
    /// emitter draws nothing (line mode). `system` is the batch's id.
    pub fn batch(&self, time: f32, system: u32) -> Option<ParticleBatch> {
        let d = &*self.def;
        if d.render_mode == 2 || time < 0.0 {
            return None;
        }
        // The bursts born in (time - lifetime, time].
        let newest = gm_floorf(time / d.interval) as i64;
        let oldest = gm_floorf((time - d.lifetime) / d.interval) as i64 + 1;
        let oldest = if oldest > 0 { oldest } else { 0 };
        let mut points = Vec::new();
        'bursts: for k in oldest..=newest {
            let age = time - k as f32 * d.interval;
            if age < 0.0 || age >= d.lifetime {
                continue;
            }
            for j in 0..d.burst_size {
                if points.len() >= MAX_ALIVE {
                    break 'bursts;
                }
                points.push(self.particle(k as u64 * u64::from(d.burst_size) + u64::from(j), age));
            }
        }
        if points.is_empty() {
            return None;
        }
        Some(ParticleBatch {
            system,
            shader: shader_id(d.blend),
            blend: Some(d.blend),
            texture: d.texture.clone(),
            alignment: 0,
            is_streak: false,
            is_smudge: false,
            volume_depth: 1,
            points,
        })
    }

    /// `Initialize_Particle` and the visual state at `age` seconds.
    fn particle(&self, number: u64, age: f32) -> ParticlePoint {
        let d = &*self.def;
        let mut rng = Rng::new(self.seed, number);
        let local = d.creation.sample(&mut rng);
        let mut vel = d.velocity_random.sample(&mut rng);
        if d.outward_velocity != 0.0 {
            let l2 = local[0] * local[0] + local[1] * local[1] + local[2] * local[2];
            let out = if l2 > 0.0 {
                let s = d.outward_velocity / gm_sqrtf(l2);
                [local[0] * s, local[1] * s, local[2] * s]
            } else {
                [d.outward_velocity, 0.0, 0.0]
            };
            for i in 0..3 {
                vel[i] += out[i];
            }
        }
        for i in 0..3 {
            vel[i] += d.base_velocity[i];
        }
        let (p0, v) = (rotate(&self.transform, local), rotate(&self.transform, vel));
        let origin = [
            self.transform.0[0][3],
            self.transform.0[1][3],
            self.transform.0[2][3],
        ];
        let pos: [f32; 3] =
            [0, 1, 2].map(|i| origin[i] + p0[i] + v[i] * age + 0.5 * d.acceleration[i] * age * age);

        let r_color = [rng.signed(), rng.signed(), rng.signed()];
        let r_alpha = rng.signed();
        let r_size = rng.signed();
        let color = sample(&d.colors, age, lerp3).unwrap_or([1.0; 3]);
        let color = [0, 1, 2].map(|i| (color[i] + r_color[i] * d.color_random[i]).clamp(0.0, 1.0));
        let alpha = sample(&d.opacities, age, lerp1).unwrap_or(1.0);
        let alpha = (alpha + r_alpha * d.opacity_random).clamp(0.0, 1.0);
        let size = sample(&d.sizes, age, lerp1).unwrap_or(1.0);
        let size = size + r_size * d.size_random;
        let size = if size > 0.0 { size } else { 0.0 };
        // `PointGroupClass` takes the diffuse colour and alpha as given; an additive particle
        // fades through its colour.
        let rgb = if d.blend == ParticleBlend::Additive {
            color.map(|c| c * alpha)
        } else {
            color
        };
        ParticlePoint {
            pos: Coord3D::new(pos[0], pos[1], pos[2]),
            size,
            rgba: [rgb[0], rgb[1], rgb[2], alpha],
            angle: 0,
            personality: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def() -> EmitterDef {
        EmitterDef {
            name: "Spray".into(),
            texture: "drop.tga".into(),
            blend: ParticleBlend::Alpha,
            render_mode: 1,
            interval: 0.1,
            burst_size: 2,
            max_emissions: 0,
            lifetime: 1.0,
            creation: Volume {
                class_id: VOLUME_BOX,
                values: [0.0; 3],
            },
            velocity_random: Volume {
                class_id: VOLUME_BOX,
                values: [0.0; 3],
            },
            base_velocity: [0.0, 0.0, 10.0],
            outward_velocity: 0.0,
            acceleration: [0.0, 0.0, -10.0],
            colors: vec![(0.0, [1.0, 0.0, 0.0]), (1.0, [0.0, 0.0, 1.0])],
            opacities: vec![(0.0, 1.0), (1.0, 0.0)],
            sizes: vec![(0.0, 2.0), (0.5, 4.0)],
            color_random: [0.0; 3],
            opacity_random: 0.0,
            size_random: 0.0,
        }
    }

    fn at(m: Matrix3D) -> EmitterInstance {
        EmitterInstance {
            def: Arc::new(def()),
            transform: m,
            seed: 1,
        }
    }

    const IDENT: Matrix3D = Matrix3D([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]);

    #[test]
    fn bursts_are_born_each_interval_and_die_at_the_lifetime() {
        let e = at(IDENT);
        // At 0.55 s the bursts born at 0 .. 0.5 s are alive: six of them, two particles each.
        assert_eq!(e.batch(0.55, 1).unwrap().points.len(), 12);
        // At 5.05 s the ones born in (4.05, 5.05]: ten bursts.
        assert_eq!(e.batch(5.05, 1).unwrap().points.len(), 20);
        assert!(e.batch(-1.0, 1).is_none());
    }

    #[test]
    fn a_particle_follows_velocity_and_acceleration() {
        // Born at 0.0, age 0.5: z = 10 * 0.5 - 0.5 * 10 * 0.25.
        let b = at(IDENT).batch(0.5, 1).unwrap();
        let oldest = b.points[0];
        assert!((oldest.pos.z - 3.75).abs() < 1e-5, "{}", oldest.pos.z);
        // The key lists: halfway between red and blue and half opaque, size at its key.
        assert!((oldest.rgba[0] - 0.5).abs() < 1e-5 && (oldest.rgba[2] - 0.5).abs() < 1e-5);
        assert!((oldest.rgba[3] - 0.5).abs() < 1e-5);
        assert!((oldest.size - 4.0).abs() < 1e-5);
    }

    #[test]
    fn the_emitters_transform_places_and_turns_the_velocity() {
        // Turned a quarter about y (z goes to x) and moved to x = 100.
        let m = Matrix3D([
            [0.0, 0.0, 1.0, 100.0],
            [0.0, 1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0, 0.0],
        ]);
        let b = at(m).batch(0.5, 1).unwrap();
        let p = b.points[0].pos;
        // Velocity along local z is world x; the acceleration stays in world space (-z).
        assert!((p.x - 105.0).abs() < 1e-4, "{}", p.x);
        assert!((p.z + 1.25).abs() < 1e-4, "{}", p.z);
    }

    #[test]
    fn a_creation_volume_scatters_inside_its_extent_and_is_repeatable() {
        let mut d = def();
        d.creation = Volume {
            class_id: VOLUME_SPHERE,
            values: [3.0, 0.0, 0.0],
        };
        d.base_velocity = [0.0; 3];
        d.acceleration = [0.0; 3];
        let e = EmitterInstance {
            def: Arc::new(d),
            transform: IDENT,
            seed: 7,
        };
        let a = e.batch(0.9, 1).unwrap();
        let b = e.batch(0.9, 1).unwrap();
        assert_eq!(a.points, b.points);
        for p in &a.points {
            let l = gm_sqrtf(p.pos.x * p.pos.x + p.pos.y * p.pos.y + p.pos.z * p.pos.z);
            assert!(l <= 3.0 + 1e-4);
        }
        assert!(a.points.iter().any(|p| p.pos.x != 0.0));
    }

    #[test]
    fn the_shader_bytes_pick_the_blend() {
        let mut s = [0u8; 16];
        s[3] = 1;
        s[7] = 2;
        assert_eq!(blend_of(&s), ParticleBlend::Additive);
        s[3] = 5;
        s[7] = 2;
        assert_eq!(blend_of(&s), ParticleBlend::Alpha);
        s[12] = 1;
        assert_eq!(blend_of(&s), ParticleBlend::AlphaTest);
        let mut m = [0u8; 16];
        m[3] = 2;
        assert_eq!(blend_of(&m), ParticleBlend::Multiply);
    }

    #[test]
    fn line_mode_draws_nothing() {
        let mut d = def();
        d.render_mode = 2;
        let e = EmitterInstance {
            def: Arc::new(d),
            transform: IDENT,
            seed: 1,
        };
        assert!(e.batch(0.5, 1).is_none());
    }
}
